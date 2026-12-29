//! The list of commits being tidied: what each key does to it and how it is
//! drawn.

use crate::screen::keys::Key;
use crate::screen::model::{Effect, Mode, Model};
use crate::screen::view::{line, Line, Style};
use crate::text::{fit, width};
use crate::tidy::{Action, Plan};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tidy {
    pub plan: Plan,
    pub selected: usize,
}

impl Model {
    /// The keys while commits are tidied.
    pub(super) fn tidy_key(&mut self, key: &Key) {
        let Mode::Tidy(tidy) = &mut self.mode else {
            return;
        };
        let last = tidy.plan.items.len().saturating_sub(1);
        let at = tidy.selected;
        let action = match key {
            Key::Char('p') => Some(Action::Pick),
            Key::Char('s') => Some(Action::Squash),
            Key::Char('f') => Some(Action::Fixup),
            Key::Char('r') => Some(Action::Reword),
            Key::Char('d') => Some(Action::Drop),
            _ => None,
        };
        if let Some(action) = action {
            if let Some(item) = tidy.plan.items.get_mut(at) {
                item.action = action;
            }
            tidy.selected = (at + 1).min(last);
            return;
        }
        match key {
            Key::Char('j') | Key::Down => tidy.selected = (at + 1).min(last),
            Key::Char('k') | Key::Up => tidy.selected = at.saturating_sub(1),
            // Move the commit itself.
            Key::Char('J') if at < last => {
                tidy.plan.items.swap(at, at + 1);
                tidy.selected = at + 1;
            }
            Key::Char('K') if at > 0 => {
                tidy.plan.items.swap(at, at - 1);
                tidy.selected = at - 1;
            }
            Key::Enter => self.ask_tidied(),
            Key::Escape | Key::Control('c') | Key::Char('q') => self.mode = Mode::Browse,
            _ => {}
        }
    }

    /// Show the history the list would make, and ask.
    fn ask_tidied(&mut self) {
        let Mode::Tidy(tidy) = &self.mode else {
            return;
        };
        if let Some(problem) = tidy.plan.problem() {
            self.say(problem);
            return;
        }
        let plan = tidy.plan.clone();
        let mut detail = plan.preview();
        if plan.published {
            detail.push(
                "Some are pushed: P then asks to replace the remote branch.".to_owned(),
            );
        }
        detail.push("z takes it back while it is not pushed.".to_owned());
        self.confirm(
            "Make the history look like this, newest first?".to_owned(),
            detail,
            Effect::Tidy(Box::new(plan)),
        );
    }
}

pub(super) fn browse(tidy: &Tidy, columns: usize, rows: usize) -> Vec<Line> {
    let mut lines = vec![line(
        Style::Title,
        format!(
            "Tidy {} commits, oldest first as Git replays them",
            tidy.plan.items.len()
        ),
    )];
    let room = rows.saturating_sub(1).max(1);
    let first = (tidy.selected + 1).saturating_sub(room);
    let listed = tidy.plan.items.iter().enumerate().skip(first).take(room);
    for (at, item) in listed {
        let selected = at == tidy.selected;
        let pointer = if selected { "▸ " } else { "  " };
        let start = format!("{pointer}{:<7}{} ", item.action.word(), item.short);
        let title = fit(&item.title, columns.saturating_sub(width(&start)));
        let style = match item.action {
            _ if selected => Style::Selected,
            Action::Drop => Style::Removed,
            Action::Pick => Style::Plain,
            Action::Squash | Action::Fixup | Action::Reword => Style::Hunk,
        };
        lines.push(vec![(style, format!("{start}{title}"))]);
    }
    lines
}
