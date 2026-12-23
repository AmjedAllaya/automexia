//! What a search found beside pull requests: listed under them, and one of
//! them read.

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::{line, Line, Style};
use automexia_git_screen::text::{fit, width};

use crate::search::{Chats, Hit, Place};

use super::content::wrap;
use super::model::{Mode, Model};

#[derive(Debug, Default)]
pub struct Beside {
    /// Listed under the pull requests of a search.
    pub hits: Vec<Hit>,
    pub chats: Option<Chats>,
    /// The one being read, its lines, and the first one shown.
    pub open: Option<(Hit, Vec<String>)>,
    pub scroll: usize,
}

impl Model {
    /// The hit under the cursor, which is past the pull requests.
    pub fn selected_hit(&self) -> Option<&Hit> {
        let past = self.selected.checked_sub(self.inbox.items.len())?;
        self.beside.hits.get(past)
    }

    /// The last row of the list the cursor can be on.
    pub(super) fn last_row(&self) -> usize {
        let rows = self.inbox.items.len() + self.beside.hits.len();
        rows.saturating_sub(1)
    }

    pub fn show_hit(&mut self, hit: Hit, lines: Vec<String>) {
        self.beside.open = Some((hit, lines));
        self.beside.scroll = 0;
        self.mode = Mode::Found;
    }

    pub(super) fn found_key(&mut self, key: &Key) {
        let page = self.page;
        let scroll = &mut self.beside.scroll;
        match key {
            // Drawing brings it back to the last line.
            Key::Char('j') | Key::Down => *scroll = scroll.saturating_add(1),
            Key::Char('k') | Key::Up => *scroll = scroll.saturating_sub(1),
            Key::PageDown | Key::Control('d') => *scroll = scroll.saturating_add(page),
            Key::PageUp | Key::Control('u') => *scroll = scroll.saturating_sub(page),
            Key::Char('g') | Key::Home => *scroll = 0,
            Key::Char('G') | Key::End => *scroll = usize::MAX,
            Key::Escape | Key::Left | Key::Char('h') => self.mode = Mode::Inbox,
            _ => {}
        }
    }
}

/// The lines under the pull requests, and which of them the cursor is on.
pub fn list(model: &Model, columns: usize) -> (Vec<Line>, Option<usize>) {
    let mut lines = Vec::new();
    let mut chosen = None;
    let mut place: Option<Place> = None;
    let first = model.inbox.items.len();
    for (at, hit) in model.beside.hits.iter().enumerate() {
        if place != Some(hit.place) {
            place = Some(hit.place);
            lines.push(line(Style::Title, hit.place.title()));
        }
        let selected = first + at == model.selected;
        if selected {
            chosen = Some(lines.len());
        }
        lines.push(hit_line(hit, selected, columns));
    }
    (lines, chosen)
}

fn hit_line(hit: &Hit, selected: bool, columns: usize) -> Line {
    let pointer = if selected { "▸ " } else { "  " };
    let room = columns.saturating_sub(width(pointer));
    let about = fit(&format!("  {}", hit.about), room / 2);
    let title = fit(&hit.title, room.saturating_sub(width(&about)));
    let gap = room.saturating_sub(width(&title) + width(&about));
    let (style, dim) = if selected {
        (Style::Selected, Style::Selected)
    } else {
        (Style::Plain, Style::Dim)
    };
    vec![
        (style, format!("{pointer}{title}{}", " ".repeat(gap))),
        (dim, about),
    ]
}

/// The hit being read, from where it is scrolled to.
pub fn read(beside: &mut Beside, columns: usize, rows: usize) -> Vec<Line> {
    let Some((_, text)) = &beside.open else {
        return Vec::new();
    };
    let lines: Vec<Line> = text
        .iter()
        .flat_map(|one| wrap(one, columns))
        .map(|one| {
            let style = match one.chars().next() {
                Some('+') => Style::Added,
                Some('-') => Style::Removed,
                _ => Style::Plain,
            };
            line(style, one)
        })
        .collect();
    beside.scroll = beside.scroll.min(lines.len().saturating_sub(rows));
    lines.into_iter().skip(beside.scroll).collect()
}
