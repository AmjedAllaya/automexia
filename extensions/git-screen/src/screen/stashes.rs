//! The list of changes set aside: which one the cursor is on, what its keys
//! ask for, and how it is drawn.

use crate::diff::Diff;
use crate::screen::keys::Key;
use crate::screen::model::{Effect, Focus, Mode, Model};
use crate::screen::split;
use crate::screen::view::{diff_line, line, two_panels, Line, Style, WIDE_COLUMNS};
use crate::stash::Stash;
use crate::text::{fit_end, printable, width};
use crate::undo::now;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stashes {
    pub list: Vec<Stash>,
    pub selected: usize,
    /// The files and changes of the selected entry.
    pub about: Diff,
    pub scroll: usize,
}

impl Stashes {
    pub fn stash(&self) -> Option<&Stash> {
        self.list.get(self.selected)
    }

    /// Replace the list, keeping the cursor on the same entry.
    pub fn update(&mut self, list: Vec<Stash>) {
        let previous = self.stash().map(|stash| stash.commit.clone());
        self.list = list;
        self.selected = previous
            .and_then(|commit| self.list.iter().position(|stash| stash.commit == commit))
            .unwrap_or_else(|| self.selected.min(self.list.len().saturating_sub(1)));
    }

    fn move_to(&mut self, selected: usize) {
        self.selected = selected.min(self.list.len().saturating_sub(1));
    }

    fn scroll_to(&mut self, line: usize) {
        self.scroll = line.min(self.about.lines.len().saturating_sub(1));
    }
}

impl Model {
    /// The keys of the list of changes set aside.
    pub(super) fn stash_key(&mut self, key: &Key) -> Option<Effect> {
        let reading = self.focus == Focus::Diff;
        let page = self.page.max(1);
        let stashes = &mut self.stashes;
        match key {
            Key::Escape | Key::Left | Key::BackTab | Key::Char('h') | Key::Tab
                if reading =>
            {
                self.focus = Focus::List;
            }
            Key::Enter | Key::Tab | Key::Right | Key::Char('l')
                if !reading && stashes.stash().is_some() =>
            {
                self.focus = Focus::Diff;
            }
            Key::Char('j') | Key::Down if reading => {
                stashes.scroll_to(stashes.scroll + 1);
            }
            Key::Char('k') | Key::Up if reading => {
                stashes.scroll_to(stashes.scroll.saturating_sub(1));
            }
            Key::PageDown | Key::Control('d') if reading => {
                stashes.scroll_to(stashes.scroll + page);
            }
            Key::PageUp | Key::Control('u') if reading => {
                stashes.scroll_to(stashes.scroll.saturating_sub(page));
            }
            Key::Char('j') | Key::Down => stashes.move_to(stashes.selected + 1),
            Key::Char('k') | Key::Up => {
                stashes.move_to(stashes.selected.saturating_sub(1));
            }
            Key::Char('g') | Key::Home => stashes.move_to(0),
            Key::Char('G') | Key::End => stashes.move_to(usize::MAX),
            Key::Char(' ') | Key::Char('a') => {
                let drop = *key == Key::Char(' ');
                return stashes.stash().map(|stash| Effect::Restore {
                    stash: Box::new(stash.clone()),
                    drop,
                });
            }
            Key::Char('d') => self.ask_drop(),
            _ => {}
        }
        None
    }

    fn ask_drop(&mut self) {
        let Some(stash) = self.stashes.stash().cloned() else {
            return;
        };
        self.ask(
            format!("Drop {}?", stash.shown()),
            vec!["z puts it back on the list.".to_owned()],
            Effect::DropStash(Box::new(stash)),
        );
    }

    /// `s` in the changes: what to set aside.
    pub(super) fn ask_set_aside(&mut self) {
        if self.status.has_conflicts() {
            self.say("Solve the conflicts first.");
            return;
        }
        if self.status.entries.is_empty() {
            self.say("There is nothing to set aside.");
            return;
        }
        let everything = Effect::SetAside { file: None };
        let mut detail = vec!["a  every change, new files too".to_owned()];
        let mut choices = vec![('a', "all", everything)];
        if let Some(entry) = self.entry() {
            detail.push(format!("f  only {}", entry.path.shown()));
            let file = Some(entry.path.clone());
            choices.push(('f', "file", Effect::SetAside { file }));
        }
        detail.push("esc  keep them here".to_owned());
        self.mode = Mode::Choose {
            question: "Set changes aside to bring back later?".to_owned(),
            detail,
            choices,
        };
    }
}

fn row(stash: &Stash, selected: Option<Focus>, columns: usize, current: u64) -> Line {
    let pointer = if selected.is_some() { "▸ " } else { "  " };
    let right = format!(
        " {:>3}",
        crate::screen::history_view::age(stash.at, current)
    );
    let room = columns.saturating_sub(width(pointer) + width(&right));
    let message = fit_end(&printable(stash.message.as_bytes()), room);
    let gap = room.saturating_sub(width(&message));
    let style = match selected {
        Some(Focus::List) => Style::Selected,
        Some(Focus::Diff) => Style::Title,
        None => Style::Plain,
    };
    vec![(
        style,
        format!("{pointer}{message}{}{right}", " ".repeat(gap)),
    )]
}

fn list(model: &Model, columns: usize, rows: usize) -> Vec<Line> {
    let stashes = &model.stashes;
    if stashes.list.is_empty() {
        return vec![
            line(Style::Plain, "Nothing is set aside."),
            line(Style::Dim, "s in the changes sets some aside."),
        ];
    }
    let first = (stashes.selected + 1).saturating_sub(rows);
    let current = now();
    let listed = stashes.list.iter().enumerate().skip(first).take(rows);
    listed
        .map(|(at, stash)| {
            let selected = (at == stashes.selected).then_some(model.focus);
            row(stash, selected, columns, current)
        })
        .collect()
}

fn about(model: &Model, rows: usize) -> Vec<Line> {
    let lines = &model.stashes.about.lines;
    lines
        .iter()
        .skip(model.stashes.scroll)
        .take(rows)
        .map(diff_line)
        .collect()
}

pub(super) fn browse(model: &Model, columns: usize, rows: usize) -> Vec<Line> {
    if model.split && model.focus == Focus::Diff && columns >= split::COLUMNS {
        let lines = &model.stashes.about.lines;
        return split::draw(lines, model.stashes.scroll, None, columns, rows);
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
