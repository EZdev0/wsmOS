//! Software rasterizer. Pixels are `0x00RRGGBB` (the byte order of a 32-bit
//! little-endian BGRX linear framebuffer, as used by VGA/Bochs hardware).

use crate::font;
use alloc::vec;
use alloc::vec::Vec;

pub struct Framebuffer {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

impl Framebuffer {
    pub fn new(width: i32, height: i32) -> Self {
        let (w, h) = (width.max(1), height.max(1));
        Framebuffer {
            width: w,
            height: h,
            pixels: vec![0xFFFFFF; (w * h) as usize],
        }
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        let (w, h) = (width.max(1), height.max(1));
        if w != self.width || h != self.height {
            self.width = w;
            self.height = h;
            self.pixels.clear();
            self.pixels.resize((w * h) as usize, 0xFFFFFF);
        }
    }

    pub fn clear(&mut self, color: u32) {
        for p in self.pixels.iter_mut() {
            *p = color;
        }
    }

    /// Fill a rectangle, clipped to the framebuffer.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x.saturating_add(w)).min(self.width);
        let y1 = (y.saturating_add(h)).min(self.height);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        for row in y0..y1 {
            let start = (row * self.width + x0) as usize;
            let end = (row * self.width + x1) as usize;
            for p in &mut self.pixels[start..end] {
                *p = color;
            }
        }
    }

    /// Copy `source` into this framebuffer at (`x`, `y`), clipping both edges.
    pub fn blit_from(&mut self, source: &Framebuffer, x: i32, y: i32) {
        let dest_x = x.max(0);
        let dest_y = y.max(0);
        let src_x = x.saturating_neg().max(0);
        let src_y = y.saturating_neg().max(0);
        let width = (source.width - src_x).min(self.width - dest_x).max(0);
        let height = (source.height - src_y).min(self.height - dest_y).max(0);
        if width == 0 || height == 0 {
            return;
        }
        for row in 0..height {
            let source_start = ((src_y + row) * source.width + src_x) as usize;
            let target_start = ((dest_y + row) * self.width + dest_x) as usize;
            let count = width as usize;
            self.pixels[target_start..target_start + count]
                .copy_from_slice(&source.pixels[source_start..source_start + count]);
        }
    }

    pub fn get(&self, x: i32, y: i32) -> u32 {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            0
        } else {
            self.pixels[(y * self.width + x) as usize]
        }
    }

    /// Draw one glyph scaled by an integer factor. Returns the advance in pixels.
    #[allow(clippy::too_many_arguments)] // flat paint ABI used by layout and the desktop
    pub fn draw_glyph(
        &mut self,
        x: i32,
        y: i32,
        c: char,
        color: u32,
        scale: i32,
        bold: bool,
        italic: bool,
    ) -> i32 {
        let g = font::glyph(c);
        let gh = 8 * scale;
        if y + gh < 0 || y >= self.height || x + 9 * scale < 0 || x >= self.width {
            return font::GLYPH * scale;
        }
        for (row, bits) in g.iter().enumerate() {
            if *bits == 0 {
                continue;
            }
            let skew = if italic {
                (7 - row as i32) * scale / 4
            } else {
                0
            };
            for col in 0..8 {
                if bits & (1 << col) != 0 {
                    let px = x + col * scale + skew;
                    let py = y + row as i32 * scale;
                    self.fill_rect(px, py, scale, scale, color);
                    if bold {
                        self.fill_rect(px + 1, py, scale, scale, color);
                    }
                }
            }
        }
        font::GLYPH * scale
    }

    /// Draw a string. Returns the total advance.
    #[allow(clippy::too_many_arguments)] // keep the call shape identical to draw_glyph
    pub fn draw_text(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        color: u32,
        scale: i32,
        bold: bool,
        italic: bool,
    ) -> i32 {
        let mut cx = x;
        for c in text.chars() {
            cx += self.draw_glyph(cx, y, c, color, scale, bold, italic);
        }
        cx - x
    }

    /// Convert to RGBA bytes (for HTML canvas `ImageData`).
    pub fn write_rgba(&self, out: &mut Vec<u8>) {
        out.clear();
        out.reserve(self.pixels.len() * 4);
        for &p in &self.pixels {
            out.push((p >> 16) as u8);
            out.push((p >> 8) as u8);
            out.push(p as u8);
            out.push(0xFF);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_is_clipped() {
        let mut fb = Framebuffer::new(10, 10);
        fb.clear(0);
        fb.fill_rect(-5, -5, 10, 10, 0xFF0000);
        assert_eq!(fb.get(0, 0), 0xFF0000);
        assert_eq!(fb.get(4, 4), 0xFF0000);
        assert_eq!(fb.get(5, 5), 0);
        fb.fill_rect(8, 8, 100, 100, 0x00FF00);
        assert_eq!(fb.get(9, 9), 0x00FF00);
    }

    #[test]
    fn blit_is_clipped_on_all_edges() {
        let mut source = Framebuffer::new(3, 2);
        source.pixels = alloc::vec![1, 2, 3, 4, 5, 6];
        let mut target = Framebuffer::new(2, 2);
        target.blit_from(&source, -1, 0);
        assert_eq!(target.pixels, [2, 3, 5, 6]);

        target.clear(0);
        target.blit_from(&source, 1, 1);
        assert_eq!(target.pixels, [0, 0, 0, 1]);
    }

    #[test]
    fn text_draws_pixels_and_advances() {
        let mut fb = Framebuffer::new(64, 32);
        fb.clear(0xFFFFFF);
        let adv = fb.draw_text(0, 0, "Hi", 0, 2, false, false);
        assert_eq!(adv, 32);
        assert!(fb.pixels.contains(&0));
    }

    #[test]
    fn rgba_conversion() {
        let mut fb = Framebuffer::new(1, 1);
        fb.clear(0x112233);
        let mut v = Vec::new();
        fb.write_rgba(&mut v);
        assert_eq!(v, [0x11, 0x22, 0x33, 0xFF]);
    }
}
