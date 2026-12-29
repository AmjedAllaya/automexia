//! Turning the bytes a terminal sends into keys.
//!
//! Pasted text arrives as one [`Key::Paste`], so it can never press the keys
//! that change a repository. Sequences the screen does not use are consumed
//! whole, so their letters are not read as commands.

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Char(char),
    /// A letter pressed with Control, in lower case.
    Control(char),
    Enter,
    /// Ctrl+Enter, where the terminal tells it apart from Enter.
    ControlEnter,
    Escape,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Paste(String),
}

/// Most bytes of one sequence, and of one paste.
const MAX_SEQUENCE: usize = 64;
const MAX_PASTE: usize = 256 * 1024;
const PASTE_END: &[u8] = b"\x1b[201~";

/// Keeps what has arrived but is not yet a whole key.
#[derive(Default)]
pub struct Parser {
    pending: Vec<u8>,
    paste: Option<Vec<u8>>,
}

impl Parser {
    /// Add `bytes` and return the keys that are now complete.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Key> {
        self.pending.extend_from_slice(bytes);
        let mut keys = Vec::new();
        let mut at = 0;
        while at < self.pending.len() {
            let rest = self.pending.get(at..).unwrap_or_default();
            if let Some(paste) = &mut self.paste {
                if let Some(end) = find(rest, PASTE_END) {
                    paste.extend_from_slice(rest.get(..end).unwrap_or_default());
                    paste.truncate(MAX_PASTE);
                    let text = String::from_utf8_lossy(paste)
                        .replace("\r\n", "\n")
                        .replace('\r', "\n");
                    keys.push(Key::Paste(text));
                    self.paste = None;
                    at += end + PASTE_END.len();
                    continue;
                }
                // Keep what could be the start of the end marker.
                let keep = PASTE_END.len().min(rest.len());
                let take = rest.len() - keep;
                if paste.len() < MAX_PASTE {
                    paste.extend_from_slice(rest.get(..take).unwrap_or_default());
                }
                at += take;
                break;
            }
            if rest.starts_with(b"\x1b[200~") {
                self.paste = Some(Vec::new());
                at += 6;
                continue;
            }
            match one(rest) {
                Parsed::Key(key, length) => {
                    keys.push(key);
                    at += length;
                }
                Parsed::Ignored(length) => at += length,
                Parsed::Incomplete => break,
            }
        }
        self.pending.drain(..at.min(self.pending.len()));
        keys
    }

    /// Nothing more arrived for a moment, so a lone Escape byte was the
    /// Escape key. Part of a longer sequence waits for the rest, because over a
    /// slow connection its last letter must not be read as a command.
    pub fn flush(&mut self) -> Option<Key> {
        if self.paste.is_some() || self.pending != [0x1b] {
            return None;
        }
        self.pending.clear();
        Some(Key::Escape)
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

enum Parsed {
    Key(Key, usize),
    Ignored(usize),
    Incomplete,
}

fn one(bytes: &[u8]) -> Parsed {
    let Some(&first) = bytes.first() else {
        return Parsed::Incomplete;
    };
    match first {
        0x1b => escape(bytes),
        b'\r' => Parsed::Key(Key::Enter, 1),
        b'\n' => Parsed::Key(Key::ControlEnter, 1),
        b'\t' => Parsed::Key(Key::Tab, 1),
        0x08 | 0x7f => Parsed::Key(Key::Backspace, 1),
        1..=26 => Parsed::Key(Key::Control(char::from(b'a' + first - 1)), 1),
        0..=31 => Parsed::Ignored(1),
        _ => character(bytes),
    }
}

fn character(bytes: &[u8]) -> Parsed {
    let length = match bytes.first().copied().unwrap_or_default() {
        0x00..=0x7f => 1,
        0xc0..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf7 => 4,
        _ => return Parsed::Ignored(1),
    };
    let Some(encoded) = bytes.get(..length) else {
        return Parsed::Incomplete;
    };
    match std::str::from_utf8(encoded)
        .ok()
        .and_then(|text| text.chars().next())
    {
        Some(character) if !character.is_control() => {
            Parsed::Key(Key::Char(character), length)
        }
        _ => Parsed::Ignored(length),
    }
}

fn escape(bytes: &[u8]) -> Parsed {
    match bytes.get(1) {
        None => Parsed::Incomplete,
        Some(b'[') => sequence(bytes),
        Some(b'O') => match bytes.get(2) {
            None => Parsed::Incomplete,
            Some(&last) => match arrow(last) {
                Some(key) => Parsed::Key(key, 3),
                None => Parsed::Ignored(3),
            },
        },
        Some(0x1b) => Parsed::Key(Key::Escape, 1),
        // Alt with a key: not used, and the key alone must not act.
        Some(_) => match character(bytes.get(1..).unwrap_or_default()) {
            Parsed::Key(_, length) | Parsed::Ignored(length) => {
                Parsed::Ignored(length + 1)
            }
            Parsed::Incomplete => Parsed::Incomplete,
        },
    }
}

fn arrow(last: u8) -> Option<Key> {
    match last {
        b'A' => Some(Key::Up),
        b'B' => Some(Key::Down),
        b'C' => Some(Key::Right),
        b'D' => Some(Key::Left),
        b'H' => Some(Key::Home),
        b'F' => Some(Key::End),
        _ => None,
    }
}

/// `ESC [ parameters final`.
fn sequence(bytes: &[u8]) -> Parsed {
    let body = bytes.get(2..).unwrap_or_default();
    // Looking only this far gives the same answer however the bytes arrived.
    let window = body.get(..MAX_SEQUENCE).unwrap_or(body);
    let Some(end) = window.iter().position(|byte| (0x40..=0x7e).contains(byte)) else {
        return if body.len() >= MAX_SEQUENCE {
            Parsed::Ignored(MAX_SEQUENCE + 2)
        } else {
            Parsed::Incomplete
        };
    };
    let length = end + 3;
    let parameters = body.get(..end).unwrap_or_default();
    let last = body.get(end).copied().unwrap_or_default();
    if parameters
        .first()
        .is_some_and(|byte| matches!(byte, b'<' | b'=' | b'>' | b'?'))
    {
        return Parsed::Ignored(length);
    }
    let mut numbers = parameters.split(|byte| *byte == b';').map(|field| {
        // A field may carry extra values after a colon.
        std::str::from_utf8(field.split(|byte| *byte == b':').next().unwrap_or(field))
            .ok()
            .and_then(|text| text.parse::<u32>().ok())
    });
    let first = numbers.next().flatten();
    let second = numbers.next().flatten();
    let third = numbers.next().flatten();
    let key = match last {
        b'~' => match first {
            Some(1 | 7) => Some(Key::Home),
            Some(4 | 8) => Some(Key::End),
            Some(3) => Some(Key::Delete),
            Some(5) => Some(Key::PageUp),
            Some(6) => Some(Key::PageDown),
            Some(15) => Some(Key::Control('l')),
            // `CSI 27 ; modifiers ; code ~`
            Some(27) => third.and_then(|code| coded(code, second.unwrap_or(1))),
            _ => None,
        },
        b'u' => first.and_then(|code| coded(code, second.unwrap_or(1))),
        b'Z' => Some(Key::BackTab),
        _ => arrow(last),
    };
    match key {
        Some(key) => Parsed::Key(key, length),
        None => Parsed::Ignored(length),
    }
}

/// A key reported by its code point, with `modifiers` as one more than the
/// pressed bits (1 Shift, 2 Alt, 4 Control).
fn coded(code: u32, modifiers: u32) -> Option<Key> {
    let bits = modifiers.saturating_sub(1);
    let control = bits & 4 != 0;
    if bits & 2 != 0 {
        return None;
    }
    match code {
        13 | 57414 => Some(if control {
            Key::ControlEnter
        } else {
            Key::Enter
        }),
        27 => Some(Key::Escape),
        9 => Some(if bits & 1 != 0 {
            Key::BackTab
        } else {
            Key::Tab
        }),
        127 | 8 => Some(Key::Backspace),
        _ => {
            let character = char::from_u32(code).filter(|c| !c.is_control())?;
            if control {
                Some(Key::Control(character.to_ascii_lowercase()))
            } else if (57344..=63743).contains(&code) {
                None
            } else {
                Some(Key::Char(character))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(bytes: &[u8]) -> Vec<Key> {
        Parser::default().feed(bytes)
    }

    #[test]
    fn letters_controls_and_arrows() {
        assert_eq!(
            keys("jé\r\n\t\x7f\x13".as_bytes()),
            [
                Key::Char('j'),
                Key::Char('é'),
                Key::Enter,
                Key::ControlEnter,
                Key::Tab,
                Key::Backspace,
                Key::Control('s'),
            ]
        );
        assert_eq!(
            keys(b"\x1b[A\x1b[B\x1bOC\x1b[1;5D\x1b[5~\x1b[3~\x1b[H\x1b[Z"),
            [
                Key::Up,
                Key::Down,
                Key::Right,
                Key::Left,
                Key::PageUp,
                Key::Delete,
                Key::Home,
                Key::BackTab,
            ]
        );
    }

    #[test]
    fn reported_key_codes_from_newer_keyboard_protocols() {
        assert_eq!(
            keys(b"\x1b[13;5u\x1b[27u\x1b[99;5u\x1b[27;5;13~\x1b[57414u\x1b[13;129u"),
            [
                Key::ControlEnter,
                Key::Escape,
                Key::Control('c'),
                Key::ControlEnter,
                Key::Enter,
                Key::Enter,
            ]
        );
    }

    #[test]
    fn unknown_sequences_and_alt_keys_press_nothing() {
        assert_eq!(keys(b"\x1b[?62;1c\x1b[I\x1b[<0;3;4M\x1bd\x1b[97;3u"), []);
    }

    #[test]
    fn a_paste_is_one_key_however_it_is_split() {
        let mut parser = Parser::default();
        let mut seen = Vec::new();
        for byte in b"\x1b[200~d\ry\x1b[A\x1b[201~q" {
            seen.extend(parser.feed(&[*byte]));
        }
        assert_eq!(seen, [Key::Paste("d\ny\x1b[A".to_owned()), Key::Char('q')]);
    }

    #[test]
    fn a_split_sequence_waits_and_a_lone_escape_is_the_key() {
        let mut parser = Parser::default();
        assert_eq!(parser.feed(b"\x1b["), []);
        assert_eq!(parser.feed(b"B"), [Key::Down]);
        assert_eq!(parser.feed(b"\x1b"), []);
        assert_eq!(parser.flush(), Some(Key::Escape));
        assert_eq!(parser.flush(), None);
        assert_eq!(parser.feed(b"\x1bO"), []);
        assert_eq!(parser.flush(), None);
        assert_eq!(parser.feed(b"P"), []);
    }
}
