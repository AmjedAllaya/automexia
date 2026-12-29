//! The blame view: the lines of one file with who last changed each, and a way
//! from a line to its commit.

use crate::blame::{Blame, Origin};
use crate::diff::LineKind;
use crate::screen::keys::Key;
use crate::screen::model::{Effect, Focus, Mode, Model, View};
use crate::screen::view::{line, Line, Style};
use crate::text::{fit, width};
use crate::undo::now;

/// What is blamed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Asked {
    /// A file of the changes, as it is on disk or was last committed.
    File {
        path: crate::status::RepoPath,
        deleted: bool,
    },
    /// The `index`th file a commit changed, as it was then.
    Commit {
        hash: String,
        merge: bool,
        index: usize,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    pub blame: Blame,
    pub selected: usize,
}

impl Model {
    /// `b`: blame the file the cursor is on.
    pub(super) fn ask_blame(&mut self) -> Option<Effect> {
        let asked = match self.view {
            View::Changes => {
                let entry = self.entry()?;
                if entry.untracked {
                    self.say("It is new, so nothing in it has a history yet.");
                    return None;
                }
                Asked::File {
                    path: entry.path.clone(),
                    deleted: !entry.conflicted
                        && entry.worktree == Some(crate::status::Change::Deleted),
                }
            }
            View::History => {
                let commit = self.history.commit()?;
                let above = if self.focus == Focus::Diff {
                    self.history.scroll + 1
                } else {
                    0
                };
                let headers = self.history.detail.lines.iter().take(above);
                let passed = headers.filter(|line| line.kind == LineKind::File);
                Asked::Commit {
                    hash: commit.hash.clone(),
                    merge: commit.merge,
                    index: passed.count().saturating_sub(1),
                }
            }
            View::Branches | View::Stashes => return None,
        };
        Some(Effect::Blame(asked))
    }

    /// The keys while a file is blamed.
    pub(super) fn blame_key(&mut self, key: &Key) {
        let page = self.page.max(1);
        let Mode::Blame(shown) = &mut self.mode else {
            return;
        };
        let last = shown.blame.lines.len().saturating_sub(1);
        let at = shown.selected;
        shown.selected = match key {
            Key::Char('j') | Key::Down => (at + 1).min(last),
            Key::Char('k') | Key::Up => at.saturating_sub(1),
            Key::Char('g') | Key::Home => 0,
            Key::Char('G') | Key::End => last,
            Key::PageDown | Key::Control('d') => (at + page).min(last),
            Key::PageUp | Key::Control('u') => at.saturating_sub(page),
            Key::Enter => return self.go_to_commit(),
            Key::Escape | Key::Control('c') | Key::Char('q' | 'b') => {
                self.mode = Mode::Browse;
                return;
            }
            _ => at,
        };
    }

    /// Show the commit that wrote the selected line in the history.
    fn go_to_commit(&mut self) {
        let Mode::Blame(shown) = &self.mode else {
            return;
        };
        let Some(origin) = shown.blame.origin(shown.selected) else {
            return;
        };
        if origin.uncommitted() {
            self.say("That line is not committed yet.");
            return;
        }
        let hash = origin.hash.clone();
        self.mode = Mode::Browse;
        self.view = View::History;
        self.focus = Focus::List;
        self.anchor = None;
        self.history.search(hash);
    }
}

fn initials(origin: &Origin) -> String {
    if origin.uncommitted() {
        return "you".to_owned();
    }
    crate::screen::history_view::initials(&origin.author)
}

/// Who wrote the selected line and why, in one line.
pub(super) fn about(shown: &Shown) -> String {
    let Some(origin) = shown.blame.origin(shown.selected) else {
        return String::new();
    };
    if origin.uncommitted() {
        return "not committed yet".to_owned();
    }
    let hash = origin.hash.get(..7).unwrap_or(&origin.hash);
    format!("{hash} {}: {}", origin.author, origin.summary)
}

pub(super) fn browse(shown: &Shown, columns: usize, rows: usize) -> Vec<Line> {
    let blame = &shown.blame;
    let cut = if blame.cut { ", cut short" } else { "" };
    let mut lines = vec![line(Style::Title, format!("Blame of {}{cut}", blame.name))];
    if blame.lines.is_empty() {
        lines.push(line(Style::Plain, "The file is empty."));
        return lines;
    }
    let room = rows.saturating_sub(1).max(1);
    let first = (shown.selected + 1).saturating_sub(room);
    let current = now();
    let digits = blame.lines.len().to_string().len();
    let mut previous = None;
    for (at, entry) in blame.lines.iter().enumerate().skip(first).take(room) {
        let origin = blame.origins.get(entry.origin);
        // Who wrote a run of lines is said once, at its top.
        let who = match origin {
            Some(origin) if previous != Some(entry.origin) => {
                let hash = if origin.uncommitted() {
                    "·······"
                } else {
                    origin.hash.get(..7).unwrap_or(&origin.hash)
                };
                let age = crate::screen::history_view::age(origin.at, current);
                format!("{hash} {:<3} {age:>3}", initials(origin))
            }
            _ => String::new(),
        };
        previous = Some(entry.origin);
        let selected = at == shown.selected;
        let start = format!("{who:<15} {:>digits$} ", at + 1);
        let text = fit(&entry.text, columns.saturating_sub(width(&start)));
        let style = if selected {
            Style::Selected
        } else {
            Style::Plain
        };
        let gap = columns.saturating_sub(width(&start) + width(&text));
        let fill = if selected {
            " ".repeat(gap)
        } else {
            String::new()
        };
        lines.push(vec![
            (if selected { style } else { Style::Dim }, start),
            (style, format!("{text}{fill}")),
        ]);
    }
    lines
}
