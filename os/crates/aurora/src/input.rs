//! PS/2 set-1 keyboard decoding.
//!
//! The kernel interrupt handler only drains the controller into a ring buffer.
//! This module turns those raw scan codes into key presses, including modifier
//! state, so the desktop UI and its tests share one deterministic decoder.

/// One decoded key press. Releases and modifier-only codes produce no event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Char(char),
    Enter,
    Backspace,
    Escape,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    Tab,
    PageUp,
    PageDown,
    Home,
    End,
    Function(u8),
}

/// Stateful set-1 decoder. Feed every byte from the keyboard IRQ queue.
#[derive(Debug, Clone, Copy, Default)]
pub struct Decoder {
    shift: bool,
    caps: bool,
    ctrl: bool,
    alt: bool,
    extended: bool,
}

impl Decoder {
    pub const fn new() -> Self {
        Decoder {
            shift: false,
            caps: false,
            ctrl: false,
            alt: false,
            extended: false,
        }
    }

    pub fn shift(&self) -> bool {
        self.shift
    }

    pub fn caps_lock(&self) -> bool {
        self.caps
    }

    pub fn ctrl(&self) -> bool {
        self.ctrl
    }

    pub fn alt(&self) -> bool {
        self.alt
    }

    /// Decode one scan-code byte. Returns `Some(key)` only for key presses.
    pub fn feed(&mut self, code: u8) -> Option<Key> {
        match code {
            0xE0 => {
                self.extended = true;
                return None;
            }
            0xE1 | 0xFA => return None, // pause prefix, controller ACK
            _ => {}
        }
        let released = code & 0x80 != 0;
        let base = code & 0x7F;
        // Track every modifier on press and release. Extended Alt and Ctrl
        // arrive as E0 plus the same base code; both paths set the same flag.
        match base {
            0x1D => {
                self.ctrl = !released;
                self.extended = false;
                return None;
            }
            0x38 => {
                self.alt = !released;
                self.extended = false;
                return None;
            }
            _ => {}
        }
        if released {
            match base {
                0x2A | 0x36 => self.shift = false,
                _ => {}
            }
            self.extended = false;
            return None;
        }
        let extended = core::mem::take(&mut self.extended);
        match base {
            0x2A | 0x36 => {
                self.shift = true;
                return None;
            }
            0x3A => {
                self.caps = !self.caps;
                return None;
            }
            _ => {}
        }
        if extended {
            return match base {
                0x48 => Some(Key::ArrowUp),
                0x50 => Some(Key::ArrowDown),
                0x4B => Some(Key::ArrowLeft),
                0x4D => Some(Key::ArrowRight),
                0x49 => Some(Key::PageUp),
                0x51 => Some(Key::PageDown),
                0x47 => Some(Key::Home),
                0x4F => Some(Key::End),
                _ => None,
            };
        }
        if let 0x3B..=0x44 = base {
            return Some(Key::Function(base - 0x3A));
        }
        let shifted = self.shift;
        let letter = |lower: u8, upper: u8| {
            let upper_case = shifted ^ self.caps;
            Some(Key::Char((if upper_case { upper } else { lower }) as char))
        };
        match base {
            0x01 => Some(Key::Escape),
            0x0E => Some(Key::Backspace),
            0x0F => Some(Key::Tab),
            0x1C => Some(Key::Enter),
            0x39 => Some(Key::Char(' ')),
            0x02 => Some(Key::Char(if shifted { '!' } else { '1' })),
            0x03 => Some(Key::Char(if shifted { '@' } else { '2' })),
            0x04 => Some(Key::Char(if shifted { '#' } else { '3' })),
            0x05 => Some(Key::Char(if shifted { '$' } else { '4' })),
            0x06 => Some(Key::Char(if shifted { '%' } else { '5' })),
            0x07 => Some(Key::Char(if shifted { '^' } else { '6' })),
            0x08 => Some(Key::Char(if shifted { '&' } else { '7' })),
            0x09 => Some(Key::Char(if shifted { '*' } else { '8' })),
            0x0A => Some(Key::Char(if shifted { '(' } else { '9' })),
            0x0B => Some(Key::Char(if shifted { ')' } else { '0' })),
            0x0C => Some(Key::Char(if shifted { '_' } else { '-' })),
            0x0D => Some(Key::Char(if shifted { '+' } else { '=' })),
            0x10 => letter(b'q', b'Q'),
            0x11 => letter(b'w', b'W'),
            0x12 => letter(b'e', b'E'),
            0x13 => letter(b'r', b'R'),
            0x14 => letter(b't', b'T'),
            0x15 => letter(b'y', b'Y'),
            0x16 => letter(b'u', b'U'),
            0x17 => letter(b'i', b'I'),
            0x18 => letter(b'o', b'O'),
            0x19 => letter(b'p', b'P'),
            0x1A => Some(Key::Char(if shifted { '{' } else { '[' })),
            0x1B => Some(Key::Char(if shifted { '}' } else { ']' })),
            0x1E => letter(b'a', b'A'),
            0x1F => letter(b's', b'S'),
            0x20 => letter(b'd', b'D'),
            0x21 => letter(b'f', b'F'),
            0x22 => letter(b'g', b'G'),
            0x23 => letter(b'h', b'H'),
            0x24 => letter(b'j', b'J'),
            0x25 => letter(b'k', b'K'),
            0x26 => letter(b'l', b'L'),
            0x27 => Some(Key::Char(if shifted { ':' } else { ';' })),
            0x28 => Some(Key::Char(if shifted { '"' } else { '\'' })),
            0x29 => Some(Key::Char(if shifted { '~' } else { '`' })),
            0x2B => Some(Key::Char(if shifted { '|' } else { '\\' })),
            0x2C => letter(b'z', b'Z'),
            0x2D => letter(b'x', b'X'),
            0x2E => letter(b'c', b'C'),
            0x2F => letter(b'v', b'V'),
            0x30 => letter(b'b', b'B'),
            0x31 => letter(b'n', b'N'),
            0x32 => letter(b'm', b'M'),
            0x33 => Some(Key::Char(if shifted { '<' } else { ',' })),
            0x34 => Some(Key::Char(if shifted { '>' } else { '.' })),
            0x35 => Some(Key::Char(if shifted { '?' } else { '/' })),
            0x37 => Some(Key::Char('*')),
            0x4A => Some(Key::Char('-')),
            0x4E => Some(Key::Char('+')),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(decoder: &mut Decoder, codes: &[u8]) -> Vec<Key> {
        codes
            .iter()
            .filter_map(|&code| decoder.feed(code))
            .collect()
    }

    #[test]
    fn types_a_command() {
        let mut d = Decoder::new();
        let codes = [0x2E, 0x1E, 0x26, 0x2E, 0x39, 0x02, 0x03, 0x1C];
        assert_eq!(
            keys(&mut d, &codes),
            [
                Key::Char('c'),
                Key::Char('a'),
                Key::Char('l'),
                Key::Char('c'),
                Key::Char(' '),
                Key::Char('1'),
                Key::Char('2'),
                Key::Enter,
            ]
        );
    }

    #[test]
    fn shift_and_caps_apply_to_letters_only() {
        let mut d = Decoder::new();
        assert_eq!(
            keys(&mut d, &[0x2A, 0x10, 0xAA, 0x10]),
            [Key::Char('Q'), Key::Char('q')]
        );
        assert_eq!(
            keys(&mut d, &[0x3A, 0x10, 0x3A, 0x10]),
            [Key::Char('Q'), Key::Char('q')]
        );
        assert_eq!(
            keys(&mut d, &[0x3A, 0x02, 0x2A, 0x03]),
            [Key::Char('1'), Key::Char('@')]
        );
        assert_eq!(keys(&mut d, &[0x3A, 0x10]), [Key::Char('Q')]);
    }

    #[test]
    fn releases_produce_no_events() {
        let mut d = Decoder::new();
        assert_eq!(
            keys(&mut d, &[0x1E, 0x9E, 0x2A, 0x2E, 0xAE, 0xAA]),
            [Key::Char('a'), Key::Char('C')]
        );
    }

    #[test]
    fn extended_keys_decode() {
        let mut d = Decoder::new();
        assert_eq!(
            keys(
                &mut d,
                &[
                    0xE0, 0x48, 0xE0, 0xC8, 0xE0, 0x50, 0xE0, 0x4F, 0xE0, 0x47, 0xE0, 0x4B, 0xE0,
                    0x4D,
                ]
            ),
            [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::End,
                Key::Home,
                Key::ArrowLeft,
                Key::ArrowRight,
            ]
        );
    }

    #[test]
    fn function_keys_and_symbols() {
        let mut d = Decoder::new();
        assert_eq!(
            keys(&mut d, &[0x3B, 0x3C, 0x44]),
            [Key::Function(1), Key::Function(2), Key::Function(10)]
        );
        assert_eq!(keys(&mut d, &[0x35]), [Key::Char('/')]);
        assert_eq!(keys(&mut d, &[0x2A, 0x08, 0xAA]), [Key::Char('&')]);
        assert_eq!(keys(&mut d, &[0x09]), [Key::Char('8')]);
        assert_eq!(keys(&mut d, &[0x2A, 0x09, 0xAA]), [Key::Char('*')]);
        assert_eq!(
            keys(&mut d, &[0x2A, 0x0A, 0x0C, 0x0D, 0x1A, 0x1B, 0xAA]),
            [
                Key::Char('('),
                Key::Char('_'),
                Key::Char('+'),
                Key::Char('{'),
                Key::Char('}'),
            ]
        );
    }

    #[test]
    fn unknown_and_modifier_codes_are_ignored() {
        let mut d = Decoder::new();
        assert_eq!(
            keys(&mut d, &[0x1D, 0x9D, 0xE1, 0x1D, 0x45, 0xFA, 0x00]),
            []
        );
        assert!(!d.shift());
        assert!(!d.caps_lock());
    }

    #[test]
    fn ctrl_alt_and_tab_are_decoded() {
        let mut d = Decoder::new();
        // Ctrl press, then K, then both releases.
        assert_eq!(keys(&mut d, &[0x1D]), []);
        assert!(d.ctrl());
        assert_eq!(keys(&mut d, &[0x25]), [Key::Char('k')]);
        assert!(d.ctrl());
        assert_eq!(keys(&mut d, &[0x9D]), []);
        assert!(!d.ctrl());
        // Extended Alt (right Alt) and the Tab key.
        assert_eq!(keys(&mut d, &[0xE0, 0x38]), []);
        assert!(d.alt());
        assert_eq!(keys(&mut d, &[0x0F]), [Key::Tab]);
        assert_eq!(keys(&mut d, &[0xE0, 0xB8]), []);
        assert!(!d.alt());
        // Left Alt press and release.
        assert_eq!(keys(&mut d, &[0x38, 0xB8]), []);
        assert!(!d.alt());
    }
}
