//! Rust-only desktop composition for the bare-metal framebuffer.
//!
//! The compositor paints a quiet green desktop, a glass top bar, desktop
//! icons, floating windows, a dock, the application launcher, and the boot
//! screen. Window rules live in `wm`, app metadata in `apps`, colours in
//! `theme`, and the shell text comes from the anti-aliased atlas in `ui_text`.
//!
//! Motion is a pure function of the host's millisecond clock, so a 120 Hz
//! display and a 60 Hz display show the same duration. The renderer itself
//! never reads a wall clock, which keeps QEMU frames and host frames equal.

use crate::apps;
use crate::browser::Page;
use crate::native_apps::{self, AppData};
use crate::raster::Framebuffer;
use crate::theme::{Theme, Wallpaper};
use crate::ui;
use crate::ui_text::{self, body, doc_small, head, small, title};
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

const COLOR_INK: u32 = 0x232a24;
const COLOR_INK_SOFT: u32 = 0x5e685e;
const COLOR_CREAM: u32 = 0xf6f7f4;
const COLOR_TEXT: u32 = 0xeef2e9;
const COLOR_MUTED: u32 = 0x9aa79c;
const COLOR_DIM: u32 = 0x6d7d71;
const COLOR_SHELL: u32 = 0x0d1410;
const COLOR_PANEL: u32 = 0x141c16;
const COLOR_GLASS: u32 = 0x111a14;
const COLOR_TRAFFIC_RED: u32 = 0xee756b;
const COLOR_TRAFFIC_AMBER: u32 = 0xe8bd52;
const COLOR_TRAFFIC_GREEN: u32 = 0x71bd68;

const COS: [i32; 64] = [
    1024, 1019, 1004, 980, 946, 903, 851, 792, 724, 650, 569, 483, 392, 297, 200, 100, 0, -100,
    -200, -297, -392, -483, -569, -650, -724, -792, -851, -903, -946, -980, -1004, -1019, -1024,
    -1019, -1004, -980, -946, -903, -851, -792, -724, -650, -569, -483, -392, -297, -200, -100, 0,
    100, 200, 297, 392, 483, 569, 650, 724, 792, 851, 903, 946, 980, 1004, 1019,
];
const SIN: [i32; 64] = [
    0, 100, 200, 297, 392, 483, 569, 650, 724, 792, 851, 903, 946, 980, 1004, 1019, 1024, 1019,
    1004, 980, 946, 903, 851, 792, 724, 650, 569, 483, 392, 297, 200, 100, 0, -100, -200, -297,
    -392, -483, -569, -650, -724, -792, -851, -903, -946, -980, -1004, -1019, -1024, -1019, -1004,
    -980, -946, -903, -851, -792, -724, -650, -569, -483, -392, -297, -200, -100,
];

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

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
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
    Editor,
    Settings,
    Calculator,
    Docs,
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

    /// Desktop icon grid. Every entry is a full app, not a shortcut to a
    /// different window; the browser and the kernel paint these same cells.
    pub const ICONS: [DesktopApp; 7] = [
        DesktopApp::Terminal,
        DesktopApp::Files,
        DesktopApp::Editor,
        DesktopApp::Settings,
        DesktopApp::Monitor,
        DesktopApp::Calculator,
        DesktopApp::Docs,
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
            Self::Overview => "System Overview",
            Self::Browser => "Horizon Browser",
            Self::Terminal => "Terminal",
            Self::Files => "Files",
            Self::Monitor => "System Monitor",
            Self::RenderLab => "Render Lab",
            Self::Editor => "Editor",
            Self::Settings => "Settings",
            Self::Calculator => "Calculator",
            Self::Docs => "Documents",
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
            Self::Editor => "vfs://home/user/notes.txt",
            Self::Settings => "aurora://settings",
            Self::Calculator => "aurora://calc",
            Self::Docs => "aurora://docs",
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
            Self::Editor => "7 EDIT",
            Self::Settings => "8 SET",
            Self::Calculator => "9 CALC",
            Self::Docs => "0 DOCS",
        }
    }

    fn accent(self, theme: Theme) -> u32 {
        let _ = self;
        theme.accent_rgb()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopStatus {
    pub uptime_seconds: u64,
    pub allocator_used_kib: u64,
    pub allocator_total_kib: u64,
    pub animation_frame: u64,
    pub vfs_entries: usize,
    pub process_count: usize,
}

/// Which surface the session shows. The boot screen slides up into the
/// desktop; a kernel session starts with `Desktop` and never boots twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellPhase {
    Boot,
    Entering,
    Desktop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shell {
    pub phase: ShellPhase,
    /// 0-100 slide of the boot screen out of view.
    pub enter: u8,
    /// 0-100 grow-in of the launcher panel.
    pub launcher_enter: u8,
    /// Hovered dock slot, if any.
    pub hover: Option<usize>,
    /// 0-100 lift and tooltip fade for the hovered dock slot.
    pub hover_progress: u8,
    /// Hovered launcher card, if any.
    pub menu_hover: Option<usize>,
    /// Keyboard-selected launcher result.
    pub menu_selected: usize,
    /// True when every subsystem is constructed. Set by the session, read by
    /// both input handling and the boot button so they cannot disagree.
    pub ready: bool,
    /// Milliseconds since the session started; drives the boot reveal.
    pub time_ms: u32,
}

impl Shell {
    pub const fn boot() -> Self {
        Shell {
            phase: ShellPhase::Boot,
            enter: 0,
            launcher_enter: 0,
            hover: None,
            hover_progress: 0,
            menu_hover: None,
            menu_selected: 0,
            ready: true,
            time_ms: 0,
        }
    }

    pub const fn desktop() -> Self {
        Shell {
            phase: ShellPhase::Desktop,
            enter: 100,
            launcher_enter: 100,
            hover: None,
            hover_progress: 100,
            menu_hover: None,
            menu_selected: 0,
            ready: true,
            time_ms: 0,
        }
    }
}

/// One window, ready for the compositor. `enter` is the opening animation
/// progress: 0 is a small, low window, 100 is its final rectangle.
pub struct WindowView<'a> {
    pub id: u32,
    pub app: DesktopApp,
    pub rect: Rect,
    pub minimized: bool,
    pub maximized: bool,
    pub content: Option<&'a Page>,
    pub scroll: i32,
    pub enter: u8,
    /// 0-100 focus-raise fade; the shadow grows with it.
    pub focus: u8,
}

/// A closing or minimising window card, already interpolated by the session.
pub struct GhostView<'a> {
    pub label: &'a str,
    pub rect: Rect,
    pub alpha: u8,
}

/// A toast sliding in from the right; `out` fades it away after the hold.
pub struct ToastView<'a> {
    pub text: &'a str,
    pub enter: u8,
    pub out: u8,
}

/// Browser state the compositor paints above the document. It never fetches
/// or scrolls anything; the session owns that state.
pub struct BrowserChrome<'a> {
    pub url: &'a str,
    pub phase: &'a str,
    pub error: &'a str,
    pub focus: bool,
    pub back: bool,
    pub forward: bool,
    pub loading: bool,
    pub progress: u8,
    pub caret: bool,
    /// Selected character range and caret position in the address field.
    pub selection_start: usize,
    pub selection_end: usize,
    pub caret_pos: usize,
}

pub struct Session<'a> {
    /// Windows in paint order: bottom first, focused last.
    pub windows: &'a [WindowView<'a>],
    pub focused: Option<u32>,
    pub theme: Theme,
    pub launcher: Option<&'a [DesktopApp]>,
    pub launcher_query: &'a str,
    pub status: DesktopStatus,
    /// Wall clock in `HH:MM`. The host supplies local time; the kernel passes
    /// `None`, because it has no RTC driver and shows uptime instead.
    pub clock: Option<&'a str>,
    pub browser: Option<BrowserChrome<'a>>,
    pub ghosts: &'a [GhostView<'a>],
    pub toast: Option<ToastView<'a>>,
    pub shell: Shell,
    /// Desktop frame captured before the launcher opened. When present, the
    /// compositor reuses it instead of painting the whole desktop again.
    pub backdrop: Option<&'a Framebuffer>,
    /// Native Rust app view data for the focused application.
    pub native: Option<AppData<'a>>,
}

pub struct DesktopRenderer;

impl DesktopRenderer {
    pub const TOPBAR_HEIGHT: i32 = 46;
    pub const WINDOW_TOP: i32 = 58;
    pub const TITLE_HEIGHT: i32 = 38;
    pub const BROWSER_BAR_HEIGHT: i32 = 44;
    pub const DOCK_HEIGHT: i32 = 66;

    /// Fixed browser toolbar between the title bar and the document.
    pub fn browser_bar_rect(rect: Rect) -> Rect {
        Rect::new(
            rect.x + 1,
            rect.y + Self::TITLE_HEIGHT,
            (rect.width - 2).max(1),
            Self::BROWSER_BAR_HEIGHT,
        )
    }

    pub fn browser_content_rect(rect: Rect) -> Rect {
        let bar = Self::browser_bar_rect(rect);
        Rect {
            x: rect.x + 1,
            y: bar.bottom(),
            width: (rect.width - 2).max(1),
            height: (rect.bottom() - bar.bottom()).max(1),
        }
    }

    fn browser_button(rect: Rect, offset: i32) -> Rect {
        let bar = Self::browser_bar_rect(rect);
        Rect::new(bar.x + 8 + offset, bar.y + 6, 32, 32)
    }

    pub fn browser_back_rect(rect: Rect) -> Rect {
        Self::browser_button(rect, 0)
    }

    pub fn browser_forward_rect(rect: Rect) -> Rect {
        Self::browser_button(rect, 36)
    }

    pub fn browser_reload_rect(rect: Rect) -> Rect {
        Self::browser_button(rect, 72)
    }

    /// Hand the current address to the host's real browser. This is window
    /// chrome, not a page notice: the document stays exactly as rendered.
    pub fn browser_external_rect(rect: Rect) -> Rect {
        let bar = Self::browser_bar_rect(rect);
        Rect::new(bar.right() - 90, bar.y + 6, 32, 32)
    }

    pub fn browser_go_rect(rect: Rect) -> Rect {
        let bar = Self::browser_bar_rect(rect);
        Rect::new(bar.right() - 54, bar.y + 6, 44, 32)
    }

    pub fn browser_address_rect(rect: Rect) -> Rect {
        let bar = Self::browser_bar_rect(rect);
        let left = bar.x + 118;
        let right = Self::browser_external_rect(rect).x - 6;
        Rect::new(left, bar.y + 6, (right - left).max(40), 32)
    }
    pub const DOCK_BOTTOM: i32 = 16;

    /// Usable window area between the top bar and the dock.
    pub fn window_bounds(width: i32, height: i32) -> Rect {
        let screen_width = width.max(1);
        let screen_height = height.max(1);
        let margin_x =
            (if screen_width < 620 { 10 } else { 24 }).min((screen_width - 1).max(0) / 2);
        let window_y = Self::WINDOW_TOP.min((screen_height - 1).max(0));
        let reserved = Self::DOCK_HEIGHT + Self::DOCK_BOTTOM + 12;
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

    /// Icon columns adapt to the screen: one tall column on a desktop, up to
    /// four on a short screen, so the grid never runs into the dock.
    pub fn icon_columns(width: i32, height: i32) -> i32 {
        let cell_height = 94;
        let available = (height - Self::TOPBAR_HEIGHT - 34 - Self::DOCK_HEIGHT - 34).max(94);
        let rows = (available / cell_height).max(1);
        ((DesktopApp::ICONS.len() as i32 + rows - 1) / rows)
            .clamp(1, 4)
            .min((width / 84).max(1))
    }

    /// One icon cell (tile plus label). Painting and hit-testing share it.
    pub fn icon_rect(index: usize, width: i32, height: i32) -> Rect {
        let columns = Self::icon_columns(width, height).max(1);
        let start_x = if width < 620 { 8 } else { 22 };
        let cell_width = if width < columns * 92 + start_x {
            ((width - start_x - 4) / columns).max(72)
        } else {
            92
        };
        let column = index as i32 % columns;
        let row = index as i32 / columns;
        Rect::new(
            start_x + column * cell_width,
            Self::TOPBAR_HEIGHT + 10 + row * 94,
            cell_width - 4,
            90,
        )
    }

    /// Window control hit areas. They are larger than the painted dots.
    pub fn close_rect(rect: Rect) -> Rect {
        Rect::new(rect.right() - 61, rect.y + 9, 18, 20)
    }

    pub fn minimize_rect(rect: Rect) -> Rect {
        Rect::new(rect.right() - 43, rect.y + 9, 18, 20)
    }

    pub fn maximize_rect(rect: Rect) -> Rect {
        Rect::new(rect.right() - 25, rect.y + 9, 18, 20)
    }

    pub fn title_rect(rect: Rect) -> Rect {
        Rect::new(
            rect.x + 4,
            rect.y + 2,
            (rect.width - 8).max(1),
            Self::TITLE_HEIGHT - 2,
        )
    }

    /// Bottom-right corner used for pointer resizing.
    pub fn grip_rect(rect: Rect) -> Rect {
        Rect::new(rect.x + rect.width - 22, rect.y + rect.height - 22, 22, 22)
    }

    /// Top-bar launcher button. It stays reachable after windows cover the
    /// icon grid, and it is the pointer equivalent of Ctrl+K.
    pub fn menu_rect() -> Rect {
        Rect::new(12, 9, 116, 28)
    }

    fn dock_width(width: i32) -> i32 {
        (width - 24).clamp(1, 520)
    }

    fn dock_rect(width: i32, height: i32) -> Rect {
        let dock_width = Self::dock_width(width);
        Rect::new(
            (width - dock_width) / 2,
            (height - Self::DOCK_HEIGHT - Self::DOCK_BOTTOM).max(0),
            dock_width,
            Self::DOCK_HEIGHT,
        )
    }

    /// Dock slot for one entry; mirrors `paint_dock`.
    pub fn dock_slot_rect(index: usize, width: i32, height: i32) -> Rect {
        let dock = Self::dock_rect(width, height);
        let slot = (dock.width / DesktopApp::DOCK.len() as i32).max(1);
        Rect::new(dock.x + index as i32 * slot, dock.y, slot, dock.height)
    }

    /// Launcher panel and rows; painting and pointer clicks share them.
    pub fn launcher_columns(width: i32) -> usize {
        if width < 620 {
            1
        } else {
            2
        }
    }

    pub fn launcher_card_height(width: i32) -> i32 {
        if Self::launcher_columns(width) == 1 {
            64
        } else {
            76
        }
    }

    pub fn launcher_rect(width: i32, height: i32, results: usize) -> Rect {
        let columns = Self::launcher_columns(width) as i32;
        let rows = ((results.max(1) as i32) + columns - 1) / columns;
        let panel_width = if columns == 1 {
            (width - 20).clamp(240, 560)
        } else {
            (width - 24).clamp(560, 860)
        };
        let card = Self::launcher_card_height(width);
        let gap = 8;
        let needed = 90 + rows * (card + gap) + 40;
        let panel_height = needed.min((height - 28).max(140));
        Rect::new(
            (width - panel_width) / 2,
            (height - panel_height) / 2,
            panel_width,
            panel_height,
        )
    }

    /// Card hit area. Painting and pointer hit-testing both call this.
    pub fn launcher_row_rect(index: usize, width: i32, height: i32, results: usize) -> Rect {
        let panel = Self::launcher_rect(width, height, results);
        let columns = Self::launcher_columns(width);
        let card = Self::launcher_card_height(width);
        let gap = 8;
        let padding = 18;
        let card_width = (panel.width - padding * 2 - gap * (columns as i32 - 1)) / columns as i32;
        let column = index % columns;
        let row = index / columns;
        let row_y = panel.y + 90 + row as i32 * (card + gap);
        let visible = row_y + card <= panel.y + panel.height - 40;
        if index >= results || !visible {
            return Rect::new(panel.x + padding, panel.y + 90, card_width, 0);
        }
        Rect::new(
            panel.x + padding + column as i32 * (card_width + gap),
            row_y,
            card_width,
            card,
        )
    }

    /// Quadratic ease-out for every short window and launcher motion.
    /// Integer maths keeps it identical in the kernel and the browser.
    pub fn ease_out(percent: u8) -> i32 {
        let t = percent.min(100) as i32;
        let inverse = 100 - t;
        100 - inverse * inverse / 100
    }

    /// The opening animation shrinks a window around its centre and lifts it
    /// into place. Pure integer geometry, so it is testable.
    pub fn window_motion_rect(rect: Rect, enter: u8) -> Rect {
        let progress = Self::ease_out(enter);
        if progress >= 100 {
            return rect;
        }
        let scale = 90 + progress / 10;
        let width = (rect.width * scale / 100).max(1);
        let height = (rect.height * scale / 100).max(1);
        Rect::new(
            rect.x + (rect.width - width) / 2,
            rect.y + (rect.height - height) / 2 + (100 - progress) * 16 / 100,
            width,
            height,
        )
    }

    pub fn render(target: &mut Framebuffer, session: Session) {
        target.reset_clip();
        if let Some(backdrop) = session.backdrop {
            // The launcher animation only moves the dim, blur, and panel over
            // a still desktop, so reuse that desktop instead of repainting it.
            target.copy_from(backdrop);
        } else {
            target.clear(0x060a07);
            Self::paint_backdrop(
                target,
                session.theme,
                session.status.animation_frame,
                session.launcher.is_none(),
            );
            Self::paint_icons(target, &session);
            for window in session.windows {
                if window.minimized {
                    continue;
                }
                let focused = session.focused == Some(window.id);
                let browser = if window.app == DesktopApp::Browser {
                    session.browser.as_ref()
                } else {
                    None
                };
                Self::paint_window(
                    target,
                    window,
                    session.theme,
                    focused,
                    browser,
                    session.native.as_ref(),
                );
            }
            Self::paint_topbar(target, &session);
            Self::paint_dock(target, &session);
            for ghost in session.ghosts {
                Self::paint_ghost(target, ghost);
            }
            if let Some(toast) = &session.toast {
                Self::paint_toast(target, toast, session.theme);
            }
        }
        if let Some(results) = session.launcher {
            Self::paint_launcher(target, &session, results);
        }
        if session.shell.phase != ShellPhase::Desktop {
            if session.shell.phase == ShellPhase::Entering {
                let veil = (100 - session.shell.enter.min(100) as i32) * 3 / 2;
                target.blend_rect(
                    0,
                    0,
                    target.width,
                    target.height,
                    0xf6f7f4,
                    veil.clamp(0, 150) as u8,
                );
            }
            Self::paint_boot(target, &session);
        }
    }

    // ------------------------------------------------------------- backdrop

    fn paint_backdrop(target: &mut Framebuffer, theme: Theme, frame: u64, detail: bool) {
        let height = target.height.max(1);
        // Four-row strips keep the same gradient at a quarter of the calls.
        let mut y = 0;
        while y < height {
            let t = ((y as i64 * 255) / height as i64) as u8;
            let rows = (height - y).min(4);
            target.fill_rect(
                0,
                y,
                target.width,
                rows,
                mix(theme.wallpaper.top(), theme.wallpaper.bottom(), t),
            );
            y += rows;
        }

        if !detail {
            return;
        }
        let accent = theme.accent_rgb();
        match theme.wallpaper {
            Wallpaper::Field => {
                // A soft accent glow behind the constellation, like a distant
                // light source. Concentric spans keep it cheap.
                let cx = target.width * 63 / 100;
                let cy = height * 38 / 100;
                for step in 0..8 {
                    let radius = 100 + step * 38;
                    Self::soft_disc(target, cx, cy, radius, accent, 2);
                }
                crate::ui::radial_glow_soft(target, cx, cy, 360, accent, 1);
                let drift = if theme.motion { (frame / 18) as i32 } else { 0 };
                let mut points = [(0i32, 0i32); 34];
                for (index, point) in points.iter_mut().enumerate() {
                    let index = index as i32;
                    let x = (hash(index as u32 * 73 + 11) % target.width.max(1) as u32) as i32;
                    let base_y = (hash(index as u32 * 131 + 7) % height as u32) as i32;
                    let y = (base_y + drift * (1 + index % 3)) % (height + 60) - 30;
                    let x = (x + drift * (index % 2)) % target.width.max(1);
                    *point = (x, y);
                }
                // Faint connective lines between nearby points give the field
                // its constellation depth without a full graph cost.
                for (index, (x, y)) in points.iter().enumerate() {
                    if index % 2 == 0 {
                        let (nx, ny) = points[(index + 5) % points.len()];
                        if (nx - x).abs() + (ny - y).abs() < 260 {
                            crate::ui::line(target, *x, *y, nx, ny, accent, 10);
                        }
                    }
                }
                for (index, (x, y)) in points.iter().enumerate() {
                    let depth = if theme.motion {
                        60 + (index as i32 % 5) * 16
                    } else {
                        70
                    };
                    let size = if index % 7 == 0 { 3 } else { 2 };
                    target.blend_rect(*x, *y, size, size, accent, depth.min(150) as u8);
                    if index % 7 == 0 {
                        target.blend_rect(*x - 1, *y - 1, size + 2, size + 2, accent, 30);
                    }
                }
            }
            Wallpaper::Grid => {
                let step = 48;
                let offset = if theme.motion {
                    (frame / 6 % step as u64) as i32
                } else {
                    0
                };
                let mut x = offset - step;
                while x < target.width {
                    target.blend_rect(x, 0, 1, height, 0xbfd4bd, 13);
                    x += step;
                }
                let mut y = offset - step;
                while y < height {
                    target.blend_rect(0, y, target.width, 1, 0xbfd4bd, 13);
                    y += step;
                }
            }
            Wallpaper::Noir => {
                // One dim light and a horizon; no accent glow, so the chrome
                // and the wallpaper do not compete.
                Self::soft_disc(
                    target,
                    target.width * 28 / 100,
                    height * 40 / 100,
                    190,
                    0xaebbb0,
                    3,
                );
                let horizon = height * 68 / 100;
                target.blend_rect(0, horizon, target.width, 1, 0xffffff, 18);
                for index in 0..20i32 {
                    let x = (hash(index as u32 * 73 + 11) % target.width.max(1) as u32) as i32;
                    let y = (hash(index as u32 * 131 + 7) % horizon.max(1) as u32) as i32;
                    target.blend_rect(x, y, 1, 1, 0xffffff, 26);
                }
            }
        }

        if target.width > 760 {
            // A proportional sans wordmark: the raster face stays inside the
            // Terminal only.
            ui_text::draw(
                target,
                ui_text::display(),
                30,
                target.height - 42,
                "AURORA",
                0xdfe9d8,
                if theme.wallpaper == Wallpaper::Noir {
                    6
                } else {
                    9
                },
            );
        }
    }

    fn soft_disc(target: &mut Framebuffer, cx: i32, cy: i32, radius: i32, color: u32, alpha: u8) {
        let radius = radius.max(1);
        // The glow is very low alpha; four-row spans are visually identical
        // and keep the wallpaper well inside one frame budget.
        let mut row = -radius;
        while row <= radius {
            let remaining = radius * radius - row * row;
            let span = isqrt(remaining as u32) as i32;
            target.blend_rect(cx - span, cy + row, span * 2, 1, color, alpha);
            row += 1;
        }
    }

    // ----------------------------------------------------------------- icons

    fn paint_icons(target: &mut Framebuffer, session: &Session) {
        // Narrow screens use the dock launcher; desktop tiles would sit under
        // the compact window and add noise at phone width.
        if target.width < 640 {
            return;
        }
        for (index, app) in DesktopApp::ICONS.iter().copied().enumerate() {
            let cell = Self::icon_rect(index, target.width, target.height);
            if cell.bottom() > target.height - Self::DOCK_HEIGHT - Self::DOCK_BOTTOM - 8 {
                break;
            }
            let accent = app.accent(session.theme);
            let tile_size = if cell.width < 70 { 44 } else { 52 };
            let tile_x = cell.x + (cell.width - tile_size) / 2;
            let tile_y = cell.y + 4;
            fill_round(
                target, tile_x, tile_y, tile_size, tile_size, 15, 0x0a110c, 70,
            );
            fill_round(
                target, tile_x, tile_y, tile_size, tile_size, 15, 0xffffff, 17,
            );
            stroke_round(
                target, tile_x, tile_y, tile_size, tile_size, 15, 0xffffff, 38,
            );
            ui::icon(
                target,
                native_apps::app_icon(app),
                tile_x + (tile_size - 24) / 2,
                tile_y + (tile_size - 24) / 2,
                24,
                accent,
                255,
            );
            let label = apps::entry(app).short;
            let label_y = tile_y + tile_size + 20;
            ui_text::draw_centered(
                target,
                body(),
                cell.x,
                cell.width,
                label_y,
                label,
                0xffffff,
                240,
            );
        }
    }

    // -------------------------------------------------------------- top bar

    fn paint_topbar(target: &mut Framebuffer, session: &Session) {
        let width = target.width;
        let height = Self::TOPBAR_HEIGHT;
        target.blend_rect(0, 0, width, height, COLOR_SHELL, 236);
        target.blend_rect(0, height - 1, width, 1, 0xffffff, 20);

        let menu = Self::menu_rect();
        fill_round(
            target,
            menu.x,
            menu.y,
            menu.width,
            menu.height,
            9,
            0xffffff,
            14,
        );
        let accent = session.theme.accent_rgb();
        ui::icon(
            target,
            ui::Icon::Grid,
            menu.x + 7,
            menu.y + 6,
            15,
            accent,
            255,
        );
        ui_text::draw(
            target,
            title(),
            menu.x + 36,
            menu.y + 19,
            "Aurora",
            COLOR_TEXT,
            255,
        );

        let focus = session
            .windows
            .iter()
            .find(|w| Some(w.id) == session.focused)
            .map(|w| w.app.title())
            .unwrap_or("Desktop");
        if width >= 560 {
            ui_text::draw(
                target,
                body(),
                menu.right() + 26,
                menu.y + 19,
                focus,
                COLOR_MUTED,
                210,
            );
        }

        let mut right = width - 18;
        if let Some(clock) = session.clock {
            let clock_width = ui_text::width(body(), clock);
            ui_text::draw(
                target,
                body(),
                right - clock_width,
                20,
                clock,
                COLOR_TEXT,
                235,
            );
            right -= clock_width + 20;
        }
        if width >= 720 {
            let vfs = format!("VFS {}", session.status.vfs_entries);
            let vfs_width = ui_text::width(small(), &vfs);
            ui_text::draw(
                target,
                small(),
                right - vfs_width,
                19,
                &vfs,
                COLOR_MUTED,
                220,
            );
            right -= vfs_width + 22;
            let core = "CORE";
            let core_width = ui_text::width(small(), core);
            ui_text::draw(
                target,
                small(),
                right - core_width,
                19,
                core,
                COLOR_MUTED,
                220,
            );
            target.blend_rect(right - core_width - 12, 20, 5, 5, accent, 255);
        }
    }

    // ---------------------------------------------------------------- dock

    fn paint_dock(target: &mut Framebuffer, session: &Session) {
        let dock = Self::dock_rect(target.width, target.height);
        fill_round(
            target,
            dock.x,
            dock.y + 10,
            dock.width,
            dock.height,
            20,
            0x000000,
            90,
        );
        fill_round(
            target,
            dock.x,
            dock.y,
            dock.width,
            dock.height,
            20,
            COLOR_GLASS,
            232,
        );
        stroke_round(
            target,
            dock.x,
            dock.y,
            dock.width,
            dock.height,
            20,
            0xffffff,
            30,
        );
        target.blend_rect(dock.x + 18, dock.y + 1, dock.width - 36, 1, 0xffffff, 26);

        let focused_app = session
            .windows
            .iter()
            .find(|w| Some(w.id) == session.focused)
            .map(|w| w.app);
        let slots = DesktopApp::DOCK.len() as i32;
        let slot_width = dock.width / slots.max(1);
        for (index, app) in DesktopApp::DOCK.iter().copied().enumerate() {
            let slot_x = dock.x + index as i32 * slot_width;
            let running = session.windows.iter().any(|w| w.app == app);
            let active = focused_app == Some(app);
            let hovered = session.shell.hover == Some(index);
            let lift = if hovered {
                5 * session.shell.hover_progress.min(100) as i32 / 100
            } else {
                0
            };
            let pulse = 190 + (session.shell.time_ms / 8 % 56) as u8;
            let tile = if slot_width < 74 { 40 } else { 42 };
            let tile_x = slot_x + (slot_width - tile) / 2;
            let tile_y = dock.y + 8 - lift;
            let accent = app.accent(session.theme);
            if hovered {
                fill_round(
                    target,
                    slot_x + (slot_width - tile) / 2 - 4,
                    tile_y - 4,
                    tile + 8,
                    tile + 8,
                    14,
                    0xffffff,
                    12,
                );
            }
            fill_round(
                target,
                tile_x,
                tile_y,
                tile,
                tile,
                12,
                0xffffff,
                if active { 24 } else { 12 },
            );
            stroke_round(
                target,
                tile_x,
                tile_y,
                tile,
                tile,
                12,
                if active { accent } else { 0xffffff },
                if active { 120 } else { 22 },
            );
            ui::icon(
                target,
                native_apps::app_icon(app),
                tile_x + 10,
                tile_y + 10,
                22,
                accent,
                255,
            );
            if running {
                let dot = 4;
                target.blend_rect(
                    slot_x + (slot_width - dot) / 2,
                    dock.y + dock.height - 11,
                    dot,
                    dot,
                    accent,
                    pulse,
                );
            }
            if hovered && session.launcher.is_none() {
                let label = apps::entry(app).short;
                let label_width = ui_text::width(small(), label);
                let pill_width = label_width + 18;
                let pill_x = slot_x + (slot_width - pill_width) / 2;
                let pill_y = dock.y - 30;
                fill_round(target, pill_x, pill_y, pill_width, 22, 7, 0x08100b, 242);
                stroke_round(target, pill_x, pill_y, pill_width, 22, 7, 0xffffff, 24);
                ui_text::draw(
                    target,
                    small(),
                    pill_x + 9,
                    pill_y + 15,
                    label,
                    0xffffff,
                    (220 * session.shell.hover_progress.min(100) as u32 / 100) as u8,
                );
            }
        }
    }

    // -------------------------------------------------------------- windows

    fn paint_window(
        target: &mut Framebuffer,
        window: &WindowView,
        theme: Theme,
        focused: bool,
        browser: Option<&BrowserChrome>,
        native: Option<&AppData>,
    ) {
        let rect = Self::window_motion_rect(window.rect, window.enter);
        let accent = window.app.accent(theme);
        if rect.width < 10 || rect.height < 10 {
            return;
        }
        let radius = 18;
        let bar = Self::TITLE_HEIGHT;
        // The glass samples what is actually behind the frame, before the
        // window body covers it. That keeps lower windows in the blur.
        let blurred = target.blurred_rect(rect.x, rect.y, rect.width, bar, 4);
        // Keep the desktop that shows through the rounded bottom corners.
        let corner_left = target.copy_rect(rect.x, rect.bottom() - radius, radius, radius);
        let corner_right = target.copy_rect(
            rect.right() - radius,
            rect.bottom() - radius,
            radius,
            radius,
        );

        // Wide soft shadow: three low-alpha layers blend into one falloff.
        // Focus raise grows the shadow over 160 ms instead of snapping it.
        let raise = if focused {
            window.focus.min(100) as i32
        } else {
            0
        };
        for (offset, alpha, grow) in [(18, 22, 4), (10, 38, 2), (3, 62, 0)] {
            // The window body covers the middle of each shadow layer. Paint
            // only the visible left, right and bottom bands; this is the same
            // soft falloff for a small fraction of the blends.
            let alpha = (alpha + alpha * raise / 180) as u8;
            let left = rect.x - grow;
            let top = rect.y + offset - raise / 50;
            let width = rect.width + grow * 2;
            let height = rect.height + grow + raise / 50;
            target.blend_rect(left, top, grow, height, 0x000000, alpha);
            target.blend_rect(rect.right(), top, grow, height, 0x000000, alpha);
            target.blend_rect(
                left,
                rect.bottom(),
                width,
                (offset + grow - raise / 50).max(1),
                0x000000,
                alpha,
            );
        }
        fill_round(
            target,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            radius,
            COLOR_CREAM,
            255,
        );

        // Build the frosted title bar from the blurred backdrop and a dark
        // green glass tint. Every corner keeps the 18 px radius.
        Self::blit_glass(target, &blurred, rect, bar, radius);
        fill_round(
            target, rect.x, rect.y, rect.width, bar, radius, 0x1b241e, 190,
        );
        target.blend_rect(rect.x, rect.y + bar - 1, rect.width, 1, 0xffffff, 18);

        // App icon, name, and category on the left.
        ui::icon(
            target,
            native_apps::app_icon(window.app),
            rect.x + 11,
            rect.y + 12,
            16,
            accent,
            255,
        );
        let title_text = window.app.title();
        let name_x = rect.x + 32;
        let name_alpha = 245;
        let name_width = ui_text::width(body(), title_text);
        let subtitle = apps::entry(window.app).category.to_ascii_uppercase();
        let available = rect.width - 100;
        if name_width < available {
            ui_text::draw(
                target,
                body(),
                name_x,
                rect.y + 23,
                title_text,
                0xffffff,
                name_alpha,
            );
            let sub_x = name_x + name_width + 10;
            if rect.width >= 280 && sub_x + ui_text::width(small(), &subtitle) < rect.right() - 76 {
                ui_text::draw_tracked(
                    target,
                    small(),
                    sub_x,
                    rect.y + 22,
                    &subtitle,
                    0xffffff,
                    90,
                    1,
                );
            }
        }

        // Traffic lights on the right: close, minimise, maximize.
        let dot_y = rect.y + 19;
        for (offset, color) in [
            (52, COLOR_TRAFFIC_RED),
            (34, COLOR_TRAFFIC_AMBER),
            (16, COLOR_TRAFFIC_GREEN),
        ] {
            let x = rect.right() - offset;
            fill_circle(target, x, dot_y, 6, color, 225);
            fill_circle(target, x, dot_y, 5, color, 255);
            fill_circle(target, x, dot_y, 6, 0x000000, 22);
        }

        let content = if window.app == DesktopApp::Browser && browser.is_some() {
            if let Some(chrome) = browser {
                Self::paint_browser_bar(target, rect, chrome, theme, focused);
            }
            Self::browser_content_rect(rect)
        } else {
            content_rect(rect)
        };
        target.fill_rect(
            content.x,
            content.y,
            content.width,
            content.height,
            COLOR_CREAM,
        );
        if window.app == DesktopApp::Browser {
            let native_view = native.map(|data| AppData {
                app: DesktopApp::Browser,
                rect: content,
                focused,
                scroll: window.scroll,
                pointer: if data.app == DesktopApp::Browser {
                    data.pointer
                } else {
                    None
                },
                ..*data
            });
            if let Some(view) = native_view.filter(|view| view.browser_mode != 0) {
                // Start, loading, and error surfaces are native Rust graphics.
                native_apps::paint(target, &view);
            } else if let Some(page) = window.content {
                page.paint_clipped(
                    target,
                    window.scroll,
                    content.x,
                    content.y,
                    content.width,
                    content.height,
                );
            } else {
                paint_app_card(target, &content, window.app, accent);
            }
        } else if let Some(data) = native {
            // Every native app paints its own Rust surface whether focused or
            // not; only focus ring, shadow, and pointer hover differ.
            let view = AppData {
                app: window.app,
                rect: content,
                focused,
                scroll: window.scroll,
                pointer: if data.app == window.app && focused {
                    data.pointer
                } else {
                    None
                },
                browser_mode: 0,
                ..*data
            };
            native_apps::paint(target, &view);
        } else if let Some(page) = window.content {
            // Kernel and fallback hosts pass a focus-local page instead of
            // live native data; keep their document view interactive.
            page.paint_clipped(
                target,
                window.scroll,
                content.x,
                content.y,
                content.width,
                content.height,
            );
        } else {
            // Unfocused native windows without a live view use the same
            // vector card language instead of the legacy HTML page.
            paint_app_card(target, &content, window.app, accent);
        }
        // The page fill is rectangular; mask the two bottom corners back to
        // the desktop so the 18 px frame radius stays visible.
        Self::restore_corner(
            target,
            &corner_left,
            rect.x,
            rect.bottom() - radius,
            radius,
            true,
        );
        Self::restore_corner(
            target,
            &corner_right,
            rect.right() - radius,
            rect.bottom() - radius,
            radius,
            false,
        );

        // One-pixel light border around the translucent frame.
        stroke_round(
            target,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            radius,
            0xffffff,
            if focused { 64 } else { 40 },
        );

        // Resize grip: three rising strokes in the lower-right corner.
        for step in 0..3 {
            let y = content.bottom() - 7 - step * 4;
            let x = content.right() - 7 - step * 4;
            target.blend_rect(x, y, 3, 1, accent, if focused { 190 } else { 90 });
            target.blend_rect(x + 2, y, 1, 3, accent, if focused { 190 } else { 90 });
        }
    }

    fn paint_browser_bar(
        target: &mut Framebuffer,
        rect: Rect,
        chrome: &BrowserChrome,
        theme: Theme,
        focused: bool,
    ) {
        let bar = Self::browser_bar_rect(rect);
        let accent = theme.accent_rgb();
        target.fill_rect(bar.x, bar.y, bar.width, bar.height, COLOR_CREAM);
        target.blend_rect(bar.x, bar.bottom() - 1, bar.width, 1, 0x1b241e, 20);

        let buttons = [
            (Self::browser_back_rect(rect), ui::Icon::Back, chrome.back),
            (
                Self::browser_forward_rect(rect),
                ui::Icon::Forward,
                chrome.forward,
            ),
            (Self::browser_reload_rect(rect), ui::Icon::Reload, true),
        ];
        for (button, icon, enabled) in buttons {
            fill_round(
                target,
                button.x,
                button.y,
                button.width,
                button.height,
                9,
                0xffffff,
                255,
            );
            stroke_round(
                target,
                button.x,
                button.y,
                button.width,
                button.height,
                9,
                0xd7dccf,
                220,
            );
            ui::icon(
                target,
                icon,
                button.x + 8,
                button.y + 8,
                16,
                if enabled { COLOR_INK } else { 0xa9afa6 },
                if enabled { 235 } else { 140 },
            );
        }

        let external = Self::browser_external_rect(rect);
        fill_round(
            target,
            external.x,
            external.y,
            external.width,
            external.height,
            9,
            0xffffff,
            255,
        );
        stroke_round(
            target,
            external.x,
            external.y,
            external.width,
            external.height,
            9,
            0xd7dccf,
            220,
        );
        ui::icon(
            target,
            ui::Icon::External,
            external.x + 8,
            external.y + 8,
            16,
            COLOR_INK,
            225,
        );

        let field = Self::browser_address_rect(rect);
        fill_round(
            target,
            field.x,
            field.y,
            field.width,
            field.height,
            15,
            0xffffff,
            255,
        );
        let border = if chrome.phase == "error" {
            0x9b4b3f
        } else if chrome.focus {
            accent
        } else {
            0xd7dccf
        };
        stroke_round(
            target,
            field.x,
            field.y,
            field.width,
            field.height,
            15,
            border,
            if chrome.focus { 230 } else { 255 },
        );
        if chrome.focus {
            stroke_round(
                target,
                field.x - 1,
                field.y - 1,
                field.width + 2,
                field.height + 2,
                16,
                accent,
                70,
            );
        }
        let secure = chrome.url.starts_with("https://");
        ui::icon(
            target,
            if secure {
                ui::Icon::Lock
            } else {
                ui::Icon::Globe
            },
            field.x + 10,
            field.y + 9,
            14,
            if secure { 0x2f6b4f } else { COLOR_DIM },
            235,
        );
        let placeholder = chrome.url.is_empty();
        let text = if placeholder {
            "Enter an address..."
        } else {
            chrome.url
        };
        let text_x = field.x + 30;
        let text_w = (field.width - 38).max(20);
        let _ = field.height;
        let clipped = clip_face(doc_small(), text, text_w);
        if chrome.focus && chrome.selection_end > chrome.selection_start && !placeholder {
            let chars: Vec<char> = clipped.chars().collect();
            let start = chrome.selection_start.min(chars.len());
            let end = chrome.selection_end.min(chars.len());
            if end > start {
                let prefix: String = chars[..start].iter().collect();
                let middle: String = chars[start..end].iter().collect();
                let x = text_x + ui_text::width(doc_small(), &prefix);
                let width = ui_text::width(doc_small(), &middle).max(1);
                target.fill_rect(x, field.y + 7, width.min(text_w), 16, 0xbfe0f4);
            }
        }
        ui_text::draw(
            target,
            doc_small(),
            text_x,
            field.y + 21,
            &clipped,
            if placeholder { COLOR_DIM } else { COLOR_INK },
            255,
        );
        if chrome.caret && chrome.focus {
            let chars: Vec<char> = clipped.chars().collect();
            let upto: String = chars[..chrome.caret_pos.min(chars.len())].iter().collect();
            let caret_x = text_x + ui_text::width(doc_small(), &upto);
            target.fill_rect(caret_x, field.y + 9, 1, 14, accent);
        }

        let go = Self::browser_go_rect(rect);
        fill_round(target, go.x, go.y, go.width, go.height, 10, accent, 255);
        ui_text::draw_centered(
            target,
            body(),
            go.x,
            go.width,
            go.y + 21,
            "Go",
            COLOR_INK,
            255,
        );

        if chrome.loading {
            let progress = chrome.progress.min(100) as i32;
            let width = (field.width * progress / 100).max(2);
            target.fill_rect(
                field.x + 12,
                field.bottom() - 2,
                width.min(field.width - 24),
                2,
                accent,
            );
        }
        if focused {
            target.blend_rect(bar.x, bar.y, bar.width, 1, 0xffffff, 14);
        }
    }

    /// Restore one bottom corner square outside the frame's round outline.
    fn restore_corner(
        target: &mut Framebuffer,
        pixels: &[u32],
        x: i32,
        y: i32,
        radius: i32,
        left: bool,
    ) {
        for row in 0..radius {
            for column in 0..radius {
                let dx = if left { column - radius } else { column };
                if dx * dx + row * row > radius * radius {
                    let pixel = pixels[(row * radius + column) as usize];
                    target.blend_rect(x + column, y + row, 1, 1, pixel, 255);
                }
            }
        }
    }

    /// Copy the blurred strip only inside the top rounded corners.
    fn blit_glass(target: &mut Framebuffer, blurred: &[u32], rect: Rect, height: i32, radius: i32) {
        for row in 0..height {
            let inset = if row < radius {
                let dy = radius - row;
                let inner = (radius * radius - dy * dy).max(0);
                radius - isqrt(inner as u32) as i32
            } else {
                0
            };
            let start = (rect.x + inset).max(0);
            let end = (rect.right() - inset).min(target.width);
            if end <= start {
                continue;
            }
            let dst_y = rect.y + row;
            if dst_y < 0 || dst_y >= target.height {
                continue;
            }
            for x in start..end {
                let column = x - rect.x;
                let source = blurred[(row * rect.width + column).max(0) as usize];
                target.pixels[(dst_y * target.width + x) as usize] = source;
            }
        }
    }

    /// Average the pixels behind the launcher panel in 8 px blocks. This is a
    /// real backdrop blur, not a second translucent layer; with reduced motion
    /// the shell skips it and paints the dim only.
    fn dim_outside(target: &mut Framebuffer, panel: Rect, alpha: u8) {
        if alpha == 0 {
            return;
        }
        let top = panel.y.clamp(0, target.height);
        let bottom = panel.bottom().clamp(0, target.height);
        target.blend_rect_table(0, 0, target.width, top, 0x020503, alpha);
        target.blend_rect_table(
            0,
            bottom,
            target.width,
            target.height - bottom,
            0x020503,
            alpha,
        );
        let left = panel.x.clamp(0, target.width);
        let right = panel.right().clamp(0, target.width);
        target.blend_rect_table(0, top, left, bottom - top, 0x020503, alpha);
        target.blend_rect_table(
            right,
            top,
            target.width - right,
            bottom - top,
            0x020503,
            alpha,
        );
    }

    fn blur_backdrop(target: &mut Framebuffer, rect: Rect) {
        let step = 8;
        let left = rect.x.max(0);
        let top = rect.y.max(0);
        let right = rect.right().min(target.width);
        let bottom = rect.bottom().min(target.height);
        for block_y in (top..bottom).step_by(step as usize) {
            for block_x in (left..right).step_by(step as usize) {
                let mut r = 0u32;
                let mut g = 0u32;
                let mut b = 0u32;
                let mut count = 0u32;
                // Four corner samples per block are enough for a heavy
                // launcher blur and cut reads by sixteen compared with a full
                // average.
                for (y, x) in [
                    (block_y, block_x),
                    (block_y, (block_x + step - 1).min(right - 1)),
                    ((block_y + step - 1).min(bottom - 1), block_x),
                    (
                        (block_y + step - 1).min(bottom - 1),
                        (block_x + step - 1).min(right - 1),
                    ),
                ] {
                    let pixel = target.pixels[(y * target.width + x) as usize];
                    r += (pixel >> 16) & 0xff;
                    g += (pixel >> 8) & 0xff;
                    b += pixel & 0xff;
                    count += 1;
                }
                if count == 0 {
                    continue;
                }
                let color = ((r / count) << 16) | ((g / count) << 8) | (b / count);
                let row_end = (block_x + step).min(right);
                for y in block_y..(block_y + step).min(bottom) {
                    let start = (y * target.width + block_x) as usize;
                    let end = (y * target.width + row_end) as usize;
                    target.pixels[start..end].fill(color);
                }
            }
        }
    }

    fn paint_ghost(target: &mut Framebuffer, ghost: &GhostView) {
        let rect = ghost.rect;
        if rect.width < 6 || rect.height < 6 {
            return;
        }
        let alpha = ghost.alpha;
        fill_round(
            target,
            rect.x,
            rect.y + 10,
            rect.width,
            rect.height,
            14,
            0x000000,
            alpha / 3,
        );
        fill_round(
            target,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            14,
            COLOR_CREAM,
            alpha,
        );
        stroke_round(
            target,
            rect.x,
            rect.y,
            rect.width,
            rect.height,
            14,
            0x1b241e,
            alpha / 5,
        );
        if rect.width > 90 && rect.height > 40 {
            let label = clip_face(body(), ghost.label, rect.width - 20);
            ui_text::draw_centered(
                target,
                body(),
                rect.x,
                rect.width,
                rect.y + rect.height / 2 + 4,
                &label,
                COLOR_INK,
                alpha,
            );
        }
    }

    fn paint_toast(target: &mut Framebuffer, toast: &ToastView, theme: Theme) {
        let width = 300.min(target.width - 24).max(120);
        let slide = (100 - toast.enter.min(100) as i32) * width / 100;
        let x = target.width - width - 12 + slide;
        let y = Self::TOPBAR_HEIGHT + 14;
        let alpha = if toast.out > 0 {
            255 * (100 - toast.out.min(100) as i32) / 100
        } else {
            255 * toast.enter.min(100) as i32 / 100
        }
        .clamp(0, 255) as u8;
        if alpha == 0 {
            return;
        }
        fill_round(target, x, y, width, 46, 12, 0x101a13, alpha);
        stroke_round(target, x, y, width, 46, 12, 0xffffff, alpha / 6);
        target.blend_rect(x + 14, y + 21, 5, 5, theme.accent_rgb(), alpha);
        let label = clip_face(doc_small(), toast.text, width - 36);
        ui_text::draw(target, doc_small(), x + 26, y + 28, &label, 0xffffff, alpha);
    }

    // ------------------------------------------------------------- launcher

    fn paint_launcher(target: &mut Framebuffer, session: &Session, results: &[DesktopApp]) {
        let enter = session.shell.launcher_enter.min(100) as i32;
        let mut panel = Self::launcher_rect(target.width, target.height, results.len());
        panel.y += (100 - enter) * 10 / 100;
        if enter > 0 && session.theme.motion {
            Self::blur_backdrop(
                target,
                Rect::new(
                    panel.x - 6,
                    panel.y - 6,
                    panel.width + 12,
                    panel.height + 12,
                ),
            );
        }
        let dim = 40 + enter * 80 / 100;
        // The panel is 93% opaque, so a wash under it is invisible. Dimming
        // only the visible strips saves a full panel of blend work per frame.
        Self::dim_outside(target, panel, dim as u8);
        // The drop shadow is soft; hold it until the panel settles so the
        // opening frames do not pay for a second full-panel blend.
        if enter >= 100 {
            fill_round(
                target,
                panel.x,
                panel.y + 18,
                panel.width,
                panel.height,
                22,
                0x000000,
                120,
            );
        }
        fill_round(
            target,
            panel.x,
            panel.y,
            panel.width,
            panel.height,
            22,
            COLOR_PANEL,
            238,
        );
        stroke_round(
            target,
            panel.x,
            panel.y,
            panel.width,
            panel.height,
            22,
            0xffffff,
            34,
        );

        let accent = session.theme.accent_rgb();
        ui_text::draw_tracked(
            target,
            small(),
            panel.x + 22,
            panel.y + 28,
            "APPLICATIONS",
            accent,
            235,
            2,
        );
        let hint = "CTRL+K";
        ui_text::draw(
            target,
            small(),
            panel.right() - ui_text::width(small(), hint) - 22,
            panel.y + 28,
            hint,
            COLOR_DIM,
            200,
        );

        let field = Rect::new(panel.x + 18, panel.y + 38, panel.width - 36, 36);
        fill_round(
            target,
            field.x,
            field.y,
            field.width,
            field.height,
            11,
            0x0a110c,
            255,
        );
        stroke_round(
            target,
            field.x,
            field.y,
            field.width,
            field.height,
            11,
            0xffffff,
            26,
        );
        ui::icon(
            target,
            ui::Icon::Search,
            field.x + 11,
            field.y + 11,
            16,
            COLOR_MUTED,
            230,
        );
        let esc = Rect::new(field.right() - 44, field.y + 8, 34, 20);
        fill_round(target, esc.x, esc.y, esc.width, esc.height, 6, 0xffffff, 16);
        ui_text::draw_centered(
            target,
            small(),
            esc.x,
            esc.width,
            esc.y + 14,
            "ESC",
            COLOR_MUTED,
            220,
        );
        let query_x = field.x + 34;
        let shown = if session.launcher_query.is_empty() {
            "Search applications and capabilities..."
        } else {
            session.launcher_query
        };
        ui_text::draw(
            target,
            body(),
            query_x,
            field.y + 23,
            shown,
            if session.launcher_query.is_empty() {
                COLOR_DIM
            } else {
                COLOR_TEXT
            },
            230,
        );
        if !session.launcher_query.is_empty() {
            let caret_x =
                (query_x + ui_text::width(body(), session.launcher_query) + 2).min(esc.x - 8);
            target.fill_rect(caret_x, field.y + 11, 1, 15, accent);
        }

        if results.is_empty() {
            ui_text::draw(
                target,
                body(),
                panel.x + 24,
                panel.y + 112,
                "No matching application",
                COLOR_MUTED,
                220,
            );
        }
        for (index, app) in results.iter().copied().enumerate() {
            let card = Self::launcher_row_rect(index, target.width, target.height, results.len());
            if card.height == 0 {
                break;
            }
            let hovered = session.shell.menu_hover == Some(index);
            let selected = index
                == session
                    .shell
                    .menu_selected
                    .min(results.len().saturating_sub(1))
                || hovered;
            let y = card.y - if hovered { 2 } else { 0 };
            fill_round(
                target,
                card.x,
                y,
                card.width,
                card.height,
                16,
                0xffffff,
                if hovered { 20 } else { 8 },
            );
            stroke_round(
                target,
                card.x,
                y,
                card.width,
                card.height,
                16,
                if selected { accent } else { 0xffffff },
                if selected {
                    90
                } else if hovered {
                    40
                } else {
                    18
                },
            );
            let tile = 36;
            let tile_x = card.x + 12;
            let tile_y = y + (card.height - tile) / 2;
            fill_round(target, tile_x, tile_y, tile, tile, 10, 0xffffff, 16);
            ui::icon(
                target,
                native_apps::app_icon(app),
                tile_x + 8,
                tile_y + 8,
                20,
                app.accent(session.theme),
                255,
            );
            let text_x = card.x + 60;
            let tall = card.height >= 72;
            let category = apps::entry(app).category.to_ascii_uppercase();
            ui_text::draw_tracked(
                target,
                small(),
                text_x,
                y + if tall { 22 } else { 19 },
                &category,
                accent,
                210,
                1,
            );
            ui_text::draw(
                target,
                body(),
                text_x,
                y + if tall { 41 } else { 35 },
                apps::entry(app).name,
                COLOR_TEXT,
                245,
            );
            let description = clip_face(
                ui_text::doc_small(),
                apps::entry(app).description,
                card.width - 88,
            );
            ui_text::draw(
                target,
                ui_text::doc_small(),
                text_x,
                y + if tall { 58 } else { 51 },
                &description,
                0xffffff,
                88,
            );
            // Chevron: two clean strokes, not a dotted line.
            let chevron_x = card.right() - 21;
            let chevron_y = y + card.height / 2;
            line(
                target,
                chevron_x,
                chevron_y - 4,
                chevron_x + 4,
                chevron_y,
                COLOR_MUTED,
                190,
            );
            line(
                target,
                chevron_x + 4,
                chevron_y,
                chevron_x,
                chevron_y + 4,
                COLOR_MUTED,
                190,
            );
        }

        let narrow = panel.width < 560;
        let footer_y = panel.bottom() - if narrow { 32 } else { 17 };
        let counts = format!(
            "{} PROCESSES   {} NODES",
            session.status.process_count, session.status.vfs_entries
        );
        if !narrow {
            ui_text::draw_tracked(
                target,
                small(),
                panel.x + 22,
                footer_y,
                &counts,
                COLOR_DIM,
                200,
                1,
            );
        }
        let axiom = "AURORA / 1.0";
        ui_text::draw(
            target,
            small(),
            panel.right() - ui_text::width(small(), axiom) - 22,
            footer_y,
            axiom,
            accent,
            235,
        );
        let help = if results.is_empty() {
            "ESC CLOSE   ALT+TAB"
        } else {
            "ENTER OPEN   ESC CLOSE   ALT+TAB"
        };
        if narrow {
            ui_text::draw_tracked(
                target,
                small(),
                panel.x + 26,
                footer_y,
                help,
                COLOR_DIM,
                190,
                1,
            );
        } else {
            let help_x = panel.x
                + 24
                + ui_text::width(small(), &counts)
                + counts.chars().count() as i32
                + 24;
            if help_x + ui_text::width(small(), help) < panel.right() - 100 {
                ui_text::draw_tracked(target, small(), help_x, footer_y, help, COLOR_DIM, 190, 1);
            }
        }
    }

    // ----------------------------------------------------------------- boot

    fn paint_boot(target: &mut Framebuffer, session: &Session) {
        let height = target.height;
        let width = target.width;
        let enter = if session.shell.phase == ShellPhase::Entering {
            session.shell.enter.min(100) as i32
        } else {
            0
        };
        let offset = -(height * enter / 100);

        for row in 0..height {
            let t = ((row as i64 * 255) / height.max(1) as i64) as u8;
            target.fill_rect(0, offset + row, width, 1, mix(0x1a2a21, 0x0a100c, t));
        }

        let accent = session.theme.accent_rgb();
        let narrow = width < 620;
        let cx = if narrow {
            width * 56 / 100
        } else {
            width * 76 / 100
        };
        let cy = offset + height * if narrow { 68 } else { 47 } / 100;
        let radius = if narrow {
            (width * 28 / 100).clamp(78, 130)
        } else {
            (width.min(height) * 36 / 100).clamp(120, 420)
        };
        for step in 0..14 {
            Self::soft_disc(
                target,
                cx,
                cy,
                (radius - step * (radius / 20)).max(20),
                accent,
                3,
            );
        }

        // Faint engineering grid, fading to the left.
        let mut x = 0;
        while x < width {
            target.blend_rect(x, offset, 1, height, 0xc9f57a, 7);
            x += 56;
        }
        let mut y = offset % 56;
        while y < offset + height {
            let fade = if y - offset < height / 2 { 8 } else { 4 };
            target.blend_rect(0, y, width, 1, 0xc9f57a, fade);
            y += 56;
        }

        let elapsed = session.shell.time_ms as i32;
        let frame = if session.theme.motion { elapsed } else { 0 };
        for (index, ring) in [0.30f32, 0.40, 0.50].iter().enumerate() {
            let r = (radius as f32 * ring) as i32;
            let phase = frame / (24 + index as i32 * 6) + index as i32 * 9;
            let dots = 40 - index as i32 * 6;
            for point in (0..64).step_by(64 / dots.max(1) as usize) {
                let angle = (point + (phase as usize % 64)) % 64;
                let px = cx + COS[angle] * r / 1024;
                let py = cy + SIN[angle] * r / 1024;
                let size = if (point + phase as usize).is_multiple_of(5) {
                    3
                } else {
                    1
                };
                target.blend_rect(px, py, size, size, accent, 120);
            }
        }
        fill_circle(target, cx, cy, 7, accent, 255);
        Self::soft_disc(target, cx, cy, 46, accent, 16);

        let pad = if width < 620 { 22 } else { 40 };
        let header_y = offset + 28;
        fill_round(target, pad, header_y, 28, 28, 9, accent, 255);
        ui::icon(
            target,
            ui::Icon::Grid,
            pad + 7,
            header_y + 7,
            14,
            COLOR_SHELL,
            255,
        );
        ui_text::draw_tracked(
            target,
            small(),
            pad + 40,
            header_y + 19,
            "AURORA SYSTEMS",
            COLOR_TEXT,
            235,
            2,
        );
        ui_text::draw(
            target,
            small(),
            pad + 190,
            header_y + 19,
            "/ BUILD 2026.12",
            COLOR_DIM,
            220,
        );
        if width >= 720 {
            let sandbox = "SHARED RUST CORE / WEBASSEMBLY";
            ui_text::draw(
                target,
                small(),
                width - pad - ui_text::width(small(), sandbox),
                header_y + 19,
                sandbox,
                COLOR_MUTED,
                210,
            );
        }

        // Wordmark: the anti-aliased display face at weight 700, with the
        // second line dim. Tight tracking keeps the two lines together.
        let face = ui_text::display();
        let reveal = if session.theme.motion {
            (elapsed * 100 / 360).min(100)
        } else {
            100
        };
        let lift = (100 - reveal) * 26 / 100;
        let word_y = offset + height * 30 / 100 + lift;
        ui_text::draw_tracked(
            target,
            face,
            pad,
            word_y + face.size,
            "AURORA",
            COLOR_TEXT,
            255,
            -2,
        );
        ui_text::draw_tracked(
            target,
            face,
            pad,
            word_y + face.size * 2 - 2,
            "/ OS",
            0xffffff,
            55,
            -2,
        );
        let sub_y = word_y + face.size * 2 + 30;
        ui_text::draw(
            target,
            body(),
            pad + 2,
            sub_y,
            "A real Rust desktop: windows, shell, files, and motion.",
            COLOR_MUTED,
            225,
        );
        if width >= 720 {
            ui_text::draw_tracked(
                target,
                small(),
                pad + 2,
                sub_y + 22,
                "ONE CANVAS   /   NO DOM CHROME   /   SHARED COMPOSITOR",
                COLOR_DIM,
                200,
                1,
            );
        }

        let ready = session.shell.ready;
        let footer_y = offset + height - if width < 620 { 112 } else { 104 };
        target.blend_rect(0, footer_y - 1, width, 1, 0xffffff, 22);
        let statuses = [
            (
                if width < 620 {
                    "SHARED CORE"
                } else {
                    "SHARED RUST CORE"
                },
                "READY".to_string(),
            ),
            (
                "FILESYSTEM",
                format!("{} NODES", session.status.vfs_entries),
            ),
            ("APPLICATIONS", format!("{} READY", apps::APPS.len())),
        ];
        let column = if width < 380 {
            (width - 2 * pad) / 2
        } else if width < 720 {
            (width - 2 * pad) / 3
        } else {
            190
        };
        for (index, (name, value)) in statuses.iter().enumerate() {
            let x = pad + index as i32 * column;
            if width < 380 && index == 2 {
                continue;
            }
            let dot_color = if ready { accent } else { COLOR_DIM };
            fill_circle(target, x + 3, footer_y + 21, 3, dot_color, 255);
            ui_text::draw_tracked(
                target,
                small(),
                x + 14,
                footer_y + 24,
                name,
                COLOR_MUTED,
                220,
                1,
            );
            ui_text::draw(
                target,
                small(),
                x + 14,
                footer_y + 40,
                value,
                COLOR_TEXT,
                220,
            );
        }

        let button_width = if width < 620 { width - 2 * pad } else { 224 };
        let button_height = 46;
        let button_x = if width < 620 {
            pad
        } else {
            width - pad - button_width
        };
        let button_y = if width < 620 {
            footer_y + 50
        } else {
            footer_y + 28
        };
        if ready {
            fill_round(
                target,
                button_x,
                button_y,
                button_width,
                button_height,
                23,
                accent,
                255,
            );
            fill_round(
                target,
                button_x,
                button_y + button_height - 1,
                button_width,
                1,
                1,
                0x000000,
                30,
            );
        } else {
            fill_round(
                target,
                button_x,
                button_y,
                button_width,
                button_height,
                23,
                0xffffff,
                20,
            );
        }
        let label = if ready {
            "Enter workspace"
        } else {
            "Starting core"
        };
        let hint = if width < 620 {
            "TAP TO START"
        } else {
            "PRESS ENTER"
        };
        ui_text::draw_centered(
            target,
            title(),
            button_x,
            button_width,
            button_y + 21,
            label,
            if ready { COLOR_INK } else { COLOR_MUTED },
            255,
        );
        ui_text::draw_centered(
            target,
            small(),
            button_x,
            button_width,
            button_y + 35,
            if ready { hint } else { "PLEASE WAIT" },
            if ready { COLOR_INK } else { COLOR_DIM },
            150,
        );
    }
}

pub fn content_rect(rect: Rect) -> Rect {
    let chrome_y = DesktopRenderer::TITLE_HEIGHT;
    let x = (rect.x + 1).min(rect.right() - 1).max(rect.x);
    let y = (rect.y + chrome_y).min(rect.bottom() - 1).max(rect.y);
    Rect {
        x,
        y,
        width: (rect.right() - x).max(1),
        height: (rect.bottom() - y).max(1),
    }
}

fn clip_face(face: &crate::ui_font::Face, text: &str, max_width: i32) -> String {
    if ui_text::width(face, text) <= max_width {
        return text.to_string();
    }
    let ellipsis = "...";
    let mut out = String::new();
    let mut used = ui_text::width(face, ellipsis);
    for c in text.chars() {
        let advance = ui_text::advance(face, c);
        if used + advance > max_width {
            break;
        }
        out.push(c);
        used += advance;
    }
    out.push_str(ellipsis);
    out
}

fn paint_app_card(target: &mut Framebuffer, content: &Rect, app: DesktopApp, accent: u32) {
    target.fill_rect(
        content.x,
        content.y,
        content.width,
        content.height,
        COLOR_CREAM,
    );
    let entry = apps::entry(app);
    ui::icon(
        target,
        native_apps::app_icon(app),
        content.x + 22,
        content.y + 26,
        32,
        accent,
        255,
    );
    ui_text::draw(
        target,
        head(),
        content.x + 70,
        content.y + 46,
        entry.name,
        COLOR_INK,
        255,
    );
    ui_text::draw_tracked(
        target,
        small(),
        content.x + 70,
        content.y + 64,
        &entry.category.to_ascii_uppercase(),
        0x4f6f1b,
        230,
        2,
    );
    ui_text::draw(
        target,
        body(),
        content.x + 24,
        content.y + 104,
        entry.description,
        COLOR_INK_SOFT,
        235,
    );
}

// ------------------------------------------------------------------ painting

fn hash(mut value: u32) -> u32 {
    value ^= value >> 16;
    value = value.wrapping_mul(0x7feb_352d);
    value ^= value >> 15;
    value = value.wrapping_mul(0x846c_a68b);
    value ^ (value >> 16)
}

fn isqrt(value: u32) -> u32 {
    if value < 2 {
        return value;
    }
    let mut current = value;
    let mut next = current.div_ceil(2);
    while next < current {
        current = next;
        next = (current + value / current) / 2;
    }
    current
}

fn arc_inset(radius: i32, row: i32, height: i32, width: i32) -> i32 {
    let radius = radius.min(width / 2).min(height / 2);
    if radius <= 0 {
        return 0;
    }
    let from_top = row;
    let from_bottom = height - 1 - row;
    let distance = from_top.min(from_bottom).max(0).min(radius);
    let dy = radius - distance;
    let span = isqrt((radius * radius - dy * dy).max(0) as u32) as i32;
    radius - span
}

#[allow(clippy::too_many_arguments)]
fn fill_round(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
    color: u32,
    alpha: u8,
) {
    let width = width.max(0);
    let height = height.max(0);
    if width == 0 || height == 0 || alpha == 0 {
        return;
    }
    for row in 0..height {
        let inset = arc_inset(radius, row, height, width);
        if alpha == 255 {
            target.fill_rect(x + inset, y + row, (width - inset * 2).max(0), 1, color);
        } else {
            target.blend_rect(
                x + inset,
                y + row,
                (width - inset * 2).max(0),
                1,
                color,
                alpha,
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_round(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
    color: u32,
    alpha: u8,
) {
    let width = width.max(1);
    let height = height.max(1);
    for row in 0..height {
        let inset = arc_inset(radius, row, height, width);
        let span = (width - inset * 2).max(0);
        if span == 0 {
            continue;
        }
        if row == 0 || row == height - 1 {
            target.blend_rect(x + inset, y + row, span, 1, color, alpha);
        } else {
            target.blend_rect(x + inset, y + row, 1, 1, color, alpha);
            target.blend_rect(x + width - 1 - inset, y + row, 1, 1, color, alpha);
        }
    }
}

fn fill_circle(target: &mut Framebuffer, cx: i32, cy: i32, radius: i32, color: u32, alpha: u8) {
    if radius <= 0 {
        return;
    }
    for row in -radius..=radius {
        let span = isqrt((radius * radius - row * row).max(0) as u32) as i32;
        target.blend_rect(cx - span, cy + row, span * 2 + 1, 1, color, alpha);
    }
}

fn stroke_circle(target: &mut Framebuffer, cx: i32, cy: i32, radius: i32, color: u32, alpha: u8) {
    let mut x = radius;
    let mut y = 0;
    let mut error = 1 - radius;
    while x >= y {
        for (px, py) in [
            (x, y),
            (y, x),
            (-y, x),
            (-x, y),
            (-x, -y),
            (-y, -x),
            (y, -x),
            (x, -y),
        ] {
            target.blend_rect(cx + px, cy + py, 1, 1, color, alpha);
        }
        y += 1;
        if error < 0 {
            error += 2 * y + 1;
        } else {
            x -= 1;
            error += 2 * (y - x) + 1;
        }
    }
}

fn line(target: &mut Framebuffer, x0: i32, y0: i32, x1: i32, y1: i32, color: u32, alpha: u8) {
    let mut x = x0;
    let mut y = y0;
    let dx = (x1 - x0).abs();
    let sx = if x0 < x1 { 1 } else { -1 };
    let dy = -(y1 - y0).abs();
    let sy = if y0 < y1 { 1 } else { -1 };
    let mut error = dx + dy;
    loop {
        target.blend_rect(x, y, 2, 2, color, alpha);
        if x == x1 && y == y1 {
            break;
        }
        let doubled = 2 * error;
        if doubled >= dy {
            error += dy;
            x += sx;
        }
        if doubled <= dx {
            error += dx;
            y += sy;
        }
    }
}

#[allow(dead_code)]
fn paint_app_glyph(
    target: &mut Framebuffer,
    app: DesktopApp,
    cx: i32,
    cy: i32,
    size: i32,
    color: u32,
) {
    let half = size / 2;
    let left = cx - half;
    let top = cy - half;
    let stroke = (size / 12).max(1);
    let alpha = 255;
    match app {
        DesktopApp::Terminal => {
            line(
                target,
                left + size / 5,
                top + size / 4,
                left + size / 2,
                cy,
                color,
                alpha,
            );
            line(
                target,
                left + size / 2,
                cy,
                left + size / 5,
                top + size * 3 / 4,
                color,
                alpha,
            );
            target.blend_rect(
                left + size / 2 + 2,
                top + size * 3 / 4,
                size / 3,
                stroke,
                color,
                alpha,
            );
        }
        DesktopApp::Files => {
            fill_round(
                target,
                left + size / 6,
                top + size / 5,
                size * 2 / 3,
                size / 6,
                2,
                color,
                180,
            );
            fill_round(
                target,
                left + size / 6,
                top + size / 3,
                size * 2 / 3,
                size / 2,
                3,
                color,
                alpha,
            );
        }
        DesktopApp::Editor => {
            stroke_round(
                target,
                left + size / 4,
                top + size / 7,
                size / 2,
                size * 3 / 4,
                2,
                color,
                alpha,
            );
            for line_index in 0..3 {
                target.blend_rect(
                    left + size / 3,
                    top + size / 3 + line_index * size / 6,
                    size / 5,
                    stroke,
                    color,
                    alpha,
                );
            }
        }
        DesktopApp::Settings => {
            for (index, knob) in [2, 4, 5].iter().enumerate() {
                let y = top + size / 4 + index as i32 * size / 5;
                target.blend_rect(left + size / 6, y, size * 2 / 3, stroke, color, 170);
                fill_circle(
                    target,
                    left + size / 3 + knob * size / 16,
                    y,
                    stroke + 1,
                    color,
                    alpha,
                );
            }
        }
        DesktopApp::Monitor => {
            for (index, height) in [size / 3, size / 2, size / 4].iter().enumerate() {
                target.blend_rect(
                    left + size / 5 + index as i32 * size / 4,
                    top + size * 3 / 4 - height,
                    stroke * 2,
                    *height,
                    color,
                    alpha,
                );
            }
            target.blend_rect(
                left + size / 6,
                top + size * 3 / 4,
                size * 2 / 3,
                stroke,
                color,
                170,
            );
        }
        DesktopApp::Calculator => {
            stroke_round(
                target,
                left + size / 5,
                top + size / 6,
                size * 3 / 5,
                size * 2 / 3,
                2,
                color,
                alpha,
            );
            for row in 0..3 {
                for column in 0..3 {
                    target.blend_rect(
                        left + size / 3 + column * size / 6,
                        top + size / 3 + row * size / 6,
                        stroke,
                        stroke,
                        color,
                        alpha,
                    );
                }
            }
        }
        DesktopApp::Docs => {
            stroke_round(
                target,
                left + size / 3,
                top + size / 6,
                size / 2,
                size * 2 / 3,
                2,
                color,
                alpha,
            );
            for line_index in 0..3 {
                target.blend_rect(
                    left + size / 2,
                    top + size / 3 + line_index * size / 7,
                    size / 5,
                    stroke,
                    color,
                    alpha,
                );
            }
            target.blend_rect(
                left + size / 5,
                top + size / 4,
                stroke,
                size / 2,
                color,
                120,
            );
        }
        DesktopApp::Browser => {
            stroke_circle(target, cx, cy, size / 3, color, alpha);
            target.blend_rect(left + size / 6, cy, size * 2 / 3, stroke, color, 200);
            let r = size / 3;
            for offset in [-r / 2, r / 2] {
                line(
                    target,
                    cx + offset,
                    cy - r + 2,
                    cx + offset,
                    cy + r - 2,
                    color,
                    140,
                );
            }
        }
        DesktopApp::Overview => {
            for row in 0..2 {
                for column in 0..2 {
                    fill_round(
                        target,
                        left + size / 5 + column * size * 2 / 5,
                        top + size / 5 + row * size * 2 / 5,
                        size / 4,
                        size / 4,
                        2,
                        color,
                        if row == column { alpha } else { 150 },
                    );
                }
            }
        }
        DesktopApp::RenderLab => {
            line(
                target,
                cx,
                top + size / 5,
                left + size * 4 / 5,
                top + size * 3 / 4,
                color,
                alpha,
            );
            line(
                target,
                left + size * 4 / 5,
                top + size * 3 / 4,
                left + size / 5,
                top + size * 3 / 4,
                color,
                alpha,
            );
            line(
                target,
                left + size / 5,
                top + size * 3 / 4,
                cx,
                top + size / 5,
                color,
                alpha,
            );
            fill_circle(target, cx, cy + size / 8, stroke + 1, color, alpha);
        }
    }
}

#[allow(dead_code)]
fn draw_launcher_glyph(target: &mut Framebuffer, x: i32, y: i32, accent: u32) {
    for row in 0..2 {
        for column in 0..2 {
            fill_round(target, x + column * 7, y + row * 7, 5, 5, 1, accent, 255);
        }
    }
}

#[allow(dead_code)]
fn draw_search_glyph(target: &mut Framebuffer, x: i32, y: i32, color: u32) {
    stroke_circle(target, x + 5, y + 5, 4, color, 200);
    target.blend_rect(x + 9, y + 9, 4, 1, color, 200);
    target.blend_rect(x + 9, y + 8, 1, 4, color, 200);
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
            animation_frame: 40,
            vfs_entries: 12,
            process_count: 3,
        }
    }

    fn view<'a>(page: &'a Page, rect: Rect) -> [WindowView<'a>; 1] {
        [WindowView {
            id: 1,
            app: DesktopApp::Browser,
            rect,
            minimized: false,
            maximized: true,
            content: Some(page),
            scroll: 0,
            enter: 100,
            focus: 100,
        }]
    }

    #[test]
    fn viewport_stays_inside_normal_display() {
        let rect = DesktopRenderer::viewport(1024, 768);
        assert!(rect.x >= 0 && rect.y >= 0);
        assert!(rect.width > 700 && rect.height > 300);
        assert!(rect.right() <= 1024);
        assert!(rect.bottom() <= 768);
    }

    #[test]
    fn viewport_is_safe_for_tiny_displays() {
        let rect = DesktopRenderer::viewport(1, 1);
        assert!(rect.width >= 1 && rect.height >= 1);
        assert!(rect.right() <= 1 && rect.bottom() <= 1);
    }

    #[test]
    fn compositor_embeds_the_focused_document_at_the_viewport() {
        let mut page = Page::new(
            "about:test",
            "<html><body style='background:#ff0000'><p>Hello</p></body></html>",
        );
        let viewport = DesktopRenderer::viewport(640, 480);
        page.relayout(viewport.width);
        let bounds = DesktopRenderer::window_bounds(640, 480);
        let windows = view(&page, bounds);
        let mut target = Framebuffer::new(640, 480);
        DesktopRenderer::render(
            &mut target,
            Session {
                windows: &windows,
                focused: Some(1),
                theme: Theme::default(),
                launcher: None,
                launcher_query: "",
                status: status(),
                clock: None,
                browser: None,
                ghosts: &[],
                toast: None,
                shell: Shell::desktop(),
                backdrop: None,
                native: None,
            },
        );
        assert_eq!(target.get(viewport.x, viewport.y), 0xff0000);
        assert_ne!(target.get(0, 0), 0xff0000);
    }

    #[test]
    fn boot_screen_covers_the_desktop_until_it_enters() {
        let page = Page::new("about:test", "<html><body>hi</body></html>");
        let bounds = DesktopRenderer::window_bounds(640, 480);
        let windows = view(&page, bounds);
        let render = |target: &mut Framebuffer, shell: Shell| {
            DesktopRenderer::render(
                target,
                Session {
                    windows: &windows,
                    focused: Some(1),
                    theme: Theme::default(),
                    launcher: None,
                    launcher_query: "",
                    status: status(),
                    clock: None,
                    browser: None,
                    ghosts: &[],
                    toast: None,
                    shell,
                    backdrop: None,
                    native: None,
                },
            );
        };
        let mut boot = Framebuffer::new(640, 480);
        render(&mut boot, Shell::boot());
        let mut desktop = Framebuffer::new(640, 480);
        render(&mut desktop, Shell::desktop());
        assert_ne!(boot.pixels, desktop.pixels);
        assert_ne!(boot.get(320, 100), desktop.get(320, 100));
    }

    #[test]
    fn window_motion_shrinks_and_lifts_before_it_lands() {
        let rect = Rect::new(100, 100, 400, 300);
        let early = DesktopRenderer::window_motion_rect(rect, 0);
        let middle = DesktopRenderer::window_motion_rect(rect, 50);
        assert!(early.width < middle.width);
        assert!(middle.width < rect.width);
        assert!(early.y > middle.y);
        assert_eq!(DesktopRenderer::window_motion_rect(rect, 100), rect);
    }

    #[test]
    fn backdrop_animation_changes_framebuffer() {
        let mut first = Framebuffer::new(320, 240);
        let mut second = Framebuffer::new(320, 240);
        DesktopRenderer::paint_backdrop(&mut first, Theme::default(), 0, true);
        DesktopRenderer::paint_backdrop(&mut second, Theme::default(), 370, true);
        assert_ne!(first.pixels, second.pixels);
    }

    #[test]
    fn static_motion_freezes_the_backdrop() {
        let mut first = Framebuffer::new(320, 240);
        let mut second = Framebuffer::new(320, 240);
        let theme = Theme {
            motion: false,
            ..Theme::default()
        };
        DesktopRenderer::paint_backdrop(&mut first, theme, 0, true);
        DesktopRenderer::paint_backdrop(&mut second, theme, 370, true);
        assert_eq!(first.pixels, second.pixels);
    }

    #[test]
    fn launcher_grid_and_titlebar_metrics_match_the_shell() {
        assert!(DesktopRenderer::launcher_columns(1024) >= 2);
        assert_eq!(DesktopRenderer::launcher_columns(412), 1);
        assert_eq!(DesktopRenderer::TITLE_HEIGHT, 38);
    }

    #[test]
    fn the_launcher_dim_layer_and_panel_change_the_frame() {
        let page = Page::new("about:test", "<html><body>hi</body></html>");
        let bounds = DesktopRenderer::window_bounds(640, 480);
        let windows = view(&page, bounds);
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
                    clock: None,
                    browser: None,
                    ghosts: &[],
                    toast: None,
                    shell: Shell::desktop(),
                    backdrop: None,
                    native: None,
                },
            );
        };
        let mut closed = Framebuffer::new(640, 480);
        let mut open = Framebuffer::new(640, 480);
        render(&mut closed, None);
        let results = apps::launch_filter("term");
        render(&mut open, Some(&results));
        assert_ne!(closed.pixels, open.pixels);
    }

    #[test]
    fn a_cached_backdrop_is_reused_without_repainting_the_desktop() {
        let page = Page::new("about:test", "<html><body>hi</body></html>");
        let bounds = DesktopRenderer::window_bounds(640, 480);
        let windows = view(&page, bounds);
        let results = apps::launch_filter("term");
        let mut cache = Framebuffer::new(640, 480);
        DesktopRenderer::render(
            &mut cache,
            Session {
                windows: &windows,
                focused: Some(1),
                theme: Theme::default(),
                launcher: None,
                launcher_query: "",
                status: status(),
                clock: None,
                browser: None,
                ghosts: &[],
                toast: None,
                shell: Shell::desktop(),
                backdrop: None,
                native: None,
            },
        );
        let mut reused = Framebuffer::new(640, 480);
        DesktopRenderer::render(
            &mut reused,
            Session {
                windows: &windows,
                focused: Some(1),
                theme: Theme::default(),
                launcher: Some(&results),
                launcher_query: "term",
                status: status(),
                clock: None,
                browser: None,
                ghosts: &[],
                toast: None,
                shell: Shell::desktop(),
                backdrop: Some(&cache),
                native: None,
            },
        );
        assert_ne!(
            reused.pixels, cache.pixels,
            "the launcher overlay is missing"
        );
        // The panel itself is opaque enough that a point above it must still
        // carry the dim wash from the overlay, not the undimmed cached pixel.
        let top = reused.get(8, DesktopRenderer::TOPBAR_HEIGHT + 4);
        let base = cache.get(8, DesktopRenderer::TOPBAR_HEIGHT + 4);
        assert_ne!(top, base, "the cached backdrop was not dimmed");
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

    #[test]
    fn icons_and_dock_stay_above_the_window_floor() {
        for (width, height) in [(400, 640), (1024, 768), (1400, 900)] {
            for index in 0..DesktopApp::ICONS.len() {
                let icon = DesktopRenderer::icon_rect(index, width, height);
                assert!(icon.right() <= width, "icon {index} at {width}");
                assert!(
                    icon.bottom()
                        <= height - DesktopRenderer::DOCK_HEIGHT - DesktopRenderer::DOCK_BOTTOM,
                    "icon {index} overlaps dock at {height}"
                );
            }
            for index in 0..DesktopApp::DOCK.len() {
                let slot = DesktopRenderer::dock_slot_rect(index, width, height);
                assert!(slot.x >= 0 && slot.right() <= width);
            }
        }
    }
}
