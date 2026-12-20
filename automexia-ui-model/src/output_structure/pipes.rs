//! Tables drawn with separators: `psql`, MySQL, SQLite, Markdown and the
//! box-drawing tables of newer tools.
//!
//! A table is a header row, a border row, and data rows that use the same number
//! of separators (`|`, `│`, `┃`, `║`). Per-row analysis only records what a row
//! *could* be, because a header only counts when a border follows it and rows
//! line up under it; `Analyzer::finish` decides. A separator is a word of its
//! own, so a pipe inside a word (`a||b`, `x|y`) or inside quotes never splits a
//! cell. Inside a confirmed table the separators and borders are quiet, the
//! titles are headings and an empty value (`NULL`) is quiet.
//!
//! `psql` in expanded mode prints `-[ RECORD 1 ]---` and then `key | value`
//! rows; the keys are labels.

use super::{lexer::Word, lines::push_field, Field, FieldRole};

/// Longest border row that is read.
const MAX_RULE_BYTES: usize = 512;

/// `|` and the box-drawing verticals.
fn is_separator(raw: &str) -> bool {
    matches!(raw, "|" | "\u{2502}" | "\u{2503}" | "\u{2551}")
}

/// How many words of the row are separators on their own.
pub(super) fn separators(text: &str, words: &[Word]) -> u8 {
    let mut count = 0u8;
    for word in words {
        let len = word.end - word.start;
        if (len == 1 || len == 3) && is_separator(word.raw(text)) {
            count = count.saturating_add(1);
        }
    }
    count
}

/// A border: only dashes, `+`, `|`, `:` (an alignment mark) and box-drawing
/// characters, at least two line characters and at least one junction.
/// `----+----`, `+----+----+`, `|---|:---:|`, `├────┼────┤`.
pub(super) fn is_rule(text: &str, first: &Word, last: &Word) -> bool {
    let Some(body) = text.get(first.start as usize..last.end as usize) else {
        return false;
    };
    if body.len() > MAX_RULE_BYTES
        || !body
            .bytes()
            .next()
            .is_some_and(|b| matches!(b, b'-' | b'+' | b'|' | b'=' | b':') || b == 0xE2)
    {
        return false;
    }
    let (mut lines, mut junctions) = (0u32, 0u32);
    for ch in body.chars() {
        match ch {
            '-' | '=' | '\u{2500}' | '\u{2501}' | '\u{2550}' => lines += 1,
            '+' | '|' => junctions += 1,
            ':' | ' ' | '\t' => {}
            '\u{2502}'..='\u{257f}' => junctions += 1,
            _ => return false,
        }
    }
    lines >= 2 && junctions >= 1
}

/// `-[ RECORD 1 ]----+------`: the start of one record of expanded output.
pub(super) fn record_header(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    let [open, name, number, close] = words else {
        return false;
    };
    if open.raw(text) != "-[" || name.raw(text) != "RECORD" {
        return false;
    }
    let close_raw = close.raw(text);
    let Some(tail) = close_raw.strip_prefix(']') else {
        return false;
    };
    if !number.raw(text).bytes().all(|b| b.is_ascii_digit())
        || !tail.bytes().all(|b| matches!(b, b'-' | b'+'))
    {
        return false;
    }
    push_field(out, open.start, open.end, FieldRole::Muted);
    push_field(out, name.start, number.end, FieldRole::Heading);
    push_field(out, close.start, close.end, FieldRole::Muted);
    true
}

/// An empty value in a cell.
fn is_null(word: &str) -> bool {
    matches!(
        word,
        "NULL" | "null" | "<null>" | "(null)" | "[NULL]" | "\\N"
    )
}

/// What the cells of a row are for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Cells {
    /// Titles: every cell is a heading.
    Header,
    /// Values: only an empty value is styled.
    Data,
    /// The key of a `key | value` row of expanded output.
    Key,
}

/// The fields of a row split at its separators: the separators are quiet, and
/// each cell is styled according to `cells`.
pub(super) fn cell_fields(
    text: &str,
    words: &[Word],
    cells: Cells,
    out: &mut Vec<Field>,
) {
    let mut first: Option<usize> = None;
    let close = |out: &mut Vec<Field>, from: usize, to: usize| {
        let (start, end) = (words[from].start, words[to].end);
        match cells {
            Cells::Header => push_field(out, start, end, FieldRole::Heading),
            Cells::Key => push_field(out, start, end, FieldRole::Label),
            Cells::Data => {
                if from == to && is_null(words[from].raw(text)) {
                    push_field(out, start, end, FieldRole::Muted);
                }
            }
        }
    };
    for (index, word) in words.iter().enumerate() {
        let len = word.end - word.start;
        if (len == 1 || len == 3) && is_separator(word.raw(text)) {
            if let Some(from) = first.take() {
                close(out, from, index - 1);
            }
            push_field(out, word.start, word.end, FieldRole::Muted);
            if cells == Cells::Key {
                // `key | NULL`: the value is empty, like a cell.
                if let [value] = &words[index + 1..] {
                    if is_null(value.raw(text)) {
                        push_field(out, value.start, value.end, FieldRole::Muted);
                    }
                }
                return;
            }
        } else if first.is_none() {
            first = Some(index);
        }
    }
    if let Some(from) = first {
        if cells != Cells::Key {
            close(out, from, words.len() - 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output_structure::lexer;

    fn rule(text: &str) -> bool {
        let mut words = Vec::new();
        assert!(lexer::split_words(text, &mut words));
        match (words.first(), words.last()) {
            (Some(first), Some(last)) => is_rule(text, first, last),
            _ => false,
        }
    }

    #[test]
    fn borders_need_lines_and_a_junction() {
        for text in [
            "----+--------+--------",
            "+----+-------+--------+",
            "|---|:---:|---:|",
            "| --- | --- |",
            "\u{251c}\u{2500}\u{2500}\u{253c}\u{2500}\u{2500}\u{2524}",
        ] {
            assert!(rule(text), "{text}");
        }
        for text in [
            "----------",
            "+ + +",
            "| |",
            "--- text ---",
            "a | b",
            "++++",
        ] {
            assert!(!rule(text), "{text}");
        }
    }

    #[test]
    fn separators_are_whole_words() {
        let text = "a | b || c |d \u{2502} e";
        let mut words = Vec::new();
        assert!(lexer::split_words(text, &mut words));
        assert_eq!(separators(text, &words), 2);
    }
}
