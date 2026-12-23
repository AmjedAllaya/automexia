//! What the screen shows and what each key does. No key here changes anything
//! on GitHub.

use std::collections::BTreeMap;

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::text::printable;

use crate::inbox::{Inbox, Item};
use crate::pull::PullRequest;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Inbox,
    /// What a pull request is for and how it fares.
    Brief,
    /// Its changes, one file at a time.
    Reading,
    Help,
}

/// The longest search that can be typed.
const LONGEST_QUERY: usize = 256;

/// Something that has to be asked of GitHub, or leaving.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Quit,
    Reload,
    /// Search, or open the pull request the words name.
    Search {
        query: String,
    },
    Open {
        account: usize,
        repository: String,
        number: u64,
    },
    Browse {
        account: usize,
        repository: String,
        number: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    Info(String),
    Error(String),
}

pub struct Model {
    pub inbox: Inbox,
    pub selected: usize,
    pub pull: Option<PullRequest>,
    /// The account the pull request was read with.
    pub account: usize,
    /// The search being typed.
    pub typing: Option<String>,
    /// What was searched for, while the results are listed.
    pub query: Option<String>,
    /// The inbox and the place in it, while results are listed over it.
    behind: Option<(Inbox, usize)>,
    pub mode: Mode,
    /// Where the list of keys goes back to.
    before_help: Mode,
    pub brief_scroll: usize,
    /// The file being read.
    pub file: usize,
    /// The line of it the cursor is on, and the first one shown.
    pub line: usize,
    pub scroll: usize,
    /// How many lines the file being read takes, set when it is drawn.
    pub lines: usize,
    /// Lines a page moves, set when the screen is drawn.
    pub page: usize,
    /// The files marked as viewed, with the change each had then, so that one
    /// that changes is no longer marked.
    viewed: BTreeMap<(String, u64, String), Option<String>>,
    pub notice: Option<Notice>,
}

impl Default for Model {
    fn default() -> Self {
        Self {
            inbox: Inbox::default(),
            selected: 0,
            pull: None,
            account: 0,
            typing: None,
            query: None,
            behind: None,
            mode: Mode::Inbox,
            before_help: Mode::Inbox,
            brief_scroll: 0,
            file: 0,
            line: 0,
            scroll: 0,
            lines: 0,
            page: 10,
            viewed: BTreeMap::new(),
            notice: None,
        }
    }
}

impl Model {
    pub fn selected_item(&self) -> Option<&Item> {
        self.inbox.items.get(self.selected)
    }

    /// Put a new list in, keeping the cursor on the same pull request.
    pub fn show_inbox(&mut self, inbox: Inbox) {
        let kept = self
            .selected_item()
            .map(|item| (item.repository.clone(), item.number));
        self.selected = kept
            .and_then(|(repository, number)| {
                inbox.items.iter().position(|item| {
                    item.repository == repository && item.number == number
                })
            })
            .unwrap_or_else(|| self.selected.min(inbox.items.len().saturating_sub(1)));
        self.inbox = inbox;
    }

    /// List what a search found, over the inbox.
    pub fn show_results(&mut self, query: &str, results: Inbox) {
        if self.behind.is_none() {
            self.behind = Some((std::mem::take(&mut self.inbox), self.selected));
        }
        if self.query.as_deref() != Some(query) {
            self.selected = 0;
        }
        self.query = Some(query.to_owned());
        self.show_inbox(results);
    }

    fn leave_results(&mut self) {
        if let Some((inbox, selected)) = self.behind.take() {
            self.inbox = inbox;
            self.selected = selected;
        }
        self.query = None;
    }

    /// Show a pull request just read. Reading it again keeps the place.
    pub fn show_pull(&mut self, pull: PullRequest) {
        let again = self.pull.as_ref().is_some_and(|old| {
            old.repository == pull.repository && old.number == pull.number
        });
        // Opened from the list, it starts with what it is for.
        if !again || self.mode == Mode::Inbox {
            self.mode = Mode::Brief;
        }
        if again {
            self.file = self.file.min(pull.files.len().saturating_sub(1));
        } else {
            self.brief_scroll = 0;
            self.file = 0;
            self.line = 0;
            self.scroll = 0;
        }
        self.pull = Some(pull);
    }

    fn mark_of(&self, index: usize) -> Option<((String, u64, String), Option<String>)> {
        let pull = self.pull.as_ref()?;
        let file = pull.files.get(index)?;
        let key = (pull.repository.clone(), pull.number, file.path.clone());
        Some((key, file.patch.clone()))
    }

    pub fn is_viewed(&self, index: usize) -> bool {
        self.mark_of(index)
            .is_some_and(|(key, patch)| self.viewed.get(&key) == Some(&patch))
    }

    fn files(&self) -> usize {
        self.pull.as_ref().map_or(0, |pull| pull.files.len())
    }

    fn read_file(&mut self, index: usize) {
        self.file = index;
        self.line = 0;
        self.scroll = 0;
        self.mode = Mode::Reading;
    }

    /// The next file not yet viewed, looking past the last one to the first.
    fn next_unviewed(&self, from: usize) -> Option<usize> {
        let files = self.files();
        (0..files)
            .map(|step| (from + step) % files.max(1))
            .find(|index| !self.is_viewed(*index))
    }

    fn open(&self) -> Option<Effect> {
        let item = self.selected_item()?;
        Some(Effect::Open {
            account: item.account,
            repository: item.repository.clone(),
            number: item.number,
        })
    }

    /// The pull request on screen, or the one selected in the list.
    fn shown(&self) -> Option<(usize, String, u64)> {
        match (self.mode, &self.pull) {
            (Mode::Brief | Mode::Reading, Some(pull)) => {
                Some((self.account, pull.repository.clone(), pull.number))
            }
            _ => self
                .selected_item()
                .map(|item| (item.account, item.repository.clone(), item.number)),
        }
    }

    /// The keys of the search line, where letters are only letters.
    fn typing_key(&mut self, key: &Key) -> Option<Effect> {
        let typed = self.typing.as_mut()?;
        let room = LONGEST_QUERY.saturating_sub(typed.chars().count());
        match key {
            Key::Char(character) if !character.is_control() && room > 0 => {
                typed.push(*character);
            }
            Key::Paste(text) => {
                let first = text.lines().next().unwrap_or_default();
                typed.extend(printable(first.as_bytes()).chars().take(room));
            }
            Key::Backspace => {
                typed.pop();
            }
            Key::Control('u') => typed.clear(),
            Key::Control('c') => return Some(Effect::Quit),
            Key::Escape => self.typing = None,
            Key::Enter => {
                let query = typed.trim().to_owned();
                self.typing = None;
                return (!query.is_empty()).then_some(Effect::Search { query });
            }
            _ => {}
        }
        None
    }

    pub fn key(&mut self, key: &Key) -> Option<Effect> {
        if self.mode == Mode::Help {
            if matches!(key, Key::Escape | Key::Enter | Key::Char('?' | 'q')) {
                self.mode = self.before_help;
            }
            return None;
        }
        self.notice = None;
        if self.typing.is_some() {
            return self.typing_key(key);
        }
        match key {
            Key::Char('q') | Key::Control('c') => return Some(Effect::Quit),
            Key::Char('?') => {
                self.before_help = self.mode;
                self.mode = Mode::Help;
            }
            Key::Char('o') => {
                return self.shown().map(|(account, repository, number)| {
                    Effect::Browse {
                        account,
                        repository,
                        number,
                    }
                });
            }
            Key::Char('R') => {
                return Some(match (self.shown(), &self.query) {
                    (Some((account, repository, number)), _)
                        if self.mode != Mode::Inbox =>
                    {
                        Effect::Open {
                            account,
                            repository,
                            number,
                        }
                    }
                    (_, Some(query)) => Effect::Search {
                        query: query.clone(),
                    },
                    _ => Effect::Reload,
                });
            }
            _ => match self.mode {
                Mode::Inbox => return self.inbox_key(key),
                Mode::Brief => self.brief_key(key),
                Mode::Reading => self.reading_key(key),
                Mode::Help => {}
            },
        }
        None
    }

    fn inbox_key(&mut self, key: &Key) -> Option<Effect> {
        let last = self.inbox.items.len().saturating_sub(1);
        match key {
            Key::Char('j') | Key::Down => self.selected = (self.selected + 1).min(last),
            Key::Char('k') | Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Char('g') | Key::Home => self.selected = 0,
            Key::Char('G') | Key::End => self.selected = last,
            Key::Enter | Key::Right | Key::Char('l') => return self.open(),
            Key::Char('/') => self.typing = Some(String::new()),
            Key::Escape => self.leave_results(),
            _ => {}
        }
        None
    }

    fn brief_key(&mut self, key: &Key) {
        match key {
            Key::Char('j') | Key::Down => self.brief_scroll += 1,
            Key::Char('k') | Key::Up => {
                self.brief_scroll = self.brief_scroll.saturating_sub(1);
            }
            Key::PageDown | Key::Control('d') => self.brief_scroll += self.page,
            Key::PageUp | Key::Control('u') => {
                self.brief_scroll = self.brief_scroll.saturating_sub(self.page);
            }
            Key::Enter | Key::Right | Key::Char('l') => {
                if self.files() == 0 {
                    self.notice = Some(Notice::Info("No files changed.".to_owned()));
                } else {
                    self.read_file(self.next_unviewed(0).unwrap_or(0));
                }
            }
            Key::Escape | Key::Left | Key::Char('h') => self.mode = Mode::Inbox,
            _ => {}
        }
    }

    fn reading_key(&mut self, key: &Key) {
        let last = self.lines.saturating_sub(1);
        match key {
            Key::Char('j') | Key::Down => self.line = (self.line + 1).min(last),
            Key::Char('k') | Key::Up => self.line = self.line.saturating_sub(1),
            Key::Char('g') | Key::Home => self.line = 0,
            Key::Char('G') | Key::End => self.line = last,
            Key::PageDown | Key::Control('d') => {
                self.line = (self.line + self.page).min(last);
            }
            Key::PageUp | Key::Control('u') => {
                self.line = self.line.saturating_sub(self.page);
            }
            Key::Char(']') if self.file + 1 < self.files() => {
                self.read_file(self.file + 1);
            }
            Key::Char('[') if self.file > 0 => self.read_file(self.file - 1),
            Key::Char(' ') => self.view_file(),
            Key::Escape | Key::Left | Key::Char('h') => self.mode = Mode::Brief,
            _ => {}
        }
    }

    /// Mark the file viewed, or unmark it, and go on to the next unread one.
    fn view_file(&mut self) {
        let Some((key, patch)) = self.mark_of(self.file) else {
            return;
        };
        if self.viewed.remove(&key).as_ref() == Some(&patch) {
            return;
        }
        self.viewed.insert(key, patch);
        match self.next_unviewed(self.file) {
            Some(next) => self.read_file(next),
            None => {
                self.mode = Mode::Brief;
                self.notice =
                    Some(Notice::Info("You have viewed every file.".to_owned()));
            }
        }
    }
}
