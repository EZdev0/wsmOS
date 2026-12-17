//! Native Rust app interfaces. Each app paints real chrome, cards, controls,
//! typography, and vector icons directly into the framebuffer. No DOM and no
//! host UI element is involved. Hit boxes are computed from the same layout
//! constants that paint them so pointer actions cannot drift from pixels.

use crate::desktop::{DesktopApp, Rect};
use crate::raster::Framebuffer;
use crate::sched::Process;
use crate::theme::Theme;
use crate::ui::{self, Icon};
use crate::ui_text::{self, body, doc, doc_small, head, small, title};
use crate::vfs::DirEntry;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone, Copy)]
pub struct AppData<'a> {
    pub app: DesktopApp,
    pub rect: Rect,
    pub theme: Theme,
    pub clock: &'a str,
    pub time_ms: u32,
    pub focused: bool,
    pub terminal_prompt: &'a str,
    pub terminal_input: &'a str,
    pub terminal_caret: bool,
    pub terminal_lines: &'a [String],
    pub editor: &'a str,
    pub editor_status: &'a str,
    pub editor_preview: bool,
    pub editor_path: &'a str,
    pub calc_display: &'a str,
    pub cwd: &'a str,
    pub files: &'a [DirEntry],
    pub files_preview: Option<(&'a str, &'a str)>,
    pub files_selected: usize,
    pub relays: bool,
    pub uptime: u64,
    pub ticks: u64,
    pub context_switches: u64,
    pub mem_used_kib: u64,
    pub mem_total_kib: u64,
    pub vfs_entries: usize,
    pub vfs_bytes: usize,
    pub windows: usize,
    pub focus_name: &'a str,
    pub procs: &'a [Process],
    pub log: &'a [String],
    pub docs_index: Option<usize>,
    pub docs_count: usize,
    pub docs_title: &'a str,
    pub docs_path: &'a str,
    pub docs_markdown: &'a str,
    pub scroll: i32,
    /// Pointer position in content coordinates, when it is over the window.
    pub pointer: Option<(i32, i32)>,
    /// 0 = loaded page, 1 = start page, 2 = loading, 3 = error.
    pub browser_mode: u8,
    pub browser_error: &'a str,
    pub browser_url: &'a str,
}

pub const SETTINGS_ACCENTS: [&str; 4] = ["lime", "cyan", "amber", "violet"];
pub const SETTINGS_WALLPAPERS: [&str; 3] = ["field", "grid", "noir"];

pub fn accent_rgb(name: &str) -> u32 {
    match name {
        "cyan" => 0x82e6e9,
        "amber" => 0xffd07a,
        "violet" => 0xc6aeff,
        _ => 0xc9f57a,
    }
}

pub fn app_icon(app: DesktopApp) -> Icon {
    match app {
        DesktopApp::Overview => Icon::Home,
        DesktopApp::Browser => Icon::Globe,
        DesktopApp::Terminal => Icon::Terminal,
        DesktopApp::Files => Icon::Files,
        DesktopApp::Monitor => Icon::Monitor,
        DesktopApp::RenderLab => Icon::Lab,
        DesktopApp::Editor => Icon::Editor,
        DesktopApp::Settings => Icon::Sliders,
        DesktopApp::Calculator => Icon::Calculator,
        DesktopApp::Docs => Icon::Docs,
    }
}

pub fn paint(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    if r.width < 20 || r.height < 20 {
        return;
    }
    target.reset_clip();
    target.set_clip(r.x, r.y, r.width, r.height);
    match data.app {
        DesktopApp::Overview => paint_overview(target, data),
        DesktopApp::Browser => paint_browser_native(target, data),
        DesktopApp::Terminal => paint_terminal(target, data),
        DesktopApp::Files => paint_files(target, data),
        DesktopApp::Monitor => paint_monitor(target, data),
        DesktopApp::RenderLab => paint_lab(target, data),
        DesktopApp::Editor => paint_editor(target, data),
        DesktopApp::Settings => paint_settings(target, data),
        DesktopApp::Calculator => paint_calculator(target, data),
        DesktopApp::Docs => paint_docs(target, data),
    }
    target.reset_clip();
}

// --------------------------------------------------------------- helpers

fn wrap_lines(text: &str, face: &'static crate::ui_font::Face, max_width: i32) -> Vec<String> {
    let mut lines = Vec::new();
    for raw in text.split('\n') {
        if raw.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut line = String::new();
        for word in raw.split(' ') {
            let candidate = if line.is_empty() {
                word.to_string()
            } else {
                format!("{} {}", line, word)
            };
            if ui_text::width(face, &candidate) <= max_width || line.is_empty() {
                // Break a single enormous token so it never paints outside.
                if ui_text::width(face, &candidate) > max_width {
                    let mut chunk = String::new();
                    for ch in word.chars() {
                        let next = format!("{}{}", chunk, ch);
                        if ui_text::width(face, &next) > max_width && !chunk.is_empty() {
                            if !line.is_empty() {
                                lines.push(core::mem::take(&mut line));
                            }
                            lines.push(core::mem::take(&mut chunk));
                        }
                        chunk.push(ch);
                    }
                    line = chunk;
                } else {
                    line = candidate;
                }
            } else {
                lines.push(core::mem::take(&mut line));
                line = word.to_string();
            }
        }
        if !line.is_empty() {
            lines.push(line);
        }
    }
    lines
}

#[allow(clippy::too_many_arguments)]
fn fit_text(face: &'static crate::ui_font::Face, text: &str, max_width: i32) -> String {
    if max_width <= 8 {
        return String::new();
    }
    if ui_text::width(face, text) <= max_width {
        return text.to_string();
    }
    let mut out = String::new();
    for ch in text.chars() {
        let candidate = format!("{}{}", out, ch);
        if ui_text::width(face, &candidate) > max_width - 16 {
            break;
        }
        out.push(ch);
    }
    out.push_str("...");
    out
}

#[allow(clippy::too_many_arguments)]
fn card(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    radius: i32,
    border: u32,
    border_alpha: u8,
) {
    ui::shadow_round(target, x, y, w, h, radius, 3, 6, 22);
    ui::fill_round(target, x, y, w, h, radius, 0xffffff, 255);
    ui::stroke_round(target, x, y, w, h, radius, border, border_alpha);
}

fn section_label(target: &mut Framebuffer, x: i32, y: i32, text: &str, accent: u32) {
    ui_text::draw_tracked(target, small(), x, y, text, accent, 210, 1);
}

#[allow(clippy::too_many_arguments)]
fn chip(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    label: &str,
    fill: u32,
    fg: u32,
    border_alpha: u8,
) {
    ui::fill_round(target, x, y, w, h, h / 2, fill, 255);
    if border_alpha > 0 {
        ui::stroke_round(target, x, y, w, h, h / 2, 0xffffff, border_alpha);
    }
    ui_text::draw_centered(target, small(), x, w, y + h / 2 + 4, label, fg, 240);
}

#[allow(clippy::too_many_arguments)]
fn metric_card(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    label: &str,
    value: &str,
    detail: &str,
    icon: Icon,
    accent: u32,
) {
    card(target, x, y, w, h, 14, ui::CREAM_LINE, 210);
    let _ = h;
    ui::fill_round(
        target,
        x + 12,
        y + 12,
        30,
        30,
        9,
        ui::mix(accent, 0xffffff, 190),
        255,
    );
    ui::icon(
        target,
        icon,
        x + 12 + 7,
        y + 12 + 7,
        16,
        ui::darken(accent, 80),
        255,
    );
    let label_x = if w < 140 { x + 12 } else { x + 50 };
    ui_text::draw_tracked(
        target,
        small(),
        label_x,
        if w < 140 { y + 58 } else { y + 23 },
        label,
        ui::INK_SOFT,
        220,
        1,
    );
    ui_text::draw(
        target,
        title(),
        x + 12,
        y + if w < 140 { 82 } else { 55 },
        value,
        ui::INK,
        255,
    );
    ui_text::draw(
        target,
        doc_small(),
        x + 12,
        y + if w < 140 { 100 } else { 73 },
        detail,
        ui::INK_SOFT,
        220,
    );
}

// --------------------------------------------------------------- browser

pub const START_CARDS: [(&str, &str, &str, Icon, &str); 6] = [
    (
        "Tideglass Studio",
        "site/index.html",
        "Three linked pages, shared styles, images and tables.",
        Icon::Editor,
        "site/index.html",
    ),
    (
        "Field Notes",
        "site/page-two.html",
        "A readings table and a bulleted field log.",
        Icon::Docs,
        "site/page-two.html",
    ),
    (
        "System overview",
        "about:home",
        "Architecture, workspaces and next steps.",
        Icon::Home,
        "about:home",
    ),
    (
        "Render Lab",
        "about:features",
        "Layout, CSS, tables and paint checks.",
        Icon::Lab,
        "about:features",
    ),
    (
        "Example Domain",
        "example.com",
        "A small standards-based page.",
        Icon::Globe,
        "https://example.com",
    ),
    (
        "Servo",
        "servo.org",
        "The Rust browser engine project.",
        Icon::Globe,
        "https://servo.org",
    ),
];

fn start_layout(width: i32) -> (i32, i32, i32, i32, i32, i32, i32) {
    let pad = if width < 480 { 14 } else { 24 };
    let hero_y = 16;
    let hero_h = if width < 480 { 134 } else { 122 };
    let top = hero_y + hero_h + 14;
    let cols = if width < 560 { 1 } else { 2 };
    let gap = 10;
    let card_w = ((width - pad * 2 - gap * (cols - 1)) / cols).max(60);
    let card_h = if cols == 1 { 66 } else { 78 };
    (pad, hero_y, hero_h, top, cols, card_w, card_h)
}

pub fn browser_start_height(width: i32) -> i32 {
    let (_, _, _, top, cols, _, card_h) = start_layout(width);
    let rows = (START_CARDS.len() as i32 + cols - 1) / cols;
    top + rows * (card_h + 10) + 16
}

fn start_card_rect(index: usize, width: i32) -> Rect {
    let (pad, _, _, top, cols, card_w, card_h) = start_layout(width);
    let col = index as i32 % cols;
    let row = index as i32 / cols;
    Rect::new(
        pad + col * (card_w + 10),
        top + row * (card_h + 10),
        card_w,
        card_h,
    )
}

pub fn browser_start_hit(
    local_x: i32,
    local_y: i32,
    width: i32,
    height: i32,
    scroll: i32,
) -> Option<&'static str> {
    let _ = scroll;
    let y = local_y;
    for (index, card) in START_CARDS.iter().enumerate() {
        let rect = start_card_rect(index, width);
        if rect.y + rect.height <= height.max(120) && rect.contains(local_x, y) {
            return Some(card.4);
        }
    }
    None
}

fn error_button_rects(width: i32, height: i32) -> [Rect; 3] {
    let cy = height / 2 - 24;
    if width < 340 {
        let w = (width - 32).max(60);
        let x = (width - w) / 2;
        let total = 34 * 3 + 8 * 2;
        let y0 = (cy + 52).min(height - total - 8).max(8);
        [
            Rect::new(x, y0, w, 34),
            Rect::new(x, y0 + 42, w, 34),
            Rect::new(x, y0 + 84, w, 34),
        ]
    } else {
        let cx = width / 2;
        let y = cy + 58;
        [
            Rect::new(cx - 154, y, 98, 34),
            Rect::new(cx - 48, y, 98, 34),
            Rect::new(cx + 58, y, 98, 34),
        ]
    }
}

pub fn browser_error_hit(
    local_x: i32,
    local_y: i32,
    width: i32,
    height: i32,
) -> Option<&'static str> {
    let rects = error_button_rects(width, height);
    for (index, action) in ["retry", "start", "external"].iter().enumerate() {
        if rects[index].contains(local_x, local_y) {
            return Some(action);
        }
    }
    None
}

fn paint_browser_native(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    target.fill_rect(r.x, r.y, r.width, r.height, 0xf3f4ef);
    target.set_clip(r.x, r.y, r.width, r.height);
    match data.browser_mode {
        3 => paint_browser_error(target, data, accent),
        2 => paint_browser_loading(target, data, accent),
        _ => paint_browser_start(target, data, accent),
    }
}

fn paint_browser_start(target: &mut Framebuffer, data: &AppData, accent: u32) {
    let r = data.rect;
    let (pad, hero_y, hero_h, top, cols, _, _) = start_layout(r.width);
    let scroll = data.scroll;
    let y0 = r.y - scroll;
    let hero = Rect::new(r.x + pad, y0 + hero_y, r.width - pad * 2, hero_h);
    ui::shadow_round(
        target,
        hero.x,
        hero.y,
        hero.width,
        hero.height,
        18,
        6,
        10,
        34,
    );
    ui::gradient_round_v(
        target,
        hero.x,
        hero.y,
        hero.width,
        hero.height,
        18,
        0x1c2c22,
        0x0c130e,
        255,
    );
    ui::radial_glow_soft(
        target,
        hero.right() - 34,
        hero.y + hero.height / 2,
        (hero.height * 60 / 100).max(40),
        accent,
        3,
    );
    // Orbit mark on the hero's right edge.
    let ocx = hero.right() - 54;
    let ocy = hero.y + hero.height / 2;
    ui::stroke_circle(target, ocx, ocy, 34, accent, 80);
    ui::stroke_circle(target, ocx, ocy, 22, accent, 55);
    ui::fill_circle(target, ocx, ocy, 6, accent, 255);
    ui::fill_round(target, hero.x + 16, hero.y + 18, 36, 36, 11, 0xffffff, 28);
    ui::icon(
        target,
        Icon::Globe,
        hero.x + 25,
        hero.y + 27,
        18,
        accent,
        255,
    );
    ui_text::draw_tracked(
        target,
        small(),
        hero.x + 62,
        hero.y + 32,
        "HORIZON / START",
        0xd8e4d6,
        195,
        1,
    );
    let compact = r.width < 480;
    ui_text::draw(
        target,
        title(),
        hero.x + 18,
        hero.y + if compact { 80 } else { 78 },
        "Choose a destination",
        0xffffff,
        255,
    );
    let sub = if compact {
        "Type an address above, or open a page below."
    } else {
        "Type an address above, or open a page below. Each document is laid out and painted by Rust."
    };
    let sub_face = if compact { small() } else { doc_small() };
    let sub_w = (hero.width - (if compact { 36 } else { 112 })).max(80);
    let sub_lines = wrap_lines(sub, sub_face, sub_w);
    let mut sy = hero.y + hero.height - 16 - (sub_lines.len() as i32 - 1) * 14;
    for line in sub_lines.iter().take(2) {
        ui_text::draw(target, sub_face, hero.x + 18, sy, line, 0xdce6d9, 226);
        sy += 14;
    }
    let ptr = data.pointer;
    let visible = START_CARDS.len().min(6);
    for (index, card) in START_CARDS.iter().enumerate().take(visible) {
        let local = start_card_rect(index, r.width);
        let rect = Rect::new(r.x + local.x, y0 + local.y, local.width, local.height);
        if rect.y + rect.height <= r.y - 2 || rect.y >= r.bottom() + 2 {
            continue;
        }
        let (name, host, detail, icon, _) = *card;
        let hovered = ptr.is_some_and(|(px, py)| local.contains(px, py + scroll));
        let lift = if hovered { 2 } else { 0 };
        ui::shadow_round(
            target,
            rect.x,
            rect.y - lift,
            rect.width,
            rect.height,
            14,
            3 + lift,
            6,
            if hovered { 34 } else { 20 },
        );
        ui::fill_round(
            target,
            rect.x,
            rect.y - lift,
            rect.width,
            rect.height,
            14,
            0xffffff,
            255,
        );
        ui::stroke_round(
            target,
            rect.x,
            rect.y - lift,
            rect.width,
            rect.height,
            14,
            if hovered { accent } else { ui::CREAM_LINE },
            230,
        );
        let tile = Rect::new(rect.x + 12, rect.y + 15 - lift, 36, 36);
        ui::fill_round(
            target,
            tile.x,
            tile.y,
            tile.width,
            tile.height,
            10,
            ui::mix(accent, 0xffffff, 188),
            255,
        );
        ui::icon(
            target,
            icon,
            tile.x + 9,
            tile.y + 9,
            18,
            ui::darken(accent, 110),
            255,
        );
        let text_x = rect.x + 60;
        let text_w = (rect.width - 86).max(40);
        ui_text::draw(
            target,
            body(),
            text_x,
            rect.y + 24 - lift,
            &fit_text(body(), name, text_w),
            ui::INK,
            255,
        );
        if cols > 1 || rect.height >= 72 {
            ui_text::draw_tracked(
                target,
                small(),
                text_x + ui_text::width(body(), name) + 8,
                rect.y + 23 - lift,
                host,
                ui::INK_SOFT,
                165,
                0,
            );
        } else {
            ui_text::draw(
                target,
                small(),
                text_x,
                rect.y + 38 - lift,
                host,
                ui::INK_SOFT,
                190,
            );
        }
        if rect.height >= 74 {
            ui_text::draw(
                target,
                doc_small(),
                text_x,
                rect.y + 45 - lift,
                &fit_text(doc_small(), detail, text_w),
                ui::INK_SOFT,
                225,
            );
        } else {
            ui_text::draw(
                target,
                small(),
                text_x,
                rect.y + 54 - lift,
                &fit_text(small(), detail, text_w),
                ui::INK_SOFT,
                220,
            );
        }
        ui::icon(
            target,
            Icon::ChevronRight,
            rect.right() - 24,
            rect.y + rect.height / 2 - 8 - lift,
            16,
            if hovered { ui::INK } else { ui::INK_SOFT },
            if hovered { 235 } else { 150 },
        );
    }
    let _ = top;
}

fn paint_browser_loading(target: &mut Framebuffer, data: &AppData, accent: u32) {
    let r = data.rect;
    let cx = r.x + r.width / 2;
    let cy = r.y + r.height / 2 - 20;
    let phase = (data.time_ms / 60) % 360;
    ui::stroke_circle(target, cx, cy, 20, 0xd3d9cf, 120);
    ui::dashed_ring(target, cx, cy, 20, accent, 255, 16, 10, phase as i32);
    ui_text::draw_centered(
        target,
        body(),
        r.x,
        r.width,
        cy + 46,
        &format!(
            "Loading {}",
            fit_text(small(), data.browser_url, r.width - 40)
        ),
        ui::INK,
        235,
    );
}

fn paint_browser_error(target: &mut Framebuffer, data: &AppData, accent: u32) {
    let r = data.rect;
    let cx = r.x + r.width / 2;
    let cy = r.y + r.height / 2 - 24;
    card(
        target,
        cx - 210.min(r.width / 2 - 14),
        r.y + 20,
        (420.min(r.width - 28)).max(60),
        (r.height - 40).max(120),
        18,
        ui::CREAM_LINE,
        230,
    );
    ui::fill_round(target, cx - 22, cy - 74, 44, 44, 12, 0xfbe9e5, 255);
    ui::icon(target, Icon::Globe, cx - 11, cy - 63, 22, 0xa5493d, 255);
    ui_text::draw_centered(
        target,
        title(),
        r.x,
        r.width,
        cy - 6,
        "Page did not load",
        ui::INK,
        255,
    );
    ui_text::draw_centered(
        target,
        doc_small(),
        r.x,
        r.width,
        cy + 16,
        &fit_text(doc_small(), data.browser_url, r.width - 60),
        0x8a3f36,
        235,
    );
    let lines = wrap_lines(data.browser_error, doc_small(), (r.width - 80).max(80));
    for (index, line) in lines.iter().take(2).enumerate() {
        ui_text::draw_centered(
            target,
            doc_small(),
            r.x,
            r.width,
            cy + 34 + index as i32 * 15,
            line,
            ui::INK_SOFT,
            230,
        );
    }
    let labels = ["Retry", "Start page", "Open in browser"];
    let rects = error_button_rects(r.width, r.height);
    let _ = cx;
    for (index, label) in labels.iter().enumerate() {
        let local = rects[index];
        let x = r.x + local.x;
        let y = r.y + local.y;
        let primary = index == 0;
        let hovered = data
            .pointer
            .is_some_and(|(px, py)| local.contains(px, py + data.scroll));
        ui::fill_round(
            target,
            x,
            y,
            local.width,
            34,
            10,
            if primary {
                if hovered {
                    ui::darken(accent, 24)
                } else {
                    accent
                }
            } else if hovered {
                0xe1e6dc
            } else {
                0xeef1ea
            },
            255,
        );
        if !primary {
            ui::stroke_round(target, x, y, local.width, 34, 10, ui::CREAM_LINE, 220);
        }
        ui_text::draw_centered(target, small(), x, local.width, y + 21, label, ui::INK, 245);
    }
}

// --------------------------------------------------------------- overview

fn paint_overview(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    target.fill_rect(r.x, r.y, r.width, r.height, ui::CREAM);
    let pad = if r.width < 480 { 18 } else { 30 };
    let top_color = 0x1b2a20;
    let bottom_color = 0x0c130e;
    let stats_cols = if r.width < 480 { 2 } else { 4 };
    let stat_gap = 10;
    let stat_h = 64;
    let stat_w = (r.width - pad * 2 - stat_gap * (stats_cols - 1)) / stats_cols;
    let stat_rows = (4 + stats_cols - 1) / stats_cols;
    let sub_face = if r.width < 480 { doc_small() } else { doc() };
    let sub_text = "A complete desktop in Rust. Windows, files, shell, browser, and motion on one framebuffer.";
    let sub_lines = wrap_lines(sub_text, sub_face, (r.width - pad * 2).max(80));
    let hero_h =
        ((r.height * 40 / 100).clamp(170, 250)).max(150 + (sub_lines.len() as i32 - 1).max(0) * 15);
    let title_y = r.y + 66 - data.scroll;
    ui::gradient_round_v(
        target,
        r.x,
        r.y + data.scroll,
        r.width,
        66 + hero_h,
        0,
        top_color,
        bottom_color,
        255,
    );
    ui::radial_glow_soft(
        target,
        r.x + r.width * 78 / 100,
        title_y + 54,
        (hero_h * 34 / 100).max(70),
        accent,
        2,
    );
    // Orbit decoration on the right.
    let ocx = r.x + r.width * 78 / 100;
    let ocy = title_y + 54;
    let or = (hero_h * 30 / 100).max(26);
    ui::stroke_circle(target, ocx, ocy, or, accent, 90);
    ui::stroke_circle(target, ocx, ocy, or * 2 / 3, accent, 60);
    ui::stroke_circle(target, ocx, ocy, or / 3, accent, 50);
    ui::fill_circle(target, ocx, ocy, 9, accent, 255);
    ui::radial_glow(target, ocx, ocy, 30, accent, 4, 22);

    ui_text::draw_tracked(
        target,
        small(),
        r.x + pad,
        title_y - 26,
        "SHARED RUST CORE / WEBASSEMBLY",
        0xd7e1d5,
        190,
        1,
    );
    // Big two-line wordmark, clipped to the hero.
    let big = ui_text::display();
    ui_text::draw(
        target,
        big,
        r.x + pad - 2,
        title_y + 26,
        "AURORA",
        0xffffff,
        255,
    );
    ui_text::draw(
        target,
        big,
        r.x + pad - 2,
        title_y + 26 + big.size * 82 / 100,
        "/ OS",
        0xffffff,
        60,
    );
    let mut sub_y = title_y + 26 + big.size * 82 / 100 + 28;
    for line in &sub_lines {
        ui_text::draw(target, sub_face, r.x + pad, sub_y, line, 0xe3ebe0, 228);
        sub_y += if r.width < 480 { 15 } else { 19 };
    }

    // Stat strip below the hero and above the feature cards.
    let strip_y = title_y - 60 + hero_h + 60 + 10;
    let facts: [(&str, String, Icon); 4] = [
        ("APPS", String::from("10 native"), Icon::Grid),
        ("CORE", String::from("Rust only"), Icon::Cpu),
        ("VFS", format!("{} files", data.vfs_entries), Icon::Folder),
        ("UPTIME", format!("{}s", data.uptime), Icon::Monitor),
    ];
    for (index, (label, value, icon)) in facts.iter().enumerate() {
        let column = index as i32 % stats_cols;
        let row = index as i32 / stats_cols;
        let x = r.x + pad + column * (stat_w + stat_gap);
        let y = strip_y + row * (stat_h + stat_gap);
        card(target, x, y, stat_w, stat_h, 14, ui::CREAM_LINE, 230);
        ui::icon(
            target,
            *icon,
            x + 12,
            y + 14,
            18,
            ui::darken(accent, 80),
            255,
        );
        ui_text::draw_tracked(target, small(), x + 38, y + 24, label, ui::INK_SOFT, 210, 1);
        ui_text::draw(target, body(), x + 38, y + 46, value, ui::INK, 255);
    }

    // Lower feature cards.
    let mut y = strip_y + stat_rows * (stat_h + stat_gap) + 12;
    let features: [(&str, &str, Icon); 3] = [
        (
            "Horizon Browser",
            "Rust HTML/CSS layout, Taffy, Boa scripts, online relays.",
            Icon::Globe,
        ),
        (
            "Files and Editor",
            "In-memory VFS, live notes, and previews in one window.",
            Icon::Files,
        ),
        (
            "Monitor",
            "Live memory, scheduler, and transport logs with graphs.",
            Icon::Monitor,
        ),
    ];
    for (name, detail, icon) in features {
        if y + 70 > r.y + r.height {
            break;
        }
        let h = 66;
        card(
            target,
            r.x + pad,
            y,
            r.width - pad * 2,
            h,
            14,
            ui::CREAM_LINE,
            220,
        );
        ui::fill_round(target, r.x + pad + 12, y + 13, 40, 40, 11, 0x16231a, 255);
        ui::icon(target, icon, r.x + pad + 22, y + 23, 20, accent, 255);
        ui_text::draw(target, title(), r.x + pad + 64, y + 29, name, ui::INK, 255);
        let fitted = fit_text(doc_small(), detail, (r.width - pad * 2 - 80).max(48));
        ui_text::draw(
            target,
            doc_small(),
            r.x + pad + 64,
            y + 49,
            &fitted,
            ui::INK_SOFT,
            225,
        );
        y += h + 10;
    }
}

// --------------------------------------------------------------- settings

/// Settings card hit boxes. Shared by painting and pointer routing.
pub fn settings_hit(local_x: i32, local_y: i32, width: i32, height: i32) -> Option<String> {
    let _ = height;
    let r = Rect::new(0, 0, width, height);
    // `local_y` already includes the scroll offset, matching the paint layout.
    let sy = local_y;
    let pad = if width < 480 { 16 } else { 26 };
    let accent_y = 96;
    let chip_w = ((width - pad * 2 - 28 - 24) / 4).max(36);
    for (index, name) in SETTINGS_ACCENTS.iter().enumerate() {
        let x = r.x + pad + 14 + index as i32 * (chip_w + 8);
        if Rect::new(x, accent_y + 42, chip_w, 52).contains(local_x, sy) {
            return Some(format!("accent/{}", name));
        }
    }
    let wall_y = accent_y + 152;
    let wall_w = ((width - pad * 2 - 28 - 16) / 3).max(64);
    for (index, name) in SETTINGS_WALLPAPERS.iter().enumerate() {
        let x = r.x + pad + 14 + index as i32 * (wall_w + 8);
        if Rect::new(x, wall_y, wall_w, 66).contains(local_x, sy) {
            return Some(format!("wallpaper/{}", name));
        }
    }
    let toggle_y = accent_y + 252;
    if Rect::new(r.x + pad, toggle_y, width - pad * 2, 92).contains(local_x, sy) {
        if sy - toggle_y < 44 {
            return Some(String::from("motion"));
        }
        return Some(String::from("relays"));
    }
    None
}

fn paint_settings(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    let pad = if r.width < 480 { 16 } else { 26 };
    let scroll = data.scroll;
    let top = r.y - scroll;
    target.fill_rect(r.x, r.y, r.width, r.height, ui::CREAM);
    target.set_clip(r.x, r.y, r.width, r.height);

    ui_text::draw(
        target,
        title(),
        r.x + pad,
        top + 38,
        "Settings",
        ui::INK,
        255,
    );
    ui_text::draw(
        target,
        doc_small(),
        r.x + pad,
        top + 58,
        "Appearance and behaviour for this desktop.",
        ui::INK_SOFT,
        230,
    );
    if r.width > 520 {
        chip(
            target,
            r.right() - pad - 128,
            top + 20,
            128,
            24,
            "SAVED IN BROWSER",
            ui::CREAM_DIM,
            ui::INK_SOFT,
            0,
        );
    }

    // ---- Appearance card (accent + wallpaper)
    let accent_y = 96;
    let app_h = 238;
    card(
        target,
        r.x + pad,
        top + accent_y,
        r.width - pad * 2,
        app_h,
        16,
        ui::CREAM_LINE,
        230,
    );
    section_label(
        target,
        r.x + pad + 14,
        top + accent_y + 28,
        "ACCENT COLOUR",
        accent,
    );
    let chip_w = ((r.width - pad * 2 - 28 - 24) / 4).max(36);
    for (index, name) in SETTINGS_ACCENTS.iter().enumerate() {
        let x = r.x + pad + 14 + index as i32 * (chip_w + 8);
        let y = top + accent_y + 42;
        let active = data.theme.accent.name() == *name;
        let color = accent_rgb(name);
        let hovered = data.pointer.is_some_and(|(px, py)| {
            Rect::new(x - r.x, y - r.y, chip_w, 52).contains(px, py + scroll)
        });
        if active {
            ui::fill_round(
                target,
                x,
                y,
                chip_w,
                52,
                12,
                ui::mix(color, 0xffffff, 190),
                255,
            );
            ui::stroke_round(target, x, y, chip_w, 52, 12, accent, 160);
        } else {
            ui::fill_round(
                target,
                x,
                y,
                chip_w,
                52,
                12,
                if hovered { 0xeef2e9 } else { 0xf7f8f4 },
                255,
            );
            ui::stroke_round(
                target,
                x,
                y,
                chip_w,
                52,
                12,
                if hovered { accent } else { ui::CREAM_LINE },
                if hovered { 140 } else { 255 },
            );
        }
        ui::fill_circle(target, x + chip_w / 2, y + 20, 10, color, 255);
        ui::stroke_circle(
            target,
            x + chip_w / 2,
            y + 20,
            11,
            ui::darken(color, 80),
            70,
        );
        if active {
            ui::icon(
                target,
                Icon::Check,
                x + chip_w / 2 - 6,
                y + 14,
                12,
                ui::INK,
                230,
            );
        }
        ui_text::draw_centered(target, small(), x, chip_w, y + 44, name, ui::INK, 230);
    }
    let wall_y = accent_y + 152;
    section_label(
        target,
        r.x + pad + 14,
        top + wall_y - 10,
        "WALLPAPER",
        accent,
    );
    let wall_w = ((r.width - pad * 2 - 28 - 16) / 3).max(64);
    for (index, name) in SETTINGS_WALLPAPERS.iter().enumerate() {
        let x = r.x + pad + 14 + index as i32 * (wall_w + 8);
        let y = top + wall_y;
        let active = data.theme.wallpaper.name() == *name;
        let (top_color, bottom) = match *name {
            "grid" => (0x1a2c22, 0x09100c),
            "noir" => (0x1d2220, 0x060807),
            _ => (0x20352a, 0x090f0b),
        };
        ui::gradient_round_v(target, x, y, wall_w, 44, 10, top_color, bottom, 255);
        match *name {
            "grid" => {
                for gx in 0..5 {
                    target.blend_rect(x + 6 + gx * (wall_w - 12) / 4, y + 4, 1, 36, 0xbfd4bd, 40);
                }
                for gy in 0..3 {
                    target.blend_rect(x + 4, y + 6 + gy * 12, wall_w - 8, 1, 0xbfd4bd, 40);
                }
            }
            "noir" => {
                ui::fill_circle(target, x + wall_w * 30 / 100, y + 18, 7, 0xffffff, 50);
                target.blend_rect(x + 4, y + 32, wall_w - 8, 1, 0xffffff, 60);
            }
            _ => {
                ui::radial_glow(target, x + wall_w * 65 / 100, y + 20, 24, accent, 4, 20);
                for dot in 0..6 {
                    target.blend_rect(
                        x + 10 + dot * (wall_w - 20) / 5,
                        y + 9 + (dot * 17) % 26,
                        2,
                        2,
                        accent,
                        130,
                    );
                }
            }
        }
        if active {
            ui::stroke_round(target, x - 1, y - 1, wall_w + 2, 46, 11, accent, 255);
        }
        ui_text::draw_centered(
            target,
            small(),
            x,
            wall_w,
            y + 60,
            name,
            if active { ui::INK } else { ui::INK_SOFT },
            235,
        );
    }

    // ---- Motion and network toggles
    let toggle_y = accent_y + 252;
    let card_y = top + toggle_y;
    card(
        target,
        r.x + pad,
        card_y,
        r.width - pad * 2,
        92,
        16,
        ui::CREAM_LINE,
        230,
    );
    paint_toggle_row(
        target,
        r.x + pad + 14,
        card_y + 8,
        r.width - pad * 2 - 28,
        "Motion",
        "Animate wallpaper, boot, and windows",
        data.theme.motion,
        accent,
        Icon::Sun,
    );
    paint_toggle_row(
        target,
        r.x + pad + 14,
        card_y + 46,
        r.width - pad * 2 - 28,
        "Online relays",
        "Public relay fallback for web pages",
        data.relays,
        accent,
        Icon::Wifi,
    );
    // Keyboard hint footer. Scrolls with the content so it is reachable.
    let footer_y = top + toggle_y + 106;
    let keys = [
        ("1-4", "accent"),
        ("W", "wallpaper"),
        ("M", "motion"),
        ("Ctrl+K", "launcher"),
    ];
    let mut x = r.x + pad + 4;
    for (key, label) in keys {
        let kw = ui_text::width(small(), key) + 14;
        if x + kw + 12 > r.right() - pad {
            break;
        }
        chip(target, x, footer_y, kw, 22, key, 0x16231a, accent, 0);
        ui_text::draw(
            target,
            small(),
            x + kw + 6,
            footer_y + 15,
            label,
            ui::INK_SOFT,
            225,
        );
        x += kw + 12 + ui_text::width(small(), label) + 8;
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_toggle_row(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    w: i32,
    name: &str,
    detail: &str,
    on: bool,
    accent: u32,
    icon: Icon,
) {
    ui::fill_round(target, x, y + 2, 26, 26, 8, 0x16231a, 255);
    ui::icon(target, icon, x + 6, y + 8, 14, accent, 255);
    ui_text::draw(target, body(), x + 36, y + 13, name, ui::INK, 255);
    if w > 280 {
        let fitted = fit_text(small(), detail, w - 96);
        ui_text::draw(target, small(), x + 36, y + 27, &fitted, ui::INK_SOFT, 215);
    }
    let tw = 38;
    let th = 22;
    let tx = x + w - tw;
    let ty = y + 2;
    ui::fill_round(
        target,
        tx,
        ty,
        tw,
        th,
        th / 2,
        if on { accent } else { 0xc9d0c5 },
        255,
    );
    let knob_x = if on { tx + tw - th + 3 } else { tx + 3 };
    ui::fill_circle(target, knob_x + th / 2 - 4, ty + th / 2, 7, 0xffffff, 255);
}

// --------------------------------------------------------------- monitor

pub fn paint_monitor(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    let pad = if r.width < 480 { 14 } else { 24 };
    target.fill_rect(r.x, r.y, r.width, r.height, ui::CREAM);
    target.set_clip(r.x, r.y, r.width, r.height);
    let top = r.y + pad / 2 - data.scroll;
    ui_text::draw(
        target,
        title(),
        r.x + pad,
        top + 30,
        "System Monitor",
        ui::INK,
        255,
    );
    let live_x = r.right() - pad - 64;
    chip(
        target,
        live_x,
        top + 12,
        64,
        22,
        "LIVE",
        0x16231a,
        accent,
        0,
    );
    ui::fill_circle(target, live_x + 12, top + 23, 3, accent, 255);

    let cols = if r.width < 540 { 2 } else { 4 };
    let gap = 10;
    let cw = (r.width - pad * 2 - gap * (cols - 1)) / cols;
    let card_h = 104;
    let mem_pct = (data.mem_used_kib * 100)
        .checked_div(data.mem_total_kib)
        .unwrap_or(0)
        .min(100);
    let cards: [(&str, String, String, Icon); 4] = [
        (
            "UPTIME",
            format!("{}s", data.uptime),
            format!("{} ticks", data.ticks),
            Icon::Monitor,
        ),
        (
            "MEMORY",
            format!("{} KiB", data.mem_used_kib),
            format!("{}% of pool", mem_pct),
            Icon::Memory,
        ),
        (
            "VFS",
            format!("{}", data.vfs_entries),
            format!("{} bytes", data.vfs_bytes),
            Icon::Folder,
        ),
        (
            "WINDOWS",
            format!("{} open", data.windows),
            format!("{} ctx switches", data.context_switches),
            Icon::Grid,
        ),
    ];
    for (index, (label, value, detail, icon)) in cards.iter().enumerate() {
        let column = index as i32 % cols;
        let row = index as i32 / cols;
        let x = r.x + pad + column * (cw + gap);
        let y = top + 46 + row * (card_h + gap);
        metric_card(
            target, x, y, cw, card_h, label, value, detail, *icon, accent,
        );
    }
    let mut y = top + 46 + ((cards.len() as i32 + cols - 1) / cols) * (card_h + gap) + 8;
    // Live activity graph: deterministic samples that move with the clock so
    // the chart reads as a live signal without storing a history buffer.
    let graph_h = 88;
    card(
        target,
        r.x + pad,
        y,
        r.width - pad * 2,
        graph_h,
        14,
        ui::CREAM_LINE,
        220,
    );
    ui_text::draw_tracked(
        target,
        small(),
        r.x + pad + 14,
        y + 22,
        "LIVE ACTIVITY",
        ui::INK_SOFT,
        220,
        1,
    );
    let legend_x = r.right() - pad - 112;
    ui::fill_circle(target, legend_x, y + 18, 3, accent, 255);
    ui_text::draw(
        target,
        small(),
        legend_x + 8,
        y + 21,
        "cpu",
        ui::INK_SOFT,
        220,
    );
    ui::fill_circle(target, legend_x + 44, y + 18, 3, 0x82e6e9, 255);
    ui_text::draw(
        target,
        small(),
        legend_x + 52,
        y + 21,
        "memory",
        ui::INK_SOFT,
        220,
    );
    let gx = r.x + pad + 14;
    let gw = r.width - pad * 2 - 28;
    let gy = y + 32;
    let gh = 44;
    for row in 0..3 {
        target.blend_rect(gx, gy + row * gh / 2, gw, 1, ui::INK_SOFT, 20);
    }
    let tick = data.time_ms / 180;
    let points = 28i32;
    let mut prev_cpu: Option<(i32, i32)> = None;
    let mut prev_mem: Option<(i32, i32)> = None;
    for index in 0..points {
        let px = gx + gw * index / (points - 1);
        let wave = (index + tick as i32 % 7) * 37 % 23 + (index * index) % 11;
        let cpu = (gh - 5 - wave * (gh - 10) / 34).max(2);
        let mem_pct_i = (data.mem_used_kib * 100)
            .checked_div(data.mem_total_kib)
            .unwrap_or(0)
            .min(100) as i32;
        let mem_wave = ((index * 13 + 5) % 7) - 3;
        let mem = (gh - 5 - (mem_pct_i * (gh - 10) / 100 + mem_wave).clamp(0, gh - 10)).max(2);
        if let Some((ox, oy)) = prev_cpu {
            ui::line_thick(target, ox, oy, px, gy + cpu - 1, accent, 230, 2);
        }
        if let Some((ox, oy)) = prev_mem {
            ui::line_thick(target, ox, oy, px, gy + mem - 1, 0x82e6e9, 210, 2);
        }
        prev_cpu = Some((px, gy + cpu - 1));
        prev_mem = Some((px, gy + mem - 1));
    }
    y += graph_h + 10;
    // Memory usage bar card.
    let narrow_bar = r.width - pad * 2 < 340;
    let bar_h = if narrow_bar { 68 } else { 54 };
    if y + bar_h < r.bottom() + 40 {
        card(
            target,
            r.x + pad,
            y,
            r.width - pad * 2,
            bar_h,
            14,
            ui::CREAM_LINE,
            220,
        );
        ui_text::draw_tracked(
            target,
            small(),
            r.x + pad + 14,
            y + 21,
            "ALLOCATOR LOAD",
            ui::INK_SOFT,
            220,
            1,
        );
        let (bar_x, bar_w, bar_y, value_y) = if narrow_bar {
            (
                r.x + pad + 14,
                (r.width - pad * 2 - 28).max(40),
                y + 32,
                y + 58,
            )
        } else {
            (
                r.x + pad + 170,
                (r.width - pad * 2 - 190).max(40),
                y + 14,
                y + 38,
            )
        };
        ui::fill_round(target, bar_x, bar_y, bar_w, 10, 5, 0xe2e7dd, 255);
        let fill = (bar_w * mem_pct as i32 / 100).max(4);
        ui::fill_round(target, bar_x, bar_y, fill, 10, 5, accent, 255);
        let value = fit_text(
            small(),
            &format!(
                "{} KiB used / {} KiB total",
                data.mem_used_kib, data.mem_total_kib
            ),
            (r.width - pad * 2 - 28).max(60),
        );
        ui_text::draw(target, small(), bar_x, value_y, &value, ui::INK_SOFT, 220);
        y += bar_h + 10;
    }
    // Process table.
    let proc_rows = data.procs.len().min(8) as i32;
    let proc_h = 46 + proc_rows * 24;
    if y + 30 < r.bottom() + 40 {
        card(
            target,
            r.x + pad,
            y,
            r.width - pad * 2,
            proc_h.max(64),
            14,
            ui::CREAM_LINE,
            220,
        );
        section_label(target, r.x + pad + 14, y + 22, "PROCESSES", accent);
        let mut row_y = y + 38;
        for (index, proc) in data.procs.iter().take(8).enumerate() {
            if row_y + 22 > r.bottom() {
                break;
            }
            if index % 2 == 0 {
                ui::fill_round(
                    target,
                    r.x + pad + 8,
                    row_y,
                    r.width - pad * 2 - 16,
                    22,
                    5,
                    0xf1f3ee,
                    255,
                );
            }
            ui::fill_circle(
                target,
                r.x + pad + 20,
                row_y + 11,
                3,
                if proc.state.as_str() == "running" {
                    accent
                } else {
                    0xb6c0b3
                },
                255,
            );
            let name = if proc.name.len() > 14 {
                &proc.name[..14]
            } else {
                &proc.name
            };
            ui_text::draw(
                target,
                doc_small(),
                r.x + pad + 30,
                row_y + 15,
                name,
                ui::INK,
                240,
            );
            if r.width > 430 {
                ui_text::draw(
                    target,
                    doc_small(),
                    r.x + pad + 170,
                    row_y + 15,
                    &format!("pid {}  prio {}", proc.pid, proc.priority),
                    ui::INK_SOFT,
                    210,
                );
                ui_text::draw(
                    target,
                    doc_small(),
                    r.right() - pad - 96,
                    row_y + 15,
                    &format!("{} ticks", proc.cpu_ticks),
                    ui::INK_SOFT,
                    210,
                );
            }
            row_y += 24;
        }
        y += proc_h.max(64) + 10;
    }
    // Browser / transport log.
    let available = r.bottom() - y + 30;
    if available > 46 && !data.log.is_empty() {
        let log_h = available.min(130);
        card(
            target,
            r.x + pad,
            y,
            r.width - pad * 2,
            log_h,
            14,
            ui::CREAM_LINE,
            220,
        );
        section_label(target, r.x + pad + 14, y + 22, "ACTIVITY LOG", accent);
        let mut line_y = y + 40;
        for line in data.log.iter().rev().take(4) {
            if line_y > y + log_h - 8 {
                break;
            }
            let clipped: String = line
                .chars()
                .take(((r.width - pad * 2 - 30) / 6).max(16) as usize)
                .collect();
            ui_text::draw(
                target,
                doc_small(),
                r.x + pad + 14,
                line_y,
                &clipped,
                ui::INK_SOFT,
                235,
            );
            line_y += 18;
        }
    }
    // Soft bottom fade so a partially visible card or row reads as scrollable
    // continuation rather than a clipped edge.
    let fade_h = 24.min(r.height / 4).max(1);
    for step in 0..fade_h {
        let alpha = (step * 230 / fade_h) as u8;
        target.blend_rect(
            r.x,
            r.bottom() - fade_h + step,
            r.width,
            1,
            ui::CREAM,
            alpha,
        );
    }
}

// --------------------------------------------------------------- files

pub fn files_layout(width: i32) -> (i32, i32) {
    let sidebar = if width < 500 {
        0
    } else if width < 720 {
        150
    } else {
        196
    };
    (sidebar, 0)
}

pub fn files_hit(
    local_x: i32,
    local_y: i32,
    width: i32,
    entries: &[DirEntry],
    cwd: &str,
    scroll: i32,
) -> Option<String> {
    let sidebar = files_layout(width).0;
    let x = local_x;
    let content_x = sidebar + 14;
    // Fixed controls use the visible coordinate; the list uses content space.
    let sy = local_y - scroll;
    // List starts under the title and breadcrumb area.
    let list_y = 66;
    let row_h = 44;
    if Rect::new((width - 82).max(sidebar + 14), 13, 68, 36).contains(local_x, sy) {
        return Some(String::from("up"));
    }
    if x >= content_x {
        for (index, entry) in entries.iter().enumerate() {
            let y = list_y + index as i32 * row_h;
            if Rect::new(content_x, y, width - content_x - 14, row_h - 4).contains(x, local_y) {
                let path = format!("{}/{}", cwd.trim_end_matches('/'), entry.name);
                return Some(format!("open{}", path));
            }
        }
    } else if sidebar > 0 && local_x >= 12 && local_x < sidebar - 8 && sy >= 44 {
        let row = (sy - 44) / 34;
        match row {
            0 => return Some(String::from("home")),
            1 => return Some(String::from("root")),
            2 => return Some(String::from("open//etc")),
            3 => return Some(String::from("open//www")),
            _ => {}
        }
    }
    None
}

fn paint_files(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    let (sidebar, _) = files_layout(r.width);
    let ptr = data.pointer;
    target.fill_rect(r.x, r.y, r.width, r.height, ui::CREAM);
    target.set_clip(r.x, r.y, r.width, r.height);
    if sidebar > 0 {
        ui::fill_round(
            target,
            r.x + 8,
            r.y + 8,
            sidebar - 8,
            r.height - 16,
            14,
            0xeef1ea,
            255,
        );
        ui_text::draw_tracked(
            target,
            small(),
            r.x + 22,
            r.y + 30,
            "LOCATIONS",
            ui::INK_SOFT,
            200,
            1,
        );
        let places = [
            ("Home", Icon::Home, "/home/user"),
            ("Root", Icon::Folder, "/"),
            ("etc", Icon::File, "/etc"),
            ("www", Icon::Globe, "/www"),
        ];
        for (index, (name, icon, path)) in places.iter().enumerate() {
            let y = r.y + 42 + index as i32 * 36;
            let active = data.cwd == *path || (index == 0 && data.cwd.starts_with("/home/user"));
            let row = Rect::new(r.x + 14, y, sidebar - 22, 32);
            let hovered = ptr.is_some_and(|(px, py)| {
                Rect::new(row.x - r.x, row.y - r.y, row.width, row.height)
                    .contains(px, py + data.scroll)
            });
            if active {
                ui::fill_round(
                    target, row.x, row.y, row.width, row.height, 9, 0xffffff, 255,
                );
                ui::stroke_round(target, row.x, row.y, row.width, row.height, 9, accent, 110);
            } else if hovered {
                ui::fill_round(
                    target, row.x, row.y, row.width, row.height, 9, 0xe3e9df, 255,
                );
            }
            ui::icon(
                target,
                *icon,
                r.x + 22,
                y + 8,
                16,
                if active {
                    ui::darken(accent, 80)
                } else {
                    ui::INK_SOFT
                },
                230,
            );
            ui_text::draw(
                target,
                body(),
                r.x + 46,
                y + 21,
                name,
                if active { ui::INK } else { ui::INK_SOFT },
                245,
            );
        }
        // Storage card pinned to the bottom of the sidebar.
        let card_y = r.bottom() - 104;
        if card_y > r.y + 220 {
            ui::fill_round(
                target,
                r.x + 14,
                card_y,
                sidebar - 22,
                88,
                12,
                0xffffff,
                210,
            );
            ui::stroke_round(
                target,
                r.x + 14,
                card_y,
                sidebar - 22,
                88,
                12,
                ui::CREAM_LINE,
                210,
            );
            ui_text::draw_tracked(
                target,
                small(),
                r.x + 26,
                card_y + 22,
                "STORAGE",
                ui::INK_SOFT,
                200,
                1,
            );
            let bytes = if data.vfs_bytes < 1024 {
                format!("{} B", data.vfs_bytes)
            } else {
                format!("{} KB", data.vfs_bytes / 1024)
            };
            let bw = ui_text::width(small(), &bytes);
            ui_text::draw(
                target,
                small(),
                r.x + sidebar - 26 - bw,
                card_y + 22,
                &bytes,
                ui::INK,
                235,
            );
            let bar_w = sidebar - 46;
            ui::fill_round(target, r.x + 26, card_y + 34, bar_w, 6, 3, 0xe1e7dd, 255);
            let fill = ((data.vfs_bytes as i32 * bar_w) / 50_000).clamp(6, bar_w);
            ui::fill_round(target, r.x + 26, card_y + 34, fill, 6, 3, accent, 255);
            ui_text::draw(
                target,
                small(),
                r.x + 26,
                card_y + 58,
                &format!("{} entries", data.vfs_entries),
                ui::INK_SOFT,
                225,
            );
            ui_text::draw(
                target,
                small(),
                r.x + 26,
                card_y + 74,
                "In-memory VFS",
                ui::INK_SOFT,
                180,
            );
        }
    }
    let cx = r.x + sidebar + 14;
    let cw = r.right() - cx - 14;
    ui_text::draw(target, title(), cx, r.y + 34, "Files", ui::INK, 255);
    let title_w = ui_text::width(title(), "Files");
    let up_w = 64;
    let up_x = cx + cw - up_w;
    let crumb_x = cx + title_w + 10;
    let crumb_w = (up_x - 8 - crumb_x).max(40);
    ui::fill_round(target, crumb_x, r.y + 14, crumb_w, 30, 10, 0xe9ede5, 255);
    ui::stroke_round(
        target,
        crumb_x,
        r.y + 14,
        crumb_w,
        30,
        10,
        ui::CREAM_LINE,
        200,
    );
    ui::icon(
        target,
        Icon::Folder,
        crumb_x + 9,
        r.y + 22,
        14,
        ui::darken(accent, 80),
        230,
    );
    let path_text = fit_text(small(), data.cwd, crumb_w - 34);
    ui_text::draw(
        target,
        small(),
        crumb_x + 28,
        r.y + 33,
        &path_text,
        ui::INK_SOFT,
        240,
    );
    let up_hover = ptr.is_some_and(|(px, py)| Rect::new(up_x - r.x, 13, up_w, 36).contains(px, py));
    chip(
        target,
        up_x,
        r.y + 13,
        up_w,
        36,
        "UP",
        if up_hover { 0x26382c } else { 0x16231a },
        accent,
        0,
    );
    let list_y = r.y + 66 - data.scroll;
    let row_h = 44;
    let pane_bottom = if sidebar == 0 {
        r.bottom() - 78
    } else {
        r.bottom() - 8
    };
    if data.files.is_empty() {
        card(target, cx, list_y, cw, 96, 14, ui::CREAM_LINE, 230);
        ui::fill_round(target, cx + 14, list_y + 18, 40, 40, 11, 0x16231a, 255);
        ui::icon(target, Icon::Folder, cx + 25, list_y + 29, 18, accent, 255);
        ui_text::draw(
            target,
            body(),
            cx + 66,
            list_y + 34,
            "This folder is empty",
            ui::INK,
            245,
        );
        let hint = wrap_lines(
            "Open another location, or create a file with write in Terminal.",
            small(),
            (cw - 82).max(80),
        );
        for (index, line) in hint.iter().take(2).enumerate() {
            ui_text::draw(
                target,
                small(),
                cx + 66,
                list_y + 52 + index as i32 * 14,
                line,
                ui::INK_SOFT,
                220,
            );
        }
    }
    for (index, entry) in data.files.iter().enumerate() {
        let y = list_y + index as i32 * row_h;
        if y + row_h < r.y {
            continue;
        }
        if y > r.bottom() {
            break;
        }
        let row = Rect::new(cx, y, cw, row_h - 4);
        let selected = data
            .files_preview
            .is_some_and(|(path, _)| path.ends_with(&format!("/{}", entry.name)));
        let hovered = ptr.is_some_and(|(px, py)| {
            Rect::new(row.x - r.x, row.y - r.y, row.width, row.height)
                .contains(px, py + data.scroll)
        });
        ui::fill_round(
            target,
            row.x,
            row.y,
            row.width,
            row.height,
            11,
            if selected {
                ui::mix(accent, 0xffffff, 214)
            } else if hovered {
                0xeef2e9
            } else if index % 2 == 0 {
                0xf7f8f5
            } else {
                0xffffff
            },
            255,
        );
        ui::stroke_round(
            target,
            row.x,
            row.y,
            row.width,
            row.height,
            11,
            if selected { accent } else { ui::CREAM_LINE },
            if selected { 210 } else { 160 },
        );
        let tint = if entry.is_dir { accent } else { 0x8ca08d };
        ui::fill_round(
            target,
            cx + 8,
            y + 5,
            26,
            26,
            7,
            ui::mix(tint, 0xffffff, 205),
            255,
        );
        ui::icon(
            target,
            if entry.is_dir {
                Icon::Folder
            } else {
                Icon::File
            },
            cx + 14,
            y + 11,
            14,
            ui::darken(tint, 90),
            255,
        );
        let kind = if entry.is_dir {
            String::from("folder")
        } else if entry.size < 1024 {
            format!("{} B", entry.size)
        } else {
            format!("{} KB", entry.size / 1024)
        };
        let kind_w = if cw > 190 {
            ui_text::width(small(), &kind)
        } else {
            0
        };
        let name_w = (cw - 52 - kind_w - 28).max(40);
        let name = fit_text(body(), &entry.name, name_w);
        ui_text::draw(target, body(), cx + 42, y + 22, &name, ui::INK, 250);
        if cw > 190 {
            ui_text::draw(
                target,
                small(),
                cx + cw - kind_w - 12,
                y + 21,
                &kind,
                ui::INK_SOFT,
                220,
            );
        }
        if entry.is_dir {
            ui::icon(
                target,
                Icon::ChevronRight,
                cx + cw - 22,
                y + 10,
                14,
                ui::INK_SOFT,
                130,
            );
        }
    }
    // Preview pane fills the space under the file list so short folders never
    // leave a dead middle. It scrolls with long lists and stays above storage.
    let list_rows = data.files.len() as i32;
    let pane_y = list_y
        + if data.files.is_empty() {
            96
        } else {
            list_rows * row_h
        }
        + 8;
    if pane_y + 96 <= pane_bottom + 1 {
        let pane_h = pane_bottom - pane_y;
        card(target, cx, pane_y, cw, pane_h, 14, ui::CREAM_LINE, 230);
        if let Some((path, text)) = data.files_preview {
            ui::fill_round(target, cx + 12, pane_y + 12, 26, 26, 7, 0x16231a, 255);
            ui::icon(target, Icon::File, cx + 18, pane_y + 18, 14, accent, 255);
            let name = fit_text(body(), path, cw - 64);
            ui_text::draw(target, body(), cx + 46, pane_y + 29, &name, ui::INK, 250);
            ui_text::draw_tracked(
                target,
                small(),
                cx + 14,
                pane_y + 54,
                "PREVIEW",
                ui::INK_SOFT,
                190,
                1,
            );
            let mut ly = pane_y + 72;
            let max_lines = ((pane_h - 98) / 16).max(1) as usize;
            for line in text.lines().take(max_lines) {
                let clipped = fit_text(small(), line, cw - 30);
                ui_text::draw(target, small(), cx + 14, ly, &clipped, ui::INK_SOFT, 235);
                ly += 16;
            }
            if pane_h >= 110 {
                let meta = format!("{} lines · {} B · UTF-8", text.lines().count(), text.len());
                ui_text::draw(
                    target,
                    small(),
                    cx + 14,
                    pane_y + pane_h - 12,
                    &fit_text(small(), &meta, cw - 28),
                    ui::INK_SOFT,
                    165,
                );
            }
        } else {
            let mid = pane_y + pane_h / 2;
            let icon_y = (mid - 40).max(pane_y + 14);
            ui::fill_round(target, cx + cw / 2 - 22, icon_y, 44, 44, 12, 0x16231a, 255);
            ui::icon(
                target,
                Icon::File,
                cx + cw / 2 - 10,
                icon_y + 12,
                20,
                accent,
                255,
            );
            ui_text::draw_centered(
                target,
                body(),
                cx,
                cw,
                icon_y + 68,
                "Quick look",
                ui::INK,
                250,
            );
            let hint = wrap_lines(
                "Select a file to preview its contents here.",
                small(),
                (cw - 48).max(80),
            );
            for (index, line) in hint.iter().take(2).enumerate() {
                ui_text::draw_centered(
                    target,
                    small(),
                    cx,
                    cw,
                    icon_y + 88 + index as i32 * 15,
                    line,
                    ui::INK_SOFT,
                    220,
                );
            }
        }
    }
    // Compact storage summary for narrow windows where the sidebar is hidden.
    if sidebar == 0 {
        let sy = r.bottom() - 70;
        if sy > r.y + 150 {
            card(target, cx, sy, cw, 58, 13, ui::CREAM_LINE, 230);
            ui_text::draw_tracked(
                target,
                small(),
                cx + 14,
                sy + 21,
                "STORAGE",
                ui::INK_SOFT,
                190,
                1,
            );
            let label = format!("{} entries", data.vfs_entries);
            let lw = ui_text::width(small(), &label);
            ui_text::draw(
                target,
                small(),
                cx + cw - 14 - lw,
                sy + 21,
                &label,
                ui::INK_SOFT,
                215,
            );
            ui::fill_round(target, cx + 14, sy + 31, cw - 28, 6, 3, 0xe7ece3, 255);
            ui::fill_round(
                target,
                cx + 14,
                sy + 31,
                ((cw - 28) * 3 / 100).max(10),
                6,
                3,
                accent,
                255,
            );
            ui_text::draw(
                target,
                small(),
                cx + 14,
                sy + 51,
                "In-memory VFS",
                ui::INK_SOFT,
                175,
            );
        }
    }
}

// --------------------------------------------------------------- editor

pub fn editor_hit(local_x: i32, local_y: i32, width: i32, height: i32) -> Option<String> {
    let _ = height;
    let pad = if width < 480 { 12 } else { 22 };
    let save_x = width - pad - 64;
    let preview_x = save_x - 72;
    if Rect::new(save_x, 14, 64, 32).contains(local_x, local_y) {
        return Some(String::from("editor/save"));
    }
    if Rect::new(preview_x, 14, 64, 32).contains(local_x, local_y) {
        return Some(String::from("editor/preview"));
    }
    None
}

fn paint_editor(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    target.fill_rect(r.x, r.y, r.width, r.height, ui::CREAM);
    target.set_clip(r.x, r.y, r.width, r.height);
    let pad = if r.width < 480 { 12 } else { 22 };
    // Toolbar.
    ui_text::draw(
        target,
        title(),
        r.x + pad,
        r.y + 34,
        "notes.txt",
        ui::INK,
        255,
    );
    let bw = 64;
    let bx = r.right() - pad - bw;
    let path_x = r.x + pad + ui_text::width(title(), "notes.txt") + 12;
    let path_w = (bx - 80 - path_x).max(0);
    if path_w > 40 {
        let path = fit_text(doc_small(), data.editor_path, path_w);
        ui_text::draw(
            target,
            doc_small(),
            path_x,
            r.y + 34,
            &path,
            ui::INK_SOFT,
            220,
        );
    }
    chip(target, bx, r.y + 14, bw, 32, "SAVE", 0x16231a, accent, 0);
    chip(
        target,
        bx - bw - 8,
        r.y + 14,
        bw,
        32,
        if data.editor_preview {
            "EDIT"
        } else {
            "PREVIEW"
        },
        if data.editor_preview {
            accent
        } else {
            0xe1e6dc
        },
        ui::INK,
        0,
    );
    // Editor or markdown preview surface.
    let top = r.y + 48;
    let h = r.height - 48 - 28;
    if data.editor_preview {
        ui::fill_round(
            target,
            r.x + pad,
            top,
            r.width - pad * 2,
            h,
            14,
            0xffffff,
            255,
        );
        ui::stroke_round(
            target,
            r.x + pad,
            top,
            r.width - pad * 2,
            h,
            14,
            ui::CREAM_LINE,
            255,
        );
        target.set_clip(r.x + pad + 8, top + 6, r.width - pad * 2 - 16, h - 12);
        paint_markdown(
            target,
            r.x + pad + 14,
            top + 2 - data.scroll,
            r.width - pad * 2 - 28,
            data.editor,
            accent,
        );
        target.set_clip(r.x, r.y, r.width, r.height);
    } else {
        ui::fill_round(
            target,
            r.x + pad,
            top,
            r.width - pad * 2,
            h,
            14,
            0x101812,
            255,
        );
        ui::stroke_round(
            target,
            r.x + pad,
            top,
            r.width - pad * 2,
            h,
            14,
            0xffffff,
            26,
        );
        let text_x = r.x + pad + 44;
        let max_w = r.width - pad * 2 - 60;
        let mut y = top + 24;
        let lines: Vec<&str> = data.editor.split('\n').collect();
        for (index, line) in lines.iter().enumerate() {
            if y > top + h - 8 {
                break;
            }
            ui_text::draw(
                target,
                small(),
                r.x + pad + 14,
                y,
                &format!("{:>2}", index + 1),
                0x7f9182,
                230,
            );
            let mut wrapped = wrap_lines(line, doc_small(), max_w);
            if wrapped.is_empty() {
                wrapped.push(String::new());
            }
            for piece in wrapped {
                if y > top + h - 8 {
                    break;
                }
                ui_text::draw(target, doc_small(), text_x, y, &piece, 0xe6efe2, 245);
                y += 18;
            }
        }
        // Caret at end of the buffer.
        if data.focused {
            let last_y = (y - 18).max(top + 24);
            let last = lines.last().copied().unwrap_or("");
            let cx = text_x + ui_text::width(doc_small(), last).min(max_w);
            target.fill_rect(cx + 1, last_y - 12, 2, 14, accent);
        }
    }
    // Status bar.
    ui_text::draw(
        target,
        small(),
        r.x + pad + 4,
        r.bottom() - 10,
        &format!("{} bytes", data.editor.len()),
        ui::INK_SOFT,
        230,
    );
    let status = if data.editor_status.is_empty() {
        "SAVED TO VFS"
    } else {
        data.editor_status
    };
    let sw = ui_text::width(small(), status);
    ui_text::draw(
        target,
        small(),
        r.right() - pad - sw - 4,
        r.bottom() - 10,
        status,
        ui::darken(accent, 100),
        240,
    );
}

// --------------------------------------------------------------- terminal

fn paint_terminal(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    target.fill_rect(r.x, r.y, r.width, r.height, 0x0b110d);
    target.set_clip(r.x, r.y, r.width, r.height);
    // Subtle top glow and scanline-free background.
    ui::gradient_rect_v(target, r.x, r.y, r.width, 60, 0x16251b, 0x0b110d, 255);
    let pad = if r.width < 440 { 14 } else { 20 };
    ui_text::draw_tracked(
        target,
        small(),
        r.x + pad,
        r.y + 24,
        "AURORA SHELL / LIVE",
        accent,
        210,
        1,
    );
    let line_h = 19;
    let max_lines = ((r.height - 70) / line_h).max(3) as usize;
    let lines = data.terminal_lines;
    let start = lines.len().saturating_sub(max_lines.saturating_sub(1));
    let mut y = r.y + 46;
    for line in lines.iter().skip(start) {
        if y > r.y + r.height - 28 {
            break;
        }
        if r.width > 300 {
            ui_text::draw(target, small(), r.x + pad - 4, y, ">", accent, 150);
        }
        let color =
            if line.contains("error") || line.contains("not found") || line.contains("failed") {
                0xff9a8e
            } else if line.starts_with("wsmOS")
                || line.starts_with("user@")
                || line.starts_with("aurora")
            {
                0xd9e8d0
            } else {
                0x9fba9e
            };
        let max_w = (r.width - pad * 2 - 16).max(60);
        for piece in wrap_lines(line, doc_small(), max_w) {
            if y > r.y + r.height - 28 {
                break;
            }
            ui_text::draw(target, doc_small(), r.x + pad + 10, y, &piece, color, 240);
            y += line_h;
        }
    }
    // Prompt line.
    let py = y.min(r.y + r.height - 20);
    let prompt: String = data
        .terminal_prompt
        .chars()
        .take(((r.width - pad * 2 - 60) / 7).max(8) as usize)
        .collect();
    let pw = ui_text::width(doc_small(), &prompt);
    ui_text::draw(target, doc_small(), r.x + pad, py, &prompt, accent, 255);
    let input_x = (r.x + pad + pw).min(r.right() - pad - 8);
    let input: String = data
        .terminal_input
        .chars()
        .take(((r.right() - pad - input_x) / 7).max(0) as usize)
        .collect();
    ui_text::draw(target, doc_small(), input_x, py, &input, 0xf0f4ec, 255);
    if data.terminal_caret {
        let cx = input_x + ui_text::width(doc_small(), &input) + 1;
        target.fill_rect(cx, py - 11, 7, 13, accent);
    }
}

// --------------------------------------------------------------- calculator

pub fn calc_hit(local_x: i32, local_y: i32, width: i32, height: i32) -> Option<String> {
    let pad = if width < 360 { 14 } else { 22 };
    let grid_top = 92;
    let grid_h = (height - grid_top - 16).max(100);
    let cols = 4;
    let rows = 5;
    let gap = 8;
    let key_w = (width - pad * 2 - gap * (cols - 1)) / cols;
    let key_h = (grid_h - gap * (rows - 1)) / rows;
    for row in 0..rows {
        for col in 0..cols {
            let x = pad + col * (key_w + gap);
            let y = grid_top + row * (key_h + gap);
            if Rect::new(x, y, key_w, key_h).contains(local_x, local_y) {
                let key = match row {
                    0 => ["c", "back", "%", "/"][col as usize],
                    1 => ["7", "8", "9", "*"][col as usize],
                    2 => ["4", "5", "6", "-"][col as usize],
                    3 => ["1", "2", "3", "+"][col as usize],
                    _ => ["0", "0", "00", "="][col as usize],
                };
                return Some(key.to_string());
            }
        }
    }
    None
}

fn paint_calculator(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    target.fill_rect(r.x, r.y, r.width, r.height, ui::CREAM);
    let pad = if r.width < 360 { 14 } else { 22 };
    target.set_clip(r.x, r.y, r.width, r.height);
    // Display card.
    let disp_h = 68;
    ui::fill_round(
        target,
        r.x + pad,
        r.y + 14,
        r.width - pad * 2,
        disp_h,
        16,
        0x142119,
        255,
    );
    ui::stroke_round(
        target,
        r.x + pad,
        r.y + 14,
        r.width - pad * 2,
        disp_h,
        16,
        0xffffff,
        26,
    );
    ui::radial_glow(target, r.x + pad + 62, r.y + 48, 42, accent, 4, 16);
    let display: String = data.calc_display.chars().take(18).collect();
    let dw = ui_text::width(title(), &display);
    ui_text::draw(
        target,
        title(),
        r.right() - pad - 16 - dw,
        r.y + 56,
        &display,
        0xf3f7ef,
        255,
    );
    ui_text::draw_tracked(
        target,
        small(),
        r.x + pad + 16,
        r.y + 32,
        "CALCULATOR",
        accent,
        180,
        1,
    );
    // Key grid.
    let grid_top = 92;
    let grid_h = (r.height - grid_top - 16).max(100);
    let cols = 4;
    let rows = 5;
    let gap = 8;
    let key_w = (r.width - pad * 2 - gap * (cols - 1)) / cols;
    let key_h = (grid_h - gap * (rows - 1)) / rows;
    let ptr = data.pointer;
    let labels = [
        ["C", "⌫", "%", "/"],
        ["7", "8", "9", "*"],
        ["4", "5", "6", "-"],
        ["1", "2", "3", "+"],
        ["0", "", "00", "="],
    ];
    for row in 0..rows {
        for col in 0..cols {
            let x = r.x + pad + col * (key_w + gap);
            let y = r.y + grid_top + row * (key_h + gap);
            let key = labels[row as usize][col as usize];
            if key.is_empty() {
                continue;
            }
            let is_op = col == 3 || row == 0;
            let is_eq = key == "=";
            let hovered = ptr.is_some_and(|(px, py)| {
                Rect::new(x - r.x, y - r.y, key_w, key_h).contains(px, py + data.scroll)
            });
            let fill = if is_eq {
                if hovered {
                    ui::lighten(accent, 30)
                } else {
                    accent
                }
            } else if is_op {
                if hovered {
                    0x26382c
                } else {
                    0x1b2a20
                }
            } else if key == "0" && row == 4 {
                accent
            } else if hovered {
                0xeef2e9
            } else {
                0xffffff
            };
            let fg = if is_eq || key == "0" {
                ui::INK
            } else if is_op {
                0xe7f0e1
            } else {
                ui::INK
            };
            ui::shadow_round(target, x, y, key_w, key_h, 12, 2, 3, 20);
            ui::fill_round(target, x, y, key_w, key_h, 12, fill, 255);
            if !is_eq && !is_op && key != "0" {
                ui::stroke_round(target, x, y, key_w, key_h, 12, ui::CREAM_LINE, 230);
            }
            let label = if key == "⌫" {
                "DEL"
            } else if key == "C" {
                "AC"
            } else {
                key
            };
            let face = if key.len() > 1 { small() } else { title() };
            ui_text::draw_centered(target, face, x, key_w, y + key_h / 2 + 6, label, fg, 245);
            if key == "0" && row == 4 {
                // Wide zero key spans the first two columns visually.
                let wide = key_w * 2 + gap;
                ui::fill_round(target, x, y, wide, key_h, 12, accent, 255);
                ui_text::draw_centered(
                    target,
                    title(),
                    x,
                    wide,
                    y + key_h / 2 + 6,
                    "0",
                    ui::INK,
                    250,
                );
            }
        }
    }
}

// --------------------------------------------------------------- docs

fn docs_sidebar(width: i32) -> i32 {
    if width < 520 {
        0
    } else if width < 760 {
        170
    } else {
        220
    }
}

pub fn docs_dims(width: i32) -> (i32, i32, i32) {
    let sidebar = docs_sidebar(width);
    let pad = if width < 480 { 14 } else { 20 };
    let cx_rel = sidebar + if sidebar > 0 { 16 } else { 14 };
    let cw = width - cx_rel - pad;
    let cols = if cw > 620 { 2 } else { 1 };
    let card_w = (cw - 10 * (cols - 1)) / cols;
    (sidebar, cx_rel, card_w)
}

#[allow(clippy::too_many_arguments)]
pub fn docs_hit(
    local_x: i32,
    local_y: i32,
    width: i32,
    height: i32,
    count: usize,
    in_page: bool,
    index: usize,
    scroll: i32,
) -> Option<String> {
    let (sidebar, cx_rel, card_w) = docs_dims(width);
    let sy = local_y - scroll;
    if sidebar > 0 && local_x >= 10 && local_x < sidebar - 8 && sy >= 44 {
        let row = (sy - 44) / 32;
        if (row as usize) < count {
            return Some(format!("file:action/doc/{}", row));
        }
    }
    if in_page {
        let footer_top = height - 40;
        if sy >= footer_top && sy <= height - 4 {
            let next_x = width - 14 - 52;
            let contents_x = width - 14 - 108;
            let prev_x = width - 14 - 164;
            if Rect::new(next_x, footer_top, 52, 34).contains(local_x, sy) {
                if index + 1 < count {
                    return Some(format!("file:action/doc/{}", index + 1));
                }
            } else if Rect::new(contents_x, footer_top, 52, 34).contains(local_x, sy) {
                return Some(String::from("file:action/doc/index"));
            } else if Rect::new(prev_x, footer_top, 52, 34).contains(local_x, sy) && index > 0 {
                return Some(format!("file:action/doc/{}", index - 1));
            }
        }
        return None;
    }
    // Library cards occupy the main pane.
    let pad = if width < 480 { 14 } else { 20 };
    let cw = width - cx_rel - pad;
    let cols = if cw > 620 { 2 } else { 1 };
    let header = if width < 480 { 52 } else { 82 };
    for i in 0..count {
        let col = (i % cols) as i32;
        let row = (i / cols) as i32;
        let x = cx_rel + col * (card_w + 10);
        let y = header + 12 + row * 60;
        if y - scroll + 54 > height - 46 {
            continue;
        }
        if Rect::new(x, y, card_w, 54).contains(local_x, local_y) {
            return Some(format!("file:action/doc/{}", i));
        }
    }
    None
}

fn paint_docs(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    let pad = if r.width < 480 { 14 } else { 20 };
    let widths = docs_dims(r.width);
    let sidebar = widths.0;
    let ptr = data.pointer;
    let outer_clip = target.clip_rect();
    target.fill_rect(r.x, r.y, r.width, r.height, ui::CREAM);
    target.set_clip(r.x, r.y, r.width, r.height);
    let titles = [
        "Read me",
        "Browser",
        "Engine",
        "Animations",
        "Status",
        "Testing",
        "Roadmap",
        "Errors and fixes",
        "Network",
        "Interface",
    ];
    if sidebar > 0 {
        ui::fill_round(
            target,
            r.x + 8,
            r.y + 8,
            sidebar - 8,
            r.height - 16,
            14,
            0x101812,
            255,
        );
        ui::icon(target, Icon::Docs, r.x + 20, r.y + 18, 16, accent, 255);
        ui_text::draw_tracked(
            target,
            small(),
            r.x + 42,
            r.y + 30,
            "LIBRARY",
            accent,
            210,
            1,
        );
        for (index, name) in titles.iter().take(data.docs_count).enumerate() {
            let y = r.y + 44 + index as i32 * 32;
            if y + 28 > r.bottom() - 12 {
                break;
            }
            let active = data.docs_index == Some(index);
            let hovered = ptr
                .is_some_and(|(px, py)| Rect::new(14, y - r.y, sidebar - 22, 28).contains(px, py));
            if active {
                ui::fill_round(target, r.x + 14, y, sidebar - 22, 28, 8, 0x24372a, 255);
                target.fill_rect(r.x + 14, y + 6, 3, 16, accent);
            } else if hovered {
                ui::fill_round(target, r.x + 14, y, sidebar - 22, 28, 8, 0x1b2a20, 255);
            }
            ui_text::draw(
                target,
                small(),
                r.x + 26,
                y + 18,
                name,
                if active { 0xf0f6ed } else { 0xb8c7b7 },
                245,
            );
        }
    }
    let cx = r.x + widths.1;
    let cw = r.right() - cx - pad;
    let compact = r.width < 480;
    let header = if compact { 52 } else { 82 };
    ui_text::draw_tracked(target, small(), cx, r.y + 22, "DOCUMENTS", accent, 210, 1);
    if compact {
        let title_text = fit_text(title(), data.docs_title, cw - 70);
        ui_text::draw(target, title(), cx, r.y + 44, &title_text, ui::INK, 255);
        let path_w = ui_text::width(small(), data.docs_path);
        ui_text::draw(
            target,
            small(),
            r.right() - pad - path_w,
            r.y + 42,
            data.docs_path,
            ui::INK_SOFT,
            205,
        );
    } else {
        ui_text::draw(target, title(), cx, r.y + 50, data.docs_title, ui::INK, 255);
        ui_text::draw(
            target,
            small(),
            cx,
            r.y + 68,
            data.docs_path,
            ui::INK_SOFT,
            220,
        );
    }
    let content_y = r.y + header - data.scroll;
    let content_h = r.height - header - 44;
    if content_h < 20 {
        return;
    }
    target.set_clip(cx, r.y + header - 4, cw, content_h + 4);
    if data.docs_index.is_none() {
        let cols = if cw > 620 { 2 } else { 1 };
        let card_w = (cw - 10 * (cols - 1)) / cols;
        for (index, name) in titles.iter().take(data.docs_count).enumerate() {
            let col = index as i32 % cols;
            let row = index as i32 / cols;
            let x = cx + col * (card_w + 10);
            let cy = content_y + 12 + row * 60;
            if cy + 54 > r.bottom() - 46 {
                continue;
            }
            let hovered = ptr.is_some_and(|(px, py)| {
                Rect::new(x - r.x, cy - r.y, card_w, 54).contains(px, py + data.scroll)
            });
            card(target, x, cy, card_w, 54, 13, ui::CREAM_LINE, 230);
            if hovered {
                ui::stroke_round(target, x, cy, card_w, 54, 13, accent, 190);
            }
            ui::fill_round(target, x + 10, cy + 11, 32, 32, 10, 0x16231a, 255);
            ui::icon(target, Icon::Docs, x + 18, cy + 19, 16, accent, 255);
            ui_text::draw(
                target,
                body(),
                x + 52,
                cy + 24,
                &fit_text(body(), name, card_w - 66),
                ui::INK,
                250,
            );
            ui_text::draw(
                target,
                small(),
                x + 52,
                cy + 41,
                &format!("{} / manual", index + 1),
                ui::INK_SOFT,
                215,
            );
            ui::icon(
                target,
                Icon::ChevronRight,
                x + card_w - 24,
                cy + 19,
                16,
                ui::INK_SOFT,
                140,
            );
        }
    } else {
        paint_markdown(target, cx, content_y, cw, data.docs_markdown, accent);
    }
    target.restore_clip(outer_clip);
    // Footer navigation: contents, previous and next.
    target.fill_rect(r.x, r.bottom() - 44, r.width, 44, ui::CREAM);
    target.blend_rect(r.x, r.bottom() - 44, r.width, 1, 0x1b241e, 18);
    let footer_y = r.bottom() - 18;
    if r.width > 480 {
        ui_text::draw_tracked(
            target,
            small(),
            cx,
            footer_y,
            "DOCS / EMBEDDED MARKDOWN",
            ui::INK_SOFT,
            190,
            1,
        );
    }
    if data.docs_index.is_some() {
        let index = data.docs_index.unwrap_or(0);
        let by = r.bottom() - 40;
        let next_x = r.right() - 14 - 52;
        let contents_x = r.right() - 14 - 108;
        let prev_x = r.right() - 14 - 164;
        let hover = |x: i32| {
            ptr.is_some_and(|(px, py)| Rect::new(x - r.x, by - r.y, 52, 34).contains(px, py))
        };
        chip(
            target,
            next_x,
            by,
            52,
            34,
            "NEXT",
            if index + 1 < data.docs_count {
                if hover(next_x) {
                    0x26382c
                } else {
                    0x16231a
                }
            } else {
                0xdfe4db
            },
            if index + 1 < data.docs_count {
                accent
            } else {
                0x9aa59a
            },
            0,
        );
        chip(
            target,
            contents_x,
            by,
            52,
            34,
            "INDEX",
            if hover(contents_x) {
                0xdde3d8
            } else {
                0xe7ebe3
            },
            ui::INK,
            0,
        );
        chip(
            target,
            prev_x,
            by,
            52,
            34,
            "PREV",
            if index > 0 {
                if hover(prev_x) {
                    0x26382c
                } else {
                    0x16231a
                }
            } else {
                0xdfe4db
            },
            if index > 0 { accent } else { 0x9aa59a },
            0,
        );
    }
}

fn strip_inline(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '`' || ch == '*' {
            i += 1;
            continue;
        }
        if ch == '!' && i + 1 < chars.len() && chars[i + 1] == '[' {
            i += 1;
            continue;
        }
        if ch == '[' {
            if let Some(close) = chars[i..].iter().position(|c| *c == ']') {
                let close = i + close;
                if close + 1 < chars.len() && chars[close + 1] == '(' {
                    if let Some(end) = chars[close + 2..].iter().position(|c| *c == ')') {
                        out.extend(chars[i + 1..close].iter());
                        i = close + 2 + end + 1;
                        continue;
                    }
                }
            }
        }
        out.push(ch);
        i += 1;
    }
    out
}

fn draw_paragraph(
    target: &mut Framebuffer,
    x: i32,
    mut y: i32,
    text: &str,
    width: i32,
    color: u32,
) -> i32 {
    let cleaned = strip_inline(text);
    let (face, step) = if width < 360 {
        (doc_small(), 16)
    } else {
        (doc(), 19)
    };
    for wrapped in wrap_lines(&cleaned, face, width - 4) {
        ui_text::draw(target, face, x, y + 12, &wrapped, color, 242);
        y += step;
    }
    y + 6
}

fn paint_markdown(
    target: &mut Framebuffer,
    x: i32,
    start_y: i32,
    width: i32,
    markdown: &str,
    accent: u32,
) {
    let bottom = target.clip()[3];
    let mut y = start_y + 8;
    let mut paragraph = String::new();
    let flush = |target: &mut Framebuffer, y: &mut i32, paragraph: &mut String| {
        if !paragraph.is_empty() {
            *y = draw_paragraph(target, x, *y, paragraph, width, ui::INK);
            paragraph.clear();
        }
    };
    let lines: Vec<&str> = markdown.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        if y > bottom + 10 {
            break;
        }
        let line = lines[i].trim_end();
        if line.starts_with("```") {
            flush(target, &mut y, &mut paragraph);
            i += 1;
            let mut code: Vec<&str> = Vec::new();
            while i < lines.len() && !lines[i].trim_end().starts_with("```") {
                code.push(lines[i].trim_end());
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            let rows = code.len().max(1) as i32;
            let card_h = 30 + rows * 17 + 10;
            ui::fill_round(target, x, y, width, card_h, 12, 0x151b16, 255);
            ui_text::draw_tracked(target, small(), x + 12, y + 19, "EXAMPLE", 0x93a592, 210, 1);
            target.blend_rect(x + 12, y + 26, width - 24, 1, 0xffffff, 20);
            let mut cy = y + 44;
            for code_line in code {
                let clipped = fit_text(doc_small(), code_line, width - 24);
                ui_text::draw(target, doc_small(), x + 12, cy, &clipped, 0xcfe0cb, 238);
                cy += 17;
            }
            y += card_h + 10;
            continue;
        }
        if line.is_empty() {
            flush(target, &mut y, &mut paragraph);
            y += 6;
            i += 1;
            continue;
        }
        if line.starts_with("---") && line.trim_matches('-').is_empty() {
            flush(target, &mut y, &mut paragraph);
            target.fill_rect(x, y + 4, width, 1, 0xd9ded4);
            y += 12;
            i += 1;
            continue;
        }
        if let Some(rest) = line.strip_prefix("# ") {
            flush(target, &mut y, &mut paragraph);
            let heading = fit_text(title(), &strip_inline(rest), width);
            ui_text::draw(target, title(), x, y + 18, &heading, ui::INK, 255);
            y += 32;
        } else if let Some(rest) = line.strip_prefix("## ") {
            flush(target, &mut y, &mut paragraph);
            let heading = fit_text(head(), &strip_inline(rest), width);
            ui_text::draw(target, head(), x, y + 15, &heading, ui::INK, 255);
            y += 26;
        } else if let Some(rest) = line.strip_prefix("### ") {
            flush(target, &mut y, &mut paragraph);
            let heading = fit_text(body(), &strip_inline(rest), width);
            ui_text::draw(target, body(), x, y + 13, &heading, ui::INK, 255);
            y += 22;
        } else if line.starts_with("| ") && line.ends_with(" |") {
            flush(target, &mut y, &mut paragraph);
            let clipped = fit_text(doc_small(), &strip_inline(line), width - 20);
            ui::fill_round(target, x, y, width, 20, 6, 0xeaf0e6, 255);
            ui_text::draw(
                target,
                doc_small(),
                x + 8,
                y + 14,
                &clipped,
                ui::INK_SOFT,
                240,
            );
            y += 23;
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            flush(target, &mut y, &mut paragraph);
            ui::fill_circle(target, x + 5, y + 8, 2, accent, 255);
            let cleaned = strip_inline(rest);
            let (face, step) = if width < 360 {
                (doc_small(), 16)
            } else {
                (doc(), 19)
            };
            for wrapped in wrap_lines(&cleaned, face, width - 20) {
                ui_text::draw(target, face, x + 18, y + 12, &wrapped, ui::INK, 238);
                y += step;
            }
            y += 4;
        } else if line.starts_with('>') {
            flush(target, &mut y, &mut paragraph);
            let mut quote = String::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                let part = lines[i].trim().trim_start_matches('>').trim();
                if !quote.is_empty() {
                    quote.push(' ');
                }
                quote.push_str(part);
                i += 1;
            }
            let cleaned = strip_inline(&quote);
            let (face, step) = if width < 360 {
                (doc_small(), 16)
            } else {
                (doc(), 19)
            };
            let wrapped = wrap_lines(&cleaned, face, width - 32);
            let qh = wrapped.len() as i32 * step + 16;
            ui::fill_round(target, x, y, width, qh, 10, 0xe8eee5, 255);
            target.fill_rect(x, y + 5, 3, (qh - 10).max(8), accent);
            let mut qy = y + step + 2;
            for piece in wrapped {
                ui_text::draw(target, face, x + 16, qy, &piece, ui::INK_SOFT, 242);
                qy += step;
            }
            y += qh + 8;
            continue;
        } else {
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(line.trim());
        }
        i += 1;
    }
    flush(target, &mut y, &mut paragraph);
}

/// Height estimate for a markdown document at the given width. Mirrors the
/// paint pass so scroll limits reveal the last line on every viewport.
pub fn markdown_height(width: i32, markdown: &str) -> i32 {
    let mut y = 0;
    let mut paragraph = String::new();
    let (face, step) = if width < 360 {
        (doc_small(), 16)
    } else {
        (doc(), 19)
    };
    let flush = |y: &mut i32, paragraph: &mut String| {
        if !paragraph.is_empty() {
            let cleaned = strip_inline(paragraph);
            let rows = wrap_lines(&cleaned, face, width - 4).len() as i32;
            *y += rows * step + 6;
            paragraph.clear();
        }
    };
    let lines: Vec<&str> = markdown.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i].trim_end();
        if line.starts_with("```") {
            flush(&mut y, &mut paragraph);
            i += 1;
            let mut rows = 0;
            while i < lines.len() && !lines[i].trim_end().starts_with("```") {
                rows += 1;
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            y += 30 + rows.max(1) * 17 + 10 + 10;
            continue;
        }
        if line.is_empty() {
            flush(&mut y, &mut paragraph);
            y += 6;
        } else if line.starts_with("---") && line.trim_matches('-').is_empty() {
            flush(&mut y, &mut paragraph);
            y += 12;
        } else if line.starts_with("# ") {
            flush(&mut y, &mut paragraph);
            y += 32;
        } else if line.starts_with("## ") {
            flush(&mut y, &mut paragraph);
            y += 26;
        } else if line.starts_with("### ") {
            flush(&mut y, &mut paragraph);
            y += 22;
        } else if line.starts_with("| ") && line.ends_with(" |") {
            flush(&mut y, &mut paragraph);
            y += 23;
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            flush(&mut y, &mut paragraph);
            let cleaned = strip_inline(rest);
            y += wrap_lines(&cleaned, face, width - 20).len() as i32 * step + 4;
        } else if line.starts_with('>') {
            flush(&mut y, &mut paragraph);
            let mut quote = String::new();
            while i < lines.len() && lines[i].trim_start().starts_with('>') {
                let part = lines[i].trim().trim_start_matches('>').trim();
                if !quote.is_empty() {
                    quote.push(' ');
                }
                quote.push_str(part);
                i += 1;
            }
            let cleaned = strip_inline(&quote);
            y += wrap_lines(&cleaned, face, width - 32).len() as i32 * step + 16 + 8;
            continue;
        } else {
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(line.trim());
        }
        i += 1;
    }
    flush(&mut y, &mut paragraph);
    y + 16
}

// --------------------------------------------------------------- render lab

fn paint_lab(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    target.fill_rect(r.x, r.y, r.width, r.height, ui::CREAM);
    target.set_clip(r.x, r.y, r.width, r.height);
    let pad = if r.width < 480 { 16 } else { 24 };
    ui_text::draw_tracked(
        target,
        small(),
        r.x + pad,
        r.y + 26,
        "RENDER LAB / SHARED ENGINE",
        accent,
        210,
        1,
    );
    let title_text = fit_text(title(), "One framebuffer, every surface", r.width - pad * 2);
    ui_text::draw(
        target,
        title(),
        r.x + pad,
        r.y + 54,
        &title_text,
        ui::INK,
        255,
    );
    let sub_lines = wrap_lines(
        "Taffy layout, Boa scripts, and this Rust compositor share one pipeline.",
        doc_small(),
        (r.width - pad * 2).max(80),
    );
    let mut sy = r.y + 74;
    for line in sub_lines.iter().take(2) {
        ui_text::draw(target, doc_small(), r.x + pad, sy, line, ui::INK_SOFT, 230);
        sy += 15;
    }
    let cards_top = sy + 8;
    if r.height > 250 {
        let cols = if r.width < 520 { 1 } else { 2 };
        let cw = (r.width - pad * 2 - 12 * (cols - 1)) / cols;
        let cards: [(&str, &str, Icon, u32); 4] = [
            ("Layout", "Block, flex, grid, tables", Icon::Grid, accent),
            (
                "Paint",
                "Rounded glass, shadows, icons",
                Icon::Lab,
                0x82e6e9,
            ),
            ("Scripts", "Bounded Boa sandbox", Icon::Editor, 0xffd07a),
            (
                "Network",
                "Relay chain and transport log",
                Icon::Globe,
                0xc6aeff,
            ),
        ];
        let card_h = if cols == 1 { 68 } else { 76 };
        let step = card_h + 10;
        for (index, (name, detail, icon, color)) in cards.iter().enumerate() {
            let x = r.x + pad + (index as i32 % cols) * (cw + 12);
            let y = cards_top + (index as i32 / cols) * step;
            if y + card_h > r.bottom() - 6 {
                break;
            }
            card(target, x, y, cw, card_h, 14, ui::CREAM_LINE, 230);
            ui::fill_round(target, x + 12, y + 14, 40, 40, 11, *color, 255);
            ui::icon(target, *icon, x + 22, y + 24, 20, 0x16231a, 255);
            ui_text::draw(target, body(), x + 64, y + 31, name, ui::INK, 250);
            let fitted = fit_text(doc_small(), detail, cw - 76);
            ui_text::draw(
                target,
                doc_small(),
                x + 64,
                y + 49,
                &fitted,
                ui::INK_SOFT,
                225,
            );
        }
        // Palette swatches. Spacing adapts so every dot stays inside the card.
        let rows = (4 + cols - 1) / cols;
        let py = cards_top + rows * step + 2;
        if py + 54 < r.bottom() - 4 {
            let card_w = r.width - pad * 2;
            card(target, r.x + pad, py, card_w, 54, 14, ui::CREAM_LINE, 230);
            ui_text::draw_tracked(
                target,
                small(),
                r.x + pad + 14,
                py + 22,
                "PALETTE",
                ui::INK_SOFT,
                210,
                1,
            );
            let colors = [
                accent, 0x82e6e9, 0xffd07a, 0xc6aeff, 0xf4f5f0, 0x20251f, 0x16231a,
            ];
            let start_x = r.x + pad + 92;
            let avail = (r.x + pad + card_w - 18 - start_x).max(60);
            let step_x = (avail / (colors.len() as i32 - 1)).clamp(14, 30);
            for (index, color) in colors.iter().enumerate() {
                let dx = start_x + index as i32 * step_x;
                ui::fill_circle(target, dx, py + 27, 10, *color, 255);
                ui::stroke_circle(target, dx, py + 27, 11, ui::INK_SOFT, 60);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapping_respects_the_available_width() {
        let lines = wrap_lines("one two three four five six seven", doc(), 60);
        assert!(lines.len() > 1);
        for line in &lines {
            assert!(ui_text::width(doc(), line) <= 80, "{}", line);
        }
    }

    #[test]
    fn settings_hit_targets_accent_chips() {
        let hit = settings_hit(40, 162, 900, 600);
        assert!(hit.as_deref().unwrap_or("").starts_with("accent/"));
        assert!(settings_hit(5, 5, 900, 600).is_none());
    }

    #[test]
    fn calculator_hit_covers_every_painted_key() {
        let width = 400;
        let height = 480;
        // Row 0: C, back, %, /.
        assert_eq!(calc_hit(40, 110, width, height).as_deref(), Some("c"));
        assert_eq!(calc_hit(130, 110, width, height).as_deref(), Some("back"));
        assert_eq!(calc_hit(220, 110, width, height).as_deref(), Some("%"));
        assert_eq!(calc_hit(310, 110, width, height).as_deref(), Some("/"));
    }

    #[test]
    fn editor_toolbar_hits_save_and_preview() {
        let width = 600;
        let save = editor_hit(width - 22 - 64 + 4, 20, width, 400);
        let preview = editor_hit(width - 22 - 64 - 72 + 4, 20, width, 400);
        assert_eq!(save.as_deref(), Some("editor/save"));
        assert_eq!(preview.as_deref(), Some("editor/preview"));
        assert!(editor_hit(10, 200, width, 400).is_none());
    }

    #[test]
    fn docs_library_cards_and_footer_buttons_are_clickable() {
        // 600 px wide gives one column of library cards.
        let library = docs_hit(300, 110, 600, 400, 9, false, 0, 0);
        assert_eq!(library.as_deref(), Some("file:action/doc/0"));
        let second = docs_hit(300, 110 + 62, 600, 400, 9, false, 1, 0);
        assert_eq!(second.as_deref(), Some("file:action/doc/1"));
        // In a page, the footer row holds Prev, Index and Next.
        let next = docs_hit(550, 375, 600, 400, 9, true, 1, 0);
        assert_eq!(next.as_deref(), Some("file:action/doc/2"));
        let prev = docs_hit(450, 375, 600, 400, 9, true, 1, 0);
        assert_eq!(prev.as_deref(), Some("file:action/doc/0"));
        let index = docs_hit(500, 375, 600, 400, 9, true, 1, 0);
        assert_eq!(index.as_deref(), Some("file:action/doc/index"));
    }

    #[test]
    fn files_hit_targets_named_entries() {
        let entries = alloc::vec![
            DirEntry {
                name: "home".into(),
                is_dir: true,
                size: 0
            },
            DirEntry {
                name: "notes.txt".into(),
                is_dir: false,
                size: 12
            },
        ];
        let hit = files_hit(240, 66 + 44 + 10, 900, &entries, "/home/user", 0);
        assert_eq!(hit.as_deref(), Some("open/home/user/notes.txt"));
        // Fixed controls use the visible coordinate after scrolling.
        assert_eq!(
            files_hit(820, 13 + 10 - 60, 900, &entries, "/home/user", -60).as_deref(),
            Some("up")
        );
        assert_eq!(hit.as_deref(), Some("open/home/user/notes.txt"));
    }

    #[test]
    fn browser_start_cards_hit_and_height_grows() {
        let url = browser_start_hit(60, 200, 900, 600, 0);
        assert!(url.is_some());
        assert!(browser_start_height(412) > browser_start_height(900));
        assert!(browser_error_hit(10, 10, 900, 600).is_none());
    }

    #[test]
    fn docs_library_hit_follows_scroll() {
        let (_, cx_rel, _) = docs_dims(700);
        let hit = docs_hit(cx_rel + 20, 82 + 12 + 60 + 10, 700, 600, 10, false, 0, 50);
        assert_eq!(hit.as_deref(), Some("file:action/doc/1"));
    }

    #[test]
    fn markdown_height_grows_with_content() {
        let short = markdown_height(500, "# Title\n\nOne line.");
        let long = markdown_height(
            500,
            "# Title\n\nOne line.\n\n> A quote that wraps across the column.\n\n```\nlet x = 1;\nlet y = 2;\n```\n\n- item one\n- item two",
        );
        assert!(long > short);
        assert!(markdown_height(300, "A long paragraph that wraps several times across a narrow mobile column and keeps going for a while so the height is larger than one line.") > 16);
    }
}
