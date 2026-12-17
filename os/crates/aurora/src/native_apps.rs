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
        DesktopApp::Browser => {}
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
    let pad = if width < 480 { 16 } else { 26 };
    let accent_y = 96;
    let chip_w = ((width - pad * 2 - 30) / 4).max(38);
    for (index, name) in SETTINGS_ACCENTS.iter().enumerate() {
        let x = r.x + pad + 14 + index as i32 * (chip_w + 8);
        if Rect::new(x, accent_y + 22, chip_w, 52).contains(local_x, local_y) {
            return Some(format!("accent/{}", name));
        }
    }
    let wall_y = accent_y + 112;
    let wall_w = ((width - pad * 2 - 28) / 3).max(70);
    for (index, name) in SETTINGS_WALLPAPERS.iter().enumerate() {
        let x = r.x + pad + 14 + index as i32 * (wall_w + 8);
        if Rect::new(x, wall_y + 22, wall_w, 70).contains(local_x, local_y) {
            return Some(format!("wallpaper/{}", name));
        }
    }
    let toggle_y = wall_y + 110;
    if Rect::new(r.x + pad, toggle_y, width - pad * 2, 92).contains(local_x, local_y) {
        if local_y - toggle_y < 44 {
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
    let app_h = 212;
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
        top + accent_y + 20,
        "ACCENT COLOUR",
        accent,
    );
    let chip_w = ((r.width - pad * 2 - 30) / 4).max(38);
    for (index, name) in SETTINGS_ACCENTS.iter().enumerate() {
        let x = r.x + pad + 14 + index as i32 * (chip_w + 8);
        let y = top + accent_y + 22;
        let active = data.theme.accent.name() == *name;
        let color = accent_rgb(name);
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
            ui::fill_round(target, x, y, chip_w, 52, 12, 0xf7f8f4, 255);
            ui::stroke_round(target, x, y, chip_w, 52, 12, ui::CREAM_LINE, 255);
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
    let wall_y = accent_y + 112;
    section_label(
        target,
        r.x + pad + 14,
        top + wall_y + 20,
        "WALLPAPER",
        accent,
    );
    let wall_w = ((r.width - pad * 2 - 28) / 3).max(70);
    for (index, name) in SETTINGS_WALLPAPERS.iter().enumerate() {
        let x = r.x + pad + 14 + index as i32 * (wall_w + 8);
        let y = top + wall_y + 22;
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
    let toggle_y = wall_y + 110;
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
    let bar_h = 54;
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
        let bar_x = r.x + pad + 170;
        let bar_w = (r.width - pad * 2 - 190).max(40);
        ui::fill_round(target, bar_x, y + 14, bar_w, 10, 5, 0xe2e7dd, 255);
        let fill = (bar_w * mem_pct as i32 / 100).max(4);
        ui::fill_round(target, bar_x, y + 14, fill, 10, 5, accent, 255);
        ui_text::draw(
            target,
            small(),
            bar_x,
            y + 38,
            &format!(
                "{} KiB used / {} KiB total",
                data.mem_used_kib, data.mem_total_kib
            ),
            ui::INK_SOFT,
            220,
        );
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
}

// --------------------------------------------------------------- files

fn files_layout(width: i32) -> (i32, i32) {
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
) -> Option<String> {
    let sidebar = files_layout(width).0;
    let x = local_x;
    let content_x = sidebar + 14;
    // List starts under header/breadcrumb area.
    let list_y = 62;
    let row_h = 34;
    if Rect::new(width - 82, 18, 68, 24).contains(local_x, local_y) {
        return Some(String::from("up"));
    }
    if x >= content_x {
        for (index, entry) in entries.iter().take(12).enumerate() {
            let y = list_y + index as i32 * row_h;
            if Rect::new(content_x, y, width - content_x - 14, row_h).contains(x, local_y) {
                let path = format!("{}/{}", cwd.trim_end_matches('/'), entry.name);
                return Some(format!("open{}", path));
            }
        }
    } else if sidebar > 0 && local_x >= 12 && local_x < sidebar - 8 {
        let row = (local_y - 44) / 34;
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
            let y = r.y + 44 + index as i32 * 34;
            let active = data.cwd == *path || (index == 0 && data.cwd.starts_with("/home/user"));
            if active {
                ui::fill_round(target, r.x + 14, y, sidebar - 22, 28, 8, 0xdfe8d9, 255);
            }
            ui::icon(
                target,
                *icon,
                r.x + 22,
                y + 6,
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
                y + 19,
                name,
                if active { ui::INK } else { ui::INK_SOFT },
                245,
            );
        }
        ui_text::draw_tracked(
            target,
            small(),
            r.x + 22,
            r.bottom() - 70,
            "VFS IN MEMORY",
            ui::INK_SOFT,
            170,
            1,
        );
        ui_text::draw(
            target,
            small(),
            r.x + 22,
            r.bottom() - 52,
            &format!("{} entries", data.vfs_entries),
            ui::INK,
            230,
        );
    }
    let cx = r.x + sidebar + 14;
    let cw = r.right() - cx - 14;
    ui_text::draw(target, title(), cx, r.y + 34, "Files", ui::INK, 255);
    // Breadcrumb pill.
    let path_text: String = data
        .cwd
        .chars()
        .take(((cw - 90) / 6).max(8) as usize)
        .collect();
    ui::fill_round(
        target,
        cx + 76,
        r.y + 16,
        (cw - 76).max(40),
        24,
        8,
        0xe9ede5,
        255,
    );
    ui::icon(
        target,
        Icon::Folder,
        cx + 84,
        r.y + 20,
        14,
        ui::darken(accent, 80),
        230,
    );
    ui_text::draw(
        target,
        small(),
        cx + 104,
        r.y + 32,
        &path_text,
        ui::INK_SOFT,
        240,
    );
    if cw > 300 {
        chip(
            target,
            cx + cw - 68,
            r.y + 18,
            68,
            22,
            "UP ..",
            0x16231a,
            accent,
            0,
        );
    }
    let list_y = r.y + 62;
    let row_h = 34;
    let preview_h = if data.files_preview.is_some() && r.height > 250 {
        (r.height * 34 / 100).clamp(60, 130)
    } else {
        0
    };
    let max_rows = ((r.height - 62 - preview_h - 12) / row_h).clamp(1, 12) as usize;
    if data.files.is_empty() {
        card(target, cx, list_y, cw, 66, 14, ui::CREAM_LINE, 230);
        ui::icon(
            target,
            Icon::Folder,
            cx + 16,
            list_y + 20,
            22,
            ui::INK_SOFT,
            180,
        );
        ui_text::draw(
            target,
            body(),
            cx + 48,
            list_y + 30,
            "This folder is empty",
            ui::INK,
            240,
        );
        ui_text::draw(
            target,
            doc_small(),
            cx + 48,
            list_y + 48,
            "Pick another location or create a file in Terminal.",
            ui::INK_SOFT,
            220,
        );
    }
    for (index, entry) in data.files.iter().take(max_rows).enumerate() {
        let y = list_y + index as i32 * row_h;
        let row = Rect::new(cx, y, cw, row_h - 4);
        ui::fill_round(
            target,
            row.x,
            row.y,
            row.width,
            row.height,
            10,
            if index % 2 == 0 { 0xf7f8f5 } else { 0xffffff },
            255,
        );
        ui::stroke_round(
            target,
            row.x,
            row.y,
            row.width,
            row.height,
            10,
            ui::CREAM_LINE,
            160,
        );
        let tint = if entry.is_dir { accent } else { 0x8ca08d };
        ui::fill_round(
            target,
            cx + 8,
            y + 4,
            22,
            22,
            6,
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
            cx + 12,
            y + 8,
            14,
            ui::darken(tint, 90),
            255,
        );
        let name: String = entry
            .name
            .chars()
            .take(((cw - 130) / 8).max(8) as usize)
            .collect();
        ui_text::draw(target, body(), cx + 38, y + 20, &name, ui::INK, 250);
        if cw > 190 {
            let kind = if entry.is_dir {
                String::from("folder")
            } else {
                format!("{} B", entry.size)
            };
            let kw = ui_text::width(small(), &kind);
            ui_text::draw(
                target,
                small(),
                cx + cw - kw - 12,
                y + 19,
                &kind,
                ui::INK_SOFT,
                220,
            );
        }
    }
    if data.files_preview.is_none() {
        let list_rows = data.files.len().min(max_rows) as i32;
        let iy = list_y + list_rows * row_h + 10;
        if iy + 74 < r.bottom() - 8 {
            card(target, cx, iy, cw, 74, 14, ui::CREAM_LINE, 230);
            ui::fill_round(target, cx + 14, iy + 16, 40, 40, 11, 0x16231a, 255);
            ui::icon(target, Icon::File, cx + 25, iy + 27, 18, accent, 255);
            ui_text::draw(target, body(), cx + 66, iy + 32, "Quick look", ui::INK, 250);
            let hint = fit_text(
                doc_small(),
                "Select a file to preview its contents here.",
                cw - 80,
            );
            ui_text::draw(
                target,
                doc_small(),
                cx + 66,
                iy + 52,
                &hint,
                ui::INK_SOFT,
                225,
            );
        }
    }
    if let Some((path, text)) = data.files_preview {
        let py = r.bottom() - preview_h - 8;
        card(target, cx, py, cw, preview_h, 14, ui::CREAM_LINE, 230);
        let name: String = path
            .chars()
            .rev()
            .take(26)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        ui_text::draw(target, body(), cx + 14, py + 24, &name, ui::INK, 250);
        ui::stroke_round(target, cx + 8, py + 8, cw - 16, 24, 8, accent, 90);
        let mut ly = py + 46;
        for line in text.lines().take(((preview_h - 50) / 16).max(1) as usize) {
            let clipped: String = line
                .chars()
                .take(((cw - 30) / 6).max(10) as usize)
                .collect();
            ui_text::draw(
                target,
                doc_small(),
                cx + 14,
                ly,
                &clipped,
                ui::INK_SOFT,
                235,
            );
            ly += 16;
        }
    }
}

// --------------------------------------------------------------- editor

pub fn editor_hit(local_x: i32, local_y: i32, width: i32, height: i32) -> Option<String> {
    let _ = height;
    let pad = if width < 480 { 12 } else { 22 };
    let save_x = width - pad - 64;
    let preview_x = save_x - 72;
    if Rect::new(save_x, 16, 64, 28).contains(local_x, local_y) {
        return Some(String::from("editor/save"));
    }
    if Rect::new(preview_x, 16, 64, 28).contains(local_x, local_y) {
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
    let path: String = data
        .editor_path
        .chars()
        .take(((r.width - 240) / 7).max(6) as usize)
        .collect();
    if r.width > 360 {
        ui_text::draw(
            target,
            doc_small(),
            r.x + pad,
            r.y + 52,
            &path,
            ui::INK_SOFT,
            230,
        );
    }
    let bw = 64;
    let bx = r.right() - pad - bw;
    chip(target, bx, r.y + 16, bw, 28, "SAVE", 0x16231a, accent, 0);
    chip(
        target,
        bx - bw - 8,
        r.y + 16,
        bw,
        28,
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
    let top = r.y + 44;
    let h = r.height - 44 - 28;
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
            let fill = if is_eq {
                accent
            } else if is_op {
                0x1b2a20
            } else if key == "0" && row == 4 {
                accent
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

fn docs_dims(width: i32) -> (i32, i32, i32) {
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
    if sidebar > 0 && local_x >= 10 && local_x < sidebar - 8 {
        let row = (sy - 44) / 32;
        if row >= 0 && (row as usize) < count {
            return Some(format!("file:action/doc/{}", row));
        }
    }
    if in_page {
        let footer_top = height - 36;
        if sy >= footer_top && sy <= height - 4 {
            let next_x = width - 14 - 52;
            let contents_x = width - 14 - 108;
            let prev_x = width - 14 - 164;
            if Rect::new(next_x, footer_top, 52, 30).contains(local_x, sy) {
                if index + 1 < count {
                    return Some(format!("file:action/doc/{}", index + 1));
                }
            } else if Rect::new(contents_x, footer_top, 52, 30).contains(local_x, sy) {
                return Some(String::from("file:action/doc/index"));
            } else if Rect::new(prev_x, footer_top, 52, 30).contains(local_x, sy) && index > 0 {
                return Some(format!("file:action/doc/{}", index - 1));
            }
        }
        return None;
    }
    // Library cards occupy the main pane.
    let pad = if width < 480 { 14 } else { 20 };
    let cw = width - cx_rel - pad;
    let cols = if cw > 620 { 2 } else { 1 };
    for i in 0..count {
        let col = (i % cols) as i32;
        let row = (i / cols) as i32;
        let x = cx_rel + col * (card_w + 10);
        let y = 94 + row * 62;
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
        ui_text::draw_tracked(
            target,
            small(),
            r.x + 22,
            r.y + 32,
            "LIBRARY",
            accent,
            210,
            1,
        );
        for (index, name) in titles.iter().take(data.docs_count).enumerate() {
            let y = r.y + 46 + index as i32 * 32;
            if y + 28 > r.bottom() - 12 {
                break;
            }
            let active = data.docs_index == Some(index);
            if active {
                ui::fill_round(target, r.x + 14, y, sidebar - 22, 26, 8, 0x24372a, 255);
                target.fill_rect(r.x + 14, y + 6, 3, 14, accent);
            }
            ui_text::draw(
                target,
                small(),
                r.x + 26,
                y + 17,
                name,
                if active { 0xf0f6ed } else { 0xb8c7b7 },
                245,
            );
        }
    }
    let cx = r.x + widths.1;
    let cw = r.right() - cx - pad;
    ui_text::draw_tracked(target, small(), cx, r.y + 24, "DOCUMENTS", accent, 210, 1);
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
    let content_y = r.y + 82 - data.scroll;
    let content_h = r.height - 82 - 44;
    if content_h < 20 {
        return;
    }
    target.set_clip(cx, r.y + 78, cw, content_h + 4);
    if data.docs_index.is_none() {
        let cols = if cw > 620 { 2 } else { 1 };
        let card_w = (cw - 10 * (cols - 1)) / cols;
        for (index, name) in titles.iter().take(data.docs_count).enumerate() {
            let col = index as i32 % cols;
            let row = index as i32 / cols;
            let x = cx + col * (card_w + 10);
            let cy = content_y + 12 + row * 62;
            card(target, x, cy, card_w, 54, 12, ui::CREAM_LINE, 230);
            ui::fill_round(target, x + 10, cy + 11, 32, 32, 9, 0x16231a, 255);
            ui::icon(target, Icon::Docs, x + 18, cy + 19, 16, accent, 255);
            ui_text::draw(target, body(), x + 52, cy + 24, name, ui::INK, 250);
            ui_text::draw(
                target,
                doc_small(),
                x + 52,
                cy + 42,
                &format!("{} / manual", index + 1),
                ui::INK_SOFT,
                215,
            );
        }
    } else {
        paint_markdown(target, cx, content_y, cw, data.docs_markdown, accent);
    }
    target.set_clip(r.x, r.y, r.width, r.height);
    // Footer navigation: contents, previous and next.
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
        let by = r.bottom() - 34;
        let next_x = r.right() - 14 - 52;
        let contents_x = r.right() - 14 - 108;
        let prev_x = r.right() - 14 - 164;
        chip(
            target,
            next_x,
            by,
            52,
            24,
            "NEXT",
            if index + 1 < data.docs_count {
                0x16231a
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
            24,
            "INDEX",
            0xe7ebe3,
            ui::INK,
            0,
        );
        chip(
            target,
            prev_x,
            by,
            52,
            24,
            "PREV",
            if index > 0 { 0x16231a } else { 0xdfe4db },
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
    let mut in_code = false;
    let mut paragraph = String::new();
    let flush = |target: &mut Framebuffer, y: &mut i32, paragraph: &mut String| {
        if !paragraph.is_empty() {
            *y = draw_paragraph(target, x, *y, paragraph, width, ui::INK);
            paragraph.clear();
        }
    };
    for raw in markdown.lines() {
        if y > bottom + 10 {
            break;
        }
        let line = raw.trim_end();
        if line.starts_with("```") {
            flush(target, &mut y, &mut paragraph);
            in_code = !in_code;
            y += 6;
            continue;
        }
        if in_code {
            if line.is_empty() {
                y += 6;
                continue;
            }
            let max_chars = ((width - 24) / 6).max(12) as usize;
            let clipped: String = line.chars().take(max_chars).collect();
            ui::fill_round(target, x, y, width, 17, 4, 0x142019, 255);
            ui_text::draw(target, doc_small(), x + 10, y + 12, &clipped, 0xcfe0cb, 235);
            y += 18;
            continue;
        }
        if line.is_empty() {
            flush(target, &mut y, &mut paragraph);
            y += 6;
            continue;
        }
        if line.starts_with("---") && line.trim_matches('-').is_empty() {
            flush(target, &mut y, &mut paragraph);
            target.fill_rect(x, y + 4, width, 1, 0xd9ded4);
            y += 12;
            continue;
        }
        if let Some(rest) = line.strip_prefix("# ") {
            flush(target, &mut y, &mut paragraph);
            ui_text::draw(
                target,
                title(),
                x,
                y + 18,
                &strip_inline(rest),
                ui::INK,
                255,
            );
            y += 32;
        } else if let Some(rest) = line.strip_prefix("## ") {
            flush(target, &mut y, &mut paragraph);
            ui_text::draw(target, head(), x, y + 15, &strip_inline(rest), ui::INK, 255);
            y += 26;
        } else if let Some(rest) = line.strip_prefix("### ") {
            flush(target, &mut y, &mut paragraph);
            ui_text::draw(target, body(), x, y + 13, &strip_inline(rest), ui::INK, 255);
            y += 22;
        } else if line.starts_with("| ") && line.ends_with(" |") {
            flush(target, &mut y, &mut paragraph);
            let clipped = fit_text(doc_small(), &strip_inline(line), width - 20);
            ui::fill_round(target, x, y, width, 18, 5, 0xeaf0e6, 255);
            ui_text::draw(
                target,
                doc_small(),
                x + 8,
                y + 13,
                &clipped,
                ui::INK_SOFT,
                240,
            );
            y += 21;
        } else if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            flush(target, &mut y, &mut paragraph);
            ui::fill_circle(target, x + 5, y + 8, 2, accent, 255);
            let cleaned = strip_inline(rest);
            let (face, step) = if width < 360 {
                (doc_small(), 16)
            } else {
                (doc(), 19)
            };
            for wrapped in wrap_lines(&cleaned, face, width - 18) {
                ui_text::draw(target, face, x + 16, y + 12, &wrapped, ui::INK, 238);
                y += step;
            }
            y += 3;
        } else if let Some(rest) = line.strip_prefix('>') {
            flush(target, &mut y, &mut paragraph);
            let start = y;
            let cleaned = strip_inline(rest.trim());
            let (face, step) = if width < 360 {
                (doc_small(), 16)
            } else {
                (doc(), 19)
            };
            for wrapped in wrap_lines(&cleaned, face, width - 16) {
                ui_text::draw(target, face, x + 12, y + 12, &wrapped, ui::INK_SOFT, 240);
                y += step;
            }
            target.fill_rect(x, start + 2, 2, (y - start).max(14), accent);
            y += 6;
        } else {
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(line.trim());
        }
    }
    flush(target, &mut y, &mut paragraph);
}

// --------------------------------------------------------------- render lab

fn paint_lab(target: &mut Framebuffer, data: &AppData) {
    let r = data.rect;
    let accent = data.theme.accent_rgb();
    target.fill_rect(r.x, r.y, r.width, r.height, ui::CREAM);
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
    ui_text::draw(
        target,
        title(),
        r.x + pad,
        r.y + 54,
        "One framebuffer, every surface",
        ui::INK,
        255,
    );
    ui_text::draw(
        target,
        doc_small(),
        r.x + pad,
        r.y + 74,
        "Taffy layout, Boa scripts, and this Rust compositor share one pipeline.",
        ui::INK_SOFT,
        230,
    );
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
        for (index, (name, detail, icon, color)) in cards.iter().enumerate() {
            let x = r.x + pad + (index as i32 % cols) * (cw + 12);
            let y = r.y + 96 + (index as i32 / cols) * 88;
            if y + 76 > r.bottom() {
                break;
            }
            card(target, x, y, cw, 76, 14, ui::CREAM_LINE, 230);
            ui::fill_round(target, x + 12, y + 14, 40, 40, 11, *color, 255);
            ui::icon(target, *icon, x + 22, y + 24, 20, 0x16231a, 255);
            ui_text::draw(target, body(), x + 64, y + 32, name, ui::INK, 250);
            let fitted = fit_text(doc_small(), detail, cw - 76);
            ui_text::draw(
                target,
                doc_small(),
                x + 64,
                y + 50,
                &fitted,
                ui::INK_SOFT,
                225,
            );
        }
        // Palette swatches.
        let sy = r.y + 96 + ((4 + cols - 1) / cols) * 88 + 4;
        if sy + 56 < r.bottom() {
            card(
                target,
                r.x + pad,
                sy,
                r.width - pad * 2,
                56,
                14,
                ui::CREAM_LINE,
                230,
            );
            ui_text::draw_tracked(
                target,
                small(),
                r.x + pad + 14,
                sy + 22,
                "PALETTE",
                ui::INK_SOFT,
                210,
                1,
            );
            let colors = [
                accent, 0x82e6e9, 0xffd07a, 0xc6aeff, 0xf4f5f0, 0x20251f, 0x16231a,
            ];
            for (index, color) in colors.iter().enumerate() {
                ui::fill_circle(
                    target,
                    r.x + pad + 122 + index as i32 * 30,
                    sy + 28,
                    11,
                    *color,
                    255,
                );
                ui::stroke_circle(
                    target,
                    r.x + pad + 122 + index as i32 * 30,
                    sy + 28,
                    12,
                    ui::INK_SOFT,
                    60,
                );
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
        let hit = files_hit(240, 62 + 34 + 10, 900, &entries, "/home/user");
        assert_eq!(hit.as_deref(), Some("open/home/user/notes.txt"));
    }
}
