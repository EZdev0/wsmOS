//! Rust-only desktop composition for the bare-metal framebuffer.
//!
//! The compositor paints the wallpaper, the top bar, a stack of windows, the
//! window strip, the dock, and the launcher. Window rules live in `wm`; the app
//! names and descriptions live in `apps`; colours come from `theme`.
//!
//! Only the focused window carries live document pixels. Every other window
//! keeps its chrome and a labelled app card, so the compositor needs one page
//! surface at a time. The card says so; nothing pretends to be a screenshot.

use crate::apps;
use crate::browser::Page;
use crate::raster::Framebuffer;
use crate::theme::{Accent, Theme, Wallpaper};
use alloc::format;

const COLOR_WINDOW: u32 = 0x111a2b;
const COLOR_BORDER: u32 = 0x31405b;
const COLOR_TEXT: u32 = 0xe8efff;
const COLOR_MUTED: u32 = 0x9cadc9;
const COLOR_PINK: u32 = 0xff79bf;
const COLOR_GREEN: u32 = 0x71e6b1;
const COLOR_AMBER: u32 = 0xf1bd5b;
const COLOR_DIM: u32 = 0x6f7f9c;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> i32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopApp {
    Overview,
    Browser,
    Terminal,
    Files,
    Monitor,
    RenderLab,
}

impl DesktopApp {
    pub const DOCK: [DesktopApp; 6] = [
        DesktopApp::Overview,
        DesktopApp::Browser,
        DesktopApp::Terminal,
        DesktopApp::Files,
        DesktopApp::Monitor,
        DesktopApp::RenderLab,
    ];

    /// Map set-1 keyboard make-codes for the number row to desktop apps.
    pub const fn from_scancode(scancode: u8) -> Option<Self> {
        match scancode {
            0x02 => Some(Self::Overview),
            0x03 => Some(Self::Browser),
            0x04 => Some(Self::Terminal),
            0x05 => Some(Self::Files),
            0x06 => Some(Self::Monitor),
            0x07 => Some(Self::RenderLab),
            _ => None,
        }
    }

    /// Map the decoded digit character to a desktop app.
    pub const fn from_digit(digit: char) -> Option<Self> {
        match digit {
            '1' => Some(Self::Overview),
            '2' => Some(Self::Browser),
            '3' => Some(Self::Terminal),
            '4' => Some(Self::Files),
            '5' => Some(Self::Monitor),
            '6' => Some(Self::RenderLab),
            _ => None,
        }
    }

    /// Map an F1-F6 press to a desktop app.
    pub const fn from_function(number: u8) -> Option<Self> {
        match number {
            1 => Some(Self::Overview),
            2 => Some(Self::Browser),
            3 => Some(Self::Terminal),
            4 => Some(Self::Files),
            5 => Some(Self::Monitor),
            6 => Some(Self::RenderLab),
            _ => None,
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Overview => "SYSTEM OVERVIEW",
            Self::Browser => "HORIZON BROWSER",
            Self::Terminal => "SYSTEM TERMINAL",
            Self::Files => "FILE EXPLORER",
            Self::Monitor => "SYSTEM MONITOR",
            Self::RenderLab => "RENDER LAB",
        }
    }

    pub const fn address(self) -> &'static str {
        match self {
            Self::Overview => "aurora://overview",
            Self::Browser => "about:home",
            Self::Terminal => "aurora://terminal",
            Self::Files => "vfs://root/",
            Self::Monitor => "aurora://monitor",
            Self::RenderLab => "about:features",
        }
    }

    pub const fn dock_label(self) -> &'static str {
        match self {
            Self::Overview => "1 HOME",
            Self::Browser => "2 WEB",
            Self::Terminal => "3 CLI",
            Self::Files => "4 FILES",
            Self::Monitor => "5 SYS",
            Self::RenderLab => "6 LAB",
        }
    }

    fn accent(self, theme: Theme) -> u32 {
        match self {
            Self::Overview | Self::Monitor => theme.accent_rgb(),
            Self::Browser | Self::RenderLab => Accent::Violet.rgb(),
            Self::Terminal => Accent::Lime.rgb(),
            Self::Files => COLOR_PINK,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopStatus {
    pub uptime_seconds: u64,
    pub allocator_used_kib: u64,
    pub allocator_total_kib: u64,
    pub animation_frame: u64,
}

/// One window, ready for the compositor. `content` is `Some` only for the
/// focused window; the others paint an app card.
pub struct WindowView<'a> {
    pub id: u32,
    pub app: DesktopApp,
    pub rect: Rect,
    pub minimized: bool,
    pub maximized: bool,
    pub content: Option<&'a Page>,
    pub scroll: i32,
}

pub struct Session<'a> {
    /// Windows in paint order: bottom first, focused last.
    pub windows: &'a [WindowView<'a>],
    pub focused: Option<u32>,
    pub theme: Theme,
    pub launcher: Option<&'a [DesktopApp]>,
    pub launcher_query: &'a str,
    pub status: DesktopStatus,
}

pub struct DesktopRenderer;

impl DesktopRenderer {
    pub const TOPBAR_HEIGHT: i32 = 44;
    pub const WINDOW_TOP: i32 = 56;
    pub const TITLE_HEIGHT: i32 = 40;
    pub const ADDRESS_HEIGHT: i32 = 24;
    pub const STRIP_HEIGHT: i32 = 24;
    pub const STRIP_GAP: i32 = 6;
    pub const DOCK_HEIGHT: i32 = 54;
    pub const DOCK_GAP: i32 = 14;
    pub const BOTTOM_MARGIN: i32 = 14;

    /// Usable window area between the top bar and the window strip.
    pub fn window_bounds(width: i32, height: i32) -> Rect {
        let screen_width = width.max(1);
        let screen_height = height.max(1);
        let margin_x = 28.min((screen_width - 1).max(0) / 8);
        let window_y = Self::WINDOW_TOP.min((screen_height - 1).max(0));
        let reserved = Self::DOCK_HEIGHT
            + Self::DOCK_GAP
            + Self::BOTTOM_MARGIN
            + Self::STRIP_HEIGHT
            + Self::STRIP_GAP
            + 8;
        let window_height = (screen_height - window_y - reserved).max(1);
        Rect {
            x: margin_x,
            y: window_y,
            width: (screen_width - 2 * margin_x).max(1),
            height: window_height,
        }
    }

    /// Content area of the full-size window, shared by HTML apps and the tests.
    pub fn viewport(width: i32, height: i32) -> Rect {
        content_rect(Self::window_bounds(width, height))
    }

    pub fn render(target: &mut Framebuffer, session: Session) {
        target.reset_clip();
        // Start from a known pixel state. The backdrop covers the whole screen,
        // but a full clear also removes any pixels left by a clipped frame.
        target.clear(0x05070c);
        Self::paint_backdrop(target, session.theme, session.status.animation_frame);
        Self::paint_topbar(target, &session);
        for window in session.windows {
            if window.minimized {
                continue;
            }
            let focused = session.focused == Some(window.id);
            Self::paint_window(target, window, session.theme, focused);
        }
        Self::paint_strip(target, &session);
        Self::paint_dock(target, &session);
        if let Some(results) = session.launcher {
            Self::paint_launcher(target, session.theme, results, session.launcher_query);
        }
    }

    fn paint_backdrop(target: &mut Framebuffer, theme: Theme, frame: u64) {
        let height = target.height.max(1);
        for y in 0..height {
            let t = ((y as i64 * 255) / height as i64) as u8;
            target.fill_rect(
                0,
                y,
                target.width,
                1,
                mix(theme.wallpaper.top(), theme.wallpaper.bottom(), t),
            );
        }
        let motion = if theme.motion { frame } else { 0 };
        match theme.wallpaper {
            Wallpaper::Field => {
                paint_ribbon(
                    target,
                    motion,
                    height / 3,
                    height / 7,
                    height / 18,
                    Accent::Violet.rgb(),
                    0,
                    54,
                );
                paint_ribbon(
                    target,
                    motion,
                    height / 2,
                    height / 9,
                    height / 20,
                    Accent::Cyan.rgb(),
                    173,
                    48,
                );
                paint_ribbon(
                    target,
                    motion,
                    (height * 2) / 3,
                    height / 11,
                    height / 22,
                    COLOR_PINK,
                    347,
                    34,
                );
            }
            Wallpaper::Grid => {
                let accent = theme.accent_rgb();
                for x in (0..target.width).step_by(48) {
                    for y in 0..height {
                        blend_pixel(target, x, y, accent, 18);
                    }
                }
                for y in (0..height).step_by(48) {
                    for x in 0..target.width {
                        blend_pixel(target, x, y, accent, 18);
                    }
                }
                paint_ribbon(
                    target,
                    motion,
                    height / 4,
                    height / 14,
                    height / 26,
                    accent,
                    91,
                    26,
                );
            }
            Wallpaper::Noir => {
                paint_ribbon(
                    target,
                    motion,
                    height / 2,
                    height / 16,
                    height / 30,
                    COLOR_DIM,
                    211,
                    22,
                );
            }
        }
        for i in 0..24i32 {
            let x = (i * 137 + (motion as i32).wrapping_mul(3)) % target.width.max(1);
            let y = (i * 71 + 19) % height;
            blend_pixel(target, x, y, COLOR_TEXT, 38);
        }
    }

    fn paint_topbar(target: &mut Framebuffer, session: &Session) {
        let accent = session.theme.accent_rgb();
        target.fill_rect(0, 0, target.width, Self::TOPBAR_HEIGHT, 0x0b1220);
        target.fill_rect(0, Self::TOPBAR_HEIGHT - 1, target.width, 1, 0x2a3854);
        rounded_rect(target, 16, 13, 18, 18, 7, accent);
        rounded_rect(target, 20, 17, 10, 10, 5, 0x0b1220);
        target.draw_text(44, 15, "WSMOS / AURORA", COLOR_TEXT, 1, true, false);

        let focus = session
            .windows
            .iter()
            .find(|w| Some(w.id) == session.focused)
            .map(|w| apps::entry(w.app).name)
            .unwrap_or("Desktop");
        target.draw_text(192, 15, focus, COLOR_MUTED, 1, false, false);

        let total = session.status.allocator_total_kib.max(1);
        let used = session.status.allocator_used_kib.min(total);
        let percent = used.saturating_mul(100) / total;
        let minutes = session.status.uptime_seconds / 60;
        let seconds = session.status.uptime_seconds % 60;
        let right = format!(
            "{} WIN  |  ALLOC {}%  |  UP {:02}:{:02}",
            session.windows.len(),
            percent,
            minutes % 100,
            seconds
        );
        let text_width = right.len() as i32 * 8;
        target.draw_text(
            (target.width - text_width - 18).max(340),
            15,
            &right,
            accent,
            1,
            true,
            false,
        );

        let sweep_width = 90.min(target.width).max(1);
        let span = (target.width + sweep_width).max(1);
        let sweep_x = (session.status.animation_frame as i32)
            .wrapping_mul(7)
            .rem_euclid(span)
            - sweep_width;
        for offset in 0..sweep_width {
            let x = sweep_x + offset;
            let fade = (sweep_width - offset) * 70 / sweep_width;
            blend_pixel(target, x, Self::TOPBAR_HEIGHT - 3, accent, fade as u8);
        }
    }

    fn paint_window(target: &mut Framebuffer, window: &WindowView, theme: Theme, focused: bool) {
        let rect = window.rect;
        let accent = window.app.accent(theme);
        rounded_rect(
            target,
            rect.x + 5,
            rect.y + 7,
            rect.width,
            rect.height,
            13,
            0x050914,
        );
        rounded_rect(
            target,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            13,
            COLOR_WINDOW,
        );
        stroke_rect(
            target,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            if focused { accent } else { COLOR_BORDER },
        );

        // Title bar.
        rounded_rect(
            target,
            rect.x + 1,
            rect.y + 1,
            (rect.width - 2).max(1),
            Self::TITLE_HEIGHT,
            12,
            0x172139,
        );
        target.fill_rect(
            rect.x + 1,
            rect.y + 25,
            (rect.width - 2).max(1),
            Self::TITLE_HEIGHT - 24,
            0x172139,
        );
        rounded_rect(target, rect.x + 14, rect.y + 15, 10, 10, 4, accent);
        target.draw_text(
            rect.x + 32,
            rect.y + 15,
            window.app.title(),
            COLOR_TEXT,
            1,
            true,
            false,
        );
        let mode = if window.maximized { "MAX" } else { "FLOAT" };
        target.draw_text(
            (rect.x + 260).min(rect.x + rect.width - 200),
            rect.y + 15,
            mode,
            if focused { accent } else { COLOR_DIM },
            1,
            false,
            false,
        );
        target.draw_text(
            (rect.x + rect.width - 148).max(rect.x + 40),
            rect.y + 15,
            &format!("WIN {}", window.id),
            COLOR_MUTED,
            1,
            false,
            false,
        );

        let controls_x = (rect.x + rect.width - 86).max(rect.x + 4);
        let control_y = rect.y + 16;
        rounded_rect(target, controls_x, control_y, 10, 10, 5, COLOR_PINK);
        rounded_rect(target, controls_x + 17, control_y, 10, 10, 5, COLOR_AMBER);
        rounded_rect(target, controls_x + 34, control_y, 10, 10, 5, COLOR_GREEN);

        // Address row.
        let address_y = rect.y + Self::TITLE_HEIGHT;
        rounded_rect(
            target,
            rect.x + 14,
            address_y + 3,
            (rect.width - 28).max(1),
            Self::ADDRESS_HEIGHT,
            8,
            0x1a2438,
        );
        rounded_rect(target, rect.x + 24, address_y + 10, 9, 9, 4, accent);
        target.draw_text(
            rect.x + 42,
            address_y + 11,
            window.app.address(),
            0xc5d1e7,
            1,
            false,
            false,
        );
        target.draw_text(
            (rect.x + rect.width - 236).max(rect.x + 48),
            address_y + 11,
            "LOCAL / NO JAVASCRIPT",
            COLOR_MUTED,
            1,
            false,
            false,
        );

        let content = content_rect(rect);
        target.fill_rect(
            content.x - 1,
            content.y - 1,
            content.width + 2,
            content.height + 2,
            COLOR_BORDER,
        );
        match window.content {
            Some(page) => page.paint_clipped(
                target,
                window.scroll,
                content.x,
                content.y,
                content.width,
                content.height,
            ),
            None => paint_app_card(target, &content, window.app, accent),
        }
    }

    fn paint_strip(target: &mut Framebuffer, session: &Session) {
        let dock_y = (target.height - Self::DOCK_HEIGHT - Self::BOTTOM_MARGIN).max(0);
        let strip_y = (dock_y - Self::STRIP_HEIGHT - Self::STRIP_GAP).max(0);
        let accent = session.theme.accent_rgb();
        target.fill_rect(0, strip_y, target.width, Self::STRIP_HEIGHT, 0x0b1220);
        target.fill_rect(0, strip_y, target.width, 1, 0x24314b);
        let mut x = 16;
        if session.windows.is_empty() {
            target.draw_text(
                x,
                strip_y + 8,
                "NO WINDOWS  |  CTRL+K LAUNCHER",
                COLOR_DIM,
                1,
                false,
                false,
            );
            return;
        }
        for window in session.windows {
            let label = format!(
                "{}{}",
                apps::entry(window.app).short,
                if window.minimized { " [MIN]" } else { "" }
            );
            let width = label.len() as i32 * 8 + 22;
            if x + width > target.width - 260 {
                target.draw_text(x, strip_y + 8, "...", COLOR_DIM, 1, false, false);
                break;
            }
            let focused = session.focused == Some(window.id);
            if focused {
                rounded_rect(
                    target,
                    x,
                    strip_y + 3,
                    width,
                    Self::STRIP_HEIGHT - 6,
                    6,
                    0x1c2a44,
                );
                target.fill_rect(x, strip_y + 3, 3, Self::STRIP_HEIGHT - 6, accent);
            }
            target.draw_text(
                x + 10,
                strip_y + 8,
                &label,
                if window.minimized {
                    COLOR_DIM
                } else if focused {
                    COLOR_TEXT
                } else {
                    COLOR_MUTED
                },
                1,
                focused,
                false,
            );
            x += width + 6;
        }
        target.draw_text(
            (target.width - 268).max(x),
            strip_y + 8,
            "ALT+TAB CYCLE  |  CTRL+K LAUNCH",
            COLOR_DIM,
            1,
            false,
            false,
        );
    }

    fn paint_dock(target: &mut Framebuffer, session: &Session) {
        let dock_width = (target.width - 48).clamp(1, 600);
        let dock_x = (target.width - dock_width) / 2;
        let dock_y = (target.height - Self::DOCK_HEIGHT - Self::BOTTOM_MARGIN).max(0);
        rounded_rect(
            target,
            dock_x,
            dock_y,
            dock_width,
            Self::DOCK_HEIGHT,
            16,
            0x111a2b,
        );
        stroke_rect(
            target,
            dock_x,
            dock_y,
            dock_width,
            Self::DOCK_HEIGHT,
            0x3a4964,
        );

        let focused_app = session
            .windows
            .iter()
            .find(|w| Some(w.id) == session.focused)
            .map(|w| w.app);
        let count = DesktopApp::DOCK.len() as i32;
        let slot_width = dock_width / count.max(1);
        for (index, app) in DesktopApp::DOCK.iter().copied().enumerate() {
            let left = dock_x + index as i32 * slot_width;
            if Some(app) == focused_app {
                rounded_rect(
                    target,
                    left + 3,
                    dock_y + 5,
                    (slot_width - 6).max(1),
                    43,
                    10,
                    0x26334d,
                );
            }
            let icon_color = app.accent(session.theme);
            rounded_rect(target, left + 9, dock_y + 12, 14, 14, 5, icon_color);
            target.fill_rect(left + 13, dock_y + 16, 6, 6, 0x111a2b);
            target.draw_text(
                left + 28,
                dock_y + 16,
                app.dock_label(),
                COLOR_TEXT,
                1,
                Some(app) == focused_app,
                false,
            );
            if session.windows.iter().any(|w| w.app == app) {
                let running = session.windows.iter().filter(|w| w.app == app).count() as i32;
                target.fill_rect(left + 10, dock_y + 44, 6 + running * 4, 3, icon_color);
            }
        }
    }

    fn paint_launcher(target: &mut Framebuffer, theme: Theme, results: &[DesktopApp], query: &str) {
        // A solid backdrop for the panel, not a full-screen blend pass. The
        // panel is opaque, so the desktop stays readable around the edges and
        // the launcher costs one rectangle instead of a pixel loop.
        let width = 520.min((target.width - 32).max(200));
        let rows = results.len().max(1) as i32;
        let height = (96 + rows * 30 + 44).min((target.height - 32).max(120));
        let x = (target.width - width) / 2;
        let y = (target.height - height) / 2;
        rounded_rect(target, x + 6, y + 8, width, height, 18, 0x050914);
        rounded_rect(target, x, y, width, height, 18, 0x131c2b);
        stroke_rect(target, x, y, width, height, theme.accent_rgb());
        target.draw_text(
            x + 20,
            y + 18,
            "LAUNCHER",
            theme.accent_rgb(),
            2,
            true,
            false,
        );
        target.draw_text(
            x + width - 118,
            y + 22,
            "CTRL+K / ESC",
            COLOR_MUTED,
            1,
            false,
            false,
        );
        rounded_rect(target, x + 16, y + 52, width - 32, 28, 7, 0x0a1424);
        target.draw_text(x + 26, y + 62, ">", theme.accent_rgb(), 1, true, false);
        target.draw_text(x + 40, y + 62, query, COLOR_TEXT, 1, false, false);
        target.draw_text(
            x + 42 + query.len() as i32 * 8,
            y + 62,
            "_",
            theme.accent_rgb(),
            1,
            false,
            false,
        );

        let mut row_y = y + 92;
        if results.is_empty() {
            target.draw_text(
                x + 24,
                row_y + 8,
                "no matching application",
                COLOR_MUTED,
                1,
                false,
                false,
            );
        }
        for (index, app) in results.iter().copied().enumerate() {
            let entry = apps::entry(app);
            let selected = index == 0;
            if selected {
                rounded_rect(target, x + 14, row_y - 4, width - 28, 28, 7, 0x1f2c44);
            }
            let accent = app.accent(theme);
            rounded_rect(target, x + 24, row_y + 4, 12, 12, 4, accent);
            target.draw_text(
                x + 44,
                row_y + 6,
                &format!("{}  {}", apps::shortcut(app), entry.name),
                if selected { COLOR_TEXT } else { COLOR_MUTED },
                1,
                selected,
                false,
            );
            target.draw_text(
                (x + width - 120).max(x + 220),
                row_y + 6,
                entry.category,
                COLOR_DIM,
                1,
                false,
                false,
            );
            row_y += 30;
        }
        target.draw_text(
            x + 20,
            y + height - 24,
            "ENTER OPEN FIRST MATCH  |  TYPE TO FILTER  |  ESC CLOSE",
            COLOR_DIM,
            1,
            false,
            false,
        );
    }
}

pub fn content_rect(rect: Rect) -> Rect {
    let chrome_y = DesktopRenderer::TITLE_HEIGHT + DesktopRenderer::ADDRESS_HEIGHT + 4;
    let x = (rect.x + 14).min(rect.x + rect.width - 1).max(rect.x);
    let y = (rect.y + chrome_y)
        .min(rect.y + rect.height - 1)
        .max(rect.y);
    Rect {
        x,
        y,
        width: (rect.width - 28)
            .max(1)
            .min((rect.x + rect.width - x).max(1)),
        height: (rect.height - chrome_y - 10)
            .max(1)
            .min((rect.y + rect.height - y).max(1)),
    }
}

fn paint_app_card(target: &mut Framebuffer, content: &Rect, app: DesktopApp, accent: u32) {
    target.fill_rect(
        content.x,
        content.y,
        content.width,
        content.height,
        0x0d1626,
    );
    target.fill_rect(content.x, content.y, 4, content.height, accent);
    let entry = apps::entry(app);
    target.draw_text(
        content.x + 22,
        content.y + 20,
        entry.name,
        COLOR_TEXT,
        2,
        true,
        false,
    );
    target.draw_text(
        content.x + 22,
        content.y + 48,
        &entry.category.to_ascii_uppercase(),
        accent,
        1,
        true,
        false,
    );
    target.draw_text(
        content.x + 22,
        content.y + 74,
        entry.description,
        COLOR_MUTED,
        1,
        false,
        false,
    );
    target.draw_text(
        content.x + 22,
        content.y + 100,
        "BACKGROUND WINDOW - ALT+TAB TO FOCUS",
        COLOR_DIM,
        1,
        false,
        false,
    );
    if content.height > 160 {
        target.draw_text(
            content.x + 22,
            content.y + 126,
            &format!("{}  |  {}", app.address(), app.title()),
            COLOR_DIM,
            1,
            false,
            false,
        );
    }
}

#[allow(clippy::too_many_arguments)] // palette and geometry are deliberately explicit
fn paint_ribbon(
    target: &mut Framebuffer,
    frame: u64,
    base_y: i32,
    amplitude: i32,
    thickness: i32,
    color: u32,
    phase_offset: i32,
    strength: u8,
) {
    let width = target.width.max(1);
    let height = target.height.max(1);
    let period = width.saturating_mul(2).max(2);
    let half = (period / 2).max(1);
    let amplitude = amplitude.max(1);
    let thickness = thickness.max(1);
    let phase_shift = ((frame % period as u64) as i32).wrapping_mul(3);

    for x in 0..width {
        let phase = (x + phase_shift + phase_offset).rem_euclid(period);
        let triangle = if phase < half { phase } else { period - phase };
        let centered = triangle - half / 2;
        let center_y = base_y + centered.saturating_mul(amplitude) / half;
        for dy in -thickness..=thickness {
            let y = center_y + dy;
            if y < 0 || y >= height {
                continue;
            }
            let distance = dy.abs();
            let alpha = ((thickness - distance + 1) * strength as i32 / (thickness + 1)) as u8;
            blend_pixel(target, x, y, color, alpha);
        }
    }
}

fn blend_pixel(target: &mut Framebuffer, x: i32, y: i32, source: u32, alpha: u8) {
    let clip = target.clip();
    if x < clip[0] || y < clip[1] || x >= clip[2] || y >= clip[3] {
        return;
    }
    let index = (y * target.width + x) as usize;
    let destination = target.pixels[index];
    let alpha = alpha as u32;
    let inverse = 255 - alpha;
    let mut result = 0;
    for shift in [16, 8, 0] {
        let src = (source >> shift) & 0xff;
        let dst = (destination >> shift) & 0xff;
        result |= ((src * alpha + dst * inverse) / 255) << shift;
    }
    target.pixels[index] = result;
}

fn rounded_rect(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
    color: u32,
) {
    let width = width.max(0);
    let height = height.max(0);
    if width == 0 || height == 0 {
        return;
    }
    let radius = radius.max(0).min(width / 2).min(height / 2);
    for row in 0..height {
        let top_inset = (radius - row).max(0);
        let bottom_inset = (row - (height - radius - 1)).max(0);
        let inset = top_inset.max(bottom_inset).min(radius);
        target.fill_rect(x + inset, y + row, (width - 2 * inset).max(0), 1, color);
    }
}

fn stroke_rect(target: &mut Framebuffer, x: i32, y: i32, width: i32, height: i32, color: u32) {
    if width <= 0 || height <= 0 {
        return;
    }
    target.fill_rect(x, y, width, 1, color);
    target.fill_rect(x, y + height - 1, width, 1, color);
    target.fill_rect(x, y, 1, height, color);
    target.fill_rect(x + width - 1, y, 1, height, color);
}

fn mix(a: u32, b: u32, t: u8) -> u32 {
    let t = t as u32;
    let inv = 255 - t;
    let mut color = 0;
    for shift in [16, 8, 0] {
        let left = (a >> shift) & 0xff;
        let right = (b >> shift) & 0xff;
        color |= ((left * inv + right * t) / 255) << shift;
    }
    color
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status() -> DesktopStatus {
        DesktopStatus {
            uptime_seconds: 42,
            allocator_used_kib: 1_024,
            allocator_total_kib: 8_192,
            animation_frame: 3,
        }
    }

    fn one_window<'a>(page: &'a Page, bounds: Rect, scroll: i32) -> [WindowView<'a>; 1] {
        [WindowView {
            id: 1,
            app: DesktopApp::Browser,
            rect: bounds,
            minimized: false,
            maximized: true,
            content: Some(page),
            scroll,
        }]
    }

    #[test]
    fn viewport_stays_inside_normal_display() {
        let rect = DesktopRenderer::viewport(1024, 768);
        assert!(rect.x >= 0 && rect.y >= 0);
        assert!(rect.width > 700 && rect.height > 300);
        assert!(rect.x + rect.width <= 1024);
        assert!(rect.y + rect.height <= 768);
    }

    #[test]
    fn viewport_is_safe_for_tiny_displays() {
        let rect = DesktopRenderer::viewport(1, 1);
        assert!(rect.width >= 1 && rect.height >= 1);
        assert!(rect.x + rect.width <= 1 && rect.y + rect.height <= 1);
    }

    #[test]
    fn compositor_embeds_the_focused_document_at_the_viewport() {
        let mut target = Framebuffer::new(320, 240);
        let page = Page::new(
            "about:test",
            "<html><body style='background:#ff0000'><p>Hello</p></body></html>",
        );
        let mut page = page;
        let viewport = DesktopRenderer::viewport(320, 240);
        page.relayout(viewport.width);
        let bounds = DesktopRenderer::window_bounds(320, 240);
        let windows = one_window(&page, bounds, 0);
        DesktopRenderer::render(
            &mut target,
            Session {
                windows: &windows,
                focused: Some(1),
                theme: Theme::default(),
                launcher: None,
                launcher_query: "",
                status: status(),
            },
        );
        assert_eq!(target.get(viewport.x, viewport.y), 0xff0000);
        assert_ne!(target.get(0, 0), 0xff0000);
        assert_ne!(target.get(0, 100), 0);
    }

    #[test]
    fn clipped_page_never_paints_outside_its_rect() {
        let mut page = Page::new(
            "about:test",
            "<html><body style='background:#ffffff'><pre>alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima\nmike november oscar papa quebec romeo sierra tango uniform victor whiskey\n</pre><p>tail paragraph</p></body></html>",
        );
        page.relayout(300);
        let mut fb = Framebuffer::new(640, 480);
        fb.clear(0x123456);
        page.paint_clipped(&mut fb, 0, 100, 100, 300, 200);
        for x in 0..640 {
            assert_eq!(fb.get(x, 50), 0x123456, "leak above at x={x}");
            assert_eq!(fb.get(x, 350), 0x123456, "leak below at x={x}");
        }
        for y in 0..480 {
            assert_eq!(fb.get(50, y), 0x123456, "leak left at y={y}");
            assert_eq!(fb.get(450, y), 0x123456, "leak right at y={y}");
        }
        assert_eq!(fb.get(110, 110), 0xffffff);
    }

    #[test]
    fn backdrop_animation_changes_framebuffer() {
        let mut first = Framebuffer::new(128, 96);
        let mut second = Framebuffer::new(128, 96);
        DesktopRenderer::paint_backdrop(&mut first, Theme::default(), 0);
        DesktopRenderer::paint_backdrop(&mut second, Theme::default(), 37);
        assert_ne!(first.pixels, second.pixels);
    }

    #[test]
    fn static_motion_freezes_the_backdrop() {
        let mut first = Framebuffer::new(128, 96);
        let mut second = Framebuffer::new(128, 96);
        let theme = Theme {
            motion: false,
            ..Theme::default()
        };
        DesktopRenderer::paint_backdrop(&mut first, theme, 0);
        DesktopRenderer::paint_backdrop(&mut second, theme, 37);
        assert_eq!(first.pixels, second.pixels);
    }

    #[test]
    fn theme_changes_the_top_bar_colour() {
        let page = Page::new("about:test", "<html><body>hi</body></html>");
        let bounds = DesktopRenderer::window_bounds(320, 240);
        let windows = one_window(&page, bounds, 0);
        let mut lime = Framebuffer::new(320, 240);
        let mut cyan = Framebuffer::new(320, 240);
        let mut theme = Theme::default();
        DesktopRenderer::render(
            &mut lime,
            Session {
                windows: &windows,
                focused: Some(1),
                theme,
                launcher: None,
                launcher_query: "",
                status: status(),
            },
        );
        theme.accent = Accent::Cyan;
        DesktopRenderer::render(
            &mut cyan,
            Session {
                windows: &windows,
                focused: Some(1),
                theme,
                launcher: None,
                launcher_query: "",
                status: status(),
            },
        );
        assert_ne!(lime.pixels, cyan.pixels);
    }

    #[test]
    fn launcher_overlay_covers_part_of_the_screen() {
        let page = Page::new("about:test", "<html><body>hi</body></html>");
        let bounds = DesktopRenderer::window_bounds(640, 480);
        let windows = one_window(&page, bounds, 0);
        let mut closed = Framebuffer::new(640, 480);
        let mut open = Framebuffer::new(640, 480);
        let render = |target: &mut Framebuffer, launcher: Option<&[DesktopApp]>| {
            DesktopRenderer::render(
                target,
                Session {
                    windows: &windows,
                    focused: Some(1),
                    theme: Theme::default(),
                    launcher,
                    launcher_query: "term",
                    status: status(),
                },
            );
        };
        render(&mut closed, None);
        let results = apps::launch_filter("term");
        render(&mut open, Some(&results));
        assert_ne!(closed.pixels, open.pixels);
    }

    #[test]
    fn app_shortcuts_are_stable() {
        assert_eq!(DesktopApp::from_scancode(0x02), Some(DesktopApp::Overview));
        assert_eq!(DesktopApp::from_scancode(0x07), Some(DesktopApp::RenderLab));
        assert_eq!(DesktopApp::from_scancode(0x08), None);
        assert_eq!(DesktopApp::from_digit('3'), Some(DesktopApp::Terminal));
        assert_eq!(DesktopApp::from_digit('9'), None);
        assert_eq!(DesktopApp::from_function(6), Some(DesktopApp::RenderLab));
        assert_eq!(DesktopApp::from_function(7), None);
    }
}
