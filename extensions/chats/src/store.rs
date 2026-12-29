//! The chats kept on this computer: one private file for each, and an index so
//! that listing them does not read them all.
//!
//! The index is only a cache. A chat file it does not know is read and added,
//! and an entry without a file is dropped, so the two cannot stay apart.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Chat, Source};

const INDEX: &str = "index.json";
const MAX_INDEX_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CHAT_BYTES: u64 = 256 * 1024 * 1024;

/// How private files are made, read and replaced. The application supplies
/// these, so every feature protects its files the same way.
#[derive(Clone, Copy, Debug)]
pub struct Files {
    /// Make a folder, with its parents, that only this user can read.
    pub ensure_folder: fn(&Path) -> Result<(), String>,
    /// Read a file of at most this many bytes.
    pub read: fn(&Path, u64) -> Result<Vec<u8>, String>,
    /// Replace a private file in one step.
    pub write: fn(&Path, &[u8]) -> Result<(), String>,
}

/// What the list shows of a chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub id: String,
    pub source: Source,
    pub title: String,
    pub updated: Option<i64>,
    pub saved: i64,
    pub messages: usize,
    pub marked: usize,
}

impl Summary {
    fn of(chat: &Chat) -> Self {
        Self {
            id: chat.id(),
            source: chat.source,
            title: chat.title.clone(),
            updated: chat.updated,
            saved: chat.saved,
            messages: chat.messages.len(),
            marked: chat.marked(),
        }
    }
}

/// What saving a chat changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Saved {
    New,
    Updated,
    /// The copy already held is the same or newer.
    Unchanged,
}

#[derive(Debug)]
pub struct Store {
    folder: PathBuf,
    files: Files,
    index: BTreeMap<String, Summary>,
    changed: bool,
}

/// Whether `id` can only name a chat file of this store.
fn is_id(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

impl Store {
    pub fn open(folder: PathBuf, files: Files) -> Result<Self, String> {
        (files.ensure_folder)(&folder)?;
        let mut store = Self {
            folder,
            files,
            index: BTreeMap::new(),
            changed: false,
        };
        store.load_index()?;
        Ok(store)
    }

    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if !is_id(id) {
            return Err(format!("`{id}` is not the name of a saved chat"));
        }
        Ok(self.folder.join(format!("{id}.json")))
    }

    fn load_index(&mut self) -> Result<(), String> {
        let held: BTreeSet<String> = fs::read_dir(&self.folder)
            .map_err(|error| format!("saved chats cannot be listed: {error}"))?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let id = name.strip_suffix(".json")?;
                is_id(id).then(|| id.to_owned())
            })
            .collect();
        let path = self.folder.join(INDEX);
        let known: Vec<Summary> = (self.files.read)(&path, MAX_INDEX_BYTES)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        let listed = known.len();
        self.index = known
            .into_iter()
            .filter(|summary| held.contains(&summary.id))
            .map(|summary| (summary.id.clone(), summary))
            .collect();
        self.changed = self.index.len() != listed;
        for id in held {
            if !self.index.contains_key(&id) {
                if let Ok(chat) = self.load(&id) {
                    self.index.insert(id, Summary::of(&chat));
                    self.changed = true;
                }
            }
        }
        Ok(())
    }

    /// Every chat, the most recently changed first.
    pub fn list(&self) -> Vec<Summary> {
        let mut chats: Vec<Summary> = self.index.values().cloned().collect();
        chats.sort_by(|a, b| {
            (b.updated, b.saved)
                .cmp(&(a.updated, a.saved))
                .then_with(|| a.title.cmp(&b.title))
        });
        chats
    }

    pub fn load(&self, id: &str) -> Result<Chat, String> {
        let bytes = (self.files.read)(&self.path(id)?, MAX_CHAT_BYTES)?;
        serde_json::from_slice(&bytes)
            .map_err(|error| format!("chat {id} is damaged: {error}"))
    }

    fn write(&mut self, chat: &Chat) -> Result<(), String> {
        let id = chat.id();
        let bytes = serde_json::to_vec(chat).map_err(|error| error.to_string())?;
        (self.files.write)(&self.path(&id)?, &bytes)?;
        self.index.insert(id, Summary::of(chat));
        self.changed = true;
        Ok(())
    }

    /// Keep `chat`, saved at `now`. Marks made on the copy already held stay.
    pub fn save(&mut self, mut chat: Chat, now: i64) -> Result<Saved, String> {
        let id = chat.id();
        chat.saved = now;
        let held = match self.index.contains_key(&id) {
            true => self.load(&id).ok(),
            false => None,
        };
        let outcome = match held {
            None => Saved::New,
            // An older export must not take the place of a newer one.
            Some(held) if held.updated > chat.updated => return Ok(Saved::Unchanged),
            Some(held) => {
                carry_marks(&held, &mut chat);
                if held.messages == chat.messages && held.title == chat.title {
                    return Ok(Saved::Unchanged);
                }
                Saved::Updated
            }
        };
        self.write(&chat)?;
        Ok(outcome)
    }

    /// Mark or unmark message number `message`, counted from zero.
    pub fn mark(
        &mut self,
        id: &str,
        message: usize,
        marked: bool,
    ) -> Result<Chat, String> {
        let mut chat = self.load(id)?;
        let Some(found) = chat.messages.get_mut(message) else {
            return Err("that message is no longer in the chat".to_owned());
        };
        found.marked = marked;
        self.write(&chat)?;
        Ok(chat)
    }

    pub fn remove(&mut self, id: &str) -> Result<(), String> {
        fs::remove_file(self.path(id)?)
            .map_err(|error| format!("chat {id} cannot be removed: {error}"))?;
        self.index.remove(id);
        self.changed = true;
        Ok(())
    }

    /// The one chat whose name starts with `start`.
    pub fn find(&self, start: &str) -> Result<String, String> {
        let start = start.to_ascii_lowercase();
        let mut found = self.index.keys().filter(|id| id.starts_with(&start));
        match (found.next(), found.next()) {
            (Some(id), None) if !start.is_empty() => Ok(id.clone()),
            (Some(_), _) => Err(format!("more than one chat starts with `{start}`")),
            (None, _) => Err(format!("no saved chat starts with `{start}`")),
        }
    }

    /// Chats holding every word of `query`, in their title or their messages.
    pub fn search(&self, query: &str) -> Vec<Summary> {
        let words: Vec<String> =
            query.split_whitespace().map(str::to_lowercase).collect();
        let mut chats = self.list();
        if !words.is_empty() {
            chats.retain(|summary| {
                self.load(&summary.id)
                    .is_ok_and(|chat| chat.matches(&words))
            });
        }
        chats
    }

    /// Write the index, when anything changed since it was read.
    pub fn flush(&mut self) -> Result<(), String> {
        if self.changed {
            let summaries: Vec<&Summary> = self.index.values().collect();
            let bytes =
                serde_json::to_vec(&summaries).map_err(|error| error.to_string())?;
            (self.files.write)(&self.folder.join(INDEX), &bytes)?;
            self.changed = false;
        }
        Ok(())
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        // A lost index is rebuilt from the chat files.
        let _ = self.flush();
    }
}

/// Mark in `new` what was marked in `held`. A marked message the newer export
/// no longer has is kept at the end, so a mark never loses what it points at.
fn carry_marks(held: &Chat, new: &mut Chat) {
    for marked in held.messages.iter().filter(|message| message.marked) {
        let same = new.messages.iter_mut().find(|message| {
            !message.marked
                && message.speaker == marked.speaker
                && message.text == marked.text
        });
        match same {
            Some(message) => message.marked = true,
            None => new.messages.push(marked.clone()),
        }
    }
}
