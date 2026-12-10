//! Whitespace and quote aware word splitting for one logical output row.
//!
//! Offsets are byte offsets into the caller's text and always fall on `char`
//! boundaries. Nothing here allocates except the caller-owned `Vec`.

use super::{MAX_ROW_BYTES, MAX_WORDS_PER_ROW};

/// The longest quoted span that is joined into one word. A longer span is
/// almost never a single value, and the bound keeps the closing-quote search
/// linear in the row.
const MAX_QUOTED_BYTES: usize = 160;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Word {
    /// Byte range of the whole word, including surrounding punctuation.
    pub start: u32,
    pub end: u32,
    /// Byte range without wrapping punctuation (`(1.2.3),` -> `1.2.3`).
    pub core_start: u32,
    pub core_end: u32,
    /// The word ended in `:` before trimming (`Label:`).
    pub colon: bool,
    /// The word is one quoted span, quotes included.
    pub quoted: bool,
}

impl Word {
    #[inline]
    pub fn core<'a>(&self, text: &'a str) -> &'a str {
        text.get(self.core_start as usize..self.core_end as usize)
            .unwrap_or("")
    }

    #[inline]
    pub fn raw<'a>(&self, text: &'a str) -> &'a str {
        text.get(self.start as usize..self.end as usize)
            .unwrap_or("")
    }
}

#[inline]
fn is_leading_wrap(ch: char) -> bool {
    matches!(
        ch,
        '(' | '[' | '{' | '<' | '"' | '\'' | '`' | '\u{201c}' | '\u{2018}'
    )
}

#[inline]
fn is_trailing_wrap(ch: char) -> bool {
    matches!(
        ch,
        ')' | ']'
            | '}'
            | '>'
            | ','
            | ';'
            | '.'
            | '!'
            | '?'
            | '"'
            | '\''
            | '`'
            | '\u{201d}'
            | '\u{2019}'
    )
}

#[inline]
fn is_quote(ch: char) -> bool {
    matches!(ch, '\'' | '"' | '`')
}

/// A quote opens a span only after a boundary; an apostrophe inside a word
/// (`don't`, `it's`) never does.
#[inline]
fn opens_quote(previous: Option<char>) -> bool {
    previous.is_none_or(|ch| {
        ch.is_whitespace() || matches!(ch, '(' | '[' | '{' | '<' | '=' | ',' | ':' | ';')
    })
}

/// Find the byte index just past the closing quote of the span opened at
/// `open`, or `None` when the span does not close within the row bound.
fn closing_quote(text: &str, open: usize, quote: char) -> Option<usize> {
    let body_start = open + quote.len_utf8();
    let rest = text.get(body_start..)?;
    // `'` or `"` directly followed by whitespace is a lone mark, not an opener.
    if rest.chars().next().is_none_or(char::is_whitespace) {
        return None;
    }
    let limit = rest.len().min(MAX_QUOTED_BYTES);
    let mut previous = quote;
    for (offset, ch) in rest.char_indices() {
        if offset > limit {
            return None;
        }
        if ch == quote && previous != '\\' && offset > 0 {
            let after = rest.get(offset + ch.len_utf8()..).unwrap_or("");
            let closes = after.chars().next().is_none_or(|next| {
                next.is_whitespace()
                    || matches!(
                        next,
                        ')' | ']' | '}' | '>' | ',' | ';' | ':' | '.' | '!' | '?'
                    )
            });
            if closes {
                return Some(body_start + offset + ch.len_utf8());
            }
        }
        previous = ch;
    }
    None
}

/// Split `text` into words. Returns `false` when the row is not eligible
/// (over budget or containing a control character other than a tab).
pub(super) fn split_words(text: &str, words: &mut Vec<Word>) -> bool {
    words.clear();
    if text.len() > MAX_ROW_BYTES || text.chars().any(|ch| ch.is_control() && ch != '\t')
    {
        return false;
    }
    let mut chars = text.char_indices().peekable();
    let mut previous: Option<char> = None;
    while let Some(&(index, ch)) = chars.peek() {
        if words.len() >= MAX_WORDS_PER_ROW {
            break;
        }
        if ch.is_whitespace() {
            previous = Some(ch);
            chars.next();
            continue;
        }
        // Word start. A quote right at the start joins its whole span.
        if is_quote(ch) && opens_quote(previous) {
            if let Some(end) = closing_quote(text, index, ch) {
                push_word(text, index, end, true, words);
                while chars.peek().is_some_and(|&(i, _)| i < end) {
                    chars.next();
                }
                previous = Some(ch);
                continue;
            }
        }
        let mut end = index;
        let mut last = ch;
        while let Some(&(i, c)) = chars.peek() {
            if c.is_whitespace() {
                break;
            }
            // A quote after punctuation (`('x')`, `key='a b'`) starts its own
            // word so the quoted value is one field.
            if i > index && is_quote(c) && opens_quote(Some(last)) {
                if let Some(close) = closing_quote(text, i, c) {
                    if i > index {
                        push_word(text, index, i, false, words);
                    }
                    push_word(text, i, close, true, words);
                    while chars.peek().is_some_and(|&(n, _)| n < close) {
                        chars.next();
                    }
                    previous = Some(c);
                    end = usize::MAX;
                    break;
                }
            }
            last = c;
            end = i + c.len_utf8();
            chars.next();
        }
        if end != usize::MAX {
            push_word(text, index, end, false, words);
            previous = Some(last);
        }
    }
    true
}

fn push_word(text: &str, start: usize, end: usize, quoted: bool, words: &mut Vec<Word>) {
    if end <= start || words.len() >= MAX_WORDS_PER_ROW {
        return;
    }
    let Some(raw) = text.get(start..end) else {
        return;
    };
    let mut core_start = start;
    let mut core_end = end;
    let mut colon = false;
    if !quoted {
        for (offset, ch) in raw.char_indices() {
            if is_leading_wrap(ch) {
                core_start = start + offset + ch.len_utf8();
            } else {
                break;
            }
        }
        let mut trimmed = raw.get(core_start - start..).unwrap_or("");
        while let Some(last) = trimmed.chars().next_back() {
            if last == ':' && !colon {
                colon = true;
            } else if is_trailing_wrap(last) {
                // keep a trailing `...` / `…` intact so it can be recognised
                if last == '.' && trimmed.ends_with("..") {
                    break;
                }
            } else {
                break;
            }
            core_end -= last.len_utf8();
            trimmed = trimmed.get(..trimmed.len() - last.len_utf8()).unwrap_or("");
        }
        if core_end < core_start {
            core_start = start;
            core_end = end;
            colon = false;
        }
    }
    words.push(Word {
        start: start as u32,
        end: end as u32,
        core_start: core_start as u32,
        core_end: core_end as u32,
        colon,
        quoted,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cores(text: &str) -> Vec<String> {
        let mut words = Vec::new();
        assert!(split_words(text, &mut words));
        words.iter().map(|w| w.core(text).to_owned()).collect()
    }

    #[test]
    fn splits_on_whitespace_and_trims_wrapping_punctuation() {
        assert_eq!(
            cores("Setting up tar (1.35-4) ..."),
            ["Setting", "up", "tar", "1.35-4", "..."]
        );
        assert_eq!(cores("a, b; c."), ["a", "b", "c"]);
    }

    #[test]
    fn quoted_spans_are_single_words_but_apostrophes_are_not_quotes() {
        assert_eq!(
            cores("enabled 'esm apps' and don't stop"),
            ["enabled", "'esm apps'", "and", "don't", "stop"]
        );
        assert_eq!(cores("key='a b' next"), ["key=", "'a b'", "next"]);
    }

    #[test]
    fn unclosed_quotes_stay_ordinary_words() {
        assert_eq!(cores("it 'is open"), ["it", "is", "open"]);
    }

    #[test]
    fn a_trailing_colon_is_recorded_not_kept() {
        let mut words = Vec::new();
        assert!(split_words("Summary:", &mut words));
        assert_eq!(words.len(), 1);
        assert!(words[0].colon);
        assert_eq!(words[0].core("Summary:"), "Summary");
    }

    #[test]
    fn controls_and_oversized_rows_are_rejected() {
        let mut words = Vec::new();
        assert!(!split_words("bad\u{1b}[31m", &mut words));
        assert!(!split_words(&"a ".repeat(MAX_ROW_BYTES), &mut words));
        assert!(split_words("tab\tseparated", &mut words));
        assert_eq!(words.len(), 2);
    }

    #[test]
    fn word_count_is_bounded() {
        let mut words = Vec::new();
        assert!(split_words(&"x ".repeat(MAX_WORDS_PER_ROW * 2), &mut words));
        assert_eq!(words.len(), MAX_WORDS_PER_ROW);
    }
}
