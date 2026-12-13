//! Bitmap image support for the document engine.
//!
//! The core has no network access. Pages receive encoded bytes from the
//! session, and this module decodes uncompressed BMP, PNG, and baseline JPEG.
//! The PNG and JPEG decoders are pure Rust and build without `std`. Header
//! dimensions and pixel counts are checked before a decoder allocates.

use crate::raster::Framebuffer;
use alloc::vec::Vec;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_core::result::DecodingResult;
use zune_jpeg::JpegDecoder;
use zune_png::PngDecoder;

/// Largest accepted width or height for any image format.
const MAX_DIMENSION: usize = 8192;
/// Largest accepted decoded pixel count. An 8192 x 8192 header is rejected
/// before its pixel buffer is allocated.
const MAX_PIXELS: usize = 8 * 1024 * 1024;
/// Do not hand a larger compressed payload to a decoder.
const MAX_ENCODED_BYTES: usize = 16 * 1024 * 1024;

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

fn be_u32(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at + 4)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn be_u16(data: &[u8], at: usize) -> Option<u16> {
    let b = data.get(at..at + 2)?;
    Some(u16::from_be_bytes([b[0], b[1]]))
}

/// Read the IHDR size without trusting the rest of the PNG stream.
fn png_size(data: &[u8]) -> Option<(usize, usize)> {
    if data.get(0..8)? != b"\x89PNG\r\n\x1a\n".as_slice() || data.get(12..16)? != b"IHDR" {
        return None;
    }
    let width = be_u32(data, 16)? as usize;
    let height = be_u32(data, 20)? as usize;
    checked_size(width, height)
}

/// Find the first start-of-frame marker. JPEG dimensions live there, before
/// the compressed scan data, so a hostile 60000 x 60000 header is rejected
/// before the decoder allocates its picture buffer.
fn jpeg_size(data: &[u8]) -> Option<(usize, usize)> {
    if data.get(0..2)? != b"\xff\xd8".as_slice() {
        return None;
    }
    let mut at = 2usize;
    while at + 4 <= data.len() {
        if data[at] != 0xff {
            at += 1;
            continue;
        }
        while data.get(at + 1) == Some(&0xff) {
            at += 1;
        }
        let marker = *data.get(at + 1)?;
        at += 2;
        // Standalone markers carry no length field.
        if marker == 0x01 || (0xd0..=0xd8).contains(&marker) {
            continue;
        }
        if marker == 0xd9 || marker == 0xda {
            break;
        }
        let length = be_u16(data, at)? as usize;
        if length < 2 || at.checked_add(length)? > data.len() {
            return None;
        }
        let frame = matches!(
            marker,
            0xc0 | 0xc1
                | 0xc2
                | 0xc3
                | 0xc5
                | 0xc6
                | 0xc7
                | 0xc9
                | 0xca
                | 0xcb
                | 0xcd
                | 0xce
                | 0xcf
        );
        if frame {
            if length < 7 {
                return None;
            }
            let height = be_u16(data, at + 3)? as usize;
            let width = be_u16(data, at + 5)? as usize;
            return checked_size(width, height);
        }
        at += length;
    }
    None
}

fn checked_size(width: usize, height: usize) -> Option<(usize, usize)> {
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        return None;
    }
    if width.checked_mul(height)? > MAX_PIXELS {
        return None;
    }
    Some((width, height))
}

fn opaque_channel(channel: u8, alpha: u8) -> u32 {
    // The bitmap has no alpha channel. Composite a transparent pixel over the
    // cream page so anti-aliased edges stay soft instead of turning black.
    (channel as u32 * alpha as u32 + 255 * (255 - alpha as u32)) / 255
}

fn png_bitmap(
    width: usize,
    height: usize,
    colorspace: ColorSpace,
    pixels: &[u8],
) -> Option<Bitmap> {
    let count = width.checked_mul(height)?;
    let mut out = Vec::with_capacity(count);
    match colorspace {
        ColorSpace::RGBA => {
            if pixels.len() < count.checked_mul(4)? {
                return None;
            }
            for pixel in pixels.as_chunks::<4>().0.iter().take(count) {
                let alpha = pixel[3];
                let red = opaque_channel(pixel[0], alpha);
                let green = opaque_channel(pixel[1], alpha);
                let blue = opaque_channel(pixel[2], alpha);
                out.push((red << 16) | (green << 8) | blue);
            }
        }
        ColorSpace::LumaA => {
            if pixels.len() < count.checked_mul(2)? {
                return None;
            }
            for pixel in pixels.as_chunks::<2>().0.iter().take(count) {
                let gray = opaque_channel(pixel[0], pixel[1]);
                out.push((gray << 16) | (gray << 8) | gray);
            }
        }
        _ => return None,
    }
    Some(Bitmap {
        width: width as i32,
        height: height as i32,
        pixels: out,
    })
}

fn decode_png(data: &[u8]) -> Option<Bitmap> {
    let (width, height) = png_size(data)?;
    let options = DecoderOptions::default()
        .png_set_add_alpha_channel(true)
        .png_set_strip_to_8bit(true);
    let mut decoder = PngDecoder::new_with_options(ZCursor::new(data), options);
    let decoded = decoder.decode().ok()?;
    let colorspace = decoder.colorspace()?;
    let bytes = match decoded {
        DecodingResult::U8(bytes) => bytes,
        DecodingResult::U16(words) => words.into_iter().map(|value| (value >> 8) as u8).collect(),
        _ => return None,
    };
    let info = decoder.info()?;
    if info.width != width || info.height != height {
        return None;
    }
    png_bitmap(width, height, colorspace, &bytes)
}

fn decode_jpeg(data: &[u8]) -> Option<Bitmap> {
    let (width, height) = jpeg_size(data)?;
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGB);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let bytes = decoder.decode().ok()?;
    let info = decoder.info()?;
    if usize::from(info.width) != width || usize::from(info.height) != height {
        return None;
    }
    let count = width.checked_mul(height)?;
    let mut pixels = Vec::with_capacity(count);
    if bytes.len() >= count.checked_mul(3)? {
        for pixel in bytes.as_chunks::<3>().0.iter().take(count) {
            pixels.push(((pixel[0] as u32) << 16) | ((pixel[1] as u32) << 8) | pixel[2] as u32);
        }
    } else if bytes.len() >= count {
        // A grayscale source stays one channel even when RGB is requested.
        for &gray in bytes.iter().take(count) {
            pixels.push(((gray as u32) << 16) | ((gray as u32) << 8) | gray as u32);
        }
    } else {
        return None;
    }
    Some(Bitmap {
        width: width as i32,
        height: height as i32,
        pixels,
    })
}

/// Decode the first frame of a BMP, PNG, or baseline JPEG image.
///
/// The format comes from the file signature, not the URL or a Content-Type
/// header. A malformed, truncated, too-large, or unsupported image returns
/// `None`; the caller keeps its alt-text placeholder.
pub fn decode_image(data: &[u8]) -> Option<Bitmap> {
    if data.len() > MAX_ENCODED_BYTES || data.len() < 8 {
        return None;
    }
    if data.starts_with(b"BM") {
        decode_bmp(data)
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png(data)
    } else if data.starts_with(b"\xff\xd8\xff") {
        decode_jpeg(data)
    } else {
        None
    }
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
    if width <= 0
        || signed_height == 0
        || width as usize > MAX_DIMENSION
        || signed_height.unsigned_abs() as usize > MAX_DIMENSION
    {
        return None;
    }
    if (width as usize).checked_mul(signed_height.unsigned_abs() as usize)? > MAX_PIXELS {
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
        assert_eq!(decode_image(&data), Some(bitmap.clone()));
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
    fn decodes_png_rgba_with_alpha_compositing() {
        let data = include_bytes!("../tests/fixtures/pixels.png");
        let bitmap = decode_image(data).expect("valid PNG");
        assert_eq!((bitmap.width, bitmap.height), (2, 2));
        assert_eq!(bitmap.pixels[0], 0xff0000);
        assert_eq!(bitmap.pixels[1], 0x00ff00);
        assert_eq!(bitmap.pixels[2], 0x0000ff);
        // Half-transparent red over the cream page becomes a light red.
        assert_eq!(bitmap.pixels[3], 0xff7f7f);
    }

    #[test]
    fn decodes_baseline_jpeg_to_rgb() {
        let data = include_bytes!("../tests/fixtures/pixels.jpg");
        let bitmap = decode_image(data).expect("valid JPEG");
        assert_eq!((bitmap.width, bitmap.height), (16, 16));
        let sample = |x: usize, y: usize| bitmap.pixels[y * 16 + x];
        let close = |pixel: u32, red: u32, green: u32, blue: u32| {
            let r = (pixel >> 16) & 0xff;
            let g = (pixel >> 8) & 0xff;
            let b = pixel & 0xff;
            r.abs_diff(red) < 24 && g.abs_diff(green) < 24 && b.abs_diff(blue) < 24
        };
        assert!(
            close(sample(2, 2), 255, 0, 0),
            "top-left: {:06x}",
            sample(2, 2)
        );
        assert!(
            close(sample(13, 2), 0, 255, 0),
            "top-right: {:06x}",
            sample(13, 2)
        );
        assert!(
            close(sample(2, 13), 0, 0, 255),
            "bottom-left: {:06x}",
            sample(2, 13)
        );
        assert!(
            close(sample(13, 13), 255, 255, 0),
            "bottom-right: {:06x}",
            sample(13, 13)
        );
    }

    #[test]
    fn decode_image_rejects_truncated_and_oversized_inputs() {
        let png = include_bytes!("../tests/fixtures/pixels.png");
        let jpeg = include_bytes!("../tests/fixtures/pixels.jpg");
        assert!(decode_image(b"not an image").is_none());
        assert!(decode_image(&png[..png.len() / 2]).is_none());
        assert!(decode_image(&jpeg[..jpeg.len() / 2]).is_none());

        // Reject an 8192 px square before its 64M-pixel allocation is tried.
        let mut huge_png = png.to_vec();
        huge_png[16..20].copy_from_slice(&8192u32.to_be_bytes());
        huge_png[20..24].copy_from_slice(&8192u32.to_be_bytes());
        assert!(decode_image(&huge_png).is_none());

        // A 6000 x 6000 JPEG header exceeds the 8M-pixel cap.
        let mut huge_jpeg = jpeg.to_vec();
        let frame = huge_jpeg
            .windows(2)
            .position(|window| window == [0xff, 0xc0])
            .expect("baseline SOF marker");
        huge_jpeg[frame + 5..frame + 7].copy_from_slice(&6000u16.to_be_bytes());
        huge_jpeg[frame + 7..frame + 9].copy_from_slice(&6000u16.to_be_bytes());
        assert!(decode_image(&huge_jpeg).is_none());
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
