//! Host bindings for the first-party Chats extension.
//!
//! The extension lives in its own crate and knows nothing of this application.
//! This file is the whole of what the application says to it: whether its
//! switch in the extension list is on, how help text is wrapped, where saved
//! chats live, how private files are handled, and the one registration the
//! extension host accepts. It offers the `chat` command and nothing else, so it
//! runs only when the person types it.

pub use automexia_chats::{ID, MANIFEST};

use std::path::{Path, PathBuf};

use automexia_chats::command::{provider, HostFacts};
use automexia_chats::store::Files;

use crate::automexia::extension_host::Registration;
use crate::automexia::{private_fs, state};

/// The person's explicit choice in the extension list, or the manifest's
/// default. A machine without a configuration directory keeps the default.
fn enabled() -> bool {
    state::explicit_choice(&MANIFEST).unwrap_or(MANIFEST.default_enabled)
}

/// Saved chats live beside the rest of Automexia's files.
fn folder() -> Option<PathBuf> {
    Some(rio_backend::config::product::try_config_dir_path()?.join("chats"))
}

fn ensure_folder(folder: &Path) -> Result<(), String> {
    let failed = || format!("{} cannot be made private", folder.display());
    if let Some(parent) = folder.parent() {
        std::fs::create_dir_all(parent).map_err(|_| failed())?;
    }
    private_fs::ensure_private_child_directory(folder).map_err(|_| failed())
}

fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    private_fs::read_bounded_regular(path, limit)
        .ok()
        .flatten()
        .ok_or_else(|| format!("{} cannot be read", path.display()))
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let failed = || format!("{} cannot be written", path.display());
    let parent = path.parent().ok_or_else(failed)?;
    private_fs::atomic_write_private(parent, path, bytes, usize::MAX, ".chat-")
        .map_err(|_| failed())
}

const FILES: Files = Files {
    ensure_folder,
    read,
    write,
};

/// The extension's offer to the extension host.
pub fn registration() -> Registration {
    Registration {
        extension_id: ID,
        environment: None,
        command: Some(provider(HostFacts {
            enabled,
            present_help: crate::cli::present_help,
            folder,
            files: FILES,
        })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automexia::extension_host::ExtensionHost;

    #[test]
    fn it_offers_the_chat_command_and_no_pane_variables() {
        let host = ExtensionHost::new(vec![registration()]).expect("a registry");
        let names: Vec<_> = host.commands().map(|surface| surface.name).collect();
        assert_eq!(names, ["chat"]);
        assert_eq!(host.assigned_variable_names().count(), 0);
    }

    #[test]
    fn saved_files_are_private_and_read_back() {
        let home = tempfile::tempdir().expect("a folder");
        let chats = home.path().join("deeper").join("chats");
        ensure_folder(&chats).expect("made");
        let file = chats.join("a.json");
        write(&file, b"[]").expect("written");
        assert_eq!(read(&file, 16).expect("read"), b"[]");
        assert!(read(&file, 1).is_err(), "the limit holds");
        assert!(read(&chats.join("missing.json"), 16).is_err());
        private_fs::inspect_private_file(&file).expect("private");
    }
}
