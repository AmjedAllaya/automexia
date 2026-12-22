//! A bounded, format-preserving model of `%UserProfile%\.wslconfig`.
//!
//! It reads the file the way WSL does (its `configfile.cpp` parser): `[section]`
//! headers, `key = value` lines, `#` comments, quotes, backslash escapes and
//! line continuations, with names compared without case and the first instance
//! of a key winning. Editing replaces only the bytes of the values it changes,
//! so comments, order, spacing, line endings and encoding stay as they were.
//! This module performs no I/O.
#![cfg_attr(not(windows), allow(dead_code))]

use serde::{Deserialize, Serialize};

/// A larger file is not one Automexia edits.
pub const CONFIG_LIMIT: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Encoding {
    #[default]
    Utf8,
    Utf8Bom,
    Utf16Le,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigError {
    TooLarge,
    /// Not UTF-8 or UTF-16 text, so it cannot be rewritten without damage.
    NotText,
}

/// A setting, named as WSL documents it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    pub section: &'static str,
    pub name: &'static str,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConfigFile {
    encoding: Encoding,
    text: String,
}

struct Entry {
    section: String,
    key: String,
    value: String,
    /// The start of its first line and the start of the line after its last one.
    start: usize,
    next: usize,
    /// The part of the value that a new value replaces.
    value_start: usize,
    value_end: usize,
}

struct Section {
    name: String,
    /// Where a new key of this section goes: after its header or last key line.
    insert_at: usize,
}

#[derive(Default)]
struct Parsed {
    entries: Vec<Entry>,
    sections: Vec<Section>,
}

impl ConfigFile {
    /// Rebuild a file from the text and encoding of an earlier read.
    pub fn from_parts(encoding: Encoding, text: String) -> Self {
        Self { encoding, text }
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ConfigError> {
        if bytes.len() > CONFIG_LIMIT {
            return Err(ConfigError::TooLarge);
        }
        let (encoding, text) = match bytes {
            [0xff, 0xfe, rest @ ..] => {
                if rest.len() % 2 != 0 {
                    return Err(ConfigError::NotText);
                }
                let units: Vec<u16> = rest
                    .chunks_exact(2)
                    .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                    .collect();
                let text =
                    String::from_utf16(&units).map_err(|_| ConfigError::NotText)?;
                (Encoding::Utf16Le, text)
            }
            [0xfe, 0xff, ..] => return Err(ConfigError::NotText),
            [0xef, 0xbb, 0xbf, rest @ ..] => (Encoding::Utf8Bom, utf8(rest)?),
            rest => (Encoding::Utf8, utf8(rest)?),
        };
        if text.contains('\0') {
            return Err(ConfigError::NotText);
        }
        Ok(Self { encoding, text })
    }

    pub fn encode(&self) -> Vec<u8> {
        match self.encoding {
            Encoding::Utf8 => self.text.clone().into_bytes(),
            Encoding::Utf8Bom => [&[0xef, 0xbb, 0xbf], self.text.as_bytes()].concat(),
            Encoding::Utf16Le => [0xff, 0xfe]
                .into_iter()
                .chain(self.text.encode_utf16().flat_map(u16::to_le_bytes))
                .collect(),
        }
    }

    pub fn encoding(&self) -> Encoding {
        self.encoding
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// The value WSL would use.
    pub fn get(&self, key: Key) -> Option<String> {
        parse(&self.text)
            .entries
            .into_iter()
            .find(|entry| entry.is(key))
            .map(|entry| entry.value)
    }

    /// Replace the value WSL would use, or add the key to its section. `value`
    /// must be a plain token without spaces, quotes, `#` or backslashes.
    pub fn set(&mut self, key: Key, value: &str) {
        let parsed = parse(&self.text);
        if let Some(entry) = parsed.entries.iter().find(|entry| entry.is(key)) {
            self.text
                .replace_range(entry.value_start..entry.value_end, value);
            return;
        }
        let newline = self.newline();
        let line = format!("{}={value}", key.name);
        if let Some(section) = parsed
            .sections
            .iter()
            .find(|section| section.name.eq_ignore_ascii_case(key.section))
        {
            let at = section.insert_at;
            let terminated = self.text[..at].ends_with(['\n', '\r']);
            let added = if terminated {
                format!("{line}{newline}")
            } else {
                format!("{newline}{line}")
            };
            self.text.insert_str(at, &added);
            return;
        }
        if !self.text.is_empty() {
            if !self.text.ends_with(['\n', '\r']) {
                self.text.push_str(newline);
            }
            let blank = format!("{newline}{newline}");
            if !self.text.ends_with(&blank) {
                self.text.push_str(newline);
            }
        }
        self.text
            .push_str(&format!("[{}]{newline}{line}{newline}", key.section));
    }

    /// Remove every instance of the key, so that no later one takes effect.
    pub fn remove(&mut self, key: Key) {
        while let Some(entry) = parse(&self.text)
            .entries
            .into_iter()
            .find(|entry| entry.is(key))
        {
            self.text.replace_range(entry.start..entry.next, "");
        }
    }

    /// The file's own line ending; Windows' for a new one.
    fn newline(&self) -> &'static str {
        if self.text.contains("\r\n") || !self.text.contains('\n') {
            "\r\n"
        } else {
            "\n"
        }
    }
}

impl Entry {
    fn is(&self, key: Key) -> bool {
        self.section.eq_ignore_ascii_case(key.section)
            && self.key.eq_ignore_ascii_case(key.name)
    }
}

fn utf8(bytes: &[u8]) -> Result<String, ConfigError> {
    std::str::from_utf8(bytes)
        .map(str::to_owned)
        .map_err(|_| ConfigError::NotText)
}

/// The start of the line after the one holding `from`.
fn next_line(text: &str, from: usize) -> usize {
    let bytes = text.as_bytes();
    let Some(offset) = bytes[from..]
        .iter()
        .position(|byte| matches!(byte, b'\n' | b'\r'))
    else {
        return text.len();
    };
    let end = from + offset;
    if bytes[end] == b'\r' && bytes.get(end + 1) == Some(&b'\n') {
        end + 2
    } else {
        end + 1
    }
}

fn skip_spaces(text: &str, from: usize) -> usize {
    from + text[from..]
        .bytes()
        .take_while(|byte| matches!(byte, b' ' | b'\t'))
        .count()
}

/// The end of a name: a letter followed by letters and digits.
fn name_end(text: &str, from: usize) -> Option<usize> {
    let bytes = &text.as_bytes()[from..];
    bytes.first().filter(|byte| byte.is_ascii_alphabetic())?;
    Some(
        from + bytes
            .iter()
            .take_while(|byte| byte.is_ascii_alphanumeric())
            .count(),
    )
}

/// The value starting at `from`: its text, the end of what a new value
/// replaces, and where reading stopped. None for a malformed value.
fn value(text: &str, from: usize) -> Option<(String, usize, usize)> {
    let mut value = String::new();
    let mut kept = 0;
    let mut end = from;
    let mut quoted = false;
    let mut characters = text[from..].char_indices().peekable();
    let mut stopped = text.len();
    while let Some((offset, character)) = characters.next() {
        let at = from + offset;
        match character {
            '\n' | '\r' => {
                stopped = at;
                break;
            }
            '#' if !quoted => {
                stopped = at;
                break;
            }
            '"' => quoted = !quoted,
            '\\' => {
                let (_, escaped) = characters.next()?;
                match escaped {
                    '\\' | '"' => value.push(escaped),
                    'b' => value.push('\u{8}'),
                    'n' => value.push('\n'),
                    't' => value.push('\t'),
                    // A continuation: the value goes on at the next line.
                    '\n' => continue,
                    '\r' => {
                        characters.next_if(|(_, next)| *next == '\n');
                        continue;
                    }
                    _ => return None,
                }
                end = at + 1 + escaped.len_utf8();
                kept = value.len();
                continue;
            }
            character => value.push(character),
        }
        if !matches!(character, ' ' | '\t') {
            end = at + character.len_utf8();
            kept = value.len();
        }
    }
    if quoted {
        return None;
    }
    value.truncate(kept);
    Some((value, end, stopped))
}

fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let mut section = String::new();
    let mut position = 0;
    while position < text.len() {
        let start = position;
        let first = skip_spaces(text, position);
        position = next_line(text, first);
        let rest = &text[first..];
        if let Some(header) = rest.strip_prefix('[') {
            section.clear();
            let from = text.len() - header.len();
            let Some(end) = name_end(text, from) else {
                continue;
            };
            let Some(after) = text[end..].strip_prefix(']') else {
                continue;
            };
            let after = after.trim_start_matches([' ', '\t']);
            if after.is_empty() || after.starts_with(['\n', '\r', '#']) {
                section.push_str(&text[from..end]);
                parsed.sections.push(Section {
                    name: section.clone(),
                    insert_at: position,
                });
            }
            continue;
        }
        let Some(key_end) = name_end(text, first) else {
            continue;
        };
        let equals = skip_spaces(text, key_end);
        if !text[equals..].starts_with('=') {
            continue;
        }
        let value_start = skip_spaces(text, equals + 1);
        let Some((value, value_end, stopped)) = value(text, value_start) else {
            continue;
        };
        position = next_line(text, stopped);
        if let Some(current) = parsed
            .sections
            .last_mut()
            .filter(|current| current.name == section)
        {
            current.insert_at = position;
        }
        parsed.entries.push(Entry {
            section: section.clone(),
            key: text[first..key_end].to_owned(),
            value,
            start,
            next: position,
            value_start,
            value_end,
        });
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;

    const MEMORY: Key = Key {
        section: "wsl2",
        name: "memory",
    };
    const RECLAIM: Key = Key {
        section: "experimental",
        name: "autoMemoryReclaim",
    };

    fn file(text: &str) -> ConfigFile {
        ConfigFile::decode(text.as_bytes()).unwrap()
    }

    #[test]
    fn reads_values_the_way_wsl_does() {
        let config = file(
            "# memory=99GB\r\n  [WSL2] # the VM\r\nMemory = 4GB   # cap\r\n\
             memory=8GB\r\nkernelCommandLine = \"a # b\" \r\n\
             swap=1\\\r\n2GB\r\n[experimental]\r\nautomemoryreclaim=gradual\r\n",
        );
        assert_eq!(config.get(MEMORY).as_deref(), Some("4GB"));
        assert_eq!(config.get(RECLAIM).as_deref(), Some("gradual"));
        let line = Key {
            section: "wsl2",
            name: "kernelCommandLine",
        };
        assert_eq!(config.get(line).as_deref(), Some("a # b"));
        let swap = Key {
            section: "wsl2",
            name: "swap",
        };
        assert_eq!(config.get(swap).as_deref(), Some("12GB"));
    }

    #[test]
    fn ignores_lines_wsl_would_reject_and_keys_of_other_sections() {
        let config = file(
            "memory=1GB\n[wsl2]\n; memory=2GB\nme_mory=3GB\nmemory 4GB\n\
             memory=\"5GB\nmemory=\\q\n[bad name]\nmemory=6GB\n[other]\nmemory=7GB\n",
        );
        assert_eq!(config.get(MEMORY), None);
    }

    #[test]
    fn replacing_a_value_keeps_everything_else() {
        let original =
            "# mine\r\n[wsl2]\r\nmemory = 4GB   # cap\r\nprocessors=2\r\n\r\n[x]\r\n";
        let mut config = file(original);
        config.set(MEMORY, "8GB");
        assert_eq!(config.text(), original.replace("4GB", "8GB"));
    }

    #[test]
    fn adds_a_key_after_the_last_line_of_its_section() {
        let mut config = file("[wsl2]\nprocessors=2\n\n# about the next\n[user]\n");
        config.set(MEMORY, "8GB");
        assert_eq!(
            config.text(),
            "[wsl2]\nprocessors=2\nmemory=8GB\n\n# about the next\n[user]\n"
        );
        let mut config = file("[wsl2]");
        config.set(MEMORY, "8GB");
        assert_eq!(config.text(), "[wsl2]\r\nmemory=8GB");
    }

    #[test]
    fn adds_a_missing_section_at_the_end() {
        let mut config = file("[wsl2]\nprocessors=2");
        config.set(RECLAIM, "dropCache");
        assert_eq!(
            config.text(),
            "[wsl2]\nprocessors=2\n\n[experimental]\nautoMemoryReclaim=dropCache\n"
        );
        let mut config = ConfigFile::default();
        config.set(MEMORY, "8GB");
        assert_eq!(config.text(), "[wsl2]\r\nmemory=8GB\r\n");
        assert_eq!(config.encode(), b"[wsl2]\r\nmemory=8GB\r\n");
    }

    #[test]
    fn removing_a_key_removes_every_instance() {
        let mut config = file("[wsl2]\nmemory=4GB\nswap=0\nmemory=8GB\n");
        config.remove(MEMORY);
        assert_eq!(config.text(), "[wsl2]\nswap=0\n");
        assert_eq!(config.get(MEMORY), None);
        let mut config = file("[wsl2]\r\nmemory=4\\\r\nGB # c\r\nswap=0");
        config.remove(MEMORY);
        assert_eq!(config.text(), "[wsl2]\r\nswap=0");
    }

    #[test]
    fn keeps_the_encoding_it_read() {
        let text = "[wsl2]\r\nmemory=4GB\r\n";
        let utf16: Vec<u8> = [0xff, 0xfe]
            .into_iter()
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        let bom = [&[0xef, 0xbb, 0xbf], text.as_bytes()].concat();
        for bytes in [utf16, bom, text.as_bytes().to_vec()] {
            let config = ConfigFile::decode(&bytes).unwrap();
            assert_eq!(config.get(MEMORY).as_deref(), Some("4GB"));
            assert_eq!(config.encode(), bytes);
        }
    }

    #[test]
    fn refuses_files_it_could_damage() {
        assert_eq!(
            ConfigFile::decode(&vec![b'#'; CONFIG_LIMIT + 1]),
            Err(ConfigError::TooLarge)
        );
        for bytes in [
            &[0xfe, 0xff, 0, b'a'][..],
            &[0xff, 0xfe, b'a'],
            &[b'#', 0xe9],
            &[b'a', 0],
        ] {
            assert_eq!(ConfigFile::decode(bytes), Err(ConfigError::NotText));
        }
    }
}
