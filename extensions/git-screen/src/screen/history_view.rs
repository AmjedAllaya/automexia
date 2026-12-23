//! Drawing the history: the graph of commits, and what the selected one did.

use crate::history::Commit;
use crate::screen::model::{Focus, Model};
use crate::screen::view::{diff_line, line, padded, Line, Style, WIDE_COLUMNS};
use crate::text::{fit, printable, width};
use crate::undo::now;

/// The first letters of up to two words of a name.
fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

/// How long ago, in as few columns as will do.
fn age(at: u64, now: u64) -> String {
    match now.saturating_sub(at) {
        0..60 => "now".to_owned(),
        seconds @ 60..3600 => format!("{}m", seconds / 60),
        seconds @ 3600..86400 => format!("{}h", seconds / 3600),
        seconds @ 86400..1_209_600 => format!("{}d", seconds / 86400),
        seconds @ 1_209_600..31_536_000 => format!("{}w", seconds / 604_800),
        seconds => format!("{}y", seconds / 31_536_000),
    }
}

/// The branches and tags at a commit, without the words Git adds to them.
fn named(names: &str) -> String {
    names.replace("HEAD -> ", "").replace("tag: ", "")
}

fn commit_row(
    graph: &str,
    commit: &Commit,
    selected: Option<Focus>,
    columns: usize,
    current: u64,
) -> Line {
    let right = format!(" {} {}", initials(&commit.author), age(commit.at, current));
    let pointer = if selected.is_some() { "▸ " } else { "  " };
    let mut parts = vec![
        (Style::Plain, pointer.to_owned()),
        (Style::Dim, graph.to_owned()),
        (Style::Hunk, format!("{} ", commit.short)),
    ];
    let used: usize = parts.iter().map(|(_, text)| width(text)).sum();
    let room = columns.saturating_sub(used + width(&right));
    let names = if commit.names.is_empty() {
        String::new()
    } else {
        fit(&format!("({}) ", named(&commit.names)), room / 2)
    };
    let title = fit(&commit.title, room.saturating_sub(width(&names)));
    let gap = room.saturating_sub(width(&names) + width(&title));
    parts.push((Style::Added, names));
    parts.push((Style::Plain, title));
    parts.push((Style::Dim, format!("{}{right}", " ".repeat(gap))));
    // The whole row is marked while the cursor is in the list.
    match selected {
        Some(Focus::List) => {
            for (style, _) in &mut parts {
                *style = Style::Selected;
            }
        }
        Some(Focus::Diff) => {
            for (style, _) in &mut parts {
                *style = Style::Title;
            }
        }
        None => {}
    }
    parts
}

fn list(model: &Model, columns: usize, rows: usize) -> Vec<Line> {
    let history = &model.history;
    if history.log.entries.is_empty() {
        let empty = if history.query.is_empty() {
            "No commits yet."
        } else {
            "Nothing found. Esc clears the search."
        };
        return vec![line(Style::Plain, empty)];
    }
    let mut lines = Vec::new();
    let height = if history.query.is_empty() {
        rows
    } else {
        lines.push(line(
            Style::Title,
            format!(
                "Found for {}   esc clears",
                printable(history.query.as_bytes())
            ),
        ));
        rows.saturating_sub(1).max(1)
    };
    // Keep a few commits below the cursor in view.
    let first = (history.selected + 1 + height / 4)
        .min(history.log.entries.len())
        .saturating_sub(height);
    let current = now();
    let entries = history.log.entries.iter().enumerate();
    lines.extend(entries.skip(first).take(height).map(|(at, entry)| {
        let selected = (at == history.selected).then_some(model.focus);
        match &entry.commit {
            Some(commit) => commit_row(&entry.graph, commit, selected, columns, current),
            None => vec![(Style::Dim, format!("  {}", entry.graph))],
        }
    }));
    lines
}

fn detail(model: &Model, rows: usize) -> Vec<Line> {
    model
        .history
        .detail
        .lines
        .iter()
        .skip(model.history.scroll)
        .take(rows)
        .map(diff_line)
        .collect()
}

pub(super) fn browse(model: &Model, columns: usize, rows: usize) -> Vec<Line> {
    if columns < WIDE_COLUMNS {
        return match model.focus {
            Focus::List => list(model, columns, rows),
            Focus::Diff => detail(model, rows),
        };
    }
    let left = (columns * 55 / 100).min(90);
    let right = columns - left - 2;
    let mut commits = list(model, left, rows).into_iter();
    let mut changes = detail(model, rows).into_iter();
    let rule = if model.focus == Focus::Diff {
        Style::Plain
    } else {
        Style::Dim
    };
    (0..rows)
        .map(|_| {
            let mut joined = padded(commits.next().unwrap_or_default(), left);
            joined.push((rule, "│ ".to_owned()));
            joined.extend(padded(changes.next().unwrap_or_default(), right));
            joined
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::parse_log;
    use crate::screen::keys::Key;
    use crate::screen::view::{render, text};

    #[test]
    fn a_row_says_who_when_and_where_and_fits_any_width() {
        let output =
            b"* \0abc\0abc\x001\0\0Dana Fox\0HEAD -> main\0A title that is long\n";
        let mut model = Model::new("repo".to_owned());
        model.key(Key::Char('2'));
        model.history.update(parse_log(output, 10));
        for columns in [1, 20, 89, 90, 200] {
            for line in render(&mut model, columns, 12).lines {
                assert_eq!(width(&text(&line)), columns);
            }
        }
        let screen: Vec<String> =
            render(&mut model, 160, 12).lines.iter().map(text).collect();
        let screen = screen.join("\n");
        for expected in ["▸ * abc (main) A title that is long", " DF "] {
            assert!(screen.contains(expected), "{expected}\n{screen}");
        }
        assert!(screen.contains("2 history"), "{screen}");
        assert_eq!(initials("é b c"), "ÉB");
        assert_eq!(age(100, 130), "now");
        assert_eq!(age(0, 7_200), "2h");
        assert_eq!(age(0, 2_000_000), "3w");
        assert_eq!(age(0, 70_000_000), "2y");
    }
}
