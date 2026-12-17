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
    content_rect, BrowserChrome, DesktopApp, DesktopRenderer, DesktopStatus, GhostView, Rect,
    Session, Shell, ShellPhase, ToastView, WindowView,
};
use crate::raster::Framebuffer;
use crate::shell::Os;
use crate::terminal::Terminal;
use crate::url::Url;
use crate::wm::{WindowManager, MIN_HEIGHT, MIN_WIDTH};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const EDITOR_PATH: &str = "/home/user/notes.txt";
const EDITOR_LIMIT: usize = 4000;
const ENTER_MS: u32 = 260;
const WINDOW_MS: u32 = 180;
const LAUNCHER_MS: u32 = 170;
const CLOSE_MS: u32 = 160;
const MINIMIZE_MS: u32 = 180;
const MAXIMIZE_MS: u32 = 170;
const FOCUS_MS: u32 = 160;
const HOVER_MS: u32 = 120;
const TOAST_IN_MS: u32 = 180;
const TOAST_HOLD_MS: u32 = 1400;
const TOAST_OUT_MS: u32 = 200;
const CARET_MS: u32 = 530;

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
            '%' => {
                self.apply_pending();
                if !self.error {
                    self.value /= 100;
                    self.entry.clear();
                }
            }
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BrowserPhase {
    Idle,
    Loading,
    /// The last navigation failed. The reason goes to the Monitor log; the
    /// page area keeps its previous document and never shows an error page.
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResourceKind {
    Document,
    Stylesheet,
    Image,
}

struct BrowserResource {
    id: u32,
    kind: ResourceKind,
    url: String,
    /// Raw `src` from the document, used to match a decoded image.
    source: String,
    sent: bool,
}

/// A window that is closing or minimising. The manager removes it at once;
/// the shell keeps this card for the duration so the motion stays visible.
struct Ghost {
    label: String,
    from: Rect,
    to: Rect,
    started: u32,
    duration: u32,
}

struct MaximizeAnim {
    id: u32,
    from: Rect,
    to: Rect,
    started: u32,
}

struct Toast {
    text: String,
    started: u32,
}

pub struct DesktopSession {
    pub os: Os,
    pub wm: WindowManager,
    pub terminal: Terminal,
    pub clock: String,
    pub launcher: bool,
    query: String,
    launcher_selected: usize,
    editor: String,
    editor_preview: bool,
    editor_status: String,
    last_title_click: Option<(u32, u32)>,
    calc: Calculator,
    browser_url: String,
    /// URL of the document that is actually on screen. It differs from
    /// `browser_url` after a failed load: the address bar shows the failed
    /// address, while the kept page must resolve its links against its own
    /// origin.
    browser_document_url: String,
    browser_input: String,
    browser_focus: bool,
    /// Address-field selection as character indices: (anchor, caret).
    browser_selection: (usize, usize),
    browser_phase: BrowserPhase,
    browser_loading_start: u32,
    browser_reason: Option<String>,
    browser_html: Option<String>,
    /// Browser and script log lines. The Monitor app shows them.
    browser_log: Vec<String>,
    /// Public relay fallback switch (Settings app).
    relays_enabled: bool,
    #[cfg(feature = "script")]
    next_script_tick: u32,
    /// Live scripts of the current document (WebAssembly target only).
    #[cfg(feature = "script")]
    browser_engine: Option<crate::js::PageEngine>,
    browser_css: Vec<(String, String)>,
    browser_images: Vec<(String, Vec<u8>)>,
    /// Stylesheet `url()` resources that were fetched for this page.
    browser_css_images: Vec<String>,
    /// Addresses the host must open in the real browser. The WASM adapter
    /// drains this queue during the same pointer or key event so the popup
    /// still has a user gesture behind it.
    open_requests: Vec<String>,
    browser_resources: Vec<BrowserResource>,
    browser_next_id: u32,
    browser_history: Vec<String>,
    browser_pos: usize,
    browser_rev: u32,
    browser_built_rev: u32,
    docs_page: Option<usize>,
    files_preview: Option<(String, String)>,
    files_selected: usize,
    /// Last pointer position in screen coordinates, for hover feedback.
    pointer: Option<(i32, i32)>,
    pages: [Option<Page>; 10],
    page_widths: [i32; 10],
    launcher_backdrop: Option<Framebuffer>,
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
    hover_started: Option<u32>,
    menu_hover: Option<usize>,
    open_times: Vec<(u32, u32)>,
    focus_times: Vec<(u32, u32)>,
    ghosts: Vec<Ghost>,
    maximize_anims: Vec<MaximizeAnim>,
    launcher_closing: bool,
    launcher_close_started: Option<u32>,
    toast: Option<Toast>,
    terminal_caret: bool,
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
        let session = DesktopSession {
            os,
            wm: WindowManager::new(bounds),
            terminal,
            clock: String::from("--:--"),
            launcher: false,
            query: String::new(),
            launcher_selected: 0,
            editor,
            editor_preview: false,
            editor_status: String::new(),
            last_title_click: None,
            calc: Calculator::default(),
            browser_url: String::from("aurora://start"),
            browser_document_url: String::from("aurora://start"),
            browser_input: String::from("aurora://start"),
            browser_focus: false,
            browser_selection: (0, 0),
            browser_phase: BrowserPhase::Idle,
            browser_loading_start: 0,
            browser_reason: None,
            browser_html: None,
            browser_log: Vec::new(),
            relays_enabled: true,
            #[cfg(feature = "script")]
            next_script_tick: 0,
            #[cfg(feature = "script")]
            browser_engine: None,
            browser_css: Vec::new(),
            browser_images: Vec::new(),
            browser_css_images: Vec::new(),
            open_requests: Vec::new(),
            browser_resources: Vec::new(),
            browser_next_id: 1,
            browser_history: alloc::vec![String::from("aurora://start")],
            browser_pos: 0,
            browser_rev: 0,
            browser_built_rev: 0,
            docs_page: None,
            files_preview: None,
            files_selected: 0,
            pointer: None,
            pages: core::array::from_fn(|_| None),
            page_widths: [0; 10],
            launcher_backdrop: None,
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
            hover_started: None,
            menu_hover: None,
            open_times: Vec::new(),
            focus_times: Vec::new(),
            ghosts: Vec::new(),
            maximize_anims: Vec::new(),
            launcher_closing: false,
            launcher_close_started: None,
            toast: None,
            terminal_caret: true,
            // Every subsystem above is constructed before this value exists,
            // so the boot screen's ready state is structural, not a timer.
            ready: true,
        };
        #[cfg(all(feature = "script", target_arch = "wasm32"))]
        session.warm_document_path();
        session
    }

    /// Compile and run the document layout and paint path once during start.
    ///
    /// The WebAssembly host compiles functions lazily. Without this, the first
    /// Browser open paid two ~36 ms frames to compile Taffy, the text measure
    /// callback, and the page painter. The boot screen already waits for the
    /// user, so this one-time cost belongs there. Only the WebAssembly build
    /// with the script feature runs it; the kernel and host tests do not.
    #[cfg(all(feature = "script", target_arch = "wasm32"))]
    fn warm_document_path(&self) {
        let html = "<body style='margin:0'><div style='display:flex;gap:4px'>\
            <div style='flex:1'>warm</div><div style='flex:1'>path</div></div>\
            <div style='display:grid;grid-template-columns:1fr 1fr'>\
            <div>a</div><div>b</div></div>\
            <table><tr><td>cell</td></tr></table>\
            <p>text wraps in the document face</p></body>";
        let mut page = Page::new("about:warm", html);
        page.relayout(360);
        let mut fb = crate::raster::Framebuffer::new(360, 220);
        page.paint(&mut fb, 0);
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
        self.tick_scripts(ms);
    }

    /// Run due page timers at most every 50 ms. A timer that changes the DOM
    /// publishes a new document revision, so the next frame relayouts it.
    fn tick_scripts(&mut self, now: u32) {
        #[cfg(feature = "script")]
        {
            if now < self.next_script_tick {
                return;
            }
            self.next_script_tick = now.saturating_add(50);
            let (changed, logs) = {
                let Some(engine) = self.browser_engine.as_mut() else {
                    return;
                };
                let ran = engine.tick(now);
                let html = if ran > 0 { Some(engine.html()) } else { None };
                (html, engine.take_logs())
            };
            for line in logs {
                self.log_browser(line);
            }
            if let Some(html) = changed {
                self.browser_html = Some(html);
                self.browser_rev = self.browser_rev.wrapping_add(1);
                self.dirty = true;
            }
        }
        #[cfg(not(feature = "script"))]
        let _ = now;
    }

    /// Append one line to the browser log the Monitor app shows.
    pub fn log_browser(&mut self, line: impl Into<String>) {
        self.browser_log.push(line.into());
        if self.browser_log.len() > 50 {
            self.browser_log.remove(0);
        }
    }

    pub fn browser_log(&self) -> &[String] {
        &self.browser_log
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
        if self.launcher_closing {
            let elapsed = self
                .launcher_close_started
                .map(|start| self.clock_ms().saturating_sub(start))
                .unwrap_or(LAUNCHER_MS);
            let gone = Self::percent(elapsed, LAUNCHER_MS);
            return 100 - gone;
        }
        match self.launcher_started {
            Some(start) => {
                let raw = Self::percent(self.clock_ms().saturating_sub(start), LAUNCHER_MS);
                (DesktopRenderer::ease_out(raw) * 100 / 100) as u8
            }
            None => 100,
        }
    }

    fn launcher_open(&self) -> bool {
        self.launcher && !self.launcher_closing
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
        if self.hover_progress() > 0 && self.hover_progress() < 100 {
            return true;
        }
        if !self.ghosts.is_empty() || !self.maximize_anims.is_empty() || self.toast.is_some() {
            return true;
        }
        self.wm
            .windows()
            .iter()
            .any(|window| self.window_progress(window.id) < 100)
    }

    fn set_launcher(&mut self, open: bool) {
        if open {
            if self.launcher_open() {
                return;
            }
            self.launcher = true;
            self.launcher_closing = false;
            self.launcher_close_started = None;
            self.launcher_started = Some(self.clock_ms());
        } else if self.launcher {
            if !self.os.theme.motion {
                self.launcher = false;
                self.launcher_closing = false;
                self.launcher_started = None;
            } else if !self.launcher_closing {
                self.launcher_closing = true;
                self.launcher_close_started = Some(self.clock_ms());
            }
        }
        self.hover = None;
        self.menu_hover = None;
        self.launcher_selected = 0;
        self.dirty = true;
    }

    fn toast(&mut self, text: &str) {
        if !self.os.theme.motion {
            return;
        }
        self.toast = Some(Toast {
            text: text.to_string(),
            started: self.clock_ms(),
        });
        self.dirty = true;
    }

    fn hover_progress(&self) -> u8 {
        if !self.os.theme.motion || self.hover.is_none() {
            return if self.hover.is_some() { 100 } else { 0 };
        }
        match self.hover_started {
            Some(start) => Self::percent(self.clock_ms().saturating_sub(start), HOVER_MS),
            None => 100,
        }
    }

    fn focus_progress(&self, id: u32) -> u8 {
        if !self.os.theme.motion {
            return 100;
        }
        match self.focus_times.iter().find(|(window, _)| *window == id) {
            Some((_, start)) => Self::percent(self.clock_ms().saturating_sub(*start), FOCUS_MS),
            None => 100,
        }
    }

    fn visual_rect(&self, id: u32, rect: Rect) -> Rect {
        if !self.os.theme.motion {
            return rect;
        }
        let Some(anim) = self
            .maximize_anims
            .iter()
            .find(|anim| anim.id == id && anim.started > 0)
        else {
            return rect;
        };
        let p = DesktopRenderer::ease_out(Self::percent(
            self.clock_ms().saturating_sub(anim.started),
            MAXIMIZE_MS,
        ))
        .clamp(0, 100);
        Rect::new(
            anim.from.x + (anim.to.x - anim.from.x) * p / 100,
            anim.from.y + (anim.to.y - anim.from.y) * p / 100,
            anim.from.width + (anim.to.width - anim.from.width) * p / 100,
            anim.from.height + (anim.to.height - anim.from.height) * p / 100,
        )
    }

    fn toast_view(&self) -> Option<ToastView<'_>> {
        let toast = self.toast.as_ref()?;
        let elapsed = self.clock_ms().saturating_sub(toast.started);
        let total = TOAST_IN_MS + TOAST_HOLD_MS + TOAST_OUT_MS;
        if elapsed >= total {
            return None;
        }
        let enter = if elapsed < TOAST_IN_MS {
            DesktopRenderer::ease_out(Self::percent(elapsed, TOAST_IN_MS))
        } else {
            100
        };
        let out = if elapsed > TOAST_IN_MS + TOAST_HOLD_MS {
            Self::percent(elapsed - TOAST_IN_MS - TOAST_HOLD_MS, TOAST_OUT_MS)
        } else {
            0
        };
        Some(ToastView {
            text: &toast.text,
            enter: enter as u8,
            out,
        })
    }

    fn push_ghost(&mut self, id: u32, to: Rect, duration: u32) {
        if !self.os.theme.motion {
            return;
        }
        let Some(window) = self.wm.windows().iter().find(|window| window.id == id) else {
            return;
        };
        self.ghosts.push(Ghost {
            label: window.app.title().to_string(),
            from: window.rect,
            to,
            started: self.clock_ms(),
            duration,
        });
    }

    fn prune_ghosts(&mut self) {
        let now = self.clock_ms();
        self.ghosts
            .retain(|ghost| now.saturating_sub(ghost.started) < ghost.duration);
    }

    fn ghost_views(&self) -> Vec<GhostView<'_>> {
        let now = self.clock_ms();
        self.ghosts
            .iter()
            .map(|ghost| {
                let raw = Self::percent(now.saturating_sub(ghost.started), ghost.duration);
                let p = DesktopRenderer::ease_out(raw);
                GhostView {
                    label: &ghost.label,
                    rect: Rect::new(
                        ghost.from.x + (ghost.to.x - ghost.from.x) * p / 100,
                        ghost.from.y + (ghost.to.y - ghost.from.y) * p / 100,
                        ghost.from.width + (ghost.to.width - ghost.from.width) * p / 100,
                        ghost.from.height + (ghost.to.height - ghost.from.height) * p / 100,
                    ),
                    alpha: (255 * (100 - raw as i32) / 100).clamp(0, 255) as u8,
                }
            })
            .collect()
    }

    fn restart_window_animation(&mut self, id: u32) {
        let now = self.clock_ms();
        self.open_times.retain(|(window, _)| *window != id);
        self.open_times.push((id, now));
    }

    fn forget_window(&mut self, id: u32) {
        self.open_times.retain(|(window, _)| *window != id);
        self.focus_times.retain(|(window, _)| *window != id);
        self.maximize_anims.retain(|anim| anim.id != id);
    }

    fn close_window(&mut self, id: u32) {
        let target = self
            .wm
            .windows()
            .iter()
            .find(|window| window.id == id)
            .map(|window| {
                Rect::new(
                    window.rect.x + window.rect.width / 2 - 34,
                    window.rect.y + window.rect.height / 2 - 24,
                    68,
                    48,
                )
            });
        if let Some(target) = target {
            self.push_ghost(id, target, CLOSE_MS);
        }
        self.wm.close(id);
        self.forget_window(id);
        self.dirty = true;
    }

    fn minimize_window(&mut self, id: u32) {
        let target = self
            .wm
            .windows()
            .iter()
            .find(|window| window.id == id)
            .and_then(|window| {
                let index = DesktopApp::DOCK.iter().position(|app| *app == window.app)?;
                let slot = DesktopRenderer::dock_slot_rect(index, self.size.0, self.size.1);
                Some(Rect::new(
                    slot.x + (slot.width - 42) / 2,
                    slot.y + 8,
                    42,
                    42,
                ))
            });
        if let Some(target) = target {
            self.push_ghost(id, target, MINIMIZE_MS);
        }
        self.wm.minimize(id);
        self.dirty = true;
    }

    fn toggle_maximize(&mut self, id: u32) {
        let before = self
            .wm
            .windows()
            .iter()
            .find(|window| window.id == id)
            .map(|window| window.rect);
        if !self.wm.toggle_maximize(id) {
            return;
        }
        let after = self
            .wm
            .windows()
            .iter()
            .find(|window| window.id == id)
            .map(|window| window.rect);
        if let (Some(from), Some(to)) = (before, after) {
            if self.os.theme.motion {
                self.maximize_anims.retain(|anim| anim.id != id);
                self.maximize_anims.push(MaximizeAnim {
                    id,
                    from,
                    to,
                    started: self.clock_ms(),
                });
            }
        }
        self.dirty = true;
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        let width = width.clamp(280, 4096);
        let height = height.clamp(240, 4096);
        if self.size == (width, height) {
            return;
        }
        self.size = (width, height);
        self.launcher_backdrop = None;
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
            self.focus_times.retain(|(window, _)| *window != id);
            self.focus_times.push((id, now));
        }
        if app == DesktopApp::Docs {
            self.docs_page = None;
        }
        if app == DesktopApp::Browser {
            self.browser_focus = false;
            self.browser_input = self.browser_url.clone();
            self.browser_selection = (0, 0);
        }
        self.scroll = 0;
        self.dirty = true;
    }

    // --------------------------------------------------------------- browser

    /// Address the browser would show when it is not being edited.
    pub fn browser_address(&self) -> &str {
        &self.browser_url
    }

    pub fn browser_error_reason(&self) -> Option<&str> {
        self.browser_reason.as_deref()
    }

    pub fn relays_enabled(&self) -> bool {
        self.relays_enabled
    }

    fn browser_loading(&self) -> bool {
        self.browser_phase == BrowserPhase::Loading
    }

    fn browser_progress(&self) -> u8 {
        if !self.browser_loading() {
            return 100;
        }
        // A bounded visual indicator, not a progress claim: it eases toward
        // 92 percent while the host fetch is outstanding.
        let elapsed = self.clock_ms().saturating_sub(self.browser_loading_start);
        (elapsed.min(1500) * 92 / 1500) as u8
    }

    fn browser_caret(&self) -> bool {
        if !self.browser_focus {
            return false;
        }
        if !self.os.theme.motion {
            return true;
        }
        (self.clock_ms() / 530).is_multiple_of(2)
    }

    fn browser_can_back(&self) -> bool {
        self.browser_pos > 0
    }

    fn browser_can_forward(&self) -> bool {
        self.browser_pos + 1 < self.browser_history.len()
    }

    fn browser_select_all(&mut self) {
        let end = self.browser_input.chars().count();
        self.browser_selection = (0, end);
    }

    fn browser_selection_range(&self) -> (usize, usize) {
        let len = self.browser_input.chars().count();
        let a = self.browser_selection.0.min(len);
        let b = self.browser_selection.1.min(len);
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    }

    fn browser_caret_pos(&self) -> usize {
        self.browser_selection
            .1
            .min(self.browser_input.chars().count())
    }

    /// Replace the selected text with `text` and place the caret after it.
    fn browser_insert(&mut self, text: &str) {
        let chars: Vec<char> = self.browser_input.chars().collect();
        let (start, end) = self.browser_selection_range();
        let mut out: Vec<char> = Vec::with_capacity(chars.len() + 8);
        out.extend_from_slice(&chars[..start]);
        let mut caret = start;
        for c in text.chars() {
            if !c.is_control() && out.len() < 2048 {
                out.push(c);
                caret += 1;
            }
        }
        out.extend_from_slice(&chars[end..]);
        out.truncate(2048);
        caret = caret.min(out.len());
        self.browser_input = out.into_iter().collect();
        self.browser_selection = (caret, caret);
        self.dirty = true;
    }

    fn browser_delete_selection(&mut self) -> bool {
        let (start, end) = self.browser_selection_range();
        if start == end {
            return false;
        }
        let chars: Vec<char> = self.browser_input.chars().collect();
        let mut out: Vec<char> = Vec::with_capacity(chars.len());
        out.extend_from_slice(&chars[..start]);
        out.extend_from_slice(&chars[end..]);
        self.browser_input = out.into_iter().collect();
        self.browser_selection = (start, start);
        self.dirty = true;
        true
    }

    fn browser_error_page(&self, reason: &str) -> String {
        let address = escape_html(&self.browser_url);
        let mut body = format!(
            "<h1>Page did not load</h1><p class=\"dim\">{}</p><p>{}</p>",
            address,
            escape_html(reason)
        );
        body.push_str("<p><a href=\"file:action/browser/retry\">Retry</a></p>");
        if self.browser_url.starts_with("http://") || self.browser_url.starts_with("https://") {
            body.push_str(
                "<p><a href=\"file:action/browser/external\">Open in your browser</a></p>",
            );
        }
        page("Page did not load", &body)
    }

    pub fn browser_document(&self) -> (String, String) {
        if self.browser_phase == BrowserPhase::Error {
            let reason = self
                .browser_reason
                .as_deref()
                .unwrap_or("The page did not load.");
            return (self.browser_url.clone(), self.browser_error_page(reason));
        }
        match &self.browser_html {
            Some(html) => (self.browser_document_url.clone(), html.clone()),
            None => {
                if self.browser_document_url.starts_with("about:")
                    || self.browser_document_url.starts_with("aurora://")
                {
                    if let Some(html) = crate::pages::builtin(&self.browser_document_url) {
                        return (self.browser_document_url.clone(), html);
                    }
                }
                if self.browser_document_url == "aurora://start" {
                    return (
                        self.browser_document_url.clone(),
                        crate::pages::browser_start(),
                    );
                }
                if self.browser_phase == BrowserPhase::Loading {
                    return (
                        self.browser_document_url.clone(),
                        page("Loading", "<h1>Loading...</h1>"),
                    );
                }
                (
                    self.browser_document_url.clone(),
                    String::from("<html><body></body></html>"),
                )
            }
        }
    }

    fn browser_set_start(&mut self) {
        self.browser_url = String::from("aurora://start");
        self.browser_document_url = self.browser_url.clone();
        self.browser_input = self.browser_url.clone();
        self.browser_focus = false;
        self.browser_selection = (0, 0);
        self.browser_phase = BrowserPhase::Idle;
        self.browser_reason = None;
        self.browser_html = None;
        self.browser_css.clear();
        self.browser_images.clear();
        self.browser_css_images.clear();
        self.browser_resources.clear();
        #[cfg(feature = "script")]
        {
            self.browser_engine = None;
        }
        self.browser_rev = self.browser_rev.wrapping_add(1);
        self.dirty = true;
    }

    /// Load an address or a link. Network fetches leave the core as requests
    /// for the host; the bare-metal kernel keeps its built-in pages.
    fn browser_address_invalid(&mut self, address: &str, reason: &str) {
        self.browser_input = address.to_string();
        self.browser_url = address.to_string();
        self.browser_focus = true;
        self.browser_select_all();
        self.browser_phase = BrowserPhase::Error;
        self.browser_reason = Some(reason.to_string());
        self.browser_resources.clear();
        self.browser_html = None;
        self.log_browser(format!("address: {reason}"));
        self.browser_rev = self.browser_rev.wrapping_add(1);
        self.dirty = true;
    }

    pub fn browser_open(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            self.browser_address_invalid(
                trimmed,
                "Address invalid: enter http://, https://, or a local .html path.",
            );
            return;
        }
        let address = normalize_address(trimmed);
        self.browser_input = address.clone();
        self.browser_focus = false;
        self.browser_selection = (0, 0);
        self.browser_url = address.clone();
        self.browser_reason = None;
        self.browser_css.clear();
        self.browser_images.clear();
        self.browser_css_images.clear();
        self.browser_resources.clear();
        self.scroll = 0;
        if address.starts_with("about:") || address.starts_with("aurora://") {
            if address != "aurora://start" && crate::pages::builtin(&address).is_none() {
                self.browser_address_invalid(
                    &address,
                    &format!("Address invalid: unknown built-in address {address}"),
                );
                return;
            }
            self.browser_phase = BrowserPhase::Idle;
            self.browser_document_url = address.clone();
            self.browser_html = None;
            self.browser_rev = self.browser_rev.wrapping_add(1);
            self.dirty = true;
            return;
        }
        if !is_fetchable(&address) {
            self.browser_address_invalid(
                &address,
                &format!("Address invalid: cannot open {address}"),
            );
            return;
        }
        self.browser_phase = BrowserPhase::Loading;
        self.browser_loading_start = self.clock_ms();
        self.browser_history.truncate(self.browser_pos + 1);
        if self.browser_history.last().map(String::as_str) != Some(address.as_str()) {
            self.browser_history.push(address.clone());
            self.browser_pos = self.browser_history.len() - 1;
        }
        self.browser_document_url = address.clone();
        self.browser_queue(ResourceKind::Document, address, String::new());
        self.browser_rev = self.browser_rev.wrapping_add(1);
        self.dirty = true;
    }

    fn browser_follow(&mut self, href: &str) {
        if let Some(anchor) = href.strip_prefix('#') {
            let slot = app_slot(DesktopApp::Browser);
            if let Some(page) = self.pages[slot].as_ref() {
                self.scroll = page.anchor_offset(anchor);
            }
            self.dirty = true;
            return;
        }
        let target = resolve_resource(&self.browser_document_url, href);
        self.browser_open(&target);
    }

    fn browser_open_external(&mut self, url: &str) {
        if !(url.starts_with("http://") || url.starts_with("https://")) {
            return;
        }
        self.open_requests.push(url.to_string());
        self.toast("Opening in your browser");
        self.log_browser(format!("open external: {url}"));
    }

    fn browser_queue(&mut self, kind: ResourceKind, url: String, source: String) {
        self.browser_resources.push(BrowserResource {
            id: self.browser_next_id,
            kind,
            url,
            source,
            sent: false,
        });
        self.browser_next_id = self.browser_next_id.wrapping_add(1).max(1);
    }

    fn browser_settle(&mut self) {
        if self.browser_resources.is_empty() && self.browser_phase == BrowserPhase::Loading {
            self.browser_phase = BrowserPhase::Idle;
            self.browser_rev = self.browser_rev.wrapping_add(1);
        }
        self.dirty = true;
    }

    /// Called by the host adapter on every tick. It marks each request as sent
    /// so a failed host call cannot spin the queue.
    /// URLs that the host must open in the real browser. They are drained by
    /// the WASM adapter during a real pointer or key event, which keeps the
    /// host's popup permission tied to the user's action.
    pub fn take_open_requests(&mut self) -> Vec<String> {
        core::mem::take(&mut self.open_requests)
    }

    pub fn take_fetch_requests(&mut self) -> Vec<(u32, String)> {
        let mut out = Vec::new();
        for resource in &mut self.browser_resources {
            if !resource.sent {
                resource.sent = true;
                out.push((resource.id, resource.url.clone()));
            }
        }
        out
    }

    pub fn browser_fetch_result(&mut self, id: u32, ok: bool, data: &[u8]) {
        let Some(index) = self.browser_resources.iter().position(|r| r.id == id) else {
            return;
        };
        let resource = self.browser_resources.remove(index);
        let text = String::from_utf8_lossy(data).into_owned();
        if !ok {
            let reason = if text.trim().is_empty() {
                String::from("The host could not fetch this address.")
            } else {
                text.trim().to_string()
            };
            if resource.kind == ResourceKind::Document {
                self.browser_phase = BrowserPhase::Error;
                self.browser_reason = Some(reason.clone());
                self.browser_focus = false;
                self.log_browser(format!("fetch {}: {reason}", resource.url));
                self.browser_resources.clear();
                #[cfg(feature = "script")]
                {
                    self.browser_engine = None;
                }
                self.browser_rev = self.browser_rev.wrapping_add(1);
            } else {
                self.log_browser(format!("fetch {}: {reason}", resource.url));
                // A failed stylesheet or image still completes the load. Leaving
                // the phase at Loading here produced a permanent spinner when
                // any optional resource returned 404, 502, or invalid bytes.
                self.browser_rev = self.browser_rev.wrapping_add(1);
                self.browser_settle();
            }
            self.dirty = true;
            return;
        }
        match resource.kind {
            ResourceKind::Document => {
                #[cfg(feature = "script")]
                let rendered = {
                    let mut engine =
                        crate::js::PageEngine::new(&text, &resource.url, self.clock_ms());
                    let html = engine.html();
                    for line in engine.take_logs() {
                        self.log_browser(line);
                    }
                    self.browser_engine = Some(engine);
                    html
                };
                #[cfg(not(feature = "script"))]
                let rendered = text.clone();
                self.browser_html = Some(rendered.clone());
                self.browser_document_url = resource.url.clone();
                self.browser_phase = BrowserPhase::Loading;
                let page = Page::new(&resource.url, &rendered);
                for url in &page.stylesheet_urls {
                    let url = resolve_resource(&resource.url, url);
                    if !self.browser_css.iter().any(|(known, _)| known == &url) {
                        self.browser_queue(ResourceKind::Stylesheet, url, String::new());
                    }
                }
                for src in page.image_sources() {
                    let url = resolve_resource(&resource.url, &src);
                    if !self.browser_images.iter().any(|(known, _)| known == &src) {
                        self.browser_queue(ResourceKind::Image, url, src);
                    }
                }
                self.browser_rev = self.browser_rev.wrapping_add(1);
                self.browser_settle();
            }
            ResourceKind::Stylesheet => {
                for raw in css_urls(&text) {
                    let url = resolve_resource(&resource.url, &raw);
                    if !url.is_empty() && !self.browser_css_images.contains(&url) {
                        self.browser_queue(ResourceKind::Image, url.clone(), format!("@css:{url}"));
                    }
                }
                self.browser_css.push((resource.url, text));
                self.browser_rev = self.browser_rev.wrapping_add(1);
                self.browser_settle();
            }
            ResourceKind::Image => {
                if let Some(url) = resource.source.strip_prefix("@css:") {
                    self.browser_css_images.push(url.to_string());
                } else {
                    self.browser_images.push((resource.source, data.to_vec()));
                }
                self.browser_rev = self.browser_rev.wrapping_add(1);
                self.browser_settle();
            }
        }
    }

    fn browser_back(&mut self) {
        if !self.browser_can_back() {
            return;
        }
        self.browser_pos -= 1;
        let url = self.browser_history[self.browser_pos].clone();
        self.browser_reopen(&url);
    }

    fn browser_forward(&mut self) {
        if !self.browser_can_forward() {
            return;
        }
        self.browser_pos += 1;
        let url = self.browser_history[self.browser_pos].clone();
        self.browser_reopen(&url);
    }

    fn browser_reopen(&mut self, url: &str) {
        // Back, forward, and reload keep the existing history. `browser_open`
        // truncates and appends for a new navigation, so restore the stack
        // after it has prepared the loading state.
        let history = self.browser_history.clone();
        let keep = self.browser_pos;
        self.browser_open(url);
        self.browser_history = history;
        self.browser_pos = keep.min(self.browser_history.len().saturating_sub(1));
    }

    fn browser_reload(&mut self) {
        let url = self.browser_url.clone();
        self.browser_reopen(&url);
    }

    fn browser_key(&mut self, key_name: &str, ch: Option<char>, ctrl: bool) -> bool {
        if ctrl && key_name.eq_ignore_ascii_case("l") {
            self.browser_focus = true;
            self.browser_input = self.browser_url.clone();
            self.browser_select_all();
            self.dirty = true;
            return true;
        }
        if ctrl && key_name.eq_ignore_ascii_case("r") {
            self.browser_reload();
            return true;
        }
        if self.browser_focus {
            if ctrl && key_name.eq_ignore_ascii_case("a") {
                self.browser_select_all();
                self.dirty = true;
                return true;
            }
            let len = self.browser_input.chars().count();
            let (sel_start, sel_end) = self.browser_selection_range();
            match key_name {
                "Enter" => {
                    let input = self.browser_input.clone();
                    self.browser_open(&input);
                }
                "Escape" => {
                    self.browser_focus = false;
                    self.browser_input = self.browser_url.clone();
                    self.browser_selection = (0, 0);
                    self.dirty = true;
                }
                "Backspace" => {
                    if !self.browser_delete_selection() && sel_start > 0 {
                        let chars: Vec<char> = self.browser_input.chars().collect();
                        let mut out: Vec<char> = Vec::with_capacity(chars.len());
                        out.extend_from_slice(&chars[..sel_start - 1]);
                        out.extend_from_slice(&chars[sel_end..]);
                        self.browser_input = out.into_iter().collect();
                        self.browser_selection = (sel_start - 1, sel_start - 1);
                        self.dirty = true;
                    }
                }
                "Delete" => {
                    if !self.browser_delete_selection() && sel_end < len {
                        let chars: Vec<char> = self.browser_input.chars().collect();
                        let mut out: Vec<char> = Vec::with_capacity(chars.len());
                        out.extend_from_slice(&chars[..sel_start]);
                        out.extend_from_slice(&chars[sel_end + 1..]);
                        self.browser_input = out.into_iter().collect();
                        self.browser_selection = (sel_start, sel_start);
                        self.dirty = true;
                    }
                }
                "ArrowLeft" => {
                    let pos = if sel_start != sel_end {
                        sel_start
                    } else {
                        sel_start.saturating_sub(1)
                    };
                    self.browser_selection = (pos, pos);
                    self.dirty = true;
                }
                "ArrowRight" => {
                    let pos = if sel_start != sel_end {
                        sel_end
                    } else {
                        (sel_start + 1).min(len)
                    };
                    self.browser_selection = (pos, pos);
                    self.dirty = true;
                }
                "Home" => {
                    self.browser_selection = (0, 0);
                    self.dirty = true;
                }
                "End" => {
                    self.browser_selection = (len, len);
                    self.dirty = true;
                }
                _ => {
                    if let Some(c) = ch {
                        if !c.is_control() {
                            self.browser_insert(&c.to_string());
                        }
                    }
                }
            }
            return true;
        }
        match key_name {
            "ArrowUp" => self.scroll = self.scroll.saturating_sub(32),
            "ArrowDown" => self.scroll = self.scroll.saturating_add(32),
            "PageUp" => self.scroll = self.scroll.saturating_sub(280),
            "PageDown" => self.scroll = self.scroll.saturating_add(280),
            "Home" => self.scroll = 0,
            "End" => self.scroll = i32::MAX,
            _ => return false,
        }
        self.dirty = true;
        true
    }

    pub fn focus(&mut self, id: u32) -> bool {
        let changed = self.wm.focus(id);
        if changed {
            self.focus_times.retain(|(window, _)| *window != id);
            self.focus_times.push((id, self.clock_ms()));
        }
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
        self.pointer = Some((x, y));
        if self.stage != ShellPhase::Desktop {
            self.enter_workspace();
            return true;
        }
        self.dirty = true;
        if self.launcher_open() {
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
        for (id, rect, app) in windows.into_iter().rev() {
            if !rect.contains(x, y) {
                continue;
            }
            if self.wm.focused_id() != Some(id) {
                self.focus(id);
                self.scroll = 0;
                return true;
            }
            if DesktopRenderer::close_rect(rect).contains(x, y) {
                self.close_window(id);
                return true;
            }
            if DesktopRenderer::minimize_rect(rect).contains(x, y) {
                self.minimize_window(id);
                return true;
            }
            if DesktopRenderer::maximize_rect(rect).contains(x, y) {
                self.toggle_maximize(id);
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
                let now = self.clock_ms();
                let double = matches!(self.last_title_click, Some((last_id, at)) if last_id == id && now.saturating_sub(at) <= 350);
                self.last_title_click = Some((id, now));
                if double {
                    self.toggle_maximize(id);
                    self.scroll = 0;
                    self.drag = None;
                    return true;
                }
                self.drag = Some(Drag {
                    id,
                    mode: DragMode::Move,
                    offset_x: x - rect.x,
                    offset_y: y - rect.y,
                });
                return true;
            }
            if app == DesktopApp::Browser {
                let bar = DesktopRenderer::browser_bar_rect(rect);
                if bar.contains(x, y) {
                    if DesktopRenderer::browser_back_rect(rect).contains(x, y) {
                        self.browser_back();
                    } else if DesktopRenderer::browser_forward_rect(rect).contains(x, y) {
                        self.browser_forward();
                    } else if DesktopRenderer::browser_reload_rect(rect).contains(x, y) {
                        self.browser_reload();
                    } else if DesktopRenderer::browser_external_rect(rect).contains(x, y) {
                        self.action("browser/external");
                    } else if DesktopRenderer::browser_address_rect(rect).contains(x, y) {
                        self.browser_focus = true;
                        self.browser_input = self.browser_url.clone();
                        self.browser_select_all();
                        self.dirty = true;
                    } else if DesktopRenderer::browser_go_rect(rect).contains(x, y) {
                        let input = self.browser_input.clone();
                        self.browser_open(&input);
                    }
                    return true;
                }
                self.browser_focus = false;
            }
            let content = if app == DesktopApp::Browser {
                DesktopRenderer::browser_content_rect(rect)
            } else {
                content_rect(rect)
            };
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
                    self.minimize_window(id);
                } else {
                    self.focus(id);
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
        let moved = self.pointer != Some((x, y));
        self.pointer = Some((x, y));
        if moved && self.wm.focused_id().is_some() && !self.launcher_open() {
            self.dirty = true;
        }
        if self.launcher_open() {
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
            if let Some(index) = hover {
                self.launcher_selected = index;
            }
            self.dirty = true;
            return true;
        }
        let Some(drag) = self.drag else {
            if self.wm.focused_app() == Some(DesktopApp::Browser) {
                if let Some(rect) = self.wm.focused().map(|window| window.rect) {
                    let content = DesktopRenderer::browser_content_rect(rect);
                    if content.contains(x, y) {
                        let slot = app_slot(DesktopApp::Browser);
                        if let Some(page) = self.pages[slot].as_mut() {
                            if page.set_hover(x - content.x, y - content.y + self.scroll) {
                                page.relayout(content.width);
                                self.dirty = true;
                                return true;
                            }
                        }
                    }
                }
            }
            let hover = DesktopApp::DOCK.iter().enumerate().find_map(|(index, _)| {
                DesktopRenderer::dock_slot_rect(index, self.size.0, self.size.1)
                    .contains(x, y)
                    .then_some(index)
            });
            if hover == self.hover {
                return false;
            }
            self.hover = hover;
            self.hover_started = Some(self.clock_ms());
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
        let content = if window.app == DesktopApp::Browser {
            DesktopRenderer::browser_content_rect(window.rect)
        } else {
            content_rect(window.rect)
        };
        // Native Rust layouts own their content height; these estimates match
        // the layout constants in `native_apps.rs` so scroll reveals every card.
        let native_height = match window.app {
            DesktopApp::Overview => 670,
            DesktopApp::Settings => 500,
            DesktopApp::Monitor => {
                let cols = if content.width < 540 { 2 } else { 4 };
                let rows = (4 + cols - 1) / cols;
                46 + rows * 114 + 98 + 64 + 46 + 8 * 24 + 10 + 140
            }
            DesktopApp::Docs => {
                let (_, cx_rel, _) = crate::native_apps::docs_dims(content.width);
                let pad = if content.width < 480 { 14 } else { 20 };
                let cw = (content.width - cx_rel - pad).max(80);
                let header = if content.width < 480 { 52 } else { 82 };
                match self.docs_page {
                    Some(index) => {
                        let markdown = DOC_FILES
                            .get(index)
                            .map(|(_, _, markdown)| *markdown)
                            .unwrap_or("");
                        header + crate::native_apps::markdown_height(cw, markdown) + 44
                    }
                    None => {
                        let cols = if cw > 620 { 2 } else { 1 };
                        let rows = (DOC_FILES.len() as i32 + cols - 1) / cols;
                        header + 12 + rows * 60 + 56
                    }
                }
            }
            DesktopApp::Editor if self.editor_preview => 400,
            DesktopApp::Files => {
                let entries = self.os.vfs.list(&self.os.cwd).map(|v| v.len()).unwrap_or(0) as i32;
                // Total content height: header, rows, preview pane minimum, and
                // the compact storage card reserved above mobile bottom.
                let reserve = if content.width < 500 { 78 } else { 0 };
                66 + entries * 44 + 8 + 104 + reserve
            }
            DesktopApp::Editor | DesktopApp::Calculator | DesktopApp::Terminal => content.height,
            _ => 0,
        };
        if window.app == DesktopApp::Browser
            && (self.browser_phase == BrowserPhase::Error
                || self.browser_url == "aurora://start"
                || (self.browser_phase == BrowserPhase::Loading && self.browser_html.is_none()))
        {
            let height = if self.browser_url == "aurora://start"
                && self.browser_phase != BrowserPhase::Error
            {
                crate::native_apps::browser_start_height(content.width)
            } else {
                content.height
            };
            return (height - content.height).max(0);
        }
        if native_height > 0 && window.app != DesktopApp::Browser {
            return (native_height - content.height).max(0);
        }
        let Some(page) = self.pages[app_slot(window.app)].as_ref() else {
            return 0;
        };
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
        #[cfg(feature = "script")]
        if app == DesktopApp::Browser {
            let target = self.pages[app_slot(app)]
                .as_ref()
                .and_then(|page| page.js_target_at(local_x, local_y));
            if let Some(id) = target {
                let now = self.clock_ms();
                let changed = self
                    .browser_engine
                    .as_mut()
                    .map(|engine| engine.dispatch_click(id, now))
                    .unwrap_or(false);
                if changed {
                    self.sync_engine_dom();
                    return;
                }
            }
        }
        let page = self.pages[app_slot(app)].as_ref();
        // Native Rust app controls route first; the page stays as a fallback
        // for anything the native layout does not own.
        let native_hit = if let Some(window) = self.wm.focused() {
            let content = content_rect(window.rect);
            let nx = local_x;
            // `local_y` already includes the scroll offset; native layouts
            // paint their content at `y - scroll`, so hit tests use the same
            // content-space coordinate directly.
            let ny = local_y;
            if app == DesktopApp::Browser {
                let visible_y = local_y - self.scroll;
                if self.browser_phase == BrowserPhase::Error {
                    if let Some(action) = crate::native_apps::browser_error_hit(
                        nx,
                        visible_y,
                        content.width,
                        content.height,
                    ) {
                        self.action(&format!("browser/{}", action));
                        return;
                    }
                } else if self.browser_url == "aurora://start" {
                    if let Some(url) = crate::native_apps::browser_start_hit(
                        nx,
                        local_y,
                        content.width,
                        content.height,
                        self.scroll,
                    ) {
                        self.browser_open(url);
                        return;
                    }
                }
            }
            match app {
                DesktopApp::Settings => {
                    crate::native_apps::settings_hit(nx, ny, content.width, content.height)
                        .map(|action| format!("file:action/{}", action))
                }
                DesktopApp::Calculator => {
                    crate::native_apps::calc_hit(nx, ny, content.width, content.height)
                        .map(|key| format!("file:action/calc/{}", key))
                }
                DesktopApp::Files => {
                    let mut entries = self.os.vfs.list(&self.os.cwd).unwrap_or_default();
                    entries
                        .sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
                    crate::native_apps::files_hit(
                        nx,
                        ny,
                        content.width,
                        &entries,
                        &self.os.cwd,
                        self.scroll,
                    )
                    .map(|action| format!("file:action/{}", action))
                }
                DesktopApp::Docs => crate::native_apps::docs_hit(
                    nx,
                    ny,
                    content.width,
                    content.height,
                    DOC_FILES.len(),
                    self.docs_page.is_some(),
                    self.docs_page.unwrap_or(0),
                    self.scroll,
                ),
                DesktopApp::Editor => {
                    crate::native_apps::editor_hit(nx, ny, content.width, content.height)
                        .map(|action| format!("file:action/{}", action))
                }
                _ => None,
            }
        } else {
            None
        };
        // Native controls own the visible layout; the hidden page is only a
        // fallback for areas the native painter does not cover.
        let href = native_hit.or_else(|| page.and_then(|page| page.hit_test(local_x, local_y)));
        let Some(href) = href else {
            return;
        };
        if app == DesktopApp::Browser
            && page.is_some_and(|page| page.is_target_blank(local_x, local_y))
        {
            self.browser_open_external(&href);
            return;
        }
        self.handle_href(&href, app);
    }

    /// Publish the live DOM after a click or timer.
    #[cfg(feature = "script")]
    fn sync_engine_dom(&mut self) {
        let Some(engine) = self.browser_engine.as_mut() else {
            return;
        };
        let html = engine.html();
        let logs = engine.take_logs();
        for line in logs {
            self.log_browser(line);
        }
        self.browser_html = Some(html);
        self.browser_rev = self.browser_rev.wrapping_add(1);
        self.browser_phase = BrowserPhase::Idle;
        self.dirty = true;
    }

    fn handle_href(&mut self, href: &str, app: DesktopApp) {
        if let Some(rest) = href.strip_prefix("file:action/") {
            self.action(rest);
            return;
        }
        if app == DesktopApp::Browser {
            self.browser_follow(href);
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
        if action == "home" {
            self.os.cwd = String::from("/home/user");
            if !self.os.vfs.is_dir(&self.os.cwd) {
                let _ = self.os.vfs.mkdir_p(&self.os.cwd);
            }
            self.files_preview = None;
            self.files_selected = 0;
            self.dirty = true;
            return;
        }
        if action == "root" {
            self.os.cwd = String::from("/");
            self.files_preview = None;
            self.files_selected = 0;
            self.dirty = true;
            return;
        }
        if action == "editor/preview" {
            self.editor_preview = !self.editor_preview;
            self.dirty = true;
            return;
        }
        if action == "editor/save" {
            if self
                .os
                .vfs
                .write(EDITOR_PATH, self.editor.as_bytes())
                .is_ok()
            {
                self.editor_status = String::from("SAVED TO VFS");
            }
            self.dirty = true;
            return;
        }
        if action == "up" {
            let parent = parent_path(&self.os.cwd);
            if self.os.vfs.is_dir(&parent) {
                self.os.cwd = parent;
            }
            self.files_preview = None;
            self.files_selected = 0;
            self.dirty = true;
            return;
        }
        if let Some(target) = action.strip_prefix("open/") {
            let mut target = target.replace("%20", " ");
            if !target.starts_with('/') {
                target.insert(0, '/');
            }
            if self.os.vfs.is_dir(&target) {
                self.os.cwd = target;
                self.files_preview = None;
                self.files_selected = 0;
            } else if let Ok(bytes) = self.os.vfs.read(&target) {
                let text = String::from_utf8_lossy(bytes).into_owned();
                let name = target.rsplit('/').next().unwrap_or("");
                if let Ok(entries) = self.os.vfs.list(&self.os.cwd) {
                    if let Some(index) = entries.iter().position(|entry| entry.name == name) {
                        self.files_selected = index;
                    }
                }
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
        if action == "relays" {
            self.relays_enabled = !self.relays_enabled;
            self.log_browser(format!(
                "relays: {}",
                if self.relays_enabled { "on" } else { "off" }
            ));
            self.dirty = true;
            return;
        }
        if let Some(key) = action.strip_prefix("calc/") {
            if key == "back" {
                self.calc.backspace();
            } else {
                for c in key.chars() {
                    self.calc.press(c);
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
        match action {
            "browser/retry" => self.browser_reload(),
            "browser/start" => self.browser_set_start(),
            "browser/external" => {
                let url = self.browser_url.clone();
                self.browser_open_external(&url);
            }
            _ => {}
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
            let open = !self.launcher_open();
            self.set_launcher(open);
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
                    if let Some(id) = self.wm.focused_id() {
                        self.minimize_window(id);
                    }
                    self.dirty = true;
                    return true;
                }
                "w" => {
                    if let Some(id) = self.wm.focused_id() {
                        self.close_window(id);
                    }
                    self.dirty = true;
                    return true;
                }
                " " | "space" => {
                    if let Some(id) = self.wm.focused_id() {
                        self.toggle_maximize(id);
                    }
                    self.dirty = true;
                    return true;
                }
                _ => {}
            }
        }
        if self.launcher_open() {
            return self.launcher_key(key_name, ch, ctrl);
        }
        if key_name == "Escape" {
            if self.wm.focused_app() == Some(DesktopApp::Browser) && self.browser_focus {
                return self.browser_key(key_name, ch, ctrl);
            }
            if self.wm.focused_app() == Some(DesktopApp::Docs) && self.docs_page.is_some() {
                self.action("doc/index");
                return true;
            }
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
        if app == DesktopApp::Browser {
            return self.browser_key(key_name, ch, ctrl);
        }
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
                // Printable keys arrive as `ch` with an empty `key_name` in
                // the browser host. Named keys still win when present.
                let named = if key_name.is_empty() {
                    ch.map(|c| c.to_ascii_lowercase().to_string())
                        .unwrap_or_default()
                } else {
                    key_name.to_ascii_lowercase()
                };
                match named.as_str() {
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
                        self.os.theme.set("violet");
                    }
                    "w" => {
                        let next = match self.os.theme.wallpaper {
                            crate::theme::Wallpaper::Field => "grid",
                            crate::theme::Wallpaper::Grid => "noir",
                            crate::theme::Wallpaper::Noir => "field",
                        };
                        self.os.theme.set(next);
                    }
                    "m" => self.os.theme.motion = !self.os.theme.motion,
                    _ => return false,
                }
                true
            }
            DesktopApp::Docs => match key_name {
                "Enter" | " " if self.docs_page.is_none() => {
                    self.action("doc/0");
                    true
                }
                "ArrowLeft" => {
                    if let Some(index) = self.docs_page {
                        if index > 0 {
                            self.action(&format!("doc/{}", index - 1));
                        }
                    }
                    true
                }
                "ArrowRight" => {
                    if let Some(index) = self.docs_page {
                        if index + 1 < DOC_FILES.len() {
                            self.action(&format!("doc/{}", index + 1));
                        }
                    }
                    true
                }
                "Escape" => {
                    self.action("doc/index");
                    true
                }
                _ => false,
            },
            DesktopApp::Files => {
                let mut entries = self.os.vfs.list(&self.os.cwd).unwrap_or_default();
                entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then_with(|| a.name.cmp(&b.name)));
                match key_name {
                    "Backspace" => {
                        self.action("up");
                        true
                    }
                    "ArrowDown" | "ArrowUp" => {
                        if entries.is_empty() {
                            return true;
                        }
                        let last = entries.len() - 1;
                        self.files_selected = if key_name == "ArrowDown" {
                            (self.files_selected + 1).min(last)
                        } else {
                            self.files_selected.saturating_sub(1)
                        };
                        if let Some(entry) = entries.get(self.files_selected) {
                            let target =
                                format!("{}/{}", self.os.cwd.trim_end_matches('/'), entry.name);
                            if entry.is_dir {
                                self.files_preview = None;
                            } else if let Ok(bytes) = self.os.vfs.read(&target) {
                                self.files_preview =
                                    Some((target, String::from_utf8_lossy(bytes).into_owned()));
                            }
                        }
                        true
                    }
                    "Enter" => {
                        if let Some(entry) = entries.get(self.files_selected) {
                            let target =
                                format!("{}/{}", self.os.cwd.trim_end_matches('/'), entry.name);
                            self.action(&format!("open/{}", target));
                        }
                        true
                    }
                    _ => false,
                }
            }
            _ => {
                let _ = shift;
                false
            }
        }
    }

    fn launcher_key(&mut self, key_name: &str, ch: Option<char>, _ctrl: bool) -> bool {
        let results = apps::launch_filter(&self.query);
        let last = results.len().saturating_sub(1);
        match key_name {
            "Escape" => {
                self.set_launcher(false);
                self.query.clear();
            }
            "ArrowDown" => {
                self.menu_hover = None;
                if !results.is_empty() {
                    self.launcher_selected = if self.launcher_selected >= last {
                        0
                    } else {
                        self.launcher_selected + 1
                    };
                }
            }
            "ArrowUp" => {
                self.menu_hover = None;
                if !results.is_empty() {
                    self.launcher_selected = self.launcher_selected.saturating_sub(1);
                }
            }
            "Home" => {
                self.menu_hover = None;
                self.launcher_selected = 0;
            }
            "End" => {
                self.menu_hover = None;
                self.launcher_selected = last;
            }
            "Enter" => {
                let index = self.menu_hover.unwrap_or(self.launcher_selected).min(last);
                if let Some(app) = results.get(index).copied() {
                    self.set_launcher(false);
                    self.query.clear();
                    self.open(app);
                }
            }
            "Backspace" => {
                self.query.pop();
                self.launcher_selected = 0;
                self.menu_hover = None;
            }
            _ => match ch {
                Some(c) if !c.is_control() => {
                    self.query.push(c);
                    self.launcher_selected = 0;
                    self.menu_hover = None;
                }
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
                self.toast("Note saved");
                return;
            }
            _ => {
                if let Some(c) = ch {
                    // Synthetic control keys must never become invisible file
                    // bytes. Normal text and whitespace still enter.
                    if !c.is_control() {
                        self.editor.push(c);
                    }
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
        let caret = !self.os.theme.motion || (self.boot_elapsed() / CARET_MS).is_multiple_of(2);
        if caret != self.terminal_caret {
            self.terminal_caret = caret;
            self.page_widths[app_slot(DesktopApp::Terminal)] = 0;
        }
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
        if self.launcher_closing && self.launcher_progress() == 0 {
            self.launcher = false;
            self.launcher_closing = false;
            self.launcher_started = None;
        }
        if self.toast_view().is_none() {
            self.toast = None;
        }
        self.prune_ghosts();
        let now = self.clock_ms();
        self.maximize_anims
            .retain(|anim| now.saturating_sub(anim.started) < MAXIMIZE_MS);
        let ghosts = self.ghost_views();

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
                rect: self.visual_rect(window.id, window.rect),
                minimized: window.minimized,
                maximized: window.maximized,
                content: self.pages[app_slot(window.app)].as_ref(),
                scroll: if Some(window.id) == focused {
                    self.scroll
                } else {
                    0
                },
                enter: self.window_progress(window.id),
                focus: self.focus_progress(window.id),
            })
            .collect();

        let results = apps::launch_filter(&self.query);
        let browser = if self.wm.focused_app() == Some(DesktopApp::Browser) {
            Some(BrowserChrome {
                url: if self.browser_focus {
                    &self.browser_input
                } else {
                    &self.browser_url
                },
                phase: match self.browser_phase {
                    BrowserPhase::Idle => "idle",
                    BrowserPhase::Loading => "loading",
                    BrowserPhase::Error => "error",
                },
                error: self.browser_reason.as_deref().unwrap_or(""),
                focus: self.browser_focus,
                back: self.browser_can_back(),
                forward: self.browser_can_forward(),
                loading: self.browser_loading(),
                progress: self.browser_progress(),
                caret: self.browser_caret(),
                selection_start: if self.browser_focus {
                    self.browser_selection_range().0
                } else {
                    0
                },
                selection_end: if self.browser_focus {
                    self.browser_selection_range().1
                } else {
                    0
                },
                caret_pos: if self.browser_focus {
                    self.browser_caret_pos()
                } else {
                    0
                },
            })
        } else {
            None
        };
        let active_app = self.wm.focused_app().unwrap_or(DesktopApp::Overview);
        let active_rect = self
            .wm
            .focused()
            .map(|window| {
                if window.app == DesktopApp::Browser {
                    DesktopRenderer::browser_content_rect(window.rect)
                } else {
                    content_rect(window.rect)
                }
            })
            .unwrap_or(Rect::new(0, 0, 0, 0));
        let pointer_local = self.pointer.and_then(|(px, py)| {
            active_rect
                .contains(px, py)
                .then_some((px - active_rect.x, py - active_rect.y))
        });
        let browser_mode = if self.browser_phase == BrowserPhase::Error {
            3
        } else if self.browser_url == "aurora://start" {
            1
        } else if self.browser_phase == BrowserPhase::Loading && self.browser_html.is_none() {
            2
        } else {
            0
        };
        let native_files = if self
            .wm
            .windows()
            .iter()
            .any(|window| window.app == DesktopApp::Files)
        {
            let mut entries = self.os.vfs.list(&self.os.cwd).unwrap_or_default();
            entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
            entries
        } else {
            Vec::new()
        };
        let native_prompt = self.os.prompt();
        let native_calc_display = self.calc.display();
        let doc_entry = self.docs_page.and_then(|index| DOC_FILES.get(index));
        let native = crate::native_apps::AppData {
            app: active_app,
            rect: active_rect,
            theme: self.os.theme,
            clock: &self.clock,
            time_ms: self.now_ms,
            focused: true,
            terminal_prompt: &native_prompt,
            terminal_input: self.terminal.input(),
            terminal_caret: self.terminal_caret,
            terminal_lines: self.terminal.lines(),
            editor: &self.editor,
            editor_status: &self.editor_status,
            editor_preview: self.editor_preview,
            editor_path: EDITOR_PATH,
            calc_display: &native_calc_display,
            cwd: &self.os.cwd,
            files: &native_files,
            files_preview: self
                .files_preview
                .as_ref()
                .map(|(path, text)| (path.as_str(), text.as_str())),
            files_selected: self.files_selected,
            relays: self.relays_enabled,
            uptime: self.os.uptime_secs(),
            ticks: self.os.sched.ticks,
            context_switches: self.os.sched.context_switches,
            mem_used_kib: self.os.frames.used_frames() as u64 * 4,
            mem_total_kib: self.os.frames.total() as u64 * 4,
            vfs_entries: self.os.vfs.count(),
            vfs_bytes: self.os.vfs.total_bytes(),
            windows: self.wm.count(),
            focus_name: self
                .wm
                .focused_app()
                .map(|app| apps::entry(app).name)
                .unwrap_or("Desktop"),
            procs: &self.os.sched.procs,
            log: &self.browser_log,
            docs_index: self.docs_page,
            docs_count: DOC_FILES.len(),
            docs_title: doc_entry.map(|(title, _, _)| *title).unwrap_or("Documents"),
            docs_path: doc_entry.map(|(_, path, _)| *path).unwrap_or("docs/"),
            docs_markdown: doc_entry.map(|(_, _, markdown)| *markdown).unwrap_or(""),
            scroll: self.scroll,
            pointer: pointer_local,
            browser_mode,
            browser_error: self.browser_reason.as_deref().unwrap_or(""),
            browser_url: &self.browser_url,
        };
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
                browser,
                ghosts: &ghosts,
                toast: self.toast_view(),
                shell: Shell {
                    phase: self.stage,
                    enter: self.enter,
                    launcher_enter: self.launcher_progress(),
                    hover: self.hover,
                    hover_progress: self.hover_progress(),
                    menu_hover: self.menu_hover,
                    menu_selected: self.launcher_selected,
                    ready: self.ready,
                    time_ms: self.boot_elapsed(),
                },
                backdrop: if self.launcher && self.stage == ShellPhase::Desktop {
                    self.launcher_backdrop.as_ref()
                } else {
                    None
                },
                native: Some(native),
            },
        );
        // Keep the last settled desktop frame ready for the next launcher
        // opening. The copy reuses its allocation and costs far less than the
        // wallpaper, windows, and dock repaint it replaces.
        if !self.launcher && self.stage == ShellPhase::Desktop {
            match &mut self.launcher_backdrop {
                Some(cache) => cache.copy_from(target),
                None => {
                    let mut cache = Framebuffer::new(target.width, target.height);
                    cache.copy_from(target);
                    self.launcher_backdrop = Some(cache);
                }
            }
        }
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
            let cached = self.pages[slot].is_some() && self.page_widths[slot] == width;
            if app == DesktopApp::Browser {
                if cached && self.browser_built_rev == self.browser_rev {
                    continue;
                }
            } else if cached {
                // Native app layouts paint from live session state, so their
                // legacy fallback page only needs one layout. Rebuilding it on
                // every dirty animation tick wasted frame time.
                continue;
            }
            let (url, html) = self.app_page(app);
            let mut page = Page::new(&url, &html);
            if app == DesktopApp::Browser {
                for (_, css) in &self.browser_css {
                    page.add_stylesheet(css);
                }
                for (src, bytes) in &self.browser_images {
                    page.add_image(src, bytes);
                }
            }
            page.relayout(width);
            self.pages[slot] = Some(page);
            self.page_widths[slot] = width;
            if app == DesktopApp::Browser {
                self.browser_built_rev = self.browser_rev;
            }
        }
        let max = self.max_scroll();
        self.scroll = self.scroll.min(max);
        self.dirty = false;
    }

    fn app_page(&self, app: DesktopApp) -> (String, String) {
        match app {
            DesktopApp::Terminal => (
                String::from("aurora://terminal"),
                self.terminal
                    .page_html(&self.os.prompt(), self.terminal_caret),
            ),
            DesktopApp::Files => self.files_page(),
            DesktopApp::Editor => self.editor_page(),
            DesktopApp::Settings => self.settings_page(),
            DesktopApp::Calculator => self.calculator_page(),
            DesktopApp::Monitor => self.monitor_page(),
            DesktopApp::Docs => self.docs_page(),
            DesktopApp::Browser => self.browser_document(),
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
        body.push_str(&format!(
            "<h2>Online relays: {}</h2><p><a href=\"file:action/relays\">toggle public relay fallback</a></p>",
            if self.relays_enabled { "on" } else { "off" }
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
        body.push_str("<h2>Browser log</h2>");
        if self.browser_log.is_empty() {
            body.push_str("<p class=\"dim\">No browser or script messages.</p>");
        } else {
            for line in self.browser_log.iter().rev().take(8) {
                body.push_str(&format!("<p class=\"dim\">{}</p>", escape_html(line)));
            }
        }
        body.push_str("<p class=\"dim\">Live scheduler and allocator data, not a picture.</p>");
        (String::from("aurora://monitor"), page("Monitor", &body))
    }

    fn docs_page(&self) -> (String, String) {
        let mut body = String::new();
        match self.docs_page.and_then(|index| DOC_FILES.get(index)) {
            None => {
                body.push_str(
                    "<h1>Documents</h1><p class=\"dim\">The repository's English manual, compiled into the core.</p>",
                );
                for (index, (title, path, _)) in DOC_FILES.iter().enumerate() {
                    body.push_str(&format!(
                        "<p><a href=\"file:action/doc/{}\">{}</a><br><span class=\"dim\">{}</span></p>",
                        index, title, path
                    ));
                }
                body.push_str("<p class=\"dim\">Click a title to read it. Links between documents work in this app.</p>");
            }
            Some((title, path, markdown)) => {
                body.push_str("<p><a href=\"file:action/doc/index\">all documents</a></p>");
                body.push_str(&format!("<p class=\"dim\">{}</p>", path));
                body.push_str(&markdown_to_html(markdown));
                let index = self.docs_page.unwrap_or(0);
                body.push_str("<hr><p>");
                if index > 0 {
                    body.push_str(&format!(
                        "<a href=\"file:action/doc/{}\">&larr; {}</a> &nbsp; ",
                        index - 1,
                        DOC_FILES[index - 1].0
                    ));
                }
                body.push_str("<a href=\"file:action/doc/index\">Contents</a>");
                if index + 1 < DOC_FILES.len() {
                    body.push_str(&format!(
                        " &nbsp; <a href=\"file:action/doc/{}\">{} &rarr;</a>",
                        index + 1,
                        DOC_FILES[index + 1].0
                    ));
                }
                body.push_str("</p>");
                let _ = title;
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
        out.push_str("\"browser\":{\"url\":");
        push_json_string(&mut out, &self.browser_url);
        out.push_str(",\"input\":");
        push_json_string(&mut out, &self.browser_input);
        out.push_str(&format!(
            ",\"phase\":\"{}\",\"error\":",
            match self.browser_phase {
                BrowserPhase::Idle => "idle",
                BrowserPhase::Loading => "loading",
                BrowserPhase::Error => "error",
            }
        ));
        push_json_string(&mut out, self.browser_reason.as_deref().unwrap_or(""));
        out.push_str(&format!(
            ",\"relays\":{},\"loading\":{},\"pending\":{},\"back\":{},\"forward\":{},\"editing\":{},\"caret\":{},\"selectionStart\":{},\"selectionEnd\":{},\"css\":{},\"images\":{},\"cssImages\":{}}},",
            self.relays_enabled,
            self.browser_loading(),
            self.browser_resources.len(),
            self.browser_can_back(),
            self.browser_can_forward(),
            self.browser_focus,
            self.browser_caret_pos(),
            self.browser_selection_range().0,
            self.browser_selection_range().1,
            self.browser_css.len(),
            self.browser_images.len(),
            self.browser_css_images.len()
        ));
        out.push_str("\"browserLog\":[");
        for (index, line) in self.browser_log.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            push_json_string(&mut out, line);
        }
        out.push_str("],");
        out.push_str("\"links\":[");
        if let Some(rect) = self.wm.focused().map(|window| window.rect) {
            if self.wm.focused_app() == Some(DesktopApp::Browser) {
                let content = DesktopRenderer::browser_content_rect(rect);
                let links = self.pages[app_slot(DesktopApp::Browser)]
                    .as_ref()
                    .map(|page| page.link_boxes())
                    .unwrap_or_default();
                for (index, (href, x, y, w, h)) in links.iter().enumerate() {
                    if index > 0 {
                        out.push(',');
                    }
                    out.push_str("{\"href\":");
                    push_json_string(&mut out, href);
                    out.push_str(&format!(
                        ",\"x\":{},\"y\":{},\"w\":{},\"h\":{}}}",
                        content.x + x,
                        content.y + y - self.scroll,
                        w,
                        h
                    ));
                }
            }
        }
        out.push(']');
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

/// The user manual is the repository's real Markdown, compiled into the
/// module. The Documents app renders it with a small Markdown reader, so the
/// desktop and the repository cannot drift apart.
const DOC_FILES: [(&str, &str, &str); 10] = [
    (
        "Read me",
        "README.md",
        include_str!("../../../../README.md"),
    ),
    (
        "Browser",
        "docs/BROWSER.md",
        include_str!("../../../../docs/BROWSER.md"),
    ),
    (
        "Engine",
        "docs/ENGINE.md",
        include_str!("../../../../docs/ENGINE.md"),
    ),
    (
        "Animations",
        "docs/ANIMATIONS.md",
        include_str!("../../../../docs/ANIMATIONS.md"),
    ),
    (
        "Status",
        "docs/STATUS.md",
        include_str!("../../../../docs/STATUS.md"),
    ),
    (
        "Testing",
        "docs/TESTING.md",
        include_str!("../../../../docs/TESTING.md"),
    ),
    (
        "Roadmap",
        "docs/ROADMAP.md",
        include_str!("../../../../docs/ROADMAP.md"),
    ),
    (
        "Errors and fixes",
        "docs/ERRORS_AND_FIXES.md",
        include_str!("../../../../docs/ERRORS_AND_FIXES.md"),
    ),
    (
        "Network",
        "docs/NETWORK.md",
        include_str!("../../../../docs/NETWORK.md"),
    ),
    (
        "Interface",
        "docs/UI.md",
        include_str!("../../../../docs/UI.md"),
    ),
];

fn doc_index(name: &str) -> Option<usize> {
    if name == "index" {
        return None;
    }
    name.parse::<usize>()
        .ok()
        .filter(|index| *index < DOC_FILES.len())
}

fn doc_target(url: &str) -> Option<usize> {
    let url = url.split('#').next().unwrap_or("").trim();
    DOC_FILES.iter().position(|(_, path, _)| {
        url == *path
            || url.ends_with(&format!("/{}", path))
            || url == path.rsplit('/').next().unwrap_or("")
    })
}

fn markdown_inline(text: &str) -> String {
    let escaped = escape_html(text);
    let bytes = escaped.as_bytes();
    let mut out = String::new();
    let mut index = 0;
    while index < bytes.len() {
        let rest = &escaped[index..];
        if let Some(after) = rest.strip_prefix("**") {
            if let Some(end) = after.find("**") {
                out.push_str("<b>");
                out.push_str(&after[..end]);
                out.push_str("</b>");
                index += 2 + end + 2;
                continue;
            }
        }
        if let Some(after) = rest.strip_prefix('`') {
            if let Some(end) = after.find('`') {
                out.push_str("<b>");
                out.push_str(&after[..end]);
                out.push_str("</b>");
                index += 1 + end + 1;
                continue;
            }
        }
        if rest.starts_with('[') {
            if let Some(close) = rest.find("](") {
                if let Some(end) = rest[close + 2..].find(')') {
                    let label = &rest[1..close];
                    let url = &rest[close + 2..close + 2 + end];
                    if let Some(target) = doc_target(url) {
                        out.push_str(&format!(
                            "<a href=\"file:action/doc/{}\">{}</a>",
                            target, label
                        ));
                    } else if url.starts_with("http://") || url.starts_with("https://") {
                        out.push_str(&format!("<a href=\"{}\">{}</a>", url, label));
                    } else {
                        out.push_str(label);
                    }
                    index += close + 2 + end + 1;
                    continue;
                }
            }
        }
        let ch = escaped[index..].chars().next().unwrap_or(' ');
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

fn markdown_to_html(markdown: &str) -> String {
    let mut out = String::new();
    let mut in_code = false;
    let mut in_list = false;
    let mut in_table = false;
    let mut table_header = false;
    for line in markdown.lines() {
        let trimmed = line.trim_end();
        let text = trimmed.trim();
        if text.starts_with("```") {
            if in_list {
                out.push_str("</ul>");
                in_list = false;
            }
            if in_table {
                out.push_str("</table>");
                in_table = false;
            }
            if in_code {
                out.push_str("</pre>");
            } else {
                out.push_str("<pre>");
            }
            in_code = !in_code;
            continue;
        }
        if in_code {
            out.push_str(&escape_html(trimmed));
            out.push('\n');
            continue;
        }
        if in_table && !text.starts_with('|') {
            out.push_str("</table>");
            in_table = false;
        }
        if text.is_empty() {
            if in_list {
                out.push_str("</ul>");
                in_list = false;
            }
            continue;
        }
        if let Some(rest) = text.strip_prefix("- ") {
            if !in_list {
                out.push_str("<ul>");
                in_list = true;
            }
            out.push_str(&format!("<li>{}</li>", markdown_inline(rest)));
            continue;
        }
        if in_list {
            out.push_str("</ul>");
            in_list = false;
        }
        if text.starts_with('|') {
            if !in_table {
                out.push_str("<table>");
                in_table = true;
                table_header = true;
            }
            let cells: Vec<&str> = text.trim_matches('|').split('|').map(str::trim).collect();
            if cells
                .iter()
                .all(|cell| !cell.is_empty() && cell.chars().all(|c| c == '-' || c == ':'))
            {
                continue;
            }
            out.push_str("<tr>");
            for cell in cells {
                let tag = if table_header { "th" } else { "td" };
                out.push_str(&format!("<{}>{}</{}>", tag, markdown_inline(cell), tag));
            }
            out.push_str("</tr>");
            table_header = false;
            continue;
        }
        let hashes = text.chars().take_while(|c| *c == '#').count();
        if hashes > 0 && hashes <= 3 && text[hashes..].starts_with(' ') {
            let level = hashes;
            out.push_str(&format!(
                "<h{level}>{}</h{level}>",
                markdown_inline(&text[hashes + 1..])
            ));
            continue;
        }
        if text == "---" {
            out.push_str("<hr>");
            continue;
        }
        if let Some(rest) = text.strip_prefix("> ") {
            out.push_str(&format!("<p class=\"dim\">{}</p>", markdown_inline(rest)));
            continue;
        }
        out.push_str(&format!("<p>{}</p>", markdown_inline(text)));
    }
    if in_list {
        out.push_str("</ul>");
    }
    if in_table {
        out.push_str("</table>");
    }
    if in_code {
        out.push_str("</pre>");
    }
    out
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

fn normalize_address(input: &str) -> String {
    let value = input.trim();
    if value.starts_with("http://")
        || value.starts_with("https://")
        || value.starts_with("about:")
        || value.starts_with("aurora://")
    {
        return value.to_string();
    }
    if value.starts_with("site/") || value.ends_with(".html") {
        return value.to_string();
    }
    if !value.contains(char::is_whitespace) && value.contains('.') {
        return format!("https://{}", value);
    }
    value.to_string()
}

fn is_fetchable(address: &str) -> bool {
    address.starts_with("http://")
        || address.starts_with("https://")
        || (address.ends_with(".html") && !address.contains(char::is_whitespace))
}

/// Collect `url(...)` values from CSS. This is a small scanner, not a full CSS
/// parser; malformed or data URLs are skipped.
fn css_urls(css: &str) -> Vec<String> {
    let lower = css.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(found) = lower[cursor..].find("url(") {
        let start = cursor + found + 4;
        let Some(end) = css[start..].find(')') else {
            break;
        };
        let raw = css[start..start + end].trim();
        let raw = raw
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .or_else(|| {
                raw.strip_prefix('\'')
                    .and_then(|value| value.strip_suffix('\''))
            })
            .unwrap_or(raw);
        let raw_lower = raw.to_ascii_lowercase();
        if !raw.is_empty()
            && !raw_lower.starts_with("data:")
            && !raw.starts_with('#')
            && !out.iter().any(|seen| seen == raw)
        {
            out.push(raw.to_string());
        }
        cursor = start + end + 1;
    }
    out
}

fn resolve_resource(base: &str, href: &str) -> String {
    let href = href.trim();
    if href.starts_with("http://")
        || href.starts_with("https://")
        || href.starts_with("about:")
        || href.starts_with("aurora://")
    {
        return href.to_string();
    }
    if base.starts_with("aurora://") || base.starts_with("about:") {
        return href.to_string();
    }
    if let Ok(parsed) = Url::parse(base) {
        if let Ok(resolved) = parsed.resolve(href) {
            return resolved.to_string();
        }
    }
    join_relative(base, href)
}

fn join_relative(base: &str, href: &str) -> String {
    if href.starts_with('/') {
        return href.to_string();
    }
    let dir = base.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    let mut parts: Vec<&str> = dir.split('/').filter(|part| !part.is_empty()).collect();
    for segment in href.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Accent;

    #[test]
    fn youtube_is_fetched_normally_instead_of_showing_a_notice() {
        let mut youtube = session();
        youtube.browser_open("https://www.youtube.com/watch?v=abc");
        assert_eq!(youtube.browser_phase, BrowserPhase::Loading);
        assert_eq!(
            youtube.take_fetch_requests().remove(0).1,
            "https://www.youtube.com/watch?v=abc"
        );
        let (_, html) = youtube.browser_document();
        assert!(!html.contains("needs JavaScript"));
        assert!(!html.contains("cannot play"));
    }

    #[test]
    fn a_failed_document_shows_the_error_page_and_logs_the_reason() {
        let mut session = session();
        session.browser_open("https://example.com/");
        let document = session.take_fetch_requests().remove(0);
        session.browser_fetch_result(
            document.0,
            true,
            b"<html><body><h1>Good page</h1><a href=\"next\">next</a></body></html>",
        );
        let (url, html) = session.browser_document();
        assert_eq!(url, "https://example.com/");
        assert!(html.contains("Good page"));

        session.browser_open("https://example.com/missing");
        let missing = session.take_fetch_requests().remove(0);
        session.browser_fetch_result(missing.0, false, b"HTTP 502 Bad Gateway");
        assert_eq!(session.browser_phase, BrowserPhase::Error);
        let (url, html) = session.browser_document();
        assert_eq!(url, "https://example.com/missing");
        assert!(html.contains("Page did not load"), "{html}");
        assert!(html.contains("HTTP 502 Bad Gateway"), "{html}");
        assert!(html.contains("file:action/browser/retry"), "{html}");
        assert!(html.contains("file:action/browser/external"), "{html}");
        assert!(!html.contains("Good page"), "{html}");
        assert!(session
            .browser_log()
            .iter()
            .any(|line| line.contains("502")));
        let (_, monitor) = session.app_page(DesktopApp::Monitor);
        assert!(monitor.contains("Browser log"));
        assert!(monitor.contains("502"));
    }

    #[test]
    fn clicking_the_address_selects_all_and_typing_replaces_it() {
        let mut session = session();
        session.open(DesktopApp::Browser);
        let window = session.wm.focused().expect("browser window");
        let field = DesktopRenderer::browser_address_rect(window.rect);
        session.pointer_down(field.x + 10, field.y + 10);
        assert!(session.browser_focus);
        assert_eq!(
            session.browser_selection_range(),
            (0, "aurora://start".len())
        );
        for c in "example.com".chars() {
            session.key("", Some(c), false, false, false);
        }
        assert_eq!(session.browser_input, "example.com");
        session.key("Enter", None, false, false, false);
        assert_eq!(session.browser_url, "https://example.com");
        assert_eq!(session.browser_phase, BrowserPhase::Loading);
        assert!(!session.browser_focus);
    }

    #[test]
    fn ctrl_a_selects_all_and_escape_restores_the_last_url() {
        let mut session = session();
        session.open(DesktopApp::Browser);
        session.key("l", None, true, false, false);
        assert!(session.browser_focus);
        for c in "junk".chars() {
            session.key("", Some(c), false, false, false);
        }
        assert_eq!(session.browser_input, "junk");
        session.key("a", None, true, false, false);
        assert_eq!(session.browser_selection_range(), (0, 4));
        session.key("", Some('x'), false, false, false);
        assert_eq!(session.browser_input, "x");
        session.key("Escape", None, false, false, false);
        assert!(!session.browser_focus);
        assert_eq!(session.browser_input, "aurora://start");
    }

    #[test]
    fn invalid_and_empty_addresses_show_an_error_and_keep_the_text_selected() {
        let mut session = session();
        session.open(DesktopApp::Browser);
        session.key("l", None, true, false, false);
        session.key("Backspace", None, false, false, false);
        assert_eq!(session.browser_input, "");
        session.key("Enter", None, false, false, false);
        assert_eq!(session.browser_phase, BrowserPhase::Error);
        assert!(session.browser_focus);
        let (_, html) = session.browser_document();
        assert!(html.contains("Address invalid"), "{html}");
        assert!(html.contains("Page did not load"), "{html}");
        for c in "aurora://startexample.com".chars() {
            session.key("", Some(c), false, false, false);
        }
        session.key("Enter", None, false, false, false);
        assert_eq!(session.browser_url, "aurora://startexample.com");
        assert_eq!(session.browser_phase, BrowserPhase::Error);
        assert!(session.browser_focus);
        assert_eq!(
            session.browser_selection_range(),
            (0, "aurora://startexample.com".len())
        );
        let (_, html) = session.browser_document();
        assert!(html.contains("Address invalid"), "{html}");
        assert!(!html.contains("needs JavaScript"), "{html}");
    }

    #[test]
    fn home_end_delete_and_caret_movement_edit_the_address() {
        let mut session = session();
        session.open(DesktopApp::Browser);
        session.key("l", None, true, false, false);
        session.key("Home", None, false, false, false);
        session.key("Delete", None, false, false, false);
        assert_eq!(session.browser_input, "urora://start");
        session.key("End", None, false, false, false);
        session.key("Backspace", None, false, false, false);
        assert_eq!(session.browser_input, "urora://star");
        session.key("ArrowLeft", None, false, false, false);
        session.key("", Some('X'), false, false, false);
        assert_eq!(session.browser_input, "urora://staXr");
    }

    #[cfg(feature = "script")]
    #[test]
    fn a_fetched_page_runs_its_scripts_and_timers() {
        let mut session = session();
        session.browser_open("https://app.example.com/");
        let document = session.take_fetch_requests().remove(0);
        session.browser_fetch_result(
            document.0,
            true,
            br#"<html><body><ul id="list"></ul><p id="t">waiting</p><script>
              var ul = document.getElementById('list');
              for (var i = 1; i <= 2; i++) {
                var li = document.createElement('li');
                li.textContent = 'Item ' + i;
                ul.appendChild(li);
              }
              setTimeout(function () { document.getElementById('t').textContent = 'done'; }, 30);
            </script></body></html>"#,
        );
        let (_, html) = session.browser_document();
        assert!(html.contains("Item 1"), "{html}");
        assert!(html.contains("Item 2"), "{html}");
        session.set_time(500);
        let (_, html) = session.browser_document();
        assert!(html.contains("done"), "{html}");
    }

    #[test]
    fn the_open_action_is_queued_for_the_host() {
        let mut session = session();
        session.browser_open("https://www.youtube.com/");
        session.action("browser/external");
        assert_eq!(
            session.take_open_requests(),
            ["https://www.youtube.com/".to_string()]
        );
        assert!(session.take_open_requests().is_empty());
    }

    #[test]
    fn printable_settings_keys_arrive_as_characters() {
        let mut session = session();
        session.open(DesktopApp::Settings);
        assert!(session.key("", Some('2'), false, false, false));
        assert_eq!(session.os.theme.accent.name(), "cyan");
        let motion = session.os.theme.motion;
        assert!(session.key("", Some('m'), false, false, false));
        assert_ne!(session.os.theme.motion, motion);
        assert!(session.key("", Some('w'), false, false, false));
    }

    #[test]
    fn control_characters_do_not_enter_the_editor() {
        let mut session = session();
        session.open(DesktopApp::Editor);
        let before = session.editor.len();
        for ch in ['\u{1}', '\u{7}', '\u{1b}', '\u{7f}'] {
            session.key("", Some(ch), false, false, false);
        }
        assert_eq!(session.editor.len(), before);
        session.key("", Some('x'), false, false, false);
        assert_eq!(session.editor.len(), before + 1);
    }

    #[test]
    fn css_urls_are_extracted_for_fetching() {
        let css = "a{background:url('img/a.png')} b{background:url(\"/b.jpg\")} c{background:url(data:image/png;base64,AA)} #d{background:url(#f)";
        assert_eq!(css_urls(css), ["img/a.png", "/b.jpg"]);
        assert!(css_urls("a{background:url(\"unterminated").is_empty());
    }

    #[test]
    fn a_failed_image_does_not_leave_the_browser_loading() {
        let mut session = session();
        session.browser_open("https://example.com/");
        let document = session.take_fetch_requests().remove(0);
        session.browser_fetch_result(
            document.0,
            true,
            b"<html><body><h1>Page</h1><img src=\"missing.png\"></body></html>",
        );
        let image = session.take_fetch_requests().remove(0);
        assert_eq!(session.browser_phase, BrowserPhase::Loading);
        session.browser_fetch_result(image.0, false, b"HTTP 502 Bad Gateway");
        assert_eq!(session.browser_phase, BrowserPhase::Idle);
        assert!(session.browser_error_reason().is_none());
    }

    #[test]
    fn a_two_kilobyte_address_is_not_truncated_at_the_old_limit() {
        let mut session = session();
        session.open(DesktopApp::Browser);
        session.key("l", None, true, false, false);
        for _ in 0..session.browser_address().chars().count() {
            session.key("Backspace", None, false, false, false);
        }
        let url = format!("https://{}/", "a".repeat(2000));
        for c in url.chars() {
            session.key("", Some(c), false, false, false);
        }
        assert_eq!(session.browser_input.chars().count(), url.chars().count());
    }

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

    #[allow(dead_code)]
    fn find_link(session: &DesktopSession, needle: &str) -> Option<(i32, i32)> {
        let window = session.wm.focused()?;
        let content = content_rect(window.rect);
        let page = session.pages[app_slot(window.app)].as_ref()?;
        page.link_boxes()
            .into_iter()
            .find(|(href, _, _, _, _)| href.contains(needle))
            .map(|(_, x, y, w, h)| (content.x + x + w / 2, content.y + y + h / 2))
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
    fn files_click_and_arrow_keys_open_preview() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Files));
        let mut fb = Framebuffer::new(1024, 768);
        for _ in 0..30 {
            session.render(&mut fb);
        }
        let rect = session.wm.focused().unwrap().rect;
        let content = content_rect(rect);
        let (sidebar, _) = crate::native_apps::files_layout(content.width);
        let entries = session.os.vfs.list(&session.os.cwd).unwrap_or_default();
        let direct = crate::native_apps::files_hit(
            sidebar + 60,
            66 + 20,
            content.width,
            &entries,
            &session.os.cwd,
            0,
        );
        assert_eq!(
            direct.as_deref(),
            Some("open/home/user/notes.txt"),
            "row hit box matches the painted row"
        );
        session.pointer_down(content.x + sidebar + 60, content.y + 66 + 20);
        session.pointer_up();
        assert!(session.files_preview.is_some(), "row click opens preview");
        let first = session.files_preview.as_ref().map(|p| p.0.clone());
        session.key("ArrowDown", None, false, false, false);
        let second = session.files_preview.as_ref().map(|p| p.0.clone());
        assert!(second.is_some());
        assert_ne!(first, second, "arrow moves the preview selection");
        session.key("Backspace", None, false, false, false);
        assert!(session.files_preview.is_none());
    }

    #[test]
    fn files_list_scrolls_past_twelve_entries() {
        let mut session = session();
        for index in 0..17 {
            let path = format!("/home/user/item-{index:02}.txt");
            session.os.vfs.write(&path, b"x").expect("write file");
        }
        assert!(click_icon(&mut session, DesktopApp::Files));
        let mut fb = Framebuffer::new(1024, 768);
        for _ in 0..30 {
            session.render(&mut fb);
        }
        assert!(session.wheel(1000), "long file list must scroll");
        assert!(session.scroll > 0);
        let max = session.scroll;
        assert!(session.wheel(1000));
        assert_eq!(session.scroll, max, "scroll clamps at the list end");
        let rect = session.wm.focused().unwrap().rect;
        let content = content_rect(rect);
        let (sidebar, _) = crate::native_apps::files_layout(content.width);
        // The last row is reachable at max scroll and opens its preview.
        let last_y = 66 + 16 * 44 + 20 - session.scroll;
        session.pointer_down(content.x + sidebar + 60, content.y + last_y);
        session.pointer_up();
        assert!(session.files_preview.is_some());
    }

    #[test]
    fn settings_and_calculator_buttons_are_clickable() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Settings));
        let mut fb = Framebuffer::new(1200, 800);
        session.render(&mut fb);
        let content = content_rect(session.wm.focused().unwrap().rect);
        let pad = if content.width < 480 { 16 } else { 26 };
        let chip_w = ((content.width - pad * 2 - 30) / 4).max(38);
        let cyan_x = content.x + pad + 14 + (chip_w + 8) + chip_w / 2;
        let cyan_y = content.y + 96 + 22 + 26;
        session.pointer_down(cyan_x, cyan_y);
        assert_eq!(session.os.theme.accent, Accent::Cyan);

        session.key("k", None, true, false, false);
        type_text(&mut session, "calculator");
        session.key("Enter", None, false, false, false);
        session.render(&mut fb);
        let content = content_rect(session.wm.focused().unwrap().rect);
        let pad = if content.width < 360 { 14 } else { 22 };
        let gap = 8;
        let key_w = (content.width - pad * 2 - gap * 3) / 4;
        let grid_h = (content.height - 92 - 16).max(100);
        let key_h = (grid_h - gap * 4) / 5;
        let key = |row: i32, col: i32| -> (i32, i32) {
            (
                content.x + pad + col * (key_w + gap) + key_w / 2,
                content.y + 92 + row * (key_h + gap) + key_h / 2,
            )
        };
        let (x, y) = key(1, 0);
        session.pointer_down(x, y);
        session.render(&mut fb);
        let (x, y) = key(3, 3);
        session.pointer_down(x, y);
        session.render(&mut fb);
        let (x, y) = key(2, 1);
        session.pointer_down(x, y);
        session.key("Enter", None, false, false, false);
        assert_eq!(session.calc.value, 12);
    }

    #[test]
    fn launcher_arrow_keys_select_and_enter_opens_the_selection() {
        let mut session = session();
        let results = apps::launch_filter("e");
        assert!(results.len() >= 2, "need two matches for this test");
        session.key("k", None, true, false, false);
        type_text(&mut session, "e");
        session.key("ArrowDown", None, false, false, false);
        session.key("Enter", None, false, false, false);
        assert_eq!(session.wm.focused_app(), Some(results[1]));
    }

    #[test]
    fn double_clicking_a_titlebar_maximizes_the_window() {
        let mut session = session();
        assert!(click_icon(&mut session, DesktopApp::Terminal));
        let window = session.wm.focused().unwrap().rect;
        let title_x = window.x + window.width / 2;
        let title_y = window.y + 18;
        session.pointer_down(title_x, title_y);
        session.pointer_up();
        session.pointer_down(title_x, title_y);
        session.pointer_up();
        assert!(session.wm.focused().unwrap().maximized);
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
    fn ease_out_is_front_loaded_and_lands_exactly() {
        assert_eq!(DesktopRenderer::ease_out(0), 0);
        assert_eq!(DesktopRenderer::ease_out(100), 100);
        assert!(DesktopRenderer::ease_out(50) > 50);
        let early = DesktopRenderer::ease_out(20);
        let late = DesktopRenderer::ease_out(80);
        assert!(early < late && late < 100);
    }

    #[test]
    fn launcher_close_reverses_before_it_hides() {
        let mut session = session();
        session.set_time(1_000);
        session.set_launcher(true);
        session.set_time(1_170);
        let full = session.launcher_progress();
        assert_eq!(full, 100);
        session.set_launcher(false);
        session.set_time(1_180);
        assert!(!session.launcher_open());
        assert!(session.launcher_progress() < full);
        let mut fb = Framebuffer::new(1200, 800);
        session.render(&mut fb);
        session.set_time(1_360);
        session.render(&mut fb);
        assert!(!session.launcher);
        assert_eq!(session.launcher_progress(), 0);
    }

    #[test]
    fn close_and_minimise_leave_a_ghost_that_expires() {
        let mut session = session();
        session.set_time(2_000);
        session.open(DesktopApp::Editor);
        session.key("w", None, true, false, false);
        assert_eq!(session.ghosts.len(), 1);
        assert!(session.animating());
        session.open(DesktopApp::Files);
        session.key("m", None, true, false, false);
        assert_eq!(session.ghosts.len(), 2);
        let mut fb = Framebuffer::new(1200, 800);
        session.set_time(2_400);
        session.render(&mut fb);
        assert!(session.ghosts.is_empty());
    }

    #[test]
    fn toast_slides_holds_and_fades_only_with_motion() {
        let mut animated = session();
        animated.set_time(3_000);
        animated.open(DesktopApp::Editor);
        animated.key("s", None, true, false, false);
        let enter = animated.toast_view().expect("toast");
        assert!(enter.enter < 100 && enter.out == 0);
        animated.set_time(3_300);
        assert_eq!(animated.toast_view().expect("held toast").enter, 100);
        animated.set_time(3_200 + TOAST_HOLD_MS);
        assert!(animated.toast_view().expect("fading toast").out > 0);
        animated.set_time(3_200 + TOAST_HOLD_MS + TOAST_OUT_MS + 10);
        assert!(animated.toast_view().is_none());

        let mut calm = session();
        calm.os.theme.motion = false;
        calm.set_time(4_000);
        calm.open(DesktopApp::Editor);
        calm.key("s", None, true, false, false);
        assert!(calm.toast_view().is_none());
        calm.key("w", None, true, false, false);
        assert!(calm.ghosts.is_empty());
    }

    #[test]
    fn the_local_site_fetches_css_and_paints_its_bmp() {
        let mut session = session();
        session.set_time(10_000);
        session.open(DesktopApp::Browser);
        let mut fb = Framebuffer::new(1200, 800);
        session.render(&mut fb);
        session.browser_open("site/index.html");
        let first = session.take_fetch_requests();
        assert_eq!(first.len(), 1, "{:?}", first);
        session.browser_fetch_result(
            first[0].0,
            true,
            include_bytes!("../../../../docs/preview/site/index.html"),
        );
        session.set_time(10_100);
        session.render(&mut fb);
        let resources = session.take_fetch_requests();
        assert!(
            resources.iter().any(|(_, url)| url.ends_with("style.css")),
            "{:?}",
            resources
        );
        assert!(
            resources.iter().any(|(_, url)| url.ends_with("coast.bmp")),
            "{:?}",
            resources
        );
        for (id, url) in resources {
            if url.ends_with("style.css") {
                session.browser_fetch_result(
                    id,
                    true,
                    include_bytes!("../../../../docs/preview/site/style.css"),
                );
            } else if url.ends_with("coast.bmp") {
                session.browser_fetch_result(
                    id,
                    true,
                    include_bytes!("../../../../docs/preview/site/img/coast.bmp"),
                );
            }
        }
        session.set_time(10_300);
        session.render(&mut fb);
        let page = session.pages[app_slot(DesktopApp::Browser)]
            .as_ref()
            .expect("page");
        let image = page
            .layout()
            .items
            .iter()
            .find_map(|item| match item {
                crate::layout::Item::Image { x, y, w, h, .. } => Some((*x, *y, *w, *h)),
                _ => None,
            })
            .expect("image item");
        assert!(image.2 > 100 && image.3 > 100, "{:?}", image);
        let window = session.wm.focused().expect("browser window");
        let content = DesktopRenderer::browser_content_rect(window.rect);
        let pixel = fb.get(
            content.x + image.0 + image.2 / 2,
            content.y + image.1 - session.scroll + image.3 / 2,
        );
        assert_ne!(pixel, 0xF6F7F4, "the bitmap was not painted");
    }

    #[test]
    fn the_documents_app_embeds_the_manual_with_working_links() {
        let mut session = session();
        session.open(DesktopApp::Docs);
        let (_, index) = session.app_page(DesktopApp::Docs);
        assert!(index.contains("Read me") && index.contains("Browser"));
        session.action("doc/1");
        let (_, browser) = session.app_page(DesktopApp::Docs);
        assert!(browser.contains("Browser") && browser.contains("host_fetch"));
        session.action("doc/index");
        assert!(session.app_page(DesktopApp::Docs).1.contains("Read me"));
    }

    #[test]
    fn markdown_renders_headings_lists_and_tables() {
        let html = markdown_to_html("# Title\n\n- one\n- two\n\n| A | B |\n|---|---|\n| 1 | 2 |\n");
        assert!(html.contains("<h1>Title</h1>"));
        assert!(html.contains("<ul><li>one</li><li>two</li></ul>"));
        assert!(html
            .contains("<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>"));
        let link = markdown_to_html("See [Browser](docs/BROWSER.md).");
        assert!(link.contains("file:action/doc/1"), "{}", link);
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
