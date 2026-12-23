//! A chat as lines of one width.

use automexia_git_screen::text::{printable, width};

use crate::model::Chat;

/// Columns before the text of a message, where the mark is.
pub const GUTTER: usize = 2;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    /// Who spoke, and when; the number is the message's.
    Speaker(usize),
    Text(String),
    Gap,
}

#[derive(Debug, Default)]
pub struct Layout {
    /// The pane width the rows were made for.
    pub width: usize,
    pub rows: Vec<Row>,
    /// The row each message starts at.
    pub starts: Vec<usize>,
}

impl Layout {
    pub fn new(chat: &Chat, columns: usize) -> Self {
        let room = columns.saturating_sub(GUTTER).max(1);
        let mut layout = Self {
            width: columns,
            ..Self::default()
        };
        for (number, message) in chat.messages.iter().enumerate() {
            if number > 0 {
                layout.rows.push(Row::Gap);
            }
            layout.starts.push(layout.rows.len());
            layout.rows.push(Row::Speaker(number));
            for line in message.text.split('\n') {
                let line = printable(line.trim_end_matches('\r').as_bytes());
                wrap(&line, room, &mut layout.rows);
            }
        }
        layout
    }
}

/// Break `line` at spaces into rows of at most `room` columns, cutting words
/// that are longer than that.
fn wrap(line: &str, room: usize, rows: &mut Vec<Row>) {
    let mut current = String::new();
    let mut used = 0;
    let end = |current: &mut String, rows: &mut Vec<Row>| {
        rows.push(Row::Text(current.trim_end().to_owned()));
        current.clear();
    };
    for word in line.split_inclusive(' ') {
        let size = width(word.trim_end());
        if used + size > room && used > 0 {
            end(&mut current, rows);
            used = 0;
        }
        if size <= room {
            current.push_str(word);
            used += width(word);
            continue;
        }
        let mut letter = [0; 4];
        for character in word.chars() {
            let size = width(character.encode_utf8(&mut letter));
            if used + size > room && used > 0 {
                end(&mut current, rows);
                used = 0;
            }
            current.push(character);
            used += size;
        }
    }
    end(&mut current, rows);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(line: &str, room: usize) -> Vec<String> {
        let mut rows = Vec::new();
        wrap(line, room, &mut rows);
        rows.into_iter()
            .map(|row| match row {
                Row::Text(text) => text,
                _ => String::new(),
            })
            .collect()
    }

    #[test]
    fn words_wrap_at_spaces_and_long_ones_are_cut() {
        assert_eq!(rows("one two three", 7), ["one two", "three"]);
        assert_eq!(rows("    indented", 12), ["    indented"]);
        assert_eq!(rows("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(rows("", 4), [""]);
        // Wide characters take two columns each.
        assert_eq!(rows("漢字漢字", 4), ["漢字", "漢字"]);
    }
}
