//! Host bindings for the first-party Reviews extension.
//!
//! The extension lives in its own crate and knows nothing of this application.
//! This file is the whole of what the application says to it: whether its
//! switch in the extension list is on, how help text is wrapped, and the one
//! registration the extension host accepts. It offers the `review` command and
//! nothing else, so it runs only when the person types it.

pub use automexia_review::{ID, MANIFEST};

use std::path::PathBuf;

use automexia_chats::model::Speaker;
use automexia_chats::store::Store;
use automexia_review::command::{provider, HostFacts};
use automexia_review::search::{Chats, Hit, Place, MAX_HITS};
use automexia_review::suggest::Files;

use super::chats;
use crate::automexia::extension_host::Registration;
use crate::automexia::{desktop_open, private_fs, state};

/// The person's explicit choice in the extension list, or the manifest's
/// default. A machine without a configuration directory keeps the default.
pub(super) fn enabled() -> bool {
    state::explicit_choice(&MANIFEST).unwrap_or(MANIFEST.default_enabled)
}

/// Where comments drafted by AI apps wait for the person.
pub(super) fn drafts() -> Option<PathBuf> {
    Some(rio_backend::config::product::try_config_dir_path()?.join("review-drafts"))
}

/// Where copies of a change are made to try it. Each is removed afterwards.
fn trials() -> Option<PathBuf> {
    Some(rio_backend::config::product::try_config_dir_path()?.join("review-trials"))
}

pub(super) const FILES: Files = Files {
    ensure_folder: private_fs::extension_folder,
    read: private_fs::extension_read,
    write: private_fs::extension_write,
};

/// Saved chats, for the search of the review screen. It finds and reads
/// nothing while Chats is turned off.
const CHATS: Chats = Chats {
    search: search_chats,
    read: read_chat,
};

fn saved_chats() -> Option<Store> {
    if !chats::enabled() {
        return None;
    }
    Store::open(chats::folder()?, chats::FILES).ok()
}

fn search_chats(words: &[String]) -> Vec<Hit> {
    let Some(store) = saved_chats() else {
        return Vec::new();
    };
    let found = store.search(&words.join(" ")).into_iter().take(MAX_HITS);
    found
        .map(|chat| Hit {
            place: Place::Chat,
            about: format!("{} · {} messages", chat.source.name(), chat.messages),
            title: chat.title,
            key: chat.id,
        })
        .collect()
}

fn read_chat(id: &str) -> Result<Vec<String>, String> {
    let store = saved_chats().ok_or("Chats are turned off.")?;
    let chat = store.load(id)?;
    let mut lines = Vec::new();
    for message in chat.messages {
        let who = match message.speaker {
            Speaker::You => "You:",
            Speaker::Assistant => "Assistant:",
        };
        lines.push(who.to_owned());
        lines.extend(message.text.lines().map(str::to_owned));
        lines.push(String::new());
    }
    Ok(lines)
}

/// The extension's offer to the extension host.
pub fn registration() -> Registration {
    Registration {
        extension_id: ID,
        environment: None,
        command: Some(provider(HostFacts {
            enabled,
            present_help: crate::cli::present_help,
            open_address: desktop_open::open,
            drafts,
            trials,
            files: FILES,
            chats: CHATS,
        })),
        decisions: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automexia::extension_host::ExtensionHost;

    #[test]
    fn it_offers_the_review_command_and_is_off_until_turned_on() {
        let host = ExtensionHost::new(vec![registration()]).expect("a registry");
        let names: Vec<_> = host.commands().map(|surface| surface.name).collect();
        assert_eq!(names, ["review"]);
        assert_eq!(host.assigned_variable_names().count(), 0);
        assert!(!std::hint::black_box(MANIFEST).default_enabled);
    }
}
