//! Rust-only desktop composition for the bare-metal framebuffer.
//!
//! This is deliberately a small software compositor rather than a web UI: it
//! draws the animated backdrop, chrome, app dock, and a viewport for the shared
//! HTML/CSS document renderer. All coordinates are clipped by `Framebuffer`.

use crate::raster::Framebuffer;
use alloc::format;

const COLOR_TOP: u32 = 0x07101f;
const COLOR_BOTTOM: u32 = 0x17142d;
const COLOR_PANEL_DARK: u32 = 0x0b1220;
const COLOR_BORDER: u32 = 0x31405b;
const COLOR_TEXT: u32 = 0xe8efff;
const COLOR_MUTED: u32 = 0x9cadc9;
const COLOR_CYAN: u32 = 0x59d9e8;
const COLOR_VIOLET: u32 = 0x9b83ff;
const COLOR_PINK: u32 = 0xff79bf;
const COLOR_GREEN: u32 = 0x71e6b1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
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

    const fn accent(self) -> u32 {
        match self {
            Self::Overview => COLOR_CYAN,
            Self::Browser => COLOR_VIOLET,
            Self::Terminal => COLOR_GREEN,
            Self::Files => COLOR_PINK,
            Self::Monitor => COLOR_CYAN,
            Self::RenderLab => COLOR_VIOLET,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DesktopStatus {
    pub app: DesktopApp,
    pub uptime_seconds: u64,
    pub allocator_used_kib: u64,
    pub allocator_total_kib: u64,
    pub animation_frame: u64,
}

pub struct DesktopRenderer;

#[derive(Debug, Clone, Copy)]
struct Geometry {
    window_x: i32,
    window_y: i32,
    window_width: i32,
    window_height: i32,
    content: Rect,
    footer_y: i32,
    footer_visible: bool,
}

impl DesktopRenderer {
    const TOPBAR_HEIGHT: i32 = 44;
    const WINDOW_TOP: i32 = 56;
    const TITLE_HEIGHT: i32 = 36;
    const ADDRESS_HEIGHT: i32 = 32;
    const ADDRESS_GAP: i32 = 18;
    const FOOTER_HEIGHT: i32 = 27;
    const DOCK_HEIGHT: i32 = 54;
    const DOCK_GAP: i32 = 14;
    const BOTTOM_MARGIN: i32 = 14;

    fn geometry(width: i32, height: i32) -> Geometry {
        let screen_width = width.max(1);
        let screen_height = height.max(1);
        let margin_x = 28.min((screen_width - 1).max(0) / 8);
        let window_x = margin_x;
        let window_y = Self::WINDOW_TOP.min((screen_height - 1).max(0));
        let window_width = (screen_width - 2 * margin_x).max(1);
        let dock_reserve = Self::DOCK_HEIGHT + Self::DOCK_GAP + Self::BOTTOM_MARGIN;
        let window_height = (screen_height - window_y - dock_reserve).max(1);

        let content_x = (window_x + 16).clamp(0, screen_width - 1);
        let content_y = (window_y + Self::TITLE_HEIGHT + Self::ADDRESS_HEIGHT + Self::ADDRESS_GAP)
            .clamp(0, screen_height - 1);
        let content_width = (window_width - 32)
            .max(1)
            .min((screen_width - content_x).max(1));
        // The footer is chrome, not a layer above the document. Keep it below
        // the content and drop it when a small display leaves no room.
        let footer_y = window_y + window_height - Self::FOOTER_HEIGHT;
        let footer_visible = footer_y >= content_y + 4;
        let content_bottom = if footer_visible {
            footer_y - 4
        } else {
            window_y + window_height
        };
        let content_height = (content_bottom - content_y)
            .max(1)
            .min((screen_height - content_y).max(1));

        Geometry {
            window_x,
            window_y,
            window_width,
            window_height,
            content: Rect {
                x: content_x,
                y: content_y,
                width: content_width,
                height: content_height,
            },
            footer_y,
            footer_visible,
        }
    }

    /// Return the inner document area, shared by HTML apps and the desktop UI.
    pub fn viewport(width: i32, height: i32) -> Rect {
        Self::geometry(width, height).content
    }

    pub fn render(target: &mut Framebuffer, content: &Framebuffer, status: DesktopStatus) {
        Self::paint_backdrop(target, status.animation_frame);
        Self::paint_topbar(target, status);
        Self::paint_window(target, content, status.app);
        Self::paint_dock(target, status.app, status.animation_frame);
    }

    fn paint_backdrop(target: &mut Framebuffer, frame: u64) {
        let height = target.height.max(1);
        for y in 0..height {
            let t = ((y as i64 * 255) / height as i64) as u8;
            target.fill_rect(0, y, target.width, 1, mix(COLOR_TOP, COLOR_BOTTOM, t));
        }

        // Two gently moving, integer-only aurora ribbons. The fixed-point
        // triangle wave avoids floating-point/SIMD requirements in the kernel.
        paint_ribbon(
            target,
            frame,
            height / 3,
            height / 7,
            height / 18,
            COLOR_VIOLET,
            0,
            54,
        );
        paint_ribbon(
            target,
            frame,
            height / 2,
            height / 9,
            height / 20,
            COLOR_CYAN,
            173,
            48,
        );
        paint_ribbon(
            target,
            frame,
            (height * 2) / 3,
            height / 11,
            height / 22,
            COLOR_PINK,
            347,
            34,
        );

        // Sparse, deterministic status lights add depth without random state.
        for i in 0..24i32 {
            let x = (i * 137 + (frame as i32).wrapping_mul(3)) % target.width.max(1);
            let y = (i * 71 + 19) % height;
            blend_pixel(target, x, y, COLOR_TEXT, 38);
        }
    }

    fn paint_topbar(target: &mut Framebuffer, status: DesktopStatus) {
        target.fill_rect(0, 0, target.width, Self::TOPBAR_HEIGHT, 0x0b1220);
        target.fill_rect(0, Self::TOPBAR_HEIGHT - 1, target.width, 1, 0x2a3854);
        rounded_rect(target, 16, 13, 18, 18, 7, COLOR_VIOLET);
        rounded_rect(target, 20, 17, 10, 10, 5, COLOR_CYAN);
        target.draw_text(44, 15, "WSMOS / AURORA", COLOR_TEXT, 1, true, false);
        target.draw_text(
            192,
            15,
            "RUST DESKTOP  |  BARE METAL",
            COLOR_MUTED,
            1,
            false,
            false,
        );

        let total = status.allocator_total_kib.max(1);
        let used = status.allocator_used_kib.min(total);
        let percent = used.saturating_mul(100) / total;
        let minutes = status.uptime_seconds / 60;
        let seconds = status.uptime_seconds % 60;
        let right = format!(
            "ALLOC {}%  |  UP {:02}:{:02}",
            percent,
            minutes % 100,
            seconds
        );
        let text_width = right.len() as i32 * 8;
        target.draw_text(
            (target.width - text_width - 18).max(340),
            15,
            &right,
            COLOR_CYAN,
            1,
            true,
            false,
        );

        // A slow status sweep keeps the chrome alive without a full redraw cost.
        let sweep_width = 90.min(target.width).max(1);
        let span = (target.width + sweep_width).max(1);
        let sweep_x = (status.animation_frame as i32)
            .wrapping_mul(7)
            .rem_euclid(span)
            - sweep_width;
        for offset in 0..sweep_width {
            let x = sweep_x + offset;
            let fade = (sweep_width - offset) * 70 / sweep_width;
            blend_pixel(target, x, Self::TOPBAR_HEIGHT - 3, COLOR_CYAN, fade as u8);
        }
    }

    fn paint_window(target: &mut Framebuffer, content: &Framebuffer, app: DesktopApp) {
        let geometry = Self::geometry(target.width, target.height);
        let window_x = geometry.window_x;
        let window_y = geometry.window_y;
        let window_width = geometry.window_width;
        let window_height = geometry.window_height;

        rounded_rect(
            target,
            window_x + 5,
            window_y + 7,
            window_width,
            window_height,
            13,
            0x050914,
        );
        rounded_rect(
            target,
            window_x,
            window_y,
            window_width,
            window_height,
            13,
            COLOR_PANEL_DARK,
        );
        stroke_rect(
            target,
            window_x,
            window_y,
            window_width,
            window_height,
            COLOR_BORDER,
        );

        rounded_rect(
            target,
            window_x + 1,
            window_y + 1,
            (window_width - 2).max(1),
            36,
            12,
            0x172139,
        );
        target.fill_rect(
            window_x + 1,
            window_y + 25,
            (window_width - 2).max(1),
            12,
            0x172139,
        );
        target.draw_text(
            window_x + 18,
            window_y + 13,
            app.title(),
            COLOR_TEXT,
            1,
            true,
            false,
        );
        target.draw_text(
            (window_x + 240).min(window_x + window_width - 220),
            window_y + 13,
            "RUST / SOFTWARE COMPOSITOR",
            COLOR_MUTED,
            1,
            false,
            false,
        );

        let control_y = window_y + 14;
        let controls_x = (window_x + window_width - 72).max(window_x + 4);
        rounded_rect(target, controls_x, control_y, 9, 9, 4, COLOR_PINK);
        rounded_rect(target, controls_x + 15, control_y, 9, 9, 4, 0xf1bd5b);
        rounded_rect(target, controls_x + 30, control_y, 9, 9, 4, COLOR_GREEN);

        let address_y = window_y + 43;
        rounded_rect(
            target,
            window_x + 14,
            address_y,
            (window_width - 28).max(1),
            26,
            8,
            0x1a2438,
        );
        rounded_rect(target, window_x + 24, address_y + 8, 9, 9, 4, app.accent());
        target.draw_text(
            window_x + 42,
            address_y + 9,
            app.address(),
            0xc5d1e7,
            1,
            false,
            false,
        );
        target.draw_text(
            (window_x + window_width - 268).max(window_x + 48),
            address_y + 9,
            "LOCAL / NO JAVASCRIPT",
            COLOR_MUTED,
            1,
            false,
            false,
        );

        let expected = geometry.content;
        target.fill_rect(
            expected.x - 1,
            expected.y - 1,
            expected.width + 2,
            expected.height + 2,
            COLOR_BORDER,
        );
        target.blit_from(content, expected.x, expected.y);

        if geometry.footer_visible {
            let footer_y = geometry.footer_y;
            target.fill_rect(
                window_x + 1,
                footer_y,
                (window_width - 2).max(1),
                25,
                0x0e1626,
            );
            target.fill_rect(
                window_x + 1,
                footer_y,
                (window_width - 2).max(1),
                1,
                0x24314b,
            );
            target.draw_text(
                window_x + 16,
                footer_y + 8,
                "AURORA RENDER PIPELINE",
                COLOR_CYAN,
                1,
                true,
                false,
            );
            target.draw_text(
                (window_x + window_width - 330).max(window_x + 200),
                footer_y + 8,
                "HTML  >  CSS  >  LAYOUT  >  PIXELS",
                COLOR_MUTED,
                1,
                false,
                false,
            );
        }
    }

    fn paint_dock(target: &mut Framebuffer, active: DesktopApp, frame: u64) {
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

        let count = DesktopApp::DOCK.len() as i32;
        let slot_width = dock_width / count.max(1);
        for (index, app) in DesktopApp::DOCK.iter().copied().enumerate() {
            let left = dock_x + index as i32 * slot_width;
            if app == active {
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
            let icon_color = app.accent();
            rounded_rect(target, left + 9, dock_y + 12, 14, 14, 5, icon_color);
            target.fill_rect(left + 13, dock_y + 16, 6, 6, 0x111a2b);
            target.draw_text(
                left + 28,
                dock_y + 16,
                app.dock_label(),
                COLOR_TEXT,
                1,
                app == active,
                false,
            );
            if app == active {
                // Bounded triangle pulse: bright, calm, and integer-only.
                let phase = ((frame / 2) % 16) as i32;
                let pulse = (if phase < 8 { phase } else { 15 - phase }) * 10;
                let pulse_color = mix(icon_color, 0xffffff, (pulse + 40) as u8);
                rounded_rect(
                    target,
                    left + (slot_width / 2) - 4 - pulse / 40,
                    dock_y + 48,
                    8 + pulse / 20,
                    3,
                    2,
                    pulse_color,
                );
            }
        }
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
    if x < 0 || y < 0 || x >= target.width || y >= target.height {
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

    #[test]
    fn viewport_stays_inside_normal_display() {
        let rect = DesktopRenderer::viewport(1024, 768);
        assert!(rect.x >= 0 && rect.y >= 0);
        assert!(rect.width > 700 && rect.height > 400);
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
    fn compositor_embeds_document_and_paints_chrome() {
        let mut target = Framebuffer::new(320, 240);
        let mut content = Framebuffer::new(40, 20);
        content.clear(0xff0000);
        DesktopRenderer::render(
            &mut target,
            &content,
            DesktopStatus {
                app: DesktopApp::Browser,
                uptime_seconds: 42,
                allocator_used_kib: 1_024,
                allocator_total_kib: 8_192,
                animation_frame: 3,
            },
        );
        let viewport = DesktopRenderer::viewport(320, 240);
        assert_eq!(target.get(viewport.x, viewport.y), 0xff0000);
        assert_ne!(target.get(0, 0), 0xff0000);
        assert_ne!(target.get(0, 100), 0);
    }

    #[test]
    fn backdrop_animation_changes_framebuffer() {
        let mut first = Framebuffer::new(128, 96);
        let mut second = Framebuffer::new(128, 96);
        DesktopRenderer::paint_backdrop(&mut first, 0);
        DesktopRenderer::paint_backdrop(&mut second, 37);
        assert_ne!(first.pixels, second.pixels);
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
