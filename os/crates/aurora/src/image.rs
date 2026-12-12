//! Minimal bitmap image support for the document engine.
//!
//! The core has no image codec dependency and no network access. Pages receive
//! decoded bytes from the session, and this module understands the simplest
//! format that can carry a real photograph: an uncompressed BMP. Everything is
//! checked arithmetic and safe indexing; malformed input returns `None`.

use crate::raster::Framebuffer;
use alloc::vec::Vec;

/// An opaque RGB bitmap. The framebuffer stores the same `0x00RRGGBB` layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u32>,
}

fn le_u16(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at + 2)?;
    Some(u16::from_le_bytes([b[0], b[1]]) as u32)
}

fn le_u32(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn le_i32(data: &[u8], at: usize) -> Option<i32> {
    Some(le_u32(data, at)? as i32)
}

/// Decode an uncompressed BI_RGB BMP with 24-bit or 32-bit pixels.
///
/// Both bottom-up (positive height) and top-down (negative height) images are
/// accepted. Compressed BMPs, palette images, and malformed lengths return
/// `None`; the caller keeps the alt-text placeholder in that case.
pub fn decode_bmp(data: &[u8]) -> Option<Bitmap> {
    if data.get(0..2)? != b"BM".as_slice() {
        return None;
    }
    let data_offset = le_u32(data, 10)? as usize;
    let dib_size = le_u32(data, 14)?;
    if dib_size < 40 {
        return None;
    }
    let width = le_i32(data, 18)?;
    let signed_height = le_i32(data, 22)?;
    let planes = le_u16(data, 26)?;
    let bpp = le_u16(data, 28)?;
    let compression = le_u32(data, 30)?;
    if planes != 1 || compression != 0 || !matches!(bpp, 24 | 32) {
        return None;
    }
    if width <= 0 || signed_height == 0 || width > 8192 || signed_height.unsigned_abs() > 8192 {
        return None;
    }
    let top_down = signed_height < 0;
    let height = signed_height.unsigned_abs() as i32;
    let bytes_per_pixel = (bpp / 8) as usize;
    let row_stride = bytes_per_pixel
        .checked_mul(width as usize)?
        .div_ceil(4)
        .checked_mul(4)?;
    let total = row_stride.checked_mul(height as usize)?;
    let end = data_offset.checked_add(total)?;
    if end > data.len() {
        return None;
    }
    let mut pixels = Vec::with_capacity((width as usize).checked_mul(height as usize)?);
    for row in 0..height as usize {
        let source_row = if top_down {
            row
        } else {
            height as usize - 1 - row
        };
        let start = data_offset + source_row * row_stride;
        for column in 0..width as usize {
            let at = start + column * bytes_per_pixel;
            let blue = *data.get(at)? as u32;
            let green = *data.get(at + 1)? as u32;
            let red = *data.get(at + 2)? as u32;
            pixels.push((red << 16) | (green << 8) | blue);
        }
    }
    Some(Bitmap {
        width,
        height,
        pixels,
    })
}

/// Draw `bitmap` inside the box at `(x, y, w, h)`.
///
/// The image keeps its aspect ratio, is centred in the box, uses nearest
/// neighbour sampling, and every pixel goes through the framebuffer's clip.
pub fn draw_scaled(target: &mut Framebuffer, bitmap: &Bitmap, x: i32, y: i32, w: i32, h: i32) {
    if w <= 0 || h <= 0 || bitmap.width <= 0 || bitmap.height <= 0 {
        return;
    }
    let (bw, bh) = (bitmap.width, bitmap.height);
    let by_width = (w, (w as i64 * bh as i64 / bw as i64).max(1) as i32);
    let by_height = ((h as i64 * bw as i64 / bh as i64).max(1) as i32, h);
    let (dest_w, dest_h) = if by_width.1 <= h { by_width } else { by_height };
    let dest_w = dest_w.min(w).max(1);
    let dest_h = dest_h.min(h).max(1);
    let left = x + (w - dest_w) / 2;
    let top = y + (h - dest_h) / 2;
    for row in 0..dest_h {
        let sy = row as i64 * bh as i64 / dest_h as i64;
        for column in 0..dest_w {
            let sx = column as i64 * bw as i64 / dest_w as i64;
            let index = sy as usize * bw as usize + sx as usize;
            if let Some(&pixel) = bitmap.pixels.get(index) {
                target.blend_pixel(left + column, top + row, pixel, 255);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bmp(width: i32, height: i32, rows: &[&[(u8, u8, u8)]]) -> Vec<u8> {
        let bpp = 3usize;
        let stride = (width as usize * bpp).div_ceil(4) * 4;
        let pixel_bytes = stride * height as usize;
        let offset = 54usize;
        let mut data = Vec::new();
        data.extend_from_slice(b"BM");
        data.extend_from_slice(&((offset + pixel_bytes) as u32).to_le_bytes());
        data.extend_from_slice(&[0, 0, 0, 0]);
        data.extend_from_slice(&(offset as u32).to_le_bytes());
        data.extend_from_slice(&40u32.to_le_bytes());
        data.extend_from_slice(&width.to_le_bytes());
        data.extend_from_slice(&height.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&24u16.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
        // DPI, palette count, and reserved colour fields complete the 54-byte
        // header. Append rows bottom-up exactly as BMP stores them.
        data.extend_from_slice(&[0; 16]);
        data.truncate(offset);
        for row in rows.iter().rev() {
            let mut line = Vec::with_capacity(stride);
            for &(r, g, b) in row.iter() {
                line.extend_from_slice(&[b, g, r]);
            }
            while line.len() < stride {
                line.push(0);
            }
            data.extend_from_slice(&line);
        }
        data
    }

    #[test]
    fn decodes_24_bit_bottom_up_with_padding() {
        let data = bmp(
            2,
            2,
            &[&[(0, 0, 255), (0, 255, 0)], &[(255, 0, 0), (255, 255, 255)]],
        );
        let bitmap = decode_bmp(&data).expect("valid BMP");
        assert_eq!((bitmap.width, bitmap.height), (2, 2));
        // Top row from the BMP's last stored row.
        assert_eq!(bitmap.pixels[0], 0x0000ff);
        assert_eq!(bitmap.pixels[1], 0x00ff00);
        // Bottom row.
        assert_eq!(bitmap.pixels[2], 0xff0000);
        assert_eq!(bitmap.pixels[3], 0xffffff);
    }

    #[test]
    fn rejects_truncated_and_compressed_images() {
        let data = bmp(2, 1, &[&[(1, 2, 3), (4, 5, 6)]]);
        assert!(decode_bmp(&data[..data.len() - 1]).is_none());
        let mut compressed = data.clone();
        compressed[30] = 1;
        assert!(decode_bmp(&compressed).is_none());
        assert!(decode_bmp(b"not a bitmap").is_none());
    }

    #[test]
    fn scaled_draw_keeps_aspect_and_clips() {
        let bitmap = Bitmap {
            width: 2,
            height: 1,
            pixels: alloc::vec![0xff0000, 0x0000ff],
        };
        let mut fb = Framebuffer::new(10, 10);
        fb.clear(0);
        draw_scaled(&mut fb, &bitmap, 2, 2, 4, 4);
        // A 2:1 image in a 4x4 box becomes 4x2, centred at y=3.
        assert_eq!(fb.get(2, 2), 0);
        assert_eq!(fb.get(2, 3), 0xff0000);
        assert_eq!(fb.get(5, 4), 0x0000ff);
        // Off-screen target positions do not panic.
        draw_scaled(&mut fb, &bitmap, -20, -20, 8, 8);
    }
}
