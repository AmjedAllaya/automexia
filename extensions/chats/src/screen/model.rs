//! What the screen shows and what each key does to it. Nothing here reads or
//! writes; keys return an [`Effect`] for the caller to carry out.

use automexia_git_screen::screen::keys::Key;

use crate::model::Chat;
use crate::screen::layout::Layout;
use crate::store::Summary;

/// Most characters of a search.
const MAX_SEARCH: usize = 200;

#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Quit,
    /// Read this chat and show it.
    Open(String),
    /// List the chats holding these words.
    Search(String),
    Mark {
        message: usize,
        marked: bool,
    },
    /// Write the marked messages, or the whole chat, to a file.
    Export,
    Remove(String),
}

#[derive(Debug)]
pub struct Notice {
    pub text: String,
    pub error: bool,
}

/// The chat being read.
#[derive(Debug)]
pub struct Open {
    pub chat: Chat,
    /// The chat as lines, for the width it was last drawn at.
    pub layout: Layout,
    /// The first line shown.
    pub scroll: usize,
    /// The chosen message, which keys act on.
    pub current: usize,
}

impl Open {
    pub fn new(chat: Chat) -> Self {
        Self {
            chat,
            layout: Layout::default(),
            scroll: 0,
            current: 0,
        }
    }

    /// The rows of message number `message`.
    fn rows_of(&self, message: usize) -> (usize, usize) {
        let starts = &self.layout.starts;
        let start = starts.get(message).copied().unwrap_or(0);
        // The row before the next message is the gap between the two.
        let end = starts
            .get(message + 1)
            .map_or(self.layout.rows.len(), |next| next.saturating_sub(1));
        (start, end)
    }

    pub fn visible(&self, page: usize) -> bool {
        let (start, end) = self.rows_of(self.current);
        end > self.scroll && start < self.scroll + page
    }

    /// Choose a message and scroll no further than shows it: whole when it
    /// fits the pane, and from its first line when it does not.
    pub fn select(&mut self, message: usize, page: usize) {
        self.current = message.min(self.layout.starts.len().saturating_sub(1));
        let (start, end) = self.rows_of(self.current);
        if start < self.scroll {
            self.scroll = start;
        } else if end > self.scroll + page {
            self.scroll = start.min(end.saturating_sub(page));
        }
    }

    /// Back to the start of a message that begins above the pane, and otherwise
    /// to the message before it.
    fn previous(&mut self, page: usize) {
        let (start, _) = self.rows_of(self.current);
        if start < self.scroll {
            self.scroll = start;
        } else {
            self.select(self.current.saturating_sub(1), page);
        }
    }

    /// Scroll by lines. The chosen message follows when it leaves the pane.
    fn scroll_by(&mut self, lines: isize, page: usize) {
        let last = self.layout.rows.len().saturating_sub(page);
        self.scroll = self.scroll.saturating_add_signed(lines).min(last);
        if !self.visible(page) {
            self.current = self
                .layout
                .starts
                .partition_point(|&start| start <= self.scroll)
                .saturating_sub(1);
        }
    }
}

#[derive(Debug, Default)]
pub struct Model {
    pub chats: Vec<Summary>,
    pub selected: usize,
    /// The first listed chat shown.
    pub top: usize,
    /// The words the list is narrowed to.
    pub filter: String,
    /// The search being written.
    pub typing: Option<String>,
    /// Whether removing the selected chat was asked and awaits `y`.
    pub confirming: bool,
    pub open: Option<Open>,
    pub notice: Option<Notice>,
    /// Lines of the body when last drawn, which paging moves by.
    pub page: usize,
}

impl Model {
    pub fn new(chats: Vec<Summary>) -> Self {
        Self {
            chats,
            page: 1,
            ..Self::default()
        }
    }

    pub fn list(&mut self, chats: Vec<Summary>) {
        self.chats = chats;
        self.selected = self.selected.min(self.chats.len().saturating_sub(1));
    }

    pub fn tell(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            text: text.into(),
            error: false,
        });
    }

    pub fn warn(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            text: text.into(),
            error: true,
        });
    }

    fn chosen(&self) -> Option<&Summary> {
        self.chats.get(self.selected)
    }

    pub fn key(&mut self, key: Key) -> Option<Effect> {
        self.notice = None;
        if key == Key::Control('c') {
            return Some(Effect::Quit);
        }
        if self.typing.is_some() {
            return self.search_key(key);
        }
        if std::mem::take(&mut self.confirming) {
            return match (key, self.chosen()) {
                (Key::Char('y'), Some(chat)) => Some(Effect::Remove(chat.id.clone())),
                _ => {
                    self.tell("Kept.");
                    None
                }
            };
        }
        if self.open.is_some() {
            self.chat_key(key)
        } else {
            self.list_key(key)
        }
    }

    fn search_key(&mut self, key: Key) -> Option<Effect> {
        let written = self.typing.as_mut()?;
        match key {
            Key::Char(character) => written.push(character),
            Key::Paste(text) => written.push_str(&text.replace('\n', " ")),
            Key::Backspace => {
                written.pop();
            }
            Key::Escape => self.typing = None,
            Key::Enter => {
                self.filter = self.typing.take().unwrap_or_default();
                self.selected = 0;
                return Some(Effect::Search(self.filter.clone()));
            }
            _ => {}
        }
        if let Some(written) = &mut self.typing {
            if let Some((end, _)) = written.char_indices().nth(MAX_SEARCH) {
                written.truncate(end);
            }
        }
        None
    }

    fn list_key(&mut self, key: Key) -> Option<Effect> {
        let last = self.chats.len().saturating_sub(1);
        let page = self.page.max(1);
        match key {
            Key::Up | Key::Char('k') => self.selected = self.selected.saturating_sub(1),
            Key::Down | Key::Char('j') => {
                self.selected = (self.selected + 1).min(last);
            }
            Key::PageUp => self.selected = self.selected.saturating_sub(page),
            Key::PageDown => self.selected = (self.selected + page).min(last),
            Key::Home | Key::Char('g') => self.selected = 0,
            Key::End | Key::Char('G') => self.selected = last,
            Key::Enter | Key::Right | Key::Char('l') => {
                return self.chosen().map(|chat| Effect::Open(chat.id.clone()));
            }
            Key::Char('/') => self.typing = Some(self.filter.clone()),
            Key::Escape if !self.filter.is_empty() => {
                self.filter.clear();
                self.selected = 0;
                return Some(Effect::Search(String::new()));
            }
            Key::Char('d') => self.confirming = self.chosen().is_some(),
            Key::Char('q') => return Some(Effect::Quit),
            _ => {}
        }
        None
    }

    fn chat_key(&mut self, key: Key) -> Option<Effect> {
        let page = self.page.max(1);
        let step = isize::try_from(page.saturating_sub(1).max(1)).unwrap_or(1);
        let open = self.open.as_mut()?;
        match key {
            Key::Up | Key::Char('k') => open.previous(page),
            Key::Down | Key::Char('j') => open.select(open.current + 1, page),
            Key::PageUp | Key::Control('u') => open.scroll_by(-step, page),
            Key::PageDown | Key::Control('d') => open.scroll_by(step, page),
            Key::Home | Key::Char('g') => open.select(0, page),
            Key::End | Key::Char('G') => open.select(usize::MAX, page),
            Key::Char(' ') => {
                let marked = open.chat.messages.get(open.current)?.marked;
                return Some(Effect::Mark {
                    message: open.current,
                    marked: !marked,
                });
            }
            Key::Char('e') => return Some(Effect::Export),
            Key::Escape | Key::Backspace | Key::Left | Key::Char('h') => {
                self.open = None;
            }
            Key::Char('q') => return Some(Effect::Quit),
            _ => {}
        }
        None
    }
}
