//! Drawing the branches: the list, and what the selected one holds.

use crate::branches::Branch;
use crate::screen::model::{Focus, Model};
use crate::screen::split;
use crate::screen::view::{diff_line, line, two_panels, Line, Style, WIDE_COLUMNS};
use crate::text::{fit_end, printable, width};
use crate::undo::now;
use crate::worktree;

/// How far the branch is from the one it follows, and what else is known.
fn state(branch: &Branch) -> String {
    let mut parts = Vec::new();
    if branch.ahead > 0 {
        parts.push(format!("↑{}", branch.ahead));
    }
    if branch.behind > 0 {
        parts.push(format!("↓{}", branch.behind));
    }
    if branch.remote {
        parts.push("remote".to_owned());
    } else if branch.gone {
        parts.push("gone".to_owned());
    } else if branch.upstream.is_none() {
        parts.push("not pushed".to_owned());
    }
    if branch.merged && !branch.current && !branch.remote {
        parts.push("merged".to_owned());
    }
    if let Some(folder) = &branch.worktree {
        parts.push(format!("in {}", worktree::folder_name(folder)));
    }
    parts.join(" ")
}

fn row(
    branch: &Branch,
    selected: Option<Focus>,
    marked: bool,
    columns: usize,
    current: u64,
) -> Line {
    let pointer = if selected.is_some() { "▸ " } else { "  " };
    let mark = match (marked, branch.current) {
        (true, _) => "= ",
        (false, true) => "* ",
        (false, false) => "  ",
    };
    let right = format!(
        " {} {:>3}",
        state(branch),
        crate::screen::history_view::age(branch.at, current)
    );
    let start = format!("{pointer}{mark}");
    let room = columns.saturating_sub(width(&start) + width(&right));
    let name = fit_end(&printable(branch.name.as_bytes()), room);
    let gap = room.saturating_sub(width(&name));
    let style = match selected {
        Some(Focus::List) => Style::Selected,
        Some(Focus::Diff) => Style::Title,
        None if branch.current => Style::Added,
        None => Style::Plain,
    };
    vec![(style, format!("{start}{name}{}{right}", " ".repeat(gap)))]
}

fn list(model: &Model, columns: usize, rows: usize) -> Vec<Line> {
    let branches = &model.branches;
    if branches.list.is_empty() {
        return vec![line(Style::Plain, "No branches yet: commit first.")];
    }
    let first = (branches.selected + 1).saturating_sub(rows);
    let current = now();
    let listed = branches.list.iter().enumerate().skip(first).take(rows);
    listed
        .map(|(at, branch)| {
            let selected = (at == branches.selected).then_some(model.focus);
            let marked = branches.marked.as_ref() == Some(&branch.reference);
            row(branch, selected, marked, columns, current)
        })
        .collect()
}

fn about(model: &Model, rows: usize) -> Vec<Line> {
    let lines = &model.branches.about.lines.lines;
    lines
        .iter()
        .skip(model.branches.scroll)
        .take(rows)
        .map(diff_line)
        .collect()
}

pub(super) fn browse(model: &Model, columns: usize, rows: usize) -> Vec<Line> {
    if model.split && model.focus == Focus::Diff && columns >= split::COLUMNS {
        let lines = &model.branches.about.lines.lines;
        return split::draw(lines, model.branches.scroll, None, columns, rows);
    }
    if columns < WIDE_COLUMNS {
        return match model.focus {
            Focus::List => list(model, columns, rows),
            Focus::Diff => about(model, rows),
        };
    }
    let left = (columns * 45 / 100).min(70);
    two_panels(
        list(model, left, rows),
        about(model, rows),
        (left, columns - left - 2),
        rows,
        model.focus,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::keys::Key;
    use crate::screen::view::{render, text};

    #[test]
    fn a_row_tells_where_the_branch_stands_at_any_width() {
        let mut model = Model::new("repo".to_owned());
        model.key(Key::Char('3'));
        model.branches.update(vec![Branch {
            name: "a/very/long/branch/name/that/goes/on/fix-login".to_owned(),
            ahead: 3,
            behind: 2,
            current: true,
            upstream: Some("origin/fix-login".to_owned()),
            ..Branch::default()
        }]);
        for columns in [1, 20, 89, 90, 200] {
            for line in render(&mut model, columns, 12).lines {
                assert_eq!(width(&text(&line)), columns);
            }
        }
        let screen = render(&mut model, 90, 12)
            .lines
            .iter()
            .map(text)
            .collect::<Vec<_>>()
            .join("\n");
        assert!(screen.contains("▸ * …"), "{screen}");
        assert!(screen.contains("fix-login ↑3 ↓2"), "{screen}");
        assert!(screen.contains("3 branches"), "{screen}");
    }
}
