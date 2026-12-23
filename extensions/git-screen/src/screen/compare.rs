//! The screen that sets two branches beside each other: the files either one
//! changed, and what each did to the selected file.

use crate::compare::{Comparison, Counts, Look};
use crate::diff::Diff;
use crate::screen::keys::Key;
use crate::screen::model::{Effect, Focus, Mode, Model};
use crate::screen::split;
use crate::screen::view::{diff_line, line, two_panels, Line, Style, WIDE_COLUMNS};
use crate::text::{fit_end, width};

/// The comparison on screen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub comparison: Comparison,
    pub selected: usize,
    pub look: Look,
    /// The change to the selected file that `look` asks for.
    pub diff: Diff,
    /// Which file and look `diff` holds.
    pub loaded: Option<(usize, Look)>,
    pub scroll: usize,
    /// The keys scroll the change instead of moving between files.
    pub reading: bool,
}

impl Model {
    /// `=` on a branch: mark it, or compare it with the marked one.
    pub(super) fn ask_compare(&mut self) -> Option<Effect> {
        let branch = self.branches.branch()?.reference.clone();
        match self.branches.marked.take() {
            None => {
                self.branches.marked = Some(branch);
                self.say("Marked. Press = on the other branch, or esc to unmark.");
                None
            }
            Some(first) if first == branch => {
                self.say("Unmarked.");
                None
            }
            Some(first) => Some(Effect::Compare {
                first,
                second: branch,
            }),
        }
    }

    /// The keys while two branches are compared.
    pub(super) fn compare_key(&mut self, key: &Key) {
        if matches!(key, Key::Char('|')) {
            self.toggle_split();
        }
        let page = self.page.max(1);
        let Mode::Compare(shown) = &mut self.mode else {
            return;
        };
        let last = shown.comparison.files.len().saturating_sub(1);
        let bottom = shown.diff.lines.len().saturating_sub(1);
        match key {
            Key::Char('1') => shown.look = Look::First,
            Key::Char('2') => shown.look = Look::Second,
            Key::Char('=') => shown.look = Look::Between,
            Key::Escape | Key::Left | Key::Char('h') | Key::Tab if shown.reading => {
                shown.reading = false;
            }
            Key::Enter | Key::Right | Key::Char('l') | Key::Tab => shown.reading = true,
            Key::Char('j') | Key::Down if shown.reading => {
                shown.scroll = (shown.scroll + 1).min(bottom);
            }
            Key::Char('k') | Key::Up if shown.reading => {
                shown.scroll = shown.scroll.saturating_sub(1);
            }
            Key::PageDown | Key::Control('d') if shown.reading => {
                shown.scroll = (shown.scroll + page).min(bottom);
            }
            Key::PageUp | Key::Control('u') if shown.reading => {
                shown.scroll = shown.scroll.saturating_sub(page);
            }
            Key::Char('j') | Key::Down => {
                shown.selected = (shown.selected + 1).min(last);
            }
            Key::Char('k') | Key::Up => {
                shown.selected = shown.selected.saturating_sub(1);
            }
            Key::Char('g') | Key::Home => shown.selected = 0,
            Key::Char('G') | Key::End => shown.selected = last,
            Key::PageDown | Key::Control('d') => {
                shown.selected = (shown.selected + page).min(last);
            }
            Key::PageUp | Key::Control('u') => {
                shown.selected = shown.selected.saturating_sub(page);
            }
            Key::Escape | Key::Control('c') | Key::Char('q') => self.mode = Mode::Browse,
            _ => {}
        }
    }
}

fn counted(counts: Option<Counts>) -> String {
    match counts {
        None => String::new(),
        Some(counts) if counts.binary => " binary".to_owned(),
        Some(counts) => format!(" +{} −{}", counts.added, counts.removed),
    }
}

/// The two branches and what each amounts to.
fn heading(shown: &Shown, columns: usize) -> Vec<Line> {
    let compared = &shown.comparison;
    let mut lines = Vec::new();
    for (at, side) in compared.sides.iter().enumerate() {
        let files = compared
            .files
            .iter()
            .filter_map(|file| file.sides.get(at).copied().flatten());
        let (count, added, removed) = files.fold((0, 0, 0), |sum, one| {
            (sum.0 + 1, sum.1 + one.added, sum.2 + one.removed)
        });
        let plural = |many: usize| if many == 1 { "" } else { "s" };
        let rest = format!(
            ": {} commit{}, {count} file{}, +{added} −{removed}",
            side.commits,
            plural(side.commits),
            plural(count),
        );
        let start = format!("{} ", at + 1);
        let room = columns.saturating_sub(width(&start) + width(&rest));
        let name = fit_end(&side.name, room);
        lines.push(line(Style::Title, format!("{start}{name}{rest}")));
    }
    let both = compared.files.iter().filter(|file| file.by_both()).count();
    let cut = if compared.cut { ", list cut short" } else { "" };
    let style = if both > 0 { Style::Warning } else { Style::Dim };
    let said = match both {
        0 => format!("No file was changed by both{cut}."),
        1 => format!("1 file was changed by both, listed first{cut}."),
        many => format!("{many} files were changed by both, listed first{cut}."),
    };
    lines.push(line(style, said));
    lines
}

fn list(shown: &Shown, columns: usize, rows: usize) -> Vec<Line> {
    let files = &shown.comparison.files;
    if files.is_empty() {
        return vec![line(Style::Plain, "Neither changed a file.")];
    }
    let first = (shown.selected + 1).saturating_sub(rows);
    let listed = files.iter().enumerate().skip(first).take(rows);
    listed
        .map(|(at, file)| {
            let selected = at == shown.selected;
            let pointer = if selected { "▸ " } else { "  " };
            let by = match file.sides {
                [Some(_), Some(_)] => "1 2 ",
                [Some(_), None] => "1   ",
                _ => "  2 ",
            };
            let start = format!("{pointer}{by}");
            let right = match shown.look {
                Look::First => counted(file.sides[0]),
                Look::Second => counted(file.sides[1]),
                Look::Between => String::new(),
            };
            let room = columns.saturating_sub(width(&start) + width(&right));
            let name = fit_end(&file.path.shown(), room);
            let gap = " ".repeat(room.saturating_sub(width(&name)));
            let style = if selected {
                Style::Selected
            } else if file.by_both() {
                Style::Warning
            } else {
                Style::Plain
            };
            line(style, format!("{start}{name}{gap}{right}"))
        })
        .collect()
}

/// What the change beside the list is a change of.
fn title(shown: &Shown) -> String {
    let [first, second] = &shown.comparison.sides;
    match shown.look {
        Look::First => format!("What 1 ({}) did", first.name),
        Look::Second => format!("What 2 ({}) did", second.name),
        Look::Between => "From 1's file to 2's".to_owned(),
    }
}

fn change(shown: &Shown, rows: usize) -> Vec<Line> {
    let mut lines = vec![line(Style::Title, title(shown))];
    let shown_lines = shown.diff.lines.iter().skip(shown.scroll);
    lines.extend(shown_lines.take(rows.saturating_sub(1)).map(diff_line));
    lines
}

pub(super) fn browse(
    shown: &Shown,
    columns: usize,
    rows: usize,
    split: bool,
) -> Vec<Line> {
    let mut lines = heading(shown, columns);
    let rows = rows.saturating_sub(lines.len());
    if split && shown.reading && columns >= split::COLUMNS {
        lines.push(line(Style::Title, title(shown)));
        let height = rows.saturating_sub(1);
        let change = &shown.diff.lines;
        lines.extend(split::draw(change, shown.scroll, None, columns, height));
        return lines;
    }
    let focus = if shown.reading {
        Focus::Diff
    } else {
        Focus::List
    };
    if columns < WIDE_COLUMNS {
        lines.extend(if shown.reading {
            change(shown, rows)
        } else {
            list(shown, columns, rows)
        });
        return lines;
    }
    let left = (columns * 40 / 100).min(60);
    lines.extend(two_panels(
        list(shown, left, rows),
        change(shown, rows),
        (left, columns - left - 2),
        rows,
        focus,
    ));
    lines
}

/// The keys shown at the bottom.
pub(super) fn hints(shown: &Shown) -> &'static str {
    if shown.reading {
        "j k scroll  1 2 sides  = between  esc files"
    } else {
        "1 first  2 second  = between  enter read  esc back"
    }
}
