//! Making text from a repository safe and narrow enough to show.
//!
//! File names, diffs, branch names and Git's messages are chosen by whoever
//! wrote the repository. None of them may reach the terminal as a control
//! sequence or reorder what the user reads.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Columns a tab is shown as.
const TAB: &str = "    ";

/// Characters that change the order or visibility of the text around them.
pub fn is_direction_control(character: char) -> bool {
    matches!(
        character,
        '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
    )
}

/// `bytes` as one printable line: invalid UTF-8 is replaced, tabs widen to
/// spaces, and every control or direction character becomes `·`.
pub fn printable(bytes: &[u8]) -> String {
    let lossy = String::from_utf8_lossy(bytes);
    let mut shown = String::with_capacity(lossy.len());
    for character in lossy.chars() {
        match character {
            '\t' => shown.push_str(TAB),
            character if character.is_control() || is_direction_control(character) => {
                shown.push('·')
            }
            character => shown.push(character),
        }
    }
    shown
}

/// Display columns `text` occupies.
pub fn width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// `text` cut to at most `columns`, ending in `…` when something was removed.
pub fn fit(text: &str, columns: usize) -> String {
    if width(text) <= columns {
        return text.to_owned();
    }
    let mut kept = String::new();
    let mut used = 0;
    for character in text.chars() {
        let size = UnicodeWidthChar::width(character).unwrap_or(0);
        if used + size + 1 > columns {
            break;
        }
        used += size;
        kept.push(character);
    }
    if columns > 0 {
        kept.push('…');
    }
    kept
}

/// The end of `text` within `columns`, starting with `…` when something was
/// removed. Paths are told apart by their ends.
pub fn fit_end(text: &str, columns: usize) -> String {
    if width(text) <= columns {
        return text.to_owned();
    }
    let mut kept = Vec::new();
    let mut used = 0;
    for character in text.chars().rev() {
        let size = UnicodeWidthChar::width(character).unwrap_or(0);
        if used + size + 1 > columns {
            break;
        }
        used += size;
        kept.push(character);
    }
    let mut shown = String::from(if columns > 0 { "…" } else { "" });
    shown.extend(kept.into_iter().rev());
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_sequences_and_direction_overrides_are_defused() {
        let hostile = b"a\x1b[2Jb\rc\x07d\xc2\x9be\xe2\x80\xaef";
        let shown = printable(hostile);
        assert!(!shown.chars().any(char::is_control), "{shown:?}");
        assert!(!shown.contains('\u{202e}'), "{shown:?}");
        assert!(shown.starts_with("a·[2Jb·c·d·e·f"), "{shown:?}");
    }

    #[test]
    fn invalid_utf8_and_tabs_stay_readable() {
        assert_eq!(printable(b"\tx\xff"), "    x\u{fffd}");
    }

    #[test]
    fn fitting_never_exceeds_the_columns_even_for_wide_characters() {
        for columns in 0..12 {
            for text in ["short", "a much longer line", "漢字漢字漢字", "é👍é👍é👍"]
            {
                assert!(width(&fit(text, columns)) <= columns, "{text} {columns}");
                assert!(
                    width(&fit_end(text, columns)) <= columns,
                    "{text} {columns}"
                );
            }
        }
        assert_eq!(fit("abcdef", 4), "abc…");
        assert_eq!(fit_end("src/screen/view.rs", 10), "…n/view.rs");
    }
}
