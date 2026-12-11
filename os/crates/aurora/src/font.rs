//! 8x8 bitmap font access. Bit 0 of every row is the left-most pixel.

use font8x8::legacy::{BASIC_LEGACY, LATIN_LEGACY};

pub const GLYPH: i32 = 8;

/// Map characters that are not in the font to the closest available glyph.
pub fn map_char(c: char) -> char {
    match c {
        '\u{2018}' | '\u{2019}' | '\u{2032}' | '\u{201B}' => '\'',
        '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{2033}' => '"',
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        '\u{2026}' => '.',
        '\u{2022}' | '\u{25CF}' | '\u{25AA}' => '*',
        '\u{2192}' | '\u{25B6}' | '\u{203A}' => '>',
        '\u{2190}' | '\u{25C0}' | '\u{2039}' => '<',
        '\u{2191}' => '^',
        '\u{2193}' => 'v',
        '\u{20AC}' => 'E',
        '\u{2122}' => 'T',
        '\u{00A0}' | '\u{2002}' | '\u{2003}' | '\u{2009}' | '\u{200B}' => ' ',
        _ => c,
    }
}

/// Return the 8 row bitmaps for a character (unknown characters become `?`).
pub fn glyph(c: char) -> &'static [u8; 8] {
    let c = map_char(c);
    let code = c as u32;
    if code < 128 {
        &BASIC_LEGACY[code as usize]
    } else if (0xA0..=0xFF).contains(&code) {
        &LATIN_LEGACY[(code - 0xA0) as usize]
    } else {
        &BASIC_LEGACY['?' as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_exist() {
        assert!(glyph('A').iter().any(|&r| r != 0));
        assert!(glyph(' ').iter().all(|&r| r == 0));
        assert_eq!(glyph('\u{4e2d}'), glyph('?'));
        assert_eq!(glyph('\u{2019}'), glyph('\''));
        assert!(glyph('é').iter().any(|&r| r != 0));
    }
}
