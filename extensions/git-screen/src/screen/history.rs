//! The history view: which commit the cursor is on, and what its keys ask for.

use crate::diff::Diff;
use crate::history::{Commit, Log, PAGE};
use crate::screen::keys::Key;
use crate::screen::model::{Effect, Focus, Mode, Model, TextArea};

/// The list asks for older commits when the cursor is this close to its end.
const NEAR_END: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct History {
    pub log: Log,
    /// The line of the log the cursor is on, always a commit if there is one.
    pub selected: usize,
    /// What was searched for, as typed.
    pub query: String,
    /// Every branch, not only this one.
    pub every: bool,
    /// Commits to read.
    pub limit: usize,
    /// The selected commit's message and changes.
    pub detail: Diff,
    pub scroll: usize,
}

impl Default for History {
    fn default() -> Self {
        Self {
            log: Log::default(),
            selected: 0,
            query: String::new(),
            every: false,
            limit: PAGE,
            detail: Diff::default(),
            scroll: 0,
        }
    }
}

impl History {
    pub fn commit(&self) -> Option<&Commit> {
        self.log.entries.get(self.selected)?.commit.as_ref()
    }

    /// The lines of the log that are commits.
    fn commits(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        self.log
            .entries
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.commit.is_some())
            .map(|(at, _)| at)
    }

    /// Replace the log, keeping the cursor on the same commit.
    pub fn update(&mut self, log: Log) {
        let previous = self.commit().map(|commit| commit.hash.clone());
        let fallback = self.selected;
        self.log = log;
        let same = previous.and_then(|hash| {
            self.commits().find(|at| {
                self.log.entries[*at]
                    .commit
                    .as_ref()
                    .is_some_and(|commit| commit.hash == hash)
            })
        });
        self.selected = same
            .or_else(|| self.commits().find(|at| *at >= fallback))
            .or_else(|| self.commits().next_back())
            .unwrap_or(0);
    }

    /// Move `steps` commits down, or up when `down` is false.
    fn step(&mut self, down: bool, steps: usize) {
        let next = if down {
            self.commits()
                .filter(|at| *at > self.selected)
                .take(steps)
                .last()
        } else {
            self.commits()
                .rev()
                .filter(|at| *at < self.selected)
                .take(steps)
                .last()
        };
        self.selected = next.unwrap_or(self.selected);
        let left = self.commits().filter(|at| *at > self.selected).count();
        if down && self.log.more && left < NEAR_END && self.log_is_full() {
            self.limit += PAGE;
        }
    }

    /// Everything asked for has arrived, so a larger page is worth asking.
    fn log_is_full(&self) -> bool {
        self.commits().count() >= self.limit
    }

    fn scroll_to(&mut self, line: usize) {
        self.scroll = line.min(self.detail.lines.len().saturating_sub(1));
    }

    /// Ask a different question, from the top.
    pub fn search(&mut self, query: String) {
        self.query = query;
        self.selected = 0;
        self.limit = PAGE;
        self.log = Log::default();
    }
}

impl Model {
    /// The keys of the history view.
    pub(super) fn history_key(&mut self, key: &Key) -> Option<Effect> {
        let reading = self.focus == Focus::Diff;
        let page = self.page.max(1);
        let history = &mut self.history;
        match key {
            Key::Escape | Key::Left | Key::BackTab | Key::Char('h') if reading => {
                self.focus = Focus::List;
            }
            Key::Tab if reading => self.focus = Focus::List,
            Key::Escape if !history.query.is_empty() => history.search(String::new()),
            Key::Enter | Key::Tab | Key::Right | Key::Char('l')
                if !reading && history.commit().is_some() =>
            {
                self.focus = Focus::Diff;
            }
            Key::Char('j') | Key::Down if reading => {
                history.scroll_to(history.scroll + 1);
            }
            Key::Char('k') | Key::Up if reading => {
                history.scroll_to(history.scroll.saturating_sub(1));
            }
            Key::Char('g') | Key::Home if reading => history.scroll_to(0),
            Key::Char('G') | Key::End if reading => history.scroll_to(usize::MAX),
            Key::Char('j') | Key::Down => history.step(true, 1),
            Key::Char('k') | Key::Up => history.step(false, 1),
            Key::Char('g') | Key::Home => history.step(false, usize::MAX),
            Key::Char('G') | Key::End => history.step(true, usize::MAX),
            Key::PageDown | Key::Control('d') if reading => {
                history.scroll_to(history.scroll + page);
            }
            Key::PageUp | Key::Control('u') if reading => {
                history.scroll_to(history.scroll.saturating_sub(page));
            }
            Key::PageDown | Key::Control('d') => history.step(true, page),
            Key::PageUp | Key::Control('u') => history.step(false, page),
            Key::Char('/') => {
                self.mode = Mode::Search {
                    area: TextArea::new(history.query.clone()),
                };
            }
            Key::Char('a') => {
                history.every = !history.every;
                history.limit = PAGE;
                let which = if history.every {
                    "Every branch."
                } else {
                    "This branch."
                };
                self.say(which);
            }
            Key::Char('t') => self.ask_revert(),
            Key::Char('y') => self.ask_copy(),
            Key::Char('b') => return self.ask_blame(),
            Key::Char('i') => {
                return history
                    .commit()
                    .map(|commit| Effect::BeginTidy(commit.hash.clone()));
            }
            Key::Char('n') => {
                if let Some(commit) = history.commit() {
                    self.mode = Mode::Name {
                        area: TextArea::default(),
                        start: Some(commit.hash.clone()),
                    };
                }
            }
            _ => {}
        }
        None
    }

    fn ask_copy(&mut self) {
        let Some(commit) = self.history.commit().cloned() else {
            return;
        };
        let Some(current) = self.status.branch.clone() else {
            self.say("Switch to a branch first.");
            return;
        };
        if commit.merge {
            self.say("A merge is not copied; merge its branch instead.");
            return;
        }
        let question = format!("Copy {} {} onto {current}?", commit.short, commit.title);
        let detail = vec![
            "Its change becomes a new commit here.".to_owned(),
            "z takes it back while it is not pushed.".to_owned(),
        ];
        self.ask(question, detail, Effect::CherryPick(Box::new(commit)));
    }

    fn ask_revert(&mut self) {
        let Some(commit) = self.history.commit().cloned() else {
            return;
        };
        let question = format!("Revert {} {}?", commit.short, commit.title);
        let mut detail = vec!["A new commit takes its changes back.".to_owned()];
        if commit.merge {
            detail.push("It is a merge: what it brought in is taken back.".to_owned());
        }
        self.ask(question, detail, Effect::Revert(Box::new(commit)));
    }

    /// The keys of the search box.
    pub(super) fn search_key(&mut self, key: Key) {
        let Mode::Search { area } = &mut self.mode else {
            return;
        };
        match key {
            Key::Escape | Key::Control('c') => self.mode = Mode::Browse,
            Key::Enter => {
                let query = area.text.trim().to_owned();
                self.mode = Mode::Browse;
                self.history.search(query);
            }
            Key::Paste(text) => area.insert(&text.replace(['\r', '\n'], " ")),
            other => area.key(&other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::parse_log;
    use crate::screen::model::View;

    fn log(commits: usize) -> Log {
        let mut output = String::new();
        for number in 0..commits {
            output.push_str(&format!(
                "* \0h{number}\0h{number}\x001\0\0Dana\0\0Commit {number}\n"
            ));
            output.push_str("|\\\n");
        }
        parse_log(output.as_bytes(), commits)
    }

    fn model(commits: usize) -> Model {
        let mut model = Model::new("repo".to_owned());
        model.key(Key::Char('2'));
        assert_eq!(model.view, View::History);
        model.history.update(log(commits));
        model
    }

    fn title(model: &Model) -> &str {
        model.history.commit().map_or("", |commit| &commit.title)
    }

    #[test]
    fn the_cursor_stops_only_on_commits() {
        let mut model = model(3);
        assert_eq!(title(&model), "Commit 0");
        model.key(Key::Char('j'));
        assert_eq!(title(&model), "Commit 1");
        model.key(Key::Char('G'));
        model.key(Key::Char('j'));
        assert_eq!(title(&model), "Commit 2");
        model.key(Key::Char('g'));
        model.key(Key::Char('k'));
        assert_eq!(title(&model), "Commit 0");
    }

    #[test]
    fn the_search_box_takes_words_and_escape_clears_the_search() {
        let mut model = model(2);
        model.key(Key::Char('/'));
        for key in [Key::Char('q'), Key::Paste("1\n2".to_owned()), Key::Enter] {
            assert_eq!(model.key(key), None);
        }
        assert_eq!(model.history.query, "q1 2");
        assert_eq!(model.mode, Mode::Browse);
        model.key(Key::Escape);
        assert_eq!(model.history.query, "");
        model.key(Key::Char('/'));
        model.key(Key::Char('x'));
        model.key(Key::Escape);
        assert_eq!(model.history.query, "");
    }

    #[test]
    fn a_revert_is_asked_first_and_changes_keys_do_nothing_here() {
        let mut model = model(2);
        for key in [Key::Char(' '), Key::Char('d'), Key::Char('c')] {
            assert_eq!(model.key(key), None);
            assert_eq!(model.mode, Mode::Browse);
        }
        model.key(Key::Char('t'));
        assert!(matches!(&model.mode, Mode::Confirm { question, .. }
            if question == "Revert h0 Commit 0?"));
        assert!(matches!(model.key(Key::Char('y')), Some(Effect::Revert(_))));
        model.key(Key::Char('1'));
        assert_eq!(model.view, View::Changes);
    }
}
