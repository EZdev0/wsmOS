//! Anti-aliased shell text drawn from the generated coverage atlas.
//!
//! The shell and document surfaces use these proportional faces. Only the
//! Terminal keeps the 8x8 raster font, so it stays a terminal.

use crate::raster::Framebuffer;
use crate::ui_font::{self, Face, BODY, DISPLAY, DOC, DOC_SMALL, HEAD, SMALL, TITLE};

/// Font selector stored in a layout item. `MONO` is the 8x8 terminal face.
pub const MONO: u8 = 0;
pub const DOC_SMALL_KIND: u8 = 1;
pub const DOC_KIND: u8 = 2;
pub const HEAD_KIND: u8 = 3;
pub const DISPLAY_KIND: u8 = 4;

pub fn face_for(kind: u8) -> &'static Face {
    match kind {
        DOC_SMALL_KIND => &DOC_SMALL,
        DOC_KIND => &DOC,
        HEAD_KIND => &HEAD,
        DISPLAY_KIND => &DISPLAY,
        _ => &DOC,
    }
}

pub fn kind_height(kind: u8) -> i32 {
    if kind == MONO {
        8
    } else {
        face_for(kind).size
    }
}

pub fn kind_advance(kind: u8, c: char) -> i32 {
    if kind == MONO {
        0
    } else {
        advance(face_for(kind), c)
    }
}

/// Advance width of `text` in pixels, without kerning.
pub fn width(face: &Face, text: &str) -> i32 {
    text.chars().map(|c| advance(face, c)).sum()
}

/// Advance width of one character.
pub fn advance(face: &Face, c: char) -> i32 {
    let index = glyph_index(c);
    match index {
        Some(index) => face.advance[index] as i32,
        None => face.size / 2,
    }
}

/// Draw `text` with its baseline at `baseline`, blended at `alpha` (0-255).
/// Returns the advance width, so callers can centre the next run.
#[allow(clippy::too_many_arguments)]
pub fn draw(
    target: &mut Framebuffer,
    face: &Face,
    x: i32,
    baseline: i32,
    text: &str,
    color: u32,
    alpha: u8,
) -> i32 {
    draw_tracked(target, face, x, baseline, text, color, alpha, 0)
}

/// Draw text with extra letter spacing. Negative tracking is allowed.
#[allow(clippy::too_many_arguments)]
pub fn draw_tracked(
    target: &mut Framebuffer,
    face: &Face,
    x: i32,
    baseline: i32,
    text: &str,
    color: u32,
    alpha: u8,
    tracking: i32,
) -> i32 {
    let mut pen = x;
    for c in text.chars() {
        let step = advance(face, c);
        let Some(index) = glyph_index(c) else {
            pen += step + tracking;
            continue;
        };
        let glyph_width = face.width[index] as i32;
        let glyph_height = face.height[index] as i32;
        if glyph_width > 0 && glyph_height > 0 {
            let start = face.offset[index] as usize;
            let end = face.offset[index + 1] as usize;
            let width = glyph_width;
            let base_x = pen + face.left[index] as i32;
            let base_y = baseline + face.top[index] as i32;
            for row in 0..glyph_height {
                let row_start = start + (row * ((width + 1) / 2)) as usize;
                for column in 0..width {
                    let byte_index = row_start + (column / 2) as usize;
                    if byte_index >= end || byte_index >= face.bits.len() {
                        continue;
                    }
                    let byte = face.bits[byte_index];
                    let coverage = if column % 2 == 0 {
                        byte >> 4
                    } else {
                        byte & 0x0f
                    };
                    if coverage == 0 {
                        continue;
                    }
                    let value = (coverage as u16 * 17 * alpha as u16 / 255) as u8;
                    target.blend_pixel(base_x + column, base_y + row, color, value);
                }
            }
        }
        pen += step + tracking;
    }
    pen - x
}

/// Draw text horizontally centred inside a rectangle.
#[allow(clippy::too_many_arguments)]
pub fn draw_centered(
    target: &mut Framebuffer,
    face: &Face,
    left: i32,
    box_width: i32,
    baseline: i32,
    text: &str,
    color: u32,
    alpha: u8,
) -> i32 {
    let text_width = width(face, text);
    draw(
        target,
        face,
        left + (box_width - text_width) / 2,
        baseline,
        text,
        color,
        alpha,
    )
}

/// The smallest face, used for tracked uppercase labels.
pub fn small() -> &'static Face {
    &SMALL
}

/// The standard interface face.
pub fn body() -> &'static Face {
    &BODY
}

/// The heading and brand face.
pub fn title() -> &'static Face {
    &TITLE
}

/// Small document copy.
pub fn doc_small() -> &'static Face {
    &DOC_SMALL
}

/// Standard document copy.
pub fn doc() -> &'static Face {
    &DOC
}

/// Document headings.
pub fn head() -> &'static Face {
    &HEAD
}

/// The large boot wordmark.
pub fn display() -> &'static Face {
    &DISPLAY
}

fn glyph_index(c: char) -> Option<usize> {
    let code = c as u32;
    if !(ui_font::FIRST as u32..=ui_font::LAST as u32).contains(&code) {
        return None;
    }
    Some((code - ui_font::FIRST as u32) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn advances_are_positive_and_proportional() {
        assert!(width(body(), "Aurora") > 0);
        assert_ne!(advance(body(), 'i'), advance(body(), 'm'));
        assert_eq!(advance(body(), '\u{4e2d}'), body().size / 2);
    }

    #[test]
    fn drawing_marks_pixels_and_returns_the_advance() {
        let mut fb = Framebuffer::new(160, 32);
        fb.clear(0);
        let advance = draw(&mut fb, title(), 4, 20, "Aurora", 0xffffff, 255);
        assert_eq!(advance, width(title(), "Aurora"));
        assert!(fb.pixels.iter().any(|pixel| *pixel != 0));
    }

    #[test]
    fn centering_never_moves_text_outside_a_wide_box() {
        let mut fb = Framebuffer::new(200, 40);
        draw_centered(&mut fb, body(), 0, 200, 24, "Terminal", 0xffffff, 255);
        let lit = fb
            .pixels
            .iter()
            .enumerate()
            .filter(|(_, pixel)| **pixel != 0);
        let min_x = lit
            .clone()
            .map(|(index, _)| index as i32 % 200)
            .min()
            .unwrap();
        let max_x = lit.map(|(index, _)| index as i32 % 200).max().unwrap();
        assert!(min_x >= 0 && max_x < 200);
        assert!(max_x - min_x > 30);
    }
}
