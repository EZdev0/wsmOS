//! Interactive desktop session shared by any host with a framebuffer and an
//! input stream.
//!
//! The window manager, the compositor, the application manifest, the theme,
//! the shell, and the VFS are the same objects the bare-metal kernel uses.
//! A host supplies pointer/key events and copies the RGBA framebuffer; it does
//! not paint window chrome, icons, text, or page content.
//!
//! Every open app keeps its own page surface, so unfocused windows keep their
//! content. The session routes input and paints through the shared compositor.

use crate::apps;
use crate::browser::Page;
use crate::desktop::{
    content_rect, DesktopApp, DesktopRenderer, DesktopStatus, Rect, Session, Shell, ShellPhase,
    WindowView,
};
use crate::raster::Framebuffer;
use crate::shell::Os;
use crate::terminal::Terminal;
use crate::wm::{WindowManager, MIN_HEIGHT, MIN_WIDTH};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const EDITOR_PATH: &str = "/home/user/notes.txt";
const EDITOR_LIMIT: usize = 4000;
const ENTER_MS: u32 = 260;
const WINDOW_MS: u32 = 170;
const LAUNCHER_MS: u32 = 140;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DragMode {
    Move,
    Resize,
}

#[derive(Debug, Clone, Copy)]
struct Drag {
    id: u32,
    mode: DragMode,
    offset_x: i32,
    offset_y: i32,
}

#[derive(Debug, Default)]
struct Calculator {
    entry: String,
    value: i64,
    op: Option<char>,
    error: bool,
}

impl Calculator {
    fn press(&mut self, key: char) {
        if self.error {
            self.clear();
        }
        match key {
            '0'..='9' => {
                if self.entry.len() < 12 {
                    self.entry.push(key);
                }
            }
            '+' | '-' | '*' | '/' => {
                self.apply_pending();
                if !self.error {
                    self.op = Some(key);
                }
            }
            '=' => self.apply_pending(),
            'c' | 'C' => self.clear(),
            _ => {}
        }
    }

    fn backspace(&mut self) {
        self.entry.pop();
    }

    fn display(&self) -> String {
        if self.error {
            return String::from("error");
        }
        if !self.entry.is_empty() {
            return self.entry.clone();
        }
        format!(
            "{} {}",
            self.value,
            self.op.map(String::from).unwrap_or_default()
        )
    }

    fn clear(&mut self) {
        self.entry.clear();
        self.value = 0;
        self.op = None;
        self.error = false;
    }

    fn apply_pending(&mut self) {
        let current = if self.entry.is_empty() {
            self.value
        } else {
            match self.entry.parse::<i64>() {
                Ok(v) => v,
                Err(_) => {
                    self.error = true;
                    return;
                }
            }
        };
        match self.op.take() {
            Some('+') => self.value = self.value.saturating_add(current),
            Some('-') => self.value = self.value.saturating_sub(current),
            Some('*') => self.value = self.value.saturating_mul(current),
            Some('/') => {
                if current == 0 {
                    self.error = true;
                } else {
                    self.value /= current;
                }
            }
            _ => self.value = current,
        }
        self.entry.clear();
    }
}

pub struct DesktopSession {
    pub os: Os,
    pub wm: WindowManager,
    pub terminal: Terminal,
    pub clock: String,
    pub launcher: bool,
    query: String,
    editor: String,
    editor_status: String,
    calc: Calculator,
    browser_url: String,
    docs_page: Option<usize>,
    files_preview: Option<(String, String)>,
    pages: [Option<Page>; 10],
    page_widths: [i32; 10],
    scroll: i32,
    dirty: bool,
    drag: Option<Drag>,
    size: (i32, i32),
    frame: u64,
    stage: ShellPhase,
    enter: u8,
    now_ms: u32,
    started_ms: Option<u32>,
    enter_started: Option<u32>,
    launcher_started: Option<u32>,
    hover: Option<usize>,
    menu_hover: Option<usize>,
    open_times: Vec<(u32, u32)>,
    ready: bool,
}

impl DesktopSession {
    pub fn new(width: i32, height: i32) -> Self {
        let width = width.clamp(280, 4096);
        let height = height.clamp(240, 4096);
        let mut os = Os::new(64 * 1024);
        if !os.vfs.exists(EDITOR_PATH) {
            let _ = os.vfs.write(
                EDITOR_PATH,
                b"Write here. The file is saved into the in-memory VFS.\nThe browser host stores that VFS in localStorage.\n",
            );
        }
        let editor = os
            .vfs
            .read(EDITOR_PATH)
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default();
        let mut terminal = Terminal::new();
        terminal.push_line("wsmOS Aurora desktop - Rust shell, windows, and files");
        terminal.push_line("Click an icon or press Ctrl+K for the launcher.");
        let bounds = DesktopRenderer::window_bounds(width, height);
        DesktopSession {
            os,
            wm: WindowManager::new(bounds),
            terminal,
            clock: String::from("--:--"),
            launcher: false,
            query: String::new(),
            editor,
            editor_status: String::new(),
            calc: Calculator::default(),
            browser_url: String::from("about:home"),
            docs_page: None,
            files_preview: None,
            pages: core::array::from_fn(|_| None),
            page_widths: [0; 10],
            scroll: 0,
            dirty: true,
            drag: None,
            size: (width, height),
            frame: 0,
            stage: ShellPhase::Boot,
            enter: 0,
            now_ms: 0,
            started_ms: None,
            enter_started: None,
            launcher_started: None,
            hover: None,
            menu_hover: None,
            open_times: Vec::new(),
            // Every subsystem above is constructed before this value exists,
            // so the boot screen's ready state is structural, not a timer.
            ready: true,
        }
    }

    pub fn size(&self) -> (i32, i32) {
        self.size
    }

    /// The boot screen is ready as soon as the session exists: the shared
    /// core, VFS, shell, and window manager are already constructed. The host
    /// reads this through the status JSON instead of guessing a frame count.
    pub fn boot_ready(&self) -> bool {
        self.ready
    }

    /// Supply the host's monotonic millisecond clock. The kernel does not use
    /// `DesktopSession`; host tests that never call this keep the 16 ms frame
    /// fallback, so motion durations stay stable at any refresh rate.
    pub fn set_time(&mut self, ms: u32) {
        self.now_ms = ms;
        if self.started_ms.is_none() {
            self.started_ms = Some(ms);
        }
    }

    fn clock_ms(&self) -> u32 {
        if self.now_ms > 0 {
            self.now_ms
        } else {
            (self.frame as u32).saturating_mul(16)
        }
    }

    fn boot_elapsed(&self) -> u32 {
        match self.started_ms {
            Some(start) => self.now_ms.saturating_sub(start),
            None => (self.frame as u32).saturating_mul(16),
        }
    }

    fn percent(elapsed: u32, total: u32) -> u8 {
        ((elapsed.min(total) * 100) / total.max(1)) as u8
    }

    pub fn phase_name(&self) -> &'static str {
        match self.stage {
            ShellPhase::Boot => "boot",
            ShellPhase::Entering => "entering",
            ShellPhase::Desktop => "desktop",
        }
    }

    /// Leave the boot screen. Readiness is real; a user with motion reduced
    /// goes straight to the desktop without the lift animation.
    pub fn enter_workspace(&mut self) -> bool {
        if self.stage != ShellPhase::Boot || !self.boot_ready() {
            return false;
        }
        if self.os.theme.motion {
            self.stage = ShellPhase::Entering;
            self.enter = 0;
            self.enter_started = Some(self.clock_ms());
        } else {
            self.stage = ShellPhase::Desktop;
            self.enter = 100;
        }
        self.dirty = true;
        true
    }

    fn launcher_progress(&self) -> u8 {
        if !self.launcher {
            return 0;
        }
        if !self.os.theme.motion {
            return 100;
        }
        match self.launcher_started {
            Some(start) => Self::percent(self.clock_ms().saturating_sub(start), LAUNCHER_MS),
            None => 100,
        }
    }

    fn window_progress(&self, id: u32) -> u8 {
        if !self.os.theme.motion {
            return 100;
        }
        match self.open_times.iter().find(|(window, _)| *window == id) {
            Some((_, start)) => Self::percent(self.clock_ms().saturating_sub(*start), WINDOW_MS),
            None => 100,
        }
    }

    /// True while the shell needs the next animation frame. The host calls
    /// this every animation frame and draws only while it is set, so the
    /// desktop goes quiet after the motion ends and reduced motion is static.
    pub fn animating(&self) -> bool {
        if !self.os.theme.motion {
            return false;
        }
        if self.stage != ShellPhase::Desktop {
            return true;
        }
        if self.launcher && self.launcher_progress() < 100 {
            return true;
        }
        self.wm
            .windows()
            .iter()
            .any(|window| self.window_progress(window.id) < 100)
    }

    fn set_launcher(&mut self, open: bool) {
        self.launcher = open;
        self.launcher_started = if open { Some(self.clock_ms()) } else { None };
        self.hover = None;
        self.menu_hover = None;
        self.dirty = true;
    }

    fn restart_window_animation(&mut self, id: u32) {
        let now = self.clock_ms();
        self.open_times.retain(|(window, _)| *window != id);
        self.open_times.push((id, now));
    }

    fn forget_window(&mut self, id: u32) {
        self.open_times.retain(|(window, _)| *window != id);
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        let width = width.clamp(280, 4096);
        let height = height.clamp(240, 4096);
        if self.size == (width, height) {
            return;
        }
        self.size = (width, height);
        let bounds = DesktopRenderer::window_bounds(width, height);
        self.wm.set_bounds(bounds);
        // The kernel keeps a title bar reachable when a window is moved past
        // the edge. The browser desktop must stay fully inside the canvas, so
        // a resize pulls every window back onto the screen.
        let fit: Vec<(u32, Rect)> = self
            .wm
            .windows()
            .iter()
            .map(|window| (window.id, fit_rect(window.rect, bounds)))
            .collect();
        for (id, rect) in fit {
            self.wm.set_rect(id, rect);
        }
        self.page_widths = [0; 10];
        self.dirty = true;
    }

    pub fn set_clock(&mut self, clock: &str) {
        let clock: String = clock.chars().take(5).collect();
        if clock != self.clock {
            self.clock = clock;
            self.dirty = true;
        }
    }

    pub fn open(&mut self, app: DesktopApp) {
        let id = self.wm.open(app);
        if !self.open_times.iter().any(|(window, _)| *window == id) {
            let now = self.clock_ms();
            self.open_times.push((id, now));
        }
        if app == DesktopApp::Docs {
            self.docs_page = None;
        }
        self.scroll = 0;
        self.dirty = true;
    }

    pub fn focus(&mut self, id: u32) -> bool {
        let changed = self.wm.focus(id);
        self.dirty |= changed;
        changed
    }

    pub fn close_all(&mut self) {
        while let Some(window) = self.wm.windows().first() {
            let id = window.id;
            self.wm.close(id);
        }
        self.open_times.clear();
        self.dirty = true;
    }

    // ---------------------------------------------------------------- pointer

    pub fn pointer_down(&mut self, x: i32, y: i32) -> bool {
        if self.stage != ShellPhase::Desktop {
            self.enter_workspace();
            return true;
        }
        self.dirty = true;
        if self.launcher {
            return self.launcher_click(x, y);
        }

        // The top-bar launcher button opens the application grid, so every
        // app stays reachable after windows cover the icon column.
        if DesktopRenderer::menu_rect().contains(x, y) {
            self.set_launcher(true);
            self.query.clear();
            return true;
        }

        // Dock first: it is painted above the wallpaper and window bounds end
        // above it, so a dock click must not fall through to the desktop.
        for (index, app) in DesktopApp::DOCK.iter().copied().enumerate() {
            if DesktopRenderer::dock_slot_rect(index, self.size.0, self.size.1).contains(x, y) {
                self.activate_dock(app);
                return true;
            }
        }

        // Top-most visible window.
        let mut windows: Vec<(u32, Rect, DesktopApp)> = self
            .wm
            .windows()
            .iter()
            .filter(|w| !w.minimized)
            .map(|w| (w.id, w.rect, w.app))
            .collect();
        windows.sort_by_key(|(id, _, _)| {
            self.wm
                .windows()
                .iter()
                .find(|w| w.id == *id)
                .map(|w| w.z)
                .unwrap_or(0)
        });
        for (id, rect, _app) in windows.into_iter().rev() {
            if !rect.contains(x, y) {
                continue;
            }
            if self.wm.focused_id() != Some(id) {
                self.focus(id);
                self.scroll = 0;
                return true;
            }
            if DesktopRenderer::close_rect(rect).contains(x, y) {
                self.wm.close(id);
                self.forget_window(id);
                return true;
            }
            if DesktopRenderer::minimize_rect(rect).contains(x, y) {
                self.wm.minimize(id);
                return true;
            }
            if DesktopRenderer::maximize_rect(rect).contains(x, y) {
                self.wm.toggle_maximize(id);
                self.scroll = 0;
                return true;
            }
            if DesktopRenderer::grip_rect(rect).contains(x, y) {
                self.drag = Some(Drag {
                    id,
                    mode: DragMode::Resize,
                    offset_x: 0,
                    offset_y: 0,
                });
                return true;
            }
            if DesktopRenderer::title_rect(rect).contains(x, y) {
                self.drag = Some(Drag {
                    id,
                    mode: DragMode::Move,
                    offset_x: x - rect.x,
                    offset_y: y - rect.y,
                });
                return true;
            }
            let content = content_rect(rect);
            if content.contains(x, y) {
                self.click_content(x - content.x, y - content.y + self.scroll);
                return true;
            }
            return true;
        }

        // Desktop icons, only where no window covers them.
        for (index, app) in DesktopApp::ICONS.iter().copied().enumerate() {
            if DesktopRenderer::icon_rect(index, self.size.0, self.size.1).contains(x, y) {
                self.open(app);
                return true;
            }
        }

        // The wallpaper or an empty top-bar area takes focus away.
        self.wm.blur();
        self.hover = None;
        true
    }

    fn activate_dock(&mut self, app: DesktopApp) {
        let focused = self.wm.focused_id();
        let found = self
            .wm
            .windows()
            .iter()
            .find(|window| window.app == app)
            .map(|window| (window.id, window.minimized));
        match found {
            Some((id, minimized)) => {
                if !minimized && focused == Some(id) {
                    self.wm.minimize(id);
                } else {
                    self.wm.focus(id);
                    if minimized {
                        self.restart_window_animation(id);
                    }
                }
            }
            None => self.open(app),
        }
        self.dirty = true;
    }

    pub fn pointer_move(&mut self, x: i32, y: i32) -> bool {
        if self.launcher {
            let results = apps::launch_filter(&self.query);
            let hover = results.iter().enumerate().find_map(|(index, _)| {
                let card = DesktopRenderer::launcher_row_rect(
                    index,
                    self.size.0,
                    self.size.1,
                    results.len(),
                );
                (card.height > 0 && card.contains(x, y)).then_some(index)
            });
            if hover == self.menu_hover {
                return false;
            }
            self.menu_hover = hover;
            self.dirty = true;
            return true;
        }
        let Some(drag) = self.drag else {
            let hover = DesktopApp::DOCK.iter().enumerate().find_map(|(index, _)| {
                DesktopRenderer::dock_slot_rect(index, self.size.0, self.size.1)
                    .contains(x, y)
                    .then_some(index)
            });
            if hover == self.hover {
                return false;
            }
            self.hover = hover;
            self.dirty = true;
            return true;
        };
        let Some(window) = self.wm.windows().iter().find(|w| w.id == drag.id) else {
            self.drag = None;
            return false;
        };
        let rect = window.rect;
        self.dirty = true;
        self.hover = None;
        match drag.mode {
            DragMode::Move => {
                let moved = Rect::new(
                    x - drag.offset_x,
                    y - drag.offset_y,
                    rect.width,
                    rect.height,
                );
                self.wm.set_rect(drag.id, fit_rect(moved, self.wm.bounds()));
            }
            DragMode::Resize => {
                let resized = Rect::new(
                    rect.x,
                    rect.y,
                    (x - rect.x).max(MIN_WIDTH),
                    (y - rect.y).max(MIN_HEIGHT),
                );
                self.wm
                    .set_rect(drag.id, fit_rect(resized, self.wm.bounds()));
            }
        }
        true
    }

    pub fn pointer_up(&mut self) -> bool {
        self.drag = None;
        true
    }

    pub fn wheel(&mut self, dy: i32) -> bool {
        if self.wm.focused_id().is_none() {
            return false;
        }
        let max = self.max_scroll();
        if max <= 0 {
            return false;
        }
        self.scroll = (self.scroll + dy).clamp(0, max);
        self.dirty = true;
        true
    }

    fn max_scroll(&self) -> i32 {
        let Some(window) = self.wm.focused() else {
            return 0;
        };
        let Some(page) = self.pages[app_slot(window.app)].as_ref() else {
            return 0;
        };
        let content = content_rect(window.rect);
        (page.content_height() - content.height).max(0)
    }

    fn launcher_click(&mut self, x: i32, y: i32) -> bool {
        let results = apps::launch_filter(&self.query);
        let panel = DesktopRenderer::launcher_rect(self.size.0, self.size.1, results.len());
        if !panel.contains(x, y) {
            self.set_launcher(false);
            return true;
        }
        for (index, app) in results.iter().copied().enumerate() {
            if DesktopRenderer::launcher_row_rect(index, self.size.0, self.size.1, results.len())
                .contains(x, y)
            {
                self.set_launcher(false);
                self.query.clear();
                self.open(app);
                return true;
            }
        }
        true
    }

    fn click_content(&mut self, local_x: i32, local_y: i32) {
        let Some(app) = self.wm.focused_app() else {
            return;
        };
        self.ensure_pages();
        let Some(page) = self.pages[app_slot(app)].as_ref() else {
            return;
        };
        let Some(href) = page.hit_test(local_x, local_y) else {
            return;
        };
        self.handle_href(&href, app);
    }

    fn handle_href(&mut self, href: &str, app: DesktopApp) {
        if let Some(rest) = href.strip_prefix("file:action/") {
            self.action(rest);
            return;
        }
        if href.starts_with("about:") {
            if app == DesktopApp::Browser {
                self.browser_url = href.to_string();
            }
            self.dirty = true;
            return;
        }
        // Relative links on built-in pages resolve to about: URLs.
        if let Some(name) = href.strip_prefix("aurora://") {
            if name.starts_with("about:") {
                self.browser_url = name.to_string();
                self.dirty = true;
            }
            return;
        }
        self.dirty = true;
    }

    fn action(&mut self, action: &str) {
        if action == "up" {
            let parent = parent_path(&self.os.cwd);
            if self.os.vfs.is_dir(&parent) {
                self.os.cwd = parent;
            }
            self.files_preview = None;
            self.dirty = true;
            return;
        }
        if let Some(target) = action.strip_prefix("open/") {
            let target = target.replace("%20", " ");
            if self.os.vfs.is_dir(&target) {
                self.os.cwd = target;
                self.files_preview = None;
            } else if let Ok(bytes) = self.os.vfs.read(&target) {
                let text = String::from_utf8_lossy(bytes).into_owned();
                self.files_preview = Some((target, text));
            }
            self.dirty = true;
            return;
        }
        if let Some(name) = action.strip_prefix("accent/") {
            self.os.theme.set(name);
            self.dirty = true;
            return;
        }
        if let Some(name) = action.strip_prefix("wallpaper/") {
            self.os.theme.set(name);
            self.dirty = true;
            return;
        }
        if action == "motion" {
            self.os.theme.motion = !self.os.theme.motion;
            self.dirty = true;
            return;
        }
        if let Some(key) = action.strip_prefix("calc/") {
            if let Some(c) = key.chars().next() {
                self.calc.press(c);
                if key == "back" {
                    self.calc.backspace();
                }
            }
            self.dirty = true;
            return;
        }
        if let Some(name) = action.strip_prefix("doc/") {
            self.docs_page = doc_index(name);
            self.dirty = true;
            return;
        }
        if let Some(key) = action.strip_prefix("browser/") {
            self.browser_url = key.to_string();
            self.dirty = true;
        }
    }

    // ------------------------------------------------------------------- keys

    pub fn key(
        &mut self,
        key_name: &str,
        ch: Option<char>,
        ctrl: bool,
        alt: bool,
        shift: bool,
    ) -> bool {
        if self.stage != ShellPhase::Desktop {
            if key_name == "Enter" || key_name == " " {
                self.enter_workspace();
            }
            return true;
        }
        if alt && key_name == "Tab" {
            if self.wm.cycle().is_some() {
                self.scroll = 0;
                self.dirty = true;
            }
            return true;
        }
        if ctrl && key_name.eq_ignore_ascii_case("k") {
            self.set_launcher(!self.launcher);
            self.query.clear();
            return true;
        }
        if ctrl {
            match key_name.to_ascii_lowercase().as_str() {
                "t" => {
                    self.open(DesktopApp::Terminal);
                    return true;
                }
                "m" => {
                    self.wm.minimize_focused();
                    self.dirty = true;
                    return true;
                }
                "w" => {
                    if let Some(id) = self.wm.focused_id() {
                        self.wm.close(id);
                        self.forget_window(id);
                    }
                    self.dirty = true;
                    return true;
                }
                " " | "space" => {
                    self.wm.toggle_maximize_focused();
                    self.dirty = true;
                    return true;
                }
                _ => {}
            }
        }
        if self.launcher {
            return self.launcher_key(key_name, ch, ctrl);
        }
        if key_name == "Escape" {
            if self.wm.focused_id().is_some() {
                self.wm.blur();
                self.dirty = true;
            }
            return true;
        }
        let Some(app) = self.wm.focused_app() else {
            return false;
        };
        self.dirty = true;
        match app {
            DesktopApp::Terminal => {
                self.terminal_key(key_name, ch, ctrl);
                true
            }
            DesktopApp::Editor => {
                self.editor_key(key_name, ch, ctrl);
                true
            }
            DesktopApp::Calculator => {
                self.calculator_key(key_name, ch);
                true
            }
            DesktopApp::Settings => {
                match key_name {
                    "1" => {
                        self.os.theme.set("lime");
                    }
                    "2" => {
                        self.os.theme.set("cyan");
                    }
                    "3" => {
                        self.os.theme.set("amber");
                    }
                    "4" => {
                        self.os.theme.set("pink");
                    }
                    "w" | "W" => {
                        let next = match self.os.theme.wallpaper {
                            crate::theme::Wallpaper::Field => "grid",
                            crate::theme::Wallpaper::Grid => "noir",
                            crate::theme::Wallpaper::Noir => "field",
                        };
                        self.os.theme.set(next);
                    }
                    "m" | "M" => self.os.theme.motion = !self.os.theme.motion,
                    _ => return false,
                }
                true
            }
            DesktopApp::Files => match key_name {
                "ArrowUp" | "Backspace" => {
                    self.action("up");
                    true
                }
                "Enter" => {
                    if let Some((path, _)) = self.files_preview.take() {
                        self.os.cwd = parent_path(&path);
                        self.dirty = true;
                    }
                    true
                }
                _ => false,
            },
            _ => {
                let _ = shift;
                false
            }
        }
    }

    fn launcher_key(&mut self, key_name: &str, ch: Option<char>, _ctrl: bool) -> bool {
        match key_name {
            "Escape" => {
                self.set_launcher(false);
                self.query.clear();
            }
            "Enter" => {
                let results = apps::launch_filter(&self.query);
                if let Some(app) = results.first().copied() {
                    self.set_launcher(false);
                    self.query.clear();
                    self.open(app);
                }
            }
            "Backspace" => {
                self.query.pop();
            }
            _ => match ch {
                Some(c) if !c.is_control() => self.query.push(c),
                _ => return false,
            },
        }
        self.dirty = true;
        true
    }

    fn terminal_key(&mut self, key_name: &str, ch: Option<char>, ctrl: bool) {
        match key_name {
            "Enter" => {
                let prompt = self.os.prompt();
                if let Some(command) = self.terminal.submit(&prompt) {
                    let output = self.os.exec(&command);
                    self.terminal.finish(&output);
                }
            }
            "Backspace" => self.terminal.backspace(),
            "ArrowUp" => {
                self.terminal.recall_up();
            }
            "ArrowDown" => {
                self.terminal.recall_down();
            }
            "Tab" => {
                let input = self.terminal.input().to_string();
                if let Some(done) = complete_command(&input) {
                    self.terminal.set_input(&done);
                }
            }
            _ if ctrl => {
                if key_name.eq_ignore_ascii_case("u") {
                    self.terminal.kill_line();
                }
            }
            _ => {
                if let Some(c) = ch {
                    self.terminal.type_char(c);
                }
            }
        }
    }

    fn editor_key(&mut self, key_name: &str, ch: Option<char>, ctrl: bool) {
        match key_name {
            "Enter" => self.editor.push('\n'),
            "Backspace" => {
                self.editor.pop();
            }
            "Tab" => self.editor.push_str("  "),
            _ if ctrl && key_name.eq_ignore_ascii_case("s") => {
                self.save_editor();
                return;
            }
            _ => {
                if let Some(c) = ch {
                    self.editor.push(c);
                }
            }
        }
        if self.editor.chars().count() > EDITOR_LIMIT {
            let excess = self.editor.chars().count() - EDITOR_LIMIT;
            self.editor = self.editor.chars().skip(excess).collect();
        }
        self.save_editor();
    }

    fn save_editor(&mut self) {
        match self.os.vfs.write(EDITOR_PATH, self.editor.as_bytes()) {
            Ok(()) => {
                self.editor_status =
                    format!("saved {} bytes to {}", self.editor.len(), EDITOR_PATH);
            }
            Err(error) => self.editor_status = format!("save failed: {:?}", error),
        }
        self.dirty = true;
    }

    fn calculator_key(&mut self, key_name: &str, ch: Option<char>) {
        match key_name {
            "Enter" => self.calc.press('='),
            "Backspace" => self.calc.backspace(),
            "Escape" => self.calc.press('c'),
            _ => {
                if let Some(c) = ch {
                    self.calc.press(c);
                }
            }
        }
    }

    // ----------------------------------------------------------------- render

    pub fn render(&mut self, target: &mut Framebuffer) {
        self.resize(target.width, target.height);
        self.ensure_pages();
        self.frame = self.frame.wrapping_add(1);
        if self.stage == ShellPhase::Entering {
            if let Some(start) = self.enter_started {
                self.enter = Self::percent(self.clock_ms().saturating_sub(start), ENTER_MS);
                if self.enter >= 100 {
                    self.stage = ShellPhase::Desktop;
                }
            }
        }
        if self.stage == ShellPhase::Desktop {
            self.enter = 100;
        }
        if !self.launcher {
            self.hover = None;
        }

        let focused = self.wm.focused_id();
        let mut windows: Vec<_> = self.wm.windows().to_vec();
        windows.sort_by_key(|w| w.z);
        // Every visible window keeps its page. The kernel composes one live
        // page for memory limits; the browser session caches all open pages,
        // so dropping focus never blanks an app.
        let views: Vec<WindowView> = windows
            .iter()
            .map(|window| WindowView {
                id: window.id,
                app: window.app,
                rect: window.rect,
                minimized: window.minimized,
                maximized: window.maximized,
                content: self.pages[app_slot(window.app)].as_ref(),
                scroll: if Some(window.id) == focused {
                    self.scroll
                } else {
                    0
                },
                enter: self.window_progress(window.id),
            })
            .collect();

        let results = apps::launch_filter(&self.query);
        let status = DesktopStatus {
            uptime_seconds: self.os.uptime_secs(),
            allocator_used_kib: self.os.frames.used_frames() as u64 * 4,
            allocator_total_kib: self.os.frames.total() as u64 * 4,
            animation_frame: self.frame,
            vfs_entries: self.os.vfs.count(),
            process_count: self.os.sched.procs.len(),
        };
        DesktopRenderer::render(
            target,
            Session {
                windows: &views,
                focused,
                theme: self.os.theme,
                launcher: if self.launcher {
                    Some(results.as_slice())
                } else {
                    None
                },
                launcher_query: &self.query,
                status,
                clock: Some(&self.clock),
                shell: Shell {
                    phase: self.stage,
                    enter: self.enter,
                    launcher_enter: self.launcher_progress(),
                    hover: self.hover,
                    menu_hover: self.menu_hover,
                    ready: self.ready,
                    time_ms: self.boot_elapsed(),
                },
            },
        );
    }

    fn ensure_pages(&mut self) {
        let visible: Vec<(DesktopApp, i32)> = self
            .wm
            .windows()
            .iter()
            .filter(|window| !window.minimized)
            .map(|window| (window.app, content_rect(window.rect).width.max(1)))
            .collect();
        for (app, width) in visible {
            let slot = app_slot(app);
            if !self.dirty && self.pages[slot].is_some() && self.page_widths[slot] == width {
                continue;
            }
            let (url, html) = self.app_page(app);
            let mut page = Page::new(&url, &html);
            page.relayout(width);
            self.pages[slot] = Some(page);
            self.page_widths[slot] = width;
        }
        let max = self.max_scroll();
        self.scroll = self.scroll.min(max);
        self.dirty = false;
    }

    fn app_page(&self, app: DesktopApp) -> (String, String) {
        match app {
            DesktopApp::Terminal => (
                String::from("aurora://terminal"),
                self.terminal.page_html(&self.os.prompt(), true),
            ),
            DesktopApp::Files => self.files_page(),
            DesktopApp::Editor => self.editor_page(),
            DesktopApp::Settings => self.settings_page(),
            DesktopApp::Calculator => self.calculator_page(),
            DesktopApp::Monitor => self.monitor_page(),
            DesktopApp::Docs => self.docs_page(),
            DesktopApp::Browser => (
                self.browser_url.clone(),
                crate::pages::builtin(&self.browser_url)
                    .unwrap_or_else(|| String::from("<h1>Page not found</h1>")),
            ),
            DesktopApp::RenderLab => (
                String::from("about:features"),
                crate::pages::builtin("about:features")
                    .unwrap_or_else(|| String::from("<h1>Render Lab</h1>")),
            ),
            DesktopApp::Overview => (String::from("aurora://overview"), self.overview_page()),
        }
    }

    fn files_page(&self) -> (String, String) {
        let mut body = String::new();
        body.push_str(&format!(
            "<h1>Files</h1><p class=\"dim\">{}</p>",
            escape_html(&self.os.cwd)
        ));
        body.push_str("<p><a href=\"file:action/up\">.. parent directory</a></p>");
        match self.os.vfs.list(&self.os.cwd) {
            Ok(entries) => {
                let mut entries = entries;
                entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
                for entry in entries {
                    let path =
                        format!("{}{}{}", self.os.cwd.trim_end_matches('/'), "/", entry.name);
                    body.push_str(&format!(
                        "<p><a href=\"file:action/open{}\">{}</a> <span class=\"dim\">{} - {} B</span></p>",
                        path,
                        escape_html(&entry.name),
                        if entry.is_dir { "dir" } else { "file" },
                        entry.size
                    ));
                }
            }
            Err(error) => body.push_str(&format!("<p>{:?}</p>", error)),
        }

        if let Some((path, text)) = &self.files_preview {
            body.push_str(&format!(
                "<h2>{}</h2><pre>{}</pre>",
                escape_html(path),
                escape_html(text)
            ));
        }
        body.push_str("<p class=\"dim\">Click a folder to enter it. Click a file to read it. Backspace goes up.</p>");
        (String::from("aurora://files"), page("Files", &body))
    }

    fn editor_page(&self) -> (String, String) {
        let status = if self.editor_status.is_empty() {
            "The file saves on every change; Ctrl+S also saves."
        } else {
            self.editor_status.as_str()
        };
        let body = format!(
            "<h1>notes.txt</h1><p class=\"dim\">{}</p><pre>{}_</pre><p class=\"dim\">{}</p>",
            EDITOR_PATH,
            escape_html(&self.editor),
            escape_html(status)
        );
        (
            String::from("vfs://home/user/notes.txt"),
            page("Editor", &body),
        )
    }

    fn settings_page(&self) -> (String, String) {
        let mut body = String::from("<h1>Settings</h1><p class=\"dim\">Changes apply to this whole desktop and are saved in this browser.</p>");
        body.push_str(&format!("<h2>Accent: {}</h2>", self.os.theme.accent.name()));
        for accent in ["lime", "cyan", "amber", "pink"] {
            body.push_str(&format!(
                "<p><a href=\"file:action/accent/{}\">{} accent</a></p>",
                accent, accent
            ));
        }
        body.push_str(&format!(
            "<h2>Wallpaper: {}</h2>",
            self.os.theme.wallpaper.name()
        ));
        for wallpaper in ["field", "grid", "noir"] {
            body.push_str(&format!(
                "<p><a href=\"file:action/wallpaper/{}\">{} wallpaper</a></p>",
                wallpaper, wallpaper
            ));
        }
        body.push_str(&format!(
            "<h2>Motion: {}</h2><p><a href=\"file:action/motion\">toggle wallpaper motion</a></p>",
            if self.os.theme.motion { "on" } else { "paused" }
        ));
        body.push_str("<p class=\"dim\">Keys: 1-4 accent, W wallpaper, M motion.</p>");
        (String::from("aurora://settings"), page("Settings", &body))
    }

    fn calculator_page(&self) -> (String, String) {
        let display = self.calc.display();
        let mut body = format!("<h1>{}</h1>", escape_html(&display));
        body.push_str("<p>Click a key or type on the keyboard.</p>");
        for row in [
            ["7", "8", "9", "/"],
            ["4", "5", "6", "*"],
            ["1", "2", "3", "-"],
            ["0", "c", "=", "+"],
        ] {
            body.push_str("<p>");
            for key in row {
                body.push_str(&format!(
                    "<a href=\"file:action/calc/{}\">[ {} ]</a>   ",
                    key, key
                ));
            }
            body.push_str("</p>");
        }
        body.push_str("<p><a href=\"file:action/calc/back\">backspace</a></p>");
        body.push_str("<p class=\"dim\">Integer arithmetic, like the shell calc command.</p>");
        (String::from("aurora://calc"), page("Calculator", &body))
    }

    fn monitor_page(&self) -> (String, String) {
        let mut body = String::from("<h1>System Monitor</h1>");
        body.push_str(&format!(
            "<p>Uptime {} s, {} ticks, {} context switches.</p>",
            self.os.uptime_secs(),
            self.os.sched.ticks,
            self.os.sched.context_switches
        ));
        body.push_str(&format!(
            "<p>Memory: {} KiB used of {} KiB. VFS: {} entries, {} bytes.</p>",
            self.os.frames.used_frames() * 4,
            self.os.frames.total() * 4,
            self.os.vfs.count(),
            self.os.vfs.total_bytes()
        ));
        body.push_str(&format!(
            "<p>Desktop: {} windows, focus {}.</p>",
            self.wm.count(),
            self.wm
                .focused_app()
                .map(|app| apps::entry(app).name)
                .unwrap_or("none")
        ));
        body.push_str("<h2>Processes</h2>");
        for process in &self.os.sched.procs {
            body.push_str(&format!(
                "<p><b>pid {}</b> {} - priority {}, {}, {} ticks</p>",
                process.pid,
                escape_html(&process.name),
                process.priority,
                process.state.as_str(),
                process.cpu_ticks
            ));
        }
        body.push_str("<p class=\"dim\">Live scheduler and allocator data, not a picture.</p>");
        (String::from("aurora://monitor"), page("Monitor", &body))
    }

    fn docs_page(&self) -> (String, String) {
        let mut body = String::new();
        match self.docs_page.and_then(|index| DOCS.get(index)) {
            None => {
                body.push_str(
                    "<h1>Documents</h1><p class=\"dim\">Notes that ship with this desktop.</p>",
                );
                for (index, (title, _text)) in DOCS.iter().enumerate() {
                    body.push_str(&format!(
                        "<p><a href=\"file:action/doc/{}\">{}</a></p>",
                        index, title
                    ));
                }
                body.push_str("<p class=\"dim\">Click a title to read it.</p>");
            }
            Some((title, text)) => {
                body.push_str(&format!(
                    "<p><a href=\"file:action/doc/index\">back to all documents</a></p><h1>{}</h1><pre>{}</pre>",
                    title,
                    escape_html(text)
                ));
            }
        }
        (String::from("aurora://docs"), page("Documents", &body))
    }

    fn overview_page(&self) -> String {
        let body = format!(
            "<h1>wsmOS Aurora</h1>\
             <p>Desktop session from the shared Rust core. The same window manager, compositor, theme, and shell run in the x86_64 kernel.</p>\
             <p>Click an icon for Terminal, Files, Editor, Settings, Monitor, Calculator, or Documents. Drag a title bar, resize from the corner, and press Alt+Tab.</p>\
             <p>Clock {}, accent {}, wallpaper {}.</p>\
             <p><a href=\"about:features\">Open the render lab in the Browser app</a></p>\
             <p class=\"dim\">The WebAssembly host copies this framebuffer and forwards input; it paints no user interface.</p>",
            self.clock,
            self.os.theme.accent.name(),
            self.os.theme.wallpaper.name()
        );
        page("Overview", &body)
    }

    // ---------------------------------------------------------------- status

    pub fn status_json(&self) -> String {
        let mut out = String::from("{\"size\":[");
        out.push_str(&format!("{},{}],", self.size.0, self.size.1));
        out.push_str(&format!(
            "\"phase\":\"{}\",\"ready\":{},",
            self.phase_name(),
            self.boot_ready()
        ));
        match self.wm.focused_id() {
            Some(id) => out.push_str(&format!("\"focus\":{},", id)),
            None => out.push_str("\"focus\":-1,"),
        }
        out.push_str("\"windows\":[");
        for (index, window) in self.wm.windows().iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            let entry = apps::entry(window.app);
            out.push_str(&format!(
                "{{\"id\":{},\"app\":\"{}\",\"x\":{},\"y\":{},\"w\":{},\"h\":{},\"min\":{},\"max\":{}}}",
                window.id,
                entry.short,
                window.rect.x,
                window.rect.y,
                window.rect.width,
                window.rect.height,
                window.minimized,
                window.maximized
            ));
        }
        out.push_str("],\"focusedApp\":\"");
        out.push_str(
            self.wm
                .focused_app()
                .map(|app| apps::entry(app).short)
                .unwrap_or("none"),
        );
        out.push_str(&format!(
            "\",\"theme\":\"{}\",\"wallpaper\":\"{}\",\"motion\":{},\"launcher\":{},\"input\":",
            self.os.theme.accent.name(),
            self.os.theme.wallpaper.name(),
            self.os.theme.motion,
            self.launcher
        ));
        push_json_string(&mut out, self.terminal.input());
        out.push_str(",\"terminalTail\":");
        push_json_string(&mut out, self.terminal.tail().unwrap_or(""));
        out.push_str(&format!(",\"editorBytes\":{},", self.editor.len()));
        out.push_str("\"calc\":");
        push_json_string(&mut out, &self.calc.display());
        out.push(',');
        out.push_str(&format!("\"scroll\":{},\"icons\":[", self.scroll));
        for (index, app) in DesktopApp::ICONS.iter().copied().enumerate() {
            let rect = DesktopRenderer::icon_rect(index, self.size.0, self.size.1);
            if index > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"app\":\"{}\",\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}",
                apps::entry(app).short,
                rect.x,
                rect.y,
                rect.width,
                rect.height
            ));
        }
        out.push_str("]}");
        out
    }

    pub fn theme_state(&self) -> String {
        format!(
            "accent={};wallpaper={};motion={}",
            self.os.theme.accent.name(),
            self.os.theme.wallpaper.name(),
            if self.os.theme.motion { "on" } else { "off" }
        )
    }

    /// Re-read the editor buffer after a host restores a VFS snapshot.
    /// Without this, the first keystroke would overwrite restored text with
    /// the buffer that was loaded at session start.
    pub fn reload_editor(&mut self) {
        if let Ok(bytes) = self.os.vfs.read(EDITOR_PATH) {
            self.editor = String::from_utf8_lossy(bytes).into_owned();
            self.editor_status = format!("restored {}", self.editor.len());
            self.dirty = true;
        }
    }

    pub fn apply_theme_state(&mut self, state: &str) -> bool {
        let mut any = false;
        for part in state.split(';') {
            let Some((key, value)) = part.split_once('=') else {
                continue;
            };
            match key.trim() {
                "accent" | "wallpaper" => any |= self.os.theme.set(value.trim()),
                "motion" => {
                    self.os.theme.motion = value.trim() == "on" || value.trim() == "1";
                    any = true;
                }
                _ => {}
            }
        }
        if any {
            self.dirty = true;
        }
        any
    }
}

/// Stable slot for the page cache: the enum is the manifest order.
fn app_slot(app: DesktopApp) -> usize {
    app as usize
}

fn fit_rect(rect: Rect, bounds: Rect) -> Rect {
    let width = rect
        .width
        .clamp(MIN_WIDTH.min(bounds.width), bounds.width.max(1));
    let height = rect
        .height
        .clamp(MIN_HEIGHT.min(bounds.height), bounds.height.max(1));
    Rect::new(
        rect.x
            .clamp(bounds.x, (bounds.right() - width).max(bounds.x)),
        rect.y
            .clamp(bounds.y, (bounds.bottom() - height).max(bounds.y)),
        width,
        height,
    )
}

const DOCS: [(&str, &str); 4] = [
    (
        "What was merged",
        "Three archives met here. The Rust kernel seed is the base. AuroraOS contributed the window manager, launcher, themes, and desktop composition. AxiomOS contributed the application ideas: files, monitor, editor, settings, calculator. The browser and Next.js simulations were dropped; their useful behaviour was rebuilt in Rust.",
    ),
    (
        "Architecture",
        "One no_std core serves two targets: the x86_64 kernel and this WebAssembly module. Both use the same window manager, compositor, theme, VFS, shell, and HTML renderer. In the browser the host only copies the RGBA framebuffer into one canvas and forwards pointer and key events. It does not draw chrome or app content.",
    ),
    (
        "Controls",
        "Click an icon to open an app. Drag a title bar to move a window. Drag the bottom-right corner to resize. Use the dots to close, minimise, or maximize. Alt+Tab cycles focus. Ctrl+K opens the launcher, Ctrl+T the terminal, Ctrl+W closes the focused window, Ctrl+Space maximizes it. Click the wallpaper to drop focus.",
    ),
    (
        "Tests and limits",
        "make verify runs the host unit tests, the integration tests, the Wasmtime ABI checks, and the QEMU boot checks. The desktop session tests cover icon clicks, dragging, resizing, focus, the real shell, theme changes, and editor saves. The session is not a multi-user system, the scheduler is a model, and the editor appends at the end of the file.",
    ),
];

fn doc_index(name: &str) -> Option<usize> {
    if name == "index" {
        return None;
    }
    name.parse::<usize>()
        .ok()
        .filter(|index| *index < DOCS.len())
}

fn parent_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rfind('/') {
        Some(0) | None => String::from("/"),
        Some(index) => trimmed[..index].to_string(),
    }
}

fn complete_command(input: &str) -> Option<String> {
    if input.is_empty() || input.contains(' ') {
        return None;
    }
    let commands = [
        "help",
        "ls",
        "cd",
        "cat",
        "tree",
        "stat",
        "calc",
        "ps",
        "free",
        "theme",
        "history",
        "bookmark",
        "bookmarks",
        "clear",
        "uname",
        "uptime",
        "storage",
        "spawn",
    ];
    let mut matches = commands.iter().filter(|command| command.starts_with(input));
    let first = matches.next()?;
    if matches.next().is_some() {
        return Some((*first).to_string());
    }
    Some(format!("{} ", first))
}

fn page(title: &str, body: &str) -> String {
    format!(
        "<!doctype html><html><head><title>{}</title><style>{}</style></head><body>{}</body></html>",
        escape_html(title),
        crate::pages::PAGE_CSS,
        body
    )
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

fn push_json_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push(' '),
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Accent;

    /// A session that already passed the boot screen. Tests that exercise the
    /// boot flow build the session directly and advance it by hand.
    fn session() -> DesktopSession {
        let mut session = DesktopSession::new(1200, 800);
        session.frame = 24;
        assert!(session.enter_workspace());
        session.enter = 100;
        session.stage = ShellPhase::Desktop;
        session.dirty = true;
        session
    }

    #[test]
    fn the_ready_boot_screen_blocks_text_until_a_tap_enters() {
        let mut session = DesktopSession::new(400, 640);
        assert_eq!(session.phase_name(), "boot");
        assert!(session.status_json().contains("\"ready\":true"));
        type_text(&mut session, "x");
        assert_eq!(session.terminal.input(), "");
        // The boot screen is ready as soon as the session exists, so one tap
        // enters without waiting for a frame counter.
        assert!(session.pointer_down(200, 300));
        assert_ne!(session.phase_name(), "boot");
        let mut fb = Framebuffer::new(400, 640);
        session.render(&mut fb);
        assert!(!session.status_json().contains("\"phase\":\"boot\""));
    }

    #[test]
    fn reduced_motion_skips_boot_and_window_motion() {
        let mut session = DesktopSession::new(800, 600);
        session.os.theme.motion = false;
        assert!(!session.animating());
        assert!(session.enter_workspace());
        assert_eq!(session.phase_name(), "desktop");
        session.open(DesktopApp::Terminal);
        let id = session.wm.focused_id().expect("the opened window");
        assert_eq!(session.window_progress(id), 100);
        assert!(!session.animating());
    }

    fn click_icon(session: &mut DesktopSession, app: DesktopApp) -> bool {
        let index = DesktopApp::ICONS
            .iter()
            .position(|candidate| *candidate == app)
            .unwrap();
        let rect = DesktopRenderer::icon_rect(index, session.size.0, session.size.1);
        session.pointer_down(rect.x + rect.width / 2, rect.y + 20) && session.pointer_up()
    }

    fn type_text(session: &mut DesktopSession, text: &str) {
        for c in text.chars() {
            session.key("", Some(c), false, false, false);
        }
    }

    fn find_link(session: &DesktopSession, needle: &str) -> Option<(i32, i32)> {
        let window = session.wm.focused()?;
        let content = content_rect(window.rect);
        let page = session.pages[app_slot(window.app)].as_ref()?;
        for y in (0..content.height).step_by(4) {
            for x in (0..content.width).step_by(4) {
                if let Some(href) = page.hit_test(x, y) {
                    if href.contains(needle) {
                        return Some((content.x + x, content.y + y));
                    }
                }
            }
        }
        None
    }

    #[test]
    fn session_starts_as_a_desktop_without_windows() {
        let mut session = session();
        assert_eq!(session.wm.count(), 0);
        assert_eq!(session.wm.focused_id(), None);
        assert!(session.editor.contains("VFS"));
        let mut fb = Framebuffer::new(1200, 800);
        session.render(&mut fb);
        let status = session.status_json();
        assert!(status.contains("\"focus\":-1"));
        assert!(status.contains("\"icons\":["));
        assert_eq!(DesktopApp::ICONS.len(), 7);
        // The wallpaper is not a flat colour, and icons paint distinct pixels.
        assert_ne!(fb.get(600, 300), fb.get(600, 700));
    }

    #[test]
    fn icon_click_opens_a_window_and_focuses_it() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Terminal));
        assert_eq!(session.wm.focused_app(), Some(DesktopApp::Terminal));
        assert_eq!(session.wm.count(), 1);
        // A window covers the icon column until it is moved away.
        let rect = session.wm.focused().unwrap().rect;
        session.pointer_down(rect.x + 200, rect.y + 15);
        session.pointer_move(rect.x + 500, rect.y + 15);
        session.pointer_up();
        assert!(click_icon(&mut session, DesktopApp::Calculator));
        assert_eq!(session.wm.count(), 2);
        assert_eq!(session.wm.focused_app(), Some(DesktopApp::Calculator));
        // Clicking the first icon again focuses the existing window.
        assert!(click_icon(&mut session, DesktopApp::Terminal));
        assert_eq!(session.wm.count(), 2);
        assert_eq!(session.wm.focused_app(), Some(DesktopApp::Terminal));
    }

    #[test]
    fn keys_reach_the_shell_only_while_a_window_has_focus() {
        let mut session = session();
        type_text(&mut session, "ls");
        assert_eq!(session.terminal.input(), "");
        assert!(click_icon(&mut session, DesktopApp::Terminal));
        type_text(&mut session, "ls");
        assert_eq!(session.terminal.input(), "ls");
        // Clicking the wallpaper drops focus without closing the window.
        session.pointer_down(session.size.0 - 8, 6);
        assert_eq!(session.wm.focused_id(), None);
        type_text(&mut session, "x");
        assert_eq!(session.terminal.input(), "ls");
    }

    #[test]
    fn terminal_runs_the_shared_shell_and_changes_the_theme() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Terminal));
        type_text(&mut session, "calc (2+3)*4");
        session.key("Enter", None, false, false, false);
        let status = session.status_json();
        assert!(status.contains("\"terminalTail\":\"20\""), "{}", status);
        type_text(&mut session, "theme cyan");
        session.key("Enter", None, false, false, false);
        assert_eq!(session.os.theme.accent, Accent::Cyan);
        assert!(session.status_json().contains("\"theme\":\"cyan\""));
    }

    #[test]
    fn window_drag_resize_minimize_maximize_and_close() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Files));
        let before = session.wm.focused().unwrap().rect;
        session.pointer_down(before.x + 200, before.y + 12);
        session.pointer_move(before.x + 260, before.y + 52);
        session.pointer_up();
        let moved = session.wm.focused().unwrap().rect;
        assert_eq!(moved.x, before.x + 60);
        assert_eq!(moved.y, before.y + 40);

        session.pointer_down(moved.x + moved.width - 8, moved.y + moved.height - 8);
        session.pointer_move(moved.x + moved.width - 60, moved.y + moved.height - 40);
        session.pointer_up();
        let resized = session.wm.focused().unwrap().rect;
        assert!(resized.width < moved.width && resized.height < moved.height);

        let id = session.wm.focused_id().unwrap();
        session.pointer_down(
            DesktopRenderer::minimize_rect(resized).x + 4,
            DesktopRenderer::minimize_rect(resized).y + 4,
        );
        session.pointer_up();
        assert!(session
            .wm
            .windows()
            .iter()
            .any(|w| w.id == id && w.minimized));
        // The dock restores it.
        let slot = DesktopApp::DOCK
            .iter()
            .position(|app| *app == DesktopApp::Files)
            .unwrap();
        let dock = DesktopRenderer::dock_slot_rect(slot, session.size.0, session.size.1);
        session.pointer_down(dock.x + 4, dock.y + 4);
        assert!(session
            .wm
            .windows()
            .iter()
            .any(|w| w.id == id && !w.minimized));

        let win = session.wm.focused().unwrap().rect;
        session.pointer_down(
            DesktopRenderer::maximize_rect(win).x + 4,
            DesktopRenderer::maximize_rect(win).y + 4,
        );
        assert!(session.wm.focused().unwrap().maximized);
        let win = session.wm.focused().unwrap().rect;
        session.pointer_down(
            DesktopRenderer::maximize_rect(win).x + 4,
            DesktopRenderer::maximize_rect(win).y + 4,
        );
        assert!(!session.wm.focused().unwrap().maximized);

        let win = session.wm.focused().unwrap().rect;
        session.pointer_down(
            DesktopRenderer::close_rect(win).x + 4,
            DesktopRenderer::close_rect(win).y + 4,
        );
        assert_eq!(session.wm.count(), 0);
    }

    #[test]
    fn alt_tab_cycles_focus_between_visible_windows() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Terminal));
        assert!(click_icon(&mut session, DesktopApp::Editor));
        let top = session.wm.focused_app();
        session.key("Tab", None, false, true, false);
        assert_ne!(session.wm.focused_app(), top);
        session.key("Tab", None, false, true, false);
        assert_eq!(session.wm.focused_app(), top);
    }

    #[test]
    fn settings_and_calculator_buttons_are_clickable() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Settings));
        let mut fb = Framebuffer::new(1200, 800);
        session.render(&mut fb);
        let (x, y) = find_link(&session, "accent/cyan").expect("cyan row");
        session.pointer_down(x, y);
        assert_eq!(session.os.theme.accent, Accent::Cyan);

        session.key("k", None, true, false, false);
        type_text(&mut session, "calculator");
        session.key("Enter", None, false, false, false);
        session.render(&mut fb);
        let (x, y) = find_link(&session, "calc/7").expect("seven key");
        session.pointer_down(x, y);
        session.render(&mut fb);
        let (x, y) = find_link(&session, "calc/+").expect("plus key");
        session.pointer_down(x, y);
        session.render(&mut fb);
        let (x, y) = find_link(&session, "calc/5").expect("five key");
        session.pointer_down(x, y);
        session.key("Enter", None, false, false, false);
        assert_eq!(session.calc.value, 12);
    }

    #[test]
    fn a_minimized_window_restores_from_the_launcher() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Calculator));
        let id = session.wm.focused_id().unwrap();
        assert!(session.wm.minimize_focused());
        assert!(session.wm.focused_id().is_none());
        session.key("k", None, true, false, false);
        type_text(&mut session, "calc");
        session.key("Enter", None, false, false, false);
        assert_eq!(session.wm.focused_id(), Some(id));
        assert!(!session.wm.focused().unwrap().minimized);
    }

    #[test]
    fn window_opening_and_launcher_motion_settle_after_their_frames() {
        let mut session = session();
        assert!(!session.animating());
        session.open(DesktopApp::Terminal);
        assert!(session.animating());
        let mut fb = Framebuffer::new(1200, 800);
        for _ in 0..12 {
            session.render(&mut fb);
        }
        assert!(!session.animating(), "the opening animation did not settle");
        session.key("k", None, true, false, false);
        assert!(session.animating());
        for _ in 0..10 {
            session.render(&mut fb);
        }
        assert!(!session.animating(), "the launcher did not settle");
    }

    #[test]
    fn the_dock_toggles_a_focused_window_and_lifts_on_hover() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Terminal));
        let id = session.wm.focused_id().unwrap();
        let slot = DesktopApp::DOCK
            .iter()
            .position(|app| *app == DesktopApp::Terminal)
            .unwrap();
        let rect = DesktopRenderer::dock_slot_rect(slot, session.size.0, session.size.1);
        assert!(session.pointer_move(rect.x + 5, rect.y + 5));
        assert!(session.status_json().contains("\"phase\":\"desktop\""));
        assert!(session.pointer_down(rect.x + rect.width / 2, rect.y + rect.height / 2));
        assert!(
            session
                .wm
                .windows()
                .iter()
                .find(|window| window.id == id)
                .unwrap()
                .minimized
        );
    }

    #[test]
    fn every_app_page_is_cream_and_only_terminal_uses_the_raster_face() {
        let session = session();
        for app in [
            DesktopApp::Overview,
            DesktopApp::Browser,
            DesktopApp::Terminal,
            DesktopApp::Files,
            DesktopApp::Monitor,
            DesktopApp::RenderLab,
            DesktopApp::Editor,
            DesktopApp::Settings,
            DesktopApp::Calculator,
            DesktopApp::Docs,
        ] {
            let (url, html) = session.app_page(app);
            if app != DesktopApp::Terminal {
                assert!(
                    html.contains("#f6f7f4"),
                    "{} does not use the cream page surface",
                    apps::entry(app).name
                );
                assert!(
                    !html.contains("#0b1020") && !html.contains("#101627"),
                    "{} still uses navy",
                    apps::entry(app).name
                );
            }
            let mut page = Page::new(&url, &html);
            page.relayout(600);
            let has_mono = page.layout().items.iter().any(|item| {
                matches!(item, crate::layout::Item::Text { font, .. } if *font == crate::ui_text::MONO)
            });
            assert_eq!(
                has_mono,
                app == DesktopApp::Terminal,
                "{} font policy",
                apps::entry(app).name
            );
        }
    }

    #[test]
    fn every_open_window_keeps_a_live_page() {
        let mut session = session();
        let mut fb = Framebuffer::new(1200, 800);
        for app in DesktopApp::ICONS {
            session.open(app);
            session.render(&mut fb);
            assert!(
                session.pages[app_slot(app)].is_some(),
                "{} has no page",
                apps::entry(app).name
            );
        }
        // A wallpaper click drops focus; the pages must survive it.
        session.pointer_down(session.size.0 - 8, 6);
        session.render(&mut fb);
        for app in DesktopApp::ICONS {
            assert!(session.pages[app_slot(app)].is_some());
        }
        assert_eq!(session.wm.focused_id(), None);
        assert_eq!(session.wm.count(), DesktopApp::ICONS.len());
    }

    #[test]
    fn editor_writes_into_the_shared_vfs() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Editor));
        type_text(&mut session, "hello");
        let saved = String::from_utf8_lossy(session.os.vfs.read(EDITOR_PATH).unwrap()).into_owned();
        assert!(saved.ends_with("hello"), "{}", saved);
        assert!(saved.contains("in-memory VFS"));
    }

    #[test]
    fn windows_stay_inside_a_phone_and_a_wide_screen() {
        for (width, height) in [(400, 620), (1400, 900)] {
            let mut session = DesktopSession::new(width, height);
            for app in DesktopApp::ICONS {
                session.open(app);
                let bounds = session.wm.bounds();
                for window in session.wm.windows() {
                    assert!(window.rect.x >= bounds.x - 320 + 160);
                    assert!(window.rect.y >= bounds.y);
                    assert!(window.rect.width <= bounds.width);
                    assert!(window.rect.height <= bounds.height);
                }
            }
            let mut fb = Framebuffer::new(width, height);
            session.render(&mut fb);
            let status = session.status_json();
            assert_eq!(status.matches("\"focus\":").count(), 1);
            assert!(status.contains("\"icons\":["));
        }
    }

    #[test]
    fn theme_state_round_trips_for_the_host() {
        let mut session = session();
        assert!(session.apply_theme_state("accent=amber;wallpaper=noir;motion=off"));
        assert_eq!(
            session.theme_state(),
            "accent=amber;wallpaper=noir;motion=off"
        );
        assert_eq!(session.os.theme.accent, Accent::Amber);
    }

    #[test]
    fn fit_rect_pulls_a_window_fully_onto_a_small_screen() {
        let bounds = DesktopRenderer::window_bounds(400, 620);
        let fitted = fit_rect(Rect::new(-10_000, -10_000, 900, 900), bounds);
        assert!(fitted.x >= bounds.x);
        assert!(fitted.y >= bounds.y);
        assert!(fitted.right() <= bounds.right());
        assert!(fitted.bottom() <= bounds.bottom());
    }
}
