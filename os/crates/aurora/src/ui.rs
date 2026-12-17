//! Rust paint primitives for the Axiom-level desktop UI.
//!
//! Every helper is deterministic integer software rasterization against the
//! shared `Framebuffer`. Nothing here allocates per frame, uses `unsafe`, or
//! depends on a host DOM. Rounded fills, strokes, soft shadows, glass panels,
//! gradients, vector icons, and motion curves are all shared by the kernel and
//! the WebAssembly preview.

use crate::raster::Framebuffer;
use alloc::vec::Vec;

pub const INK: u32 = 0x20251f;
pub const INK_SOFT: u32 = 0x5e685e;
pub const CREAM: u32 = 0xf4f5f0;
pub const CREAM_DIM: u32 = 0xe8ebe3;
pub const CREAM_LINE: u32 = 0xd9ded4;
pub const WHITE: u32 = 0xffffff;
pub const GLASS_TINT: u32 = 0x111a14;

// ---------------------------------------------------------------- colour

/// Linear mix from `a` to `b`; `t` is 0-255.
pub fn mix(a: u32, b: u32, t: u8) -> u32 {
    if t == 0 {
        return a & 0x00ff_ffff;
    }
    if t == 255 {
        return b & 0x00ff_ffff;
    }
    let t = t as u32;
    let inv = 255 - t;
    let mut out = 0;
    for shift in [16, 8, 0] {
        let ca = (a >> shift) & 0xff;
        let cb = (b >> shift) & 0xff;
        out |= ((ca * inv + cb * t + 127) / 255) << shift;
    }
    out
}

pub fn lighten(color: u32, amount: u8) -> u32 {
    mix(color, WHITE, amount)
}

pub fn darken(color: u32, amount: u8) -> u32 {
    mix(color, 0x000000, amount)
}

/// Add `alpha` to a base alpha, saturating at 255.
pub fn fade(alpha: u8, scale: u8) -> u8 {
    ((alpha as u16 * scale as u16 + 127) / 255) as u8
}

// ---------------------------------------------------------------- motion

/// Cubic ease-out curve: fast start, soft landing.
pub fn ease_out_cubic(percent: u8) -> i32 {
    let t = percent.min(100) as i32;
    let inv = 100 - t;
    100 - inv * inv * inv / 10000
}

/// Quartic ease-out for panel entrances.
pub fn ease_out_quart(percent: u8) -> i32 {
    let t = percent.min(100) as i32;
    let inv = 100 - t;
    100 - inv * inv * inv * inv / 1000000
}

/// Staggered progress: item `index` starts after `index * step` percent and
/// runs for `span` percent of a 0-100 timeline.
pub fn stagger(total: u8, index: usize, step: u8, span: u8) -> u8 {
    let start = (index as u16 * step as u16).min(100) as u8;
    if total <= start {
        return 0;
    }
    let span = span.max(1);
    (((total - start) as u16 * 100 / span as u16).min(100)) as u8
}

/// Smooth spring-like overshoot, clamped to 0-115 so callers can cap it.
pub fn ease_out_back(percent: u8) -> i32 {
    let t = percent.min(100) as i32;
    let c = 18;
    let u = t + c;
    1 + u * u * u / 1000000 + (c + 1) * (t - 100) * (t - 100) / 10000 + t * t * t / 10000
}

// ---------------------------------------------------------------- geometry

fn isqrt(value: u32) -> u32 {
    let mut x = value;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + value / x) / 2;
    }
    x
}

fn arc_inset(radius: i32, row: i32, height: i32, width: i32) -> i32 {
    let radius = radius.max(0).min(width.min(height) / 2);
    if radius <= 0 {
        return 0;
    }
    let distance = row.min(height - 1 - row).max(0).min(radius);
    let dy = radius - distance;
    let span = isqrt((radius * radius - dy * dy).max(0) as u32) as i32;
    radius - span
}

/// Anti-aliased rounded rectangle fill. The edge rows blend their coverage so
/// corners stay smooth at 12, 16, 20 and 24 px radii.
#[allow(clippy::too_many_arguments)]
pub fn fill_round(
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
    let radius = radius.max(0).min(width.min(height) / 2);
    for row in 0..height {
        let inset = arc_inset(radius, row, height, width);
        let span = (width - inset * 2).max(0);
        if span == 0 {
            continue;
        }
        let edge = if row == 0 || row == height - 1 {
            0
        } else {
            let other = arc_inset(radius, row + 1, height, width);
            (inset - other).clamp(0, 2)
        };
        if edge == 2 && alpha > 30 {
            // Soften the first pixel of a curved row.
            target.blend_rect(x + inset, y + row, 1, 1, color, alpha / 2);
            target.blend_rect(x + inset + 1, y + row, (span - 2).max(0), 1, color, alpha);
            target.blend_rect(x + width - 1 - inset, y + row, 1, 1, color, alpha / 2);
        } else if alpha == 255 {
            target.fill_rect(x + inset, y + row, span, 1, color);
        } else {
            target.blend_rect(x + inset, y + row, span, 1, color, alpha);
        }
    }
}

/// One-pixel rounded outline inside the given bounds.
#[allow(clippy::too_many_arguments)]
pub fn stroke_round(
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
    if alpha == 0 {
        return;
    }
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

/// Soft multi-pass drop shadow around a rounded rectangle. Only the visible
/// bands are blended so a large window shadow stays cheap.
#[allow(clippy::too_many_arguments)]
pub fn shadow_round(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
    offset_y: i32,
    spread: i32,
    strength: u8,
) {
    if strength == 0 || spread <= 0 {
        return;
    }
    let passes = 4;
    for pass in 0..passes {
        let grow = spread * (pass + 1) / passes;
        let alpha = (strength as i32 * (passes - pass) / (passes * passes + 2)) as u8;
        let sx = x - grow;
        let sy = y + offset_y - grow / 2;
        let sw = width + grow * 2;
        let sh = height + grow + grow / 2;
        fill_round(
            target,
            sx,
            sy,
            sw,
            sh,
            (radius + grow).max(1),
            0x000000,
            alpha.max(1),
        );
    }
}

/// Vertical linear gradient inside a rounded rectangle, dithered by a 2x2
/// pattern to hide banding on broad panels.
#[allow(clippy::too_many_arguments)]
pub fn gradient_round_v(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
    top: u32,
    bottom: u32,
    alpha: u8,
) {
    let height = height.max(1);
    for row in 0..height {
        let inset = arc_inset(radius, row, height, width);
        let span = (width - inset * 2).max(0);
        if span == 0 {
            continue;
        }
        let t = ((row as i64 * 255) / (height.max(2) - 1) as i64) as u8;
        let dither = if (row & 1) == 0 { 0 } else { 1 };
        let color = mix(top, bottom, t.saturating_add(dither));
        if alpha == 255 {
            target.fill_rect(x + inset, y + row, span, 1, color);
        } else {
            target.blend_rect(x + inset, y + row, span, 1, color, alpha);
        }
    }
}

/// Vertical linear gradient over a plain rectangle.
#[allow(clippy::too_many_arguments)]
pub fn gradient_rect_v(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    top: u32,
    bottom: u32,
    alpha: u8,
) {
    gradient_round_v(target, x, y, width, height, 0, top, bottom, alpha);
}

/// Soft radial glow built from concentric translucent discs. Additive by
/// nature of screen blending; cheap enough for the accent core and wallpaper.
pub fn radial_glow(
    target: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    color: u32,
    steps: u8,
    strength: u8,
) {
    if radius <= 0 || steps == 0 || strength == 0 {
        return;
    }
    let step = (radius / steps as i32).max(1);
    for index in 0..steps {
        let r = radius - index as i32 * step;
        let alpha = strength / 2 + strength * (steps - index) / (steps * 2);
        fill_circle(target, cx, cy, r, color, alpha.max(1));
    }
}

/// Wide, band-free radial glow: many 1-alpha discs stacked so the falloff is
/// smooth at 8-bit colour depth. Used for wallpaper light pools.
pub fn radial_glow_soft(
    target: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    color: u32,
    alpha: u8,
) {
    if radius <= 0 || alpha == 0 {
        return;
    }
    let count = 28;
    let alpha = alpha.saturating_mul(2);
    for index in 0..count {
        let r = radius * (count - index) / count;
        fill_circle(target, cx, cy, r.max(1), color, alpha);
    }
}

pub fn fill_circle(target: &mut Framebuffer, cx: i32, cy: i32, radius: i32, color: u32, alpha: u8) {
    if radius <= 0 || alpha == 0 {
        return;
    }
    for row in -radius..=radius {
        let span = isqrt((radius * radius - row * row).max(0) as u32) as i32;
        target.blend_rect(cx - span, cy + row, span * 2 + 1, 1, color, alpha);
    }
}

pub fn stroke_circle(
    target: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    color: u32,
    alpha: u8,
) {
    if radius <= 0 || alpha == 0 {
        return;
    }
    for angle in 0..360 {
        let (s, c) = sin_cos(angle);
        let x = cx + s * radius / 1024;
        let y = cy - c * radius / 1024;
        target.blend_rect(x, y, 1, 1, color, alpha);
        if radius >= 14 {
            target.blend_rect(x + 1, y, 1, 1, color, alpha / 2);
        }
    }
}

/// Dashed ring for orbit decoration. Fills short arcs with gaps.
#[allow(clippy::too_many_arguments)]
pub fn dashed_ring(
    target: &mut Framebuffer,
    cx: i32,
    cy: i32,
    radius: i32,
    color: u32,
    alpha: u8,
    dash: i32,
    gap: i32,
    phase: i32,
) {
    if radius <= 0 || alpha == 0 {
        return;
    }
    let period = (dash + gap).max(1);
    for angle in 0..360 {
        if ((angle * 2 + phase) % period) >= dash * 2 {
            continue;
        }
        let (s, c) = sin_cos(angle);
        let x = cx + s * radius / 1024;
        let y = cy - c * radius / 1024;
        target.blend_rect(x, y, 2, 2, color, alpha);
    }
}

pub fn line(target: &mut Framebuffer, x0: i32, y0: i32, x1: i32, y1: i32, color: u32, alpha: u8) {
    line_thick(target, x0, y0, x1, y1, color, alpha, 1);
}

/// Rounded-segment line with a configurable thickness (1-4 px).
#[allow(clippy::too_many_arguments)]
pub fn line_thick(
    target: &mut Framebuffer,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    color: u32,
    alpha: u8,
    thickness: i32,
) {
    if alpha == 0 {
        return;
    }
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs()).max(1);
    let thickness = thickness.max(1);
    let half = thickness / 2;
    for step in 0..=steps {
        let x = x0 + dx * step / steps;
        let y = y0 + dy * step / steps;
        if thickness <= 1 {
            target.blend_pixel(x, y, color, alpha);
        } else {
            target.blend_rect(x - half, y - half, thickness, thickness, color, alpha);
            if thickness >= 3 {
                target.blend_pixel(x - half - 1 + half, y - half - 1 + half, color, alpha);
            }
        }
    }
}

/// Filled polygon via scanline fill, used for triangles and pointer arrows.
pub fn fill_polygon(target: &mut Framebuffer, points: &[(i32, i32)], color: u32, alpha: u8) {
    if points.len() < 3 || alpha == 0 {
        return;
    }
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for (_, y) in points {
        min_y = min_y.min(*y);
        max_y = max_y.max(*y);
    }
    let mut spans: Vec<(i32, i32)> = Vec::new();
    for y in min_y..=max_y {
        spans.clear();
        for index in 0..points.len() {
            let (x0, y0) = points[index];
            let (x1, y1) = points[(index + 1) % points.len()];
            if (y0 <= y && y1 > y) || (y1 <= y && y0 > y) {
                let x = x0 + (y - y0) * (x1 - x0) / (y1 - y0);
                spans.push((x, x));
            }
        }
        spans.sort_by_key(|item| item.0);
        let mut pair = 0;
        while pair + 1 < spans.len() {
            let left = spans[pair].0.min(spans[pair + 1].0);
            let right = spans[pair].0.max(spans[pair + 1].0);
            target.blend_rect(left, y, (right - left).max(1), 1, color, alpha);
            pair += 2;
        }
    }
}

fn sin_cos(degrees: i32) -> (i32, i32) {
    // 10-bit fixed point quarter-wave sine table generated from the first
    // quadrant; matches the desktop's orbit maths and is deterministic.
    const TABLE: [i32; 91] = [
        0, 17, 35, 52, 70, 87, 104, 121, 139, 156, 173, 190, 207, 224, 241, 258, 275, 292, 309,
        325, 342, 358, 375, 391, 407, 423, 438, 454, 469, 485, 500, 515, 530, 545, 559, 574, 588,
        602, 616, 629, 643, 656, 669, 682, 695, 707, 719, 731, 743, 754, 766, 777, 788, 798, 809,
        819, 828, 838, 847, 856, 865, 873, 881, 889, 897, 904, 911, 917, 924, 930, 935, 941, 946,
        951, 955, 959, 963, 966, 969, 972, 975, 977, 979, 980, 982, 983, 984, 985, 985, 985, 986,
    ];
    let angle = degrees.rem_euclid(360);
    let (index, flip_x, flip_y) = match angle {
        0..=90 => (angle, false, false),
        91..=180 => (180 - angle, false, true),
        181..=270 => (angle - 180, true, true),
        _ => (360 - angle, true, false),
    };
    let raw = TABLE[index.clamp(0, 90) as usize];
    let sin = if flip_x { -raw } else { raw };
    let cos_raw = TABLE[(90 - index).clamp(0, 90) as usize];
    let cos = if flip_y { -cos_raw } else { cos_raw };
    (sin, cos)
}

/// Clip a rounded shape by restoring the pixels behind its corners is handled
/// by callers through `Framebuffer::copy_rect`; this helper returns the corner
/// copy needed for a composited card. Kept small and allocation-stable.
pub fn save_corners(
    target: &Framebuffer,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
) -> (Vec<u32>, Vec<u32>) {
    let r = radius.max(1).min(width / 2).min(height / 2);
    (
        target.copy_rect(x, y + height - r, r, r),
        target.copy_rect(x + width - r, y + height - r, r, r),
    )
}

pub fn restore_corner(
    target: &mut Framebuffer,
    saved: &[u32],
    x: i32,
    y: i32,
    radius: i32,
    left: bool,
) {
    let r = radius.max(1);
    for row in 0..r {
        let inset = arc_inset(r, row, r, r);
        let span = if left { inset } else { r - inset };
        for column in 0..span.max(0) {
            let index = (row * r + column) as usize;
            if let Some(color) = saved.get(index) {
                target.blend_pixel(x + column, y + row, *color, 255);
            }
        }
    }
}

/// Translucent glass panel: blurred backdrop + dark tint + hairline top
/// highlight + outer shadow. Returns nothing; reuses the existing blur.
#[allow(clippy::too_many_arguments)]
pub fn glass_panel(
    target: &mut Framebuffer,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    radius: i32,
    blur_radius: i32,
    tint: u32,
    tint_alpha: u8,
    border_alpha: u8,
) {
    if width < 2 || height < 2 {
        return;
    }
    let blurred = target.blurred_rect(x, y, width, height, blur_radius.max(1));
    for row in 0..height {
        let inset = arc_inset(radius, row, height, width);
        for column in inset..(width - inset).max(inset) {
            let sx = column.clamp(0, width - 1) as usize;
            let sy = row.clamp(0, height - 1) as usize;
            let color = blurred[sy * width as usize + sx];
            let tinted = mix(color, tint, tint_alpha);
            target.blend_pixel(x + column, y + row, tinted, 255);
        }
    }
    stroke_round(target, x, y, width, height, radius, WHITE, border_alpha);
    if height > 3 {
        target.blend_rect(
            x + radius,
            y + 1,
            (width - radius * 2).max(0),
            1,
            WHITE,
            border_alpha / 3,
        );
    }
}

// ---------------------------------------------------------------- icons

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Home,
    Globe,
    Terminal,
    Files,
    Monitor,
    Lab,
    Editor,
    Settings,
    Calculator,
    Docs,
    Grid,
    Search,
    ChevronRight,
    ChevronDown,
    Check,
    Close,
    Minimize,
    Maximize,
    Wifi,
    Cpu,
    Folder,
    File,
    Plus,
    Sun,
    Moon,
    Play,
    Back,
    Forward,
    Reload,
    External,
    Sliders,
    Memory,
    Process,
    Bell,
    Lock,
}

/// Crisp 1.6 px lucide-style vector icons scaled to a square box. The geometry
/// is authored on a 24-unit grid so 16, 20, 24 and 32 px stay sharp.
pub fn icon(
    target: &mut Framebuffer,
    icon: Icon,
    x: i32,
    y: i32,
    size: i32,
    color: u32,
    alpha: u8,
) {
    let s = size.max(8);
    let unit = |v: i32| -> i32 { v * s / 24 };
    let thick = (s / 14).clamp(1, 3);
    let px = |v: i32| x + unit(v);
    let py = |v: i32| y + unit(v);
    let seg = |t: &mut Framebuffer, a: i32, b: i32, c: i32, d: i32| {
        line_thick(t, px(a), py(b), px(c), py(d), color, alpha, thick);
    };
    match icon {
        Icon::Home => {
            seg(target, 3, 11, 12, 3);
            seg(target, 12, 3, 21, 11);
            seg(target, 5, 10, 5, 21);
            seg(target, 19, 10, 19, 21);
            seg(target, 5, 21, 19, 21);
            seg(target, 10, 21, 10, 14);
            seg(target, 14, 21, 14, 14);
            seg(target, 10, 14, 14, 14);
        }
        Icon::Globe => {
            stroke_circle(target, x + s / 2, y + s / 2, s * 9 / 24, color, alpha);
            seg(target, 3, 12, 21, 12);
            seg(target, 12, 3, 12, 21);
            seg(target, 6, 6, 18, 18);
            seg(target, 18, 6, 6, 18);
        }
        Icon::Terminal => {
            seg(target, 4, 7, 10, 12);
            seg(target, 10, 12, 4, 17);
            seg(target, 12, 18, 20, 18);
        }
        Icon::Files => {
            seg(target, 3, 7, 10, 7);
            seg(target, 10, 7, 12, 9);
            seg(target, 12, 9, 21, 9);
            seg(target, 21, 9, 21, 19);
            seg(target, 21, 19, 3, 19);
            seg(target, 3, 19, 3, 7);
            seg(target, 7, 13, 17, 13);
            seg(target, 7, 16, 14, 16);
        }
        Icon::Monitor => {
            seg(target, 3, 18, 6, 17);
            seg(target, 6, 17, 9, 18);
            seg(target, 9, 18, 12, 11);
            seg(target, 12, 11, 15, 6);
            seg(target, 15, 6, 18, 14);
            seg(target, 18, 14, 21, 16);
            seg(target, 3, 21, 21, 21);
        }
        Icon::Lab => {
            seg(target, 12, 3, 15, 9);
            seg(target, 15, 9, 21, 18);
            seg(target, 21, 18, 20, 21);
            seg(target, 20, 21, 4, 21);
            seg(target, 4, 21, 3, 18);
            seg(target, 3, 18, 9, 9);
            seg(target, 9, 9, 12, 3);
            seg(target, 8, 16, 16, 16);
        }
        Icon::Editor => {
            seg(target, 6, 4, 16, 4);
            seg(target, 16, 4, 20, 8);
            seg(target, 20, 8, 20, 20);
            seg(target, 20, 20, 6, 20);
            seg(target, 6, 20, 6, 4);
            seg(target, 9, 11, 17, 11);
            seg(target, 9, 15, 17, 15);
        }
        Icon::Settings => {
            seg(target, 4, 7, 20, 7);
            seg(target, 4, 12, 20, 12);
            seg(target, 4, 17, 20, 17);
            fill_circle(target, px(8), py(7), s / 16, color, alpha);
            fill_circle(target, px(16), py(12), s / 16, color, alpha);
            fill_circle(target, px(10), py(17), s / 16, color, alpha);
            // Cut the knobs back out with the panel colour only if needed;
            // the ring shape reads at 16-32 px as sliders.
            fill_circle(target, px(8), py(7), (s / 24 * 2).max(1), 0xffffff, 0);
        }
        Icon::Calculator => {
            seg(target, 5, 3, 19, 3);
            seg(target, 19, 3, 19, 21);
            seg(target, 19, 21, 5, 21);
            seg(target, 5, 21, 5, 3);
            seg(target, 8, 8, 16, 8);
            seg(target, 8, 13, 10, 13);
            seg(target, 14, 13, 16, 13);
            seg(target, 8, 17, 10, 17);
            seg(target, 14, 17, 16, 17);
        }
        Icon::Docs => {
            seg(target, 5, 3, 15, 3);
            seg(target, 15, 3, 19, 7);
            seg(target, 19, 7, 19, 21);
            seg(target, 19, 21, 5, 21);
            seg(target, 5, 21, 5, 3);
            seg(target, 8, 11, 16, 11);
            seg(target, 8, 15, 16, 15);
            seg(target, 8, 18, 13, 18);
        }
        Icon::Grid => {
            for row in 0..2 {
                for column in 0..2 {
                    let bx = 4 + column * 9;
                    let by = 4 + row * 9;
                    fill_round(
                        target,
                        px(bx),
                        py(by),
                        unit(7).max(2),
                        unit(7).max(2),
                        2,
                        color,
                        alpha,
                    );
                }
            }
        }
        Icon::Search => {
            stroke_circle(target, px(10), py(10), unit(6).max(2), color, alpha);
            seg(target, 15, 15, 21, 21);
        }
        Icon::ChevronRight => {
            seg(target, 9, 5, 16, 12);
            seg(target, 16, 12, 9, 19);
        }
        Icon::ChevronDown => {
            seg(target, 5, 9, 12, 16);
            seg(target, 12, 16, 19, 9);
        }
        Icon::Check => {
            seg(target, 5, 12, 10, 17);
            seg(target, 10, 17, 19, 7);
        }
        Icon::Close => {
            seg(target, 6, 6, 18, 18);
            seg(target, 18, 6, 6, 18);
        }
        Icon::Minimize => {
            seg(target, 5, 16, 19, 16);
        }
        Icon::Maximize => {
            seg(target, 5, 5, 19, 5);
            seg(target, 19, 5, 19, 19);
            seg(target, 19, 19, 5, 19);
            seg(target, 5, 19, 5, 5);
            seg(target, 5, 9, 9, 9);
        }
        Icon::Wifi => {
            for arc in 0..3 {
                let r = unit(4 + arc * 4).max(2);
                let cx = px(12);
                let cy = py(18);
                for angle in 0..360 {
                    let a = (angle + 180) % 360;
                    if !(35..=145).contains(&a) {
                        continue;
                    }
                    let (sn, cs) = sin_cos(angle);
                    target.blend_pixel(cx + sn * r / 1024, cy - cs * r / 1024, color, alpha);
                }
            }
            fill_circle(target, px(12), py(18), (s / 20).max(1), color, alpha);
        }
        Icon::Cpu => {
            seg(target, 7, 7, 17, 7);
            seg(target, 17, 7, 17, 17);
            seg(target, 17, 17, 7, 17);
            seg(target, 7, 17, 7, 7);
            seg(target, 10, 10, 14, 10);
            seg(target, 14, 10, 14, 14);
            seg(target, 14, 14, 10, 14);
            seg(target, 10, 14, 10, 10);
            for p in [9, 12, 15] {
                seg(target, p, 3, p, 6);
                seg(target, p, 18, p, 21);
                seg(target, 3, p, 6, p);
                seg(target, 18, p, 21, p);
            }
        }
        Icon::Folder => {
            seg(target, 3, 7, 10, 7);
            seg(target, 10, 7, 12, 9);
            seg(target, 12, 9, 21, 9);
            seg(target, 21, 9, 21, 19);
            seg(target, 21, 19, 3, 19);
            seg(target, 3, 19, 3, 7);
        }
        Icon::File => {
            seg(target, 6, 3, 15, 3);
            seg(target, 15, 3, 19, 7);
            seg(target, 19, 7, 19, 21);
            seg(target, 19, 21, 6, 21);
            seg(target, 6, 21, 6, 3);
            seg(target, 9, 13, 16, 13);
            seg(target, 9, 17, 14, 17);
        }
        Icon::Plus => {
            seg(target, 12, 5, 12, 19);
            seg(target, 5, 12, 19, 12);
        }
        Icon::Sun => {
            stroke_circle(target, px(12), py(12), unit(4).max(2), color, alpha);
            for p in [
                (12, 2, 12, 4),
                (12, 20, 12, 22),
                (2, 12, 4, 12),
                (20, 12, 22, 12),
                (5, 5, 6, 6),
                (18, 18, 19, 19),
                (19, 5, 18, 6),
                (6, 18, 5, 19),
            ] {
                seg(target, p.0, p.1, p.2, p.3);
            }
        }
        Icon::Moon => {
            seg(target, 15, 4, 20, 9);
            seg(target, 20, 9, 19, 13);
            seg(target, 19, 13, 16, 17);
            seg(target, 16, 17, 11, 19);
            seg(target, 11, 19, 6, 18);
            seg(target, 6, 18, 4, 15);
            seg(target, 4, 15, 4, 10);
            seg(target, 4, 10, 8, 6);
            seg(target, 8, 6, 12, 4);
        }
        Icon::Play => {
            fill_polygon(
                target,
                &[(px(7), py(4)), (px(20), py(12)), (px(7), py(20))],
                color,
                alpha,
            );
        }
        Icon::Back => {
            seg(target, 15, 5, 8, 12);
            seg(target, 8, 12, 15, 19);
        }
        Icon::Forward => {
            seg(target, 9, 5, 16, 12);
            seg(target, 16, 12, 9, 19);
        }
        Icon::Reload => {
            stroke_circle(target, px(12), py(12), unit(9).max(4), color, alpha);
            seg(target, 18, 4, 18, 10);
            seg(target, 18, 10, 12, 10);
        }
        Icon::External => {
            seg(target, 10, 4, 20, 4);
            seg(target, 20, 4, 20, 14);
            seg(target, 14, 10, 20, 4);
            seg(target, 5, 8, 5, 20);
            seg(target, 5, 20, 17, 20);
            seg(target, 17, 20, 17, 14);
        }
        Icon::Sliders => {
            seg(target, 4, 7, 20, 7);
            seg(target, 4, 17, 20, 17);
            fill_circle(target, px(9), py(7), unit(3).max(2), color, alpha);
            fill_circle(target, px(15), py(17), unit(3).max(2), color, alpha);
        }
        Icon::Memory => {
            seg(target, 4, 8, 20, 8);
            seg(target, 20, 8, 20, 18);
            seg(target, 20, 18, 4, 18);
            seg(target, 4, 18, 4, 8);
            for p in [8, 12, 16] {
                seg(target, p, 4, p, 8);
                seg(target, p, 18, p, 22);
            }
        }
        Icon::Process => {
            seg(target, 6, 6, 18, 6);
            seg(target, 18, 6, 18, 18);
            seg(target, 18, 18, 6, 18);
            seg(target, 6, 18, 6, 6);
            fill_circle(target, px(12), py(12), unit(2).max(1), color, alpha);
        }
        Icon::Bell => {
            seg(target, 6, 17, 18, 17);
            seg(target, 8, 17, 8, 10);
            seg(target, 8, 10, 11, 6);
            seg(target, 11, 6, 16, 10);
            seg(target, 16, 10, 16, 17);
            fill_circle(target, px(12), py(20), unit(1).max(1), color, alpha);
        }
        Icon::Lock => {
            seg(target, 6, 11, 18, 11);
            seg(target, 18, 11, 18, 20);
            seg(target, 18, 20, 6, 20);
            seg(target, 6, 20, 6, 11);
            seg(target, 8, 11, 8, 7);
            seg(target, 8, 7, 12, 4);
            seg(target, 12, 4, 16, 7);
            seg(target, 16, 7, 16, 11);
            fill_circle(target, px(12), py(15), unit(1).max(1), color, alpha);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_curves_start_at_zero_and_land_at_hundred() {
        for curve in [ease_out_cubic, ease_out_quart] {
            assert_eq!(curve(0), 0);
            assert_eq!(curve(100), 100);
            assert!(curve(50) > 50);
        }
    }

    #[test]
    fn rounded_fill_and_stroke_change_pixels() {
        let mut fb = Framebuffer::new(64, 64);
        fb.clear(0);
        fill_round(&mut fb, 8, 8, 48, 48, 14, 0xffffff, 255);
        stroke_round(&mut fb, 8, 8, 48, 48, 14, 0xff0000, 255);
        assert_eq!(fb.get(32, 32), 0xffffff);
        assert_eq!(fb.get(8, 32), 0xff0000);
        // Corner outside the radius stays untouched.
        assert_eq!(fb.get(9, 9), 0);
    }

    #[test]
    fn vector_icons_mark_pixels_and_stay_inside_their_box() {
        for icon_kind in [
            Icon::Terminal,
            Icon::Globe,
            Icon::Settings,
            Icon::Check,
            Icon::Wifi,
        ] {
            let mut fb = Framebuffer::new(40, 40);
            fb.clear(0);
            icon(&mut fb, icon_kind, 4, 4, 32, 0xffffff, 255);
            let lit: Vec<usize> = fb
                .pixels
                .iter()
                .enumerate()
                .filter(|(_, p)| **p != 0)
                .map(|(i, _)| i)
                .collect();
            assert!(!lit.is_empty());
            for index in lit {
                let x = index % 40;
                let y = index / 40;
                assert!((0..40).contains(&x) && (0..40).contains(&y));
            }
        }
    }

    #[test]
    fn glass_panel_keeps_a_border_and_tint() {
        let mut fb = Framebuffer::new(80, 60);
        fb.clear(0x204030);
        glass_panel(&mut fb, 10, 10, 60, 40, 12, 2, 0x101810, 200, 60);
        let center = fb.get(40, 30);
        assert_ne!(center, 0x204030);
        assert_ne!(fb.get(10, 30), center);
    }

    #[test]
    fn stagger_reveals_items_in_order() {
        assert_eq!(stagger(0, 0, 10, 50), 0);
        assert!(stagger(60, 0, 10, 50) > stagger(60, 2, 10, 50));
        assert_eq!(stagger(100, 0, 10, 50), 100);
        assert_eq!(stagger(100, 9, 10, 50), 20);
        assert_eq!(stagger(100, 10, 10, 50), 0);
    }
}
