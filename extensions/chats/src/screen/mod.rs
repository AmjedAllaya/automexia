//! The keyboard screen: the list of saved chats and one chat being read.

pub mod layout;
pub mod model;
pub mod view;

#[cfg(test)]
mod tests;

use std::io;
use std::path::PathBuf;

use automexia_git_screen::screen::keys::Parser;
use automexia_git_screen::screen::terminal::Terminal;

use crate::export::{file_stem, markdown, write_new};
use crate::store::Store;
use model::{Effect, Model, Open};

/// How long to wait for keys before looking at the pane's size again.
const WAIT_MILLISECONDS: u32 = 100;

/// The model and what carries out its effects.
pub struct Session<'a> {
    pub model: Model,
    store: &'a mut Store,
    /// Where exported files go.
    folder: PathBuf,
}

impl<'a> Session<'a> {
    pub fn new(store: &'a mut Store, folder: PathBuf) -> Self {
        Self {
            model: Model::new(store.list()),
            store,
            folder,
        }
    }

    /// Carry out `effect`. Returns false when the screen should close.
    pub fn perform(&mut self, effect: Effect) -> bool {
        let done = match effect {
            Effect::Quit => return false,
            Effect::Open(id) => self.store.load(&id).map(|chat| {
                self.model.open = Some(Open::new(chat));
            }),
            Effect::Search(words) => {
                self.model.list(self.store.search(&words));
                Ok(())
            }
            Effect::Mark { message, marked } => self.mark(message, marked),
            Effect::Export => self.export(),
            Effect::Remove(id) => self.remove(&id),
        };
        // The list shows the marks and chats as they are now.
        let done = done.and_then(|()| self.store.flush());
        if let Err(message) = done {
            self.model.warn(message);
        }
        true
    }

    fn refresh(&mut self) {
        self.model.list(self.store.search(&self.model.filter));
    }

    fn mark(&mut self, message: usize, marked: bool) -> Result<(), String> {
        let Some(open) = &mut self.model.open else {
            return Ok(());
        };
        open.chat = self.store.mark(&open.chat.id(), message, marked)?;
        self.refresh();
        Ok(())
    }

    /// The marked messages, or the whole chat when none is marked, as a file in
    /// the folder the screen was opened from.
    fn export(&mut self) -> Result<(), String> {
        let Some(open) = &self.model.open else {
            return Ok(());
        };
        let marked = open.chat.marked();
        let text = markdown(&open.chat, marked > 0);
        let path = write_new(&self.folder, &file_stem(&open.chat.title), &text)?;
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let what = match marked {
            0 => "the whole chat".to_owned(),
            1 => "1 marked message".to_owned(),
            count => format!("{count} marked messages"),
        };
        self.model.tell(format!("Wrote {what} to {name}"));
        Ok(())
    }

    fn remove(&mut self, id: &str) -> Result<(), String> {
        self.store.remove(id)?;
        self.refresh();
        self.model.tell("Removed.");
        Ok(())
    }
}

/// Show the saved chats until the person leaves.
pub fn run(store: &mut Store) -> io::Result<()> {
    let folder = std::env::current_dir()?;
    let mut session = Session::new(store, folder);
    let mut terminal = Terminal::enter()?;
    let mut parser = Parser::default();
    let mut size = (0, 0);
    let mut draw = true;
    loop {
        let current = terminal.size();
        draw |= current != size;
        size = current;
        if draw {
            let frame = view::render(&mut session.model, size.0, size.1);
            terminal.draw(&frame)?;
            draw = false;
        }
        let bytes = terminal.read(WAIT_MILLISECONDS)?;
        let keys = if bytes.is_empty() {
            parser.flush().into_iter().collect()
        } else {
            parser.feed(&bytes)
        };
        for key in keys {
            draw = true;
            let Some(effect) = session.model.key(key) else {
                continue;
            };
            if !session.perform(effect) {
                return Ok(());
            }
        }
    }
}
