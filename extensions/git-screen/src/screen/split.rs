//! A change in two columns: what was there on the left, what is there now on
//! the right.

use super::view::{diff_line, padded, Line, Style};
use crate::diff::{DiffLine, LineKind};

/// The narrowest pane that is worth splitting.
pub const COLUMNS: usize = 80;

/// The line the cursor is on and the lines marked with it, while reading.
#[derive(Clone, Copy, Debug)]
pub struct Cursor {
    pub line: usize,
    pub marked: (usize, usize),
}

/// A line of the change and its number in the file, or 0 when unknown.
type Cell = (usize, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Row {
    /// A line that belongs to neither side, such as a heading.
    Across(usize),
    Sides(Option<Cell>, Option<Cell>),
}

impl Row {
    fn holds(self, wanted: usize) -> bool {
        match self {
            Self::Across(at) => at == wanted,
            Self::Sides(left, right) => [left, right]
                .into_iter()
                .flatten()
                .any(|(at, _)| at == wanted),
        }
    }
}

/// The first line numbers of a heading such as `@@ -12,7 +14,9 @@`.
fn starts(heading: &str) -> (u32, u32) {
    let start = |sign: char| {
        let after = heading.split_once(sign)?.1;
        let digits = after.split(|c: char| !c.is_ascii_digit()).next()?;
        digits.parse().ok()
    };
    (start('-').unwrap_or(0), start('+').unwrap_or(0))
}

/// The number of the next line, or 0 while no heading has given one.
fn next(number: &mut u32) -> u32 {
    let shown = *number;
    if shown > 0 {
        *number = shown.saturating_add(1);
    }
    shown
}

#[derive(Default)]
struct Pairs {
    rows: Vec<Row>,
    removed: Vec<Cell>,
    added: Vec<Cell>,
}

impl Pairs {
    /// Set what was taken out beside what took its place.
    fn settle(&mut self) {
        for index in 0..self.removed.len().max(self.added.len()) {
            let left = self.removed.get(index).copied();
            let right = self.added.get(index).copied();
            self.rows.push(Row::Sides(left, right));
        }
        self.removed.clear();
        self.added.clear();
    }
}

fn rows_of(lines: &[DiffLine]) -> Vec<Row> {
    let mut pairs = Pairs::default();
    let (mut old, mut new) = (0, 0);
    for (at, entry) in lines.iter().enumerate() {
        match entry.kind {
            LineKind::Removed => {
                if !pairs.added.is_empty() {
                    pairs.settle();
                }
                pairs.removed.push((at, next(&mut old)));
            }
            LineKind::Added => pairs.added.push((at, next(&mut new))),
            LineKind::Context => {
                pairs.settle();
                let left = Some((at, next(&mut old)));
                let right = Some((at, next(&mut new)));
                pairs.rows.push(Row::Sides(left, right));
            }
            kind => {
                pairs.settle();
                if kind == LineKind::Hunk {
                    (old, new) = starts(&entry.text);
                } else if kind == LineKind::File {
                    (old, new) = (0, 0);
                }
                pairs.rows.push(Row::Across(at));
            }
        }
    }
    pairs.settle();
    pairs.rows
}

/// The cursor's sign and the style that shows it, for one line.
fn marked(at: usize, cursor: Option<Cursor>, plain: Style) -> (&'static str, Style) {
    let Some(cursor) = cursor else {
        return ("", plain);
    };
    let (first, last) = cursor.marked;
    if at == cursor.line {
        ("▸", Style::Selected)
    } else if (first..=last).contains(&at) {
        ("┃", Style::Selected)
    } else {
        (" ", plain)
    }
}

fn styled(entry: &DiffLine) -> Style {
    diff_line(entry)
        .first()
        .map_or(Style::Plain, |(style, _)| *style)
}

fn side(lines: &[DiffLine], cell: Option<Cell>, cursor: Option<Cursor>) -> Line {
    let Some((at, number, entry)) =
        cell.and_then(|(at, number)| Some((at, number, lines.get(at)?)))
    else {
        return Line::new();
    };
    let (mark, style) = marked(at, cursor, styled(entry));
    let number = if number == 0 {
        String::new()
    } else {
        number.to_string()
    };
    vec![(style, format!("{mark}{number:>4} {}", entry.text))]
}

/// `lines` from about `scroll` on, in `height` rows of `columns`, with the
/// cursor's line in sight.
pub(super) fn draw(
    lines: &[DiffLine],
    scroll: usize,
    cursor: Option<Cursor>,
    columns: usize,
    height: usize,
) -> Vec<Line> {
    let rows = rows_of(lines);
    let row_of = |wanted| rows.iter().position(|row| row.holds(wanted));
    let mut first = row_of(scroll).unwrap_or(rows.len().saturating_sub(1));
    if let Some(at) = cursor.and_then(|cursor| row_of(cursor.line)) {
        first = first.min(at).max((at + 1).saturating_sub(height));
    }
    let left = columns.saturating_sub(1) / 2;
    let right = columns.saturating_sub(left + 1);
    rows.iter()
        .skip(first)
        .take(height)
        .map(|row| match *row {
            Row::Across(at) => lines.get(at).map_or_else(Line::new, |entry| {
                let (mark, style) = marked(at, cursor, styled(entry));
                vec![(style, format!("{mark}{}", entry.text))]
            }),
            Row::Sides(before, after) => {
                let mut joined = padded(side(lines, before, cursor), left);
                joined.push((Style::Dim, "│".to_owned()));
                joined.extend(padded(side(lines, after, cursor), right));
                joined
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Findings;
    use crate::diff;
    use crate::screen::keys::Key;
    use crate::screen::model::Model;
    use crate::screen::view::render;
    use crate::status::parse;

    fn lines(change: &[(LineKind, &str)]) -> Vec<DiffLine> {
        change
            .iter()
            .map(|&(kind, text)| DiffLine {
                kind,
                text: text.to_owned(),
            })
            .collect()
    }

    fn sample() -> Vec<DiffLine> {
        use LineKind::{Added, Context, Hunk, Removed};
        lines(&[
            (Hunk, "@@ -10,5 +20,4 @@ fn main"),
            (Context, " keep"),
            (Removed, "-one"),
            (Removed, "-two"),
            (Removed, "-three"),
            (Added, "+uno"),
            (Added, "+dos"),
            (Context, " end"),
        ])
    }

    fn text(drawn: &[Line]) -> Vec<String> {
        drawn
            .iter()
            .map(|line| {
                let parts = line.iter().map(|(_, text)| text.as_str());
                parts.collect::<String>().trim_end().to_owned()
            })
            .collect()
    }

    #[test]
    fn what_was_taken_out_sits_beside_what_took_its_place() {
        assert_eq!(
            rows_of(&sample()),
            [
                Row::Across(0),
                Row::Sides(Some((1, 10)), Some((1, 20))),
                Row::Sides(Some((2, 11)), Some((5, 21))),
                Row::Sides(Some((3, 12)), Some((6, 22))),
                Row::Sides(Some((4, 13)), None),
                Row::Sides(Some((7, 14)), Some((7, 23))),
            ]
        );
        let drawn = text(&draw(&sample(), 0, None, 41, 9));
        assert_eq!(drawn[0], "@@ -10,5 +20,4 @@ fn main");
        assert_eq!(drawn[2], "  11 -one           │  21 +uno");
        assert_eq!(drawn[4], "  13 -three         │");
        for line in draw(&sample(), 0, None, 41, 9).iter().skip(1) {
            let width: usize = line.iter().map(|(_, t)| crate::text::width(t)).sum();
            assert_eq!(width, 41);
        }
    }

    #[test]
    fn the_cursor_stays_in_sight_and_shows_on_its_own_side() {
        // Scrolled to the last removed line, with the cursor on the first
        // added one, which sits two rows higher.
        let cursor = Cursor {
            line: 5,
            marked: (5, 6),
        };
        let drawn = draw(&sample(), 4, Some(cursor), 41, 2);
        let shown = text(&drawn);
        assert!(shown[0].contains("▸  21 +uno"), "{shown:?}");
        assert!(shown[1].contains("┃  22 +dos"), "{shown:?}");
        assert!(!shown[0].starts_with('▸'), "{shown:?}");

        // Below the window it pulls the window down.
        let cursor = Cursor {
            line: 7,
            marked: (7, 7),
        };
        let shown = text(&draw(&sample(), 0, Some(cursor), 41, 2));
        assert!(shown[1].contains("▸  14  end"), "{shown:?}");
    }

    #[test]
    fn the_key_splits_a_change_being_read_in_a_wide_pane() {
        let mut model = Model::new("repo".to_owned());
        let status = b"1 .M N... 100644 100644 100644 1 2 a.txt\0";
        model.update(parse(status), Findings::default());
        model.diff = diff::parse(
            b"diff --git a/a.txt b/a.txt\n--- a/a.txt\n+++ b/a.txt\n\
              @@ -1 +1 @@\n-old words\n+new words\n",
            false,
        );
        let shown = |model: &mut Model, columns| {
            let frame = render(model, columns, 20);
            text(&frame.lines).join("\n")
        };
        let beside = |screen: &str| {
            screen
                .lines()
                .any(|line| line.contains("-old words") && line.contains("+new words"))
        };
        model.key(Key::Enter);
        assert!(!beside(&shown(&mut model, 100)));

        model.key(Key::Char('|'));
        let wide = shown(&mut model, 100);
        assert!(beside(&wide), "{wide}");
        // A narrow pane keeps one column, and so does the list of files.
        let narrow = shown(&mut model, COLUMNS - 1);
        assert!(
            !beside(&narrow) && narrow.contains("+new words"),
            "{narrow}"
        );
        model.key(Key::Escape);
        assert!(!beside(&shown(&mut model, 100)));

        model.key(Key::Enter);
        model.key(Key::Char('|'));
        assert!(!beside(&shown(&mut model, 100)));
    }

    #[test]
    fn headings_without_numbers_and_empty_changes_are_drawn() {
        use LineKind::{Added, File, Note};
        let change = lines(&[(File, "a.txt"), (Added, "+x"), (Note, "more")]);
        let drawn = text(&draw(&change, 0, None, 41, 9));
        assert_eq!(drawn, ["a.txt", "                    │     +x", "more"]);
        assert!(draw(&[], 0, None, 80, 9).is_empty());
        assert_eq!(starts("@@ -0,0 +1 @@"), (0, 1));
        assert_eq!(starts("@@ nonsense"), (0, 0));
    }
}
