//! Software rasterizer. Pixels are `0x00RRGGBB` (the byte order of a 32-bit
//! little-endian BGRX linear framebuffer, as used by VGA/Bochs hardware).

use crate::font;
use alloc::vec;
use alloc::vec::Vec;

pub struct Framebuffer {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
    /// Inclusive-exclusive clip rectangle: `[x0, y0, x1, y1]`.
    clip: [i32; 4],
}

impl Framebuffer {
    pub fn new(width: i32, height: i32) -> Self {
        let (w, h) = (width.max(1), height.max(1));
        Framebuffer {
            width: w,
            height: h,
            pixels: vec![0xFFFFFF; (w * h) as usize],
            clip: [0, 0, w, h],
        }
    }

    /// Replace this framebuffer with a copy of `source`. The allocation is
    /// reused, so a steady animation does not allocate a frame per tick.
    pub fn copy_from(&mut self, source: &Framebuffer) {
        self.width = source.width;
        self.height = source.height;
        self.pixels.clear();
        self.pixels.extend_from_slice(&source.pixels);
        self.clip = [0, 0, self.width, self.height];
    }

    pub fn resize(&mut self, width: i32, height: i32) {
        let (w, h) = (width.max(1), height.max(1));
        if w != self.width || h != self.height {
            self.width = w;
            self.height = h;
            self.pixels.clear();
            self.pixels.resize((w * h) as usize, 0xFFFFFF);
            self.clip = [0, 0, w, h];
        }
    }

    /// Limit every later paint to a rectangle. Intersects with the current clip.
    pub fn set_clip(&mut self, x: i32, y: i32, width: i32, height: i32) {
        let x0 = x.max(self.clip[0]);
        let y0 = y.max(self.clip[1]);
        let x1 = x.saturating_add(width.max(0)).min(self.clip[2]);
        let y1 = y.saturating_add(height.max(0)).min(self.clip[3]);
        self.clip = [x0, y0, x1.max(x0), y1.max(y0)];
    }

    pub fn clip_rect(&self) -> [i32; 4] {
        self.clip
    }

    pub fn restore_clip(&mut self, clip: [i32; 4]) {
        self.clip = clip;
    }

    pub fn reset_clip(&mut self) {
        self.clip = [0, 0, self.width, self.height];
    }

    pub fn clip(&self) -> [i32; 4] {
        self.clip
    }

    pub fn clear(&mut self, color: u32) {
        self.pixels.fill(color);
    }

    /// Fill a rectangle, clipped to the framebuffer and the active clip.
    pub fn fill_rect(&mut self, x: i32, y: i32, w: i32, h: i32, color: u32) {
        let x0 = x.max(self.clip[0]);
        let y0 = y.max(self.clip[1]);
        let x1 = (x.saturating_add(w)).min(self.clip[2]);
        let y1 = (y.saturating_add(h)).min(self.clip[3]);
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        for row in y0..y1 {
            let start = (row * self.width + x0) as usize;
            let end = (row * self.width + x1) as usize;
            self.pixels[start..end].fill(color);
        }
    }

    /// Copy `source` into this framebuffer at (`x`, `y`), clipping both edges.
    pub fn blit_from(&mut self, source: &Framebuffer, x: i32, y: i32) {
        let dest_x = x.max(self.clip[0]);
        let dest_y = y.max(self.clip[1]);
        let src_x = (self.clip[0] - x).max(0);
        let src_y = (self.clip[1] - y).max(0);
        let width = (source.width - src_x).min(self.clip[2] - dest_x).max(0);
        let height = (source.height - src_y).min(self.clip[3] - dest_y).max(0);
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

    /// Mix one pixel with the destination using 8-bit alpha.
    pub fn blend_pixel(&mut self, x: i32, y: i32, color: u32, alpha: u8) {
        let clip = self.clip;
        if x < clip[0] || y < clip[1] || x >= clip[2] || y >= clip[3] {
            return;
        }
        if alpha == 0 {
            return;
        }
        if alpha == 255 {
            self.pixels[(y * self.width + x) as usize] = color & 0x00ff_ffff;
            return;
        }
        let index = (y * self.width + x) as usize;
        let destination = self.pixels[index];
        let a = alpha as u32;
        let inverse = 255 - a;
        let mut result = 0;
        for shift in [16, 8, 0] {
            let source = (color >> shift) & 0xff;
            let backdrop = (destination >> shift) & 0xff;
            // Exact `sum / 255` without an integer division per channel.
            let sum = source * a + backdrop * inverse;
            result |= (((sum + (sum >> 8) + 1) >> 8) << shift) & 0xff_ffff;
        }
        self.pixels[index] = result;
    }

    /// Blend a solid rectangle, clipped to the framebuffer and the active clip.
    pub fn blend_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: u32, alpha: u8) {
        let x0 = x.max(self.clip[0]);
        let y0 = y.max(self.clip[1]);
        let x1 = (x.saturating_add(width)).min(self.clip[2]);
        let y1 = (y.saturating_add(height)).min(self.clip[3]);
        if x1 <= x0 || y1 <= y0 || alpha == 0 {
            return;
        }
        if alpha == 255 {
            self.fill_rect(x, y, width, height, color);
            return;
        }
        let a = alpha as u32;
        let inverse = 255 - a;
        for row in y0..y1 {
            let start = (row * self.width + x0) as usize;
            let end = (row * self.width + x1) as usize;
            for pixel in &mut self.pixels[start..end] {
                let mut result = 0;
                for shift in [16, 8, 0] {
                    let source = (color >> shift) & 0xff;
                    let backdrop = (*pixel >> shift) & 0xff;
                    // Exact `sum / 255` without an integer division per channel.
                    let sum = source * a + backdrop * inverse;
                    result |= (((sum + (sum >> 8) + 1) >> 8) << shift) & 0xff_ffff;
                }
                *pixel = result;
            }
        }
    }

    /// Blend a solid rectangle through three 256-entry channel tables. The
    /// table build is tiny, and the inner loop becomes one lookup per channel.
    /// Use it for large washes such as the launcher dim.
    pub fn blend_rect_table(
        &mut self,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        color: u32,
        alpha: u8,
    ) {
        let x0 = x.max(self.clip[0]);
        let y0 = y.max(self.clip[1]);
        let x1 = (x.saturating_add(width)).min(self.clip[2]);
        let y1 = (y.saturating_add(height)).min(self.clip[3]);
        if x1 <= x0 || y1 <= y0 || alpha == 0 {
            return;
        }
        if alpha == 255 {
            self.fill_rect(x, y, width, height, color);
            return;
        }
        let a = alpha as u32;
        let inverse = 255 - a;
        let mut tables = [[0u8; 256]; 3];
        for (table, shift) in tables.iter_mut().zip([16, 8, 0]) {
            let source = (color >> shift) & 0xff;
            for (value, entry) in table.iter_mut().enumerate() {
                let sum = source * a + value as u32 * inverse;
                *entry = ((sum + (sum >> 8) + 1) >> 8) as u8;
            }
        }
        let (red, green, blue) = (tables[0], tables[1], tables[2]);
        for row in y0..y1 {
            let start = (row * self.width + x0) as usize;
            let end = (row * self.width + x1) as usize;
            for pixel in &mut self.pixels[start..end] {
                let value = *pixel;
                *pixel = ((red[((value >> 16) & 0xff) as usize] as u32) << 16)
                    | ((green[((value >> 8) & 0xff) as usize] as u32) << 8)
                    | blue[(value & 0xff) as usize] as u32;
            }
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

    /// An exact copy of a screen region, used to restore rounded window
    /// corners after the opaque page content has been painted.
    pub fn copy_rect(&self, x: i32, y: i32, w: i32, h: i32) -> Vec<u32> {
        let mut out = Vec::with_capacity((w.max(1) * h.max(1)) as usize);
        for row in 0..h.max(1) {
            for column in 0..w.max(1) {
                let sx = (x + column).clamp(0, self.width - 1);
                let sy = (y + row).clamp(0, self.height - 1);
                out.push(self.pixels[(sy * self.width + sx) as usize]);
            }
        }
        out
    }

    /// A box-blurred copy of a screen region, used by the translucent window
    /// title bars. Reading the already-composited pixels keeps the blur over
    /// the wallpaper and over lower windows, not over an imagined backdrop.
    pub fn blurred_rect(&self, x: i32, y: i32, w: i32, h: i32, radius: i32) -> Vec<u32> {
        let (w, h) = (w.max(1), h.max(1));
        let radius = radius.max(1);
        let mut out = Vec::with_capacity((w * h) as usize);
        for row in 0..h {
            for column in 0..w {
                let mut red = 0u32;
                let mut green = 0u32;
                let mut blue = 0u32;
                let mut count = 0u32;
                for dy in (-radius..=radius).step_by(2) {
                    let sy = (y + row + dy).clamp(0, self.height - 1);
                    for dx in (-radius..=radius).step_by(2) {
                        let sx = (x + column + dx).clamp(0, self.width - 1);
                        let pixel = self.pixels[(sy * self.width + sx) as usize];
                        red += (pixel >> 16) & 0xff;
                        green += (pixel >> 8) & 0xff;
                        blue += pixel & 0xff;
                        count += 1;
                    }
                }
                out.push(((red / count) << 16) | ((green / count) << 8) | (blue / count));
            }
        }
        out
    }

    /// Convert to RGBA bytes (for HTML canvas `ImageData`).
    pub fn write_rgba(&self, out: &mut Vec<u8>) {
        out.resize(self.pixels.len() * 4, 0);
        for (pixel, chunk) in self.pixels.iter().zip(out.as_chunks_mut::<4>().0) {
            chunk[0] = (pixel >> 16) as u8;
            chunk[1] = (pixel >> 8) as u8;
            chunk[2] = *pixel as u8;
            chunk[3] = 0xFF;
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
    fn clip_limits_fills_and_can_be_reset() {
        let mut fb = Framebuffer::new(10, 10);
        fb.clear(0);
        fb.set_clip(2, 2, 4, 4);
        fb.fill_rect(0, 0, 10, 10, 0xFF0000);
        assert_eq!(fb.get(1, 1), 0);
        assert_eq!(fb.get(2, 2), 0xFF0000);
        assert_eq!(fb.get(5, 5), 0xFF0000);
        assert_eq!(fb.get(6, 6), 0);
        fb.set_clip(2, 2, 1, 1);
        assert_eq!(fb.clip(), [2, 2, 3, 3]);
        fb.set_clip(0, 0, 1, 1);
        assert_eq!(fb.clip(), [2, 2, 2, 2]);
        fb.reset_clip();
        fb.fill_rect(0, 0, 10, 10, 0x00FF00);
        assert_eq!(fb.get(0, 0), 0x00FF00);
        assert_eq!(fb.get(9, 9), 0x00FF00);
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
