#!/usr/bin/env python3
"""Generate the anti-aliased UI font atlas for the Rust desktop shell.

The shell needs proportional, anti-aliased text for the top bar, dock,
launcher, window titles, and the boot screen. The shared core cannot carry a
full font rasterizer, so this script bakes the 95 printable ASCII glyphs into a
compact 4-bit coverage atlas. The generated Rust file is committed; running
this script again needs Pillow and the Inter variable font:

    python3 -m venv /tmp/font-venv
    /tmp/font-venv/bin/pip install pillow
    curl -L -o /tmp/Inter.ttf \
      "https://github.com/google/fonts/raw/main/ofl/inter/Inter%5Bopsz,wght%5D.ttf"
    /tmp/font-venv/bin/python scripts/generate_ui_font.py /tmp/Inter.ttf

Inter is licensed under the SIL Open Font License 1.1. Only rasterized glyph
coverage is stored, not the font file.
"""

from __future__ import annotations

import sys
from pathlib import Path

from PIL import Image, ImageDraw, ImageFont

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "os/crates/aurora/src/ui_font.rs"
FIRST = 32
LAST = 126

# name, pixel size, weight, line height, descriptive weight in the comment
FACES = [
    ("SMALL", 11, 600, 14),
    ("BODY", 13, 500, 17),
    ("TITLE", 15, 650, 20),
    ("DOC_SMALL", 12, 400, 16),
    ("DOC", 15, 400, 21),
    ("HEAD", 22, 400, 28),
    ("DISPLAY", 60, 700, 62),
]


def build(face, size: int, weight: int):
    font = ImageFont.truetype(face, size)
    try:
        font.set_variation_by_axes([max(14, size), weight])
    except Exception:  # A static font has no variation axes.
        pass
    probe = ImageDraw.Draw(Image.new("L", (8, 8)))
    advances, lefts, tops, widths, heights, blobs, offsets = [], [], [], [], [], [], []
    cursor = 0
    for code in range(FIRST, LAST + 1):
        text = chr(code)
        advance = max(0, round(font.getlength(text)))
        advances.append(advance)
        bbox = probe.textbbox((0, 0), text, font=font, anchor="ls")
        left, top, right, bottom = bbox
        width = max(0, right - left)
        height = max(0, bottom - top)
        bitmap = Image.new("L", (max(1, width), max(1, height)), 0)
        if width and height:
            ImageDraw.Draw(bitmap).text(
                (-left, -top), text, font=font, fill=255, anchor="ls"
            )
            bitmap = bitmap.crop(bitmap.getbbox() or (0, 0, 1, 1))
        trimmed = bitmap.getbbox()
        if trimmed is None or width == 0 or height == 0:
            lefts.append(0)
            tops.append(0)
            widths.append(0)
            heights.append(0)
            offsets.append(cursor)
            continue
        bitmap = bitmap.crop(trimmed)
        lefts.append(left + trimmed[0])
        tops.append(top + trimmed[1])
        widths.append(bitmap.width)
        heights.append(bitmap.height)
        data = bitmap.tobytes()
        row_bytes = []
        for row in range(bitmap.height):
            pixels = data[row * bitmap.width : (row + 1) * bitmap.width]
            packed = []
            for column in range(0, len(pixels), 2):
                high = (pixels[column] * 15 + 127) // 255
                low = (pixels[column + 1] * 15 + 127) // 255 if column + 1 < len(pixels) else 0
                packed.append((high << 4) | low)
            row_bytes.append(bytes(packed))
        offsets.append(cursor)
        for row in row_bytes:
            blobs.extend(row)
            cursor += len(row)
    offsets.append(cursor)
    return advances, lefts, tops, widths, heights, offsets, blobs


def emit(name: str, size: int, data) -> str:
    advances, lefts, tops, widths, heights, offsets, blobs = data
    lines = [f"pub static {name}: Face = Face {{", f"    size: {size},"]
    for label, values in (
        ("advance", advances),
        ("left", lefts),
        ("top", tops),
        ("width", widths),
        ("height", heights),
        ("offset", offsets),
    ):
        lines.append(f"    {label}: &[")
        for index in range(0, len(values), 20):
            chunk = ", ".join(str(value) for value in values[index : index + 20])
            lines.append(f"        {chunk},")
        lines.append("    ],")
    lines.append("    bits: &[")
    for index in range(0, len(blobs), 24):
        chunk = ", ".join(f"0x{value:02x}" for value in blobs[index : index + 24])
        lines.append(f"        {chunk},")
    lines.append("    ],")
    lines.append("};")
    return "\n".join(lines)


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    face = sys.argv[1]
    header = f'''//! Generated 4-bit UI font atlas. Do not edit by hand.
//!
//! Source face: Inter (SIL Open Font License 1.1), rendered by
//! `scripts/generate_ui_font.py`. Coverage is stored high nibble first, two
//! pixels per byte, rows top to bottom. `offset` holds the byte start of every
//! glyph; `advance`, `left`, and `top` are in pixels.
//!
//! Sizes 11-60 cover shell chrome, document text, headings, and the boot
//! wordmark. The 8x8 font in `font.rs` draws only the Terminal.

/// First code point in every atlas.
pub const FIRST: u8 = {FIRST};
/// Last code point in every atlas.
pub const LAST: u8 = {LAST};

pub struct Face {{
    pub size: i32,
    pub advance: &'static [u8; {LAST - FIRST + 1}],
    /// Horizontal offset from the pen position to the glyph box.
    pub left: &'static [i8; {LAST - FIRST + 1}],
    /// Vertical offset from the text baseline to the glyph box top.
    pub top: &'static [i8; {LAST - FIRST + 1}],
    pub width: &'static [u8; {LAST - FIRST + 1}],
    pub height: &'static [u8; {LAST - FIRST + 1}],
    pub offset: &'static [u16; {LAST - FIRST + 2}],
    pub bits: &'static [u8],
}}

'''
    body = [emit(name, size, build(face, size, weight)) for name, size, weight, _ in FACES]
    OUT.write_text(header + "\n".join(body) + "\n")
    print(f"wrote {OUT} ({OUT.stat().st_size} bytes)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
