//! Host bindings for the first-party Chats extension.
//!
//! The extension lives in its own crate and knows nothing of this application.
//! This file is the whole of what the application says to it: whether its
//! switch in the extension list is on, how help text is wrapped, where saved
//! chats live, how private files are handled, and the one registration the
//! extension host accepts. It offers the `chat` command and nothing else, so it
//! runs only when the person types it.

pub use automexia_chats::{ID, MANIFEST};

use std::path::PathBuf;

use automexia_chats::command::{provider, HostFacts};
use automexia_chats::store::Files;

use crate::automexia::extension_host::Registration;
use crate::automexia::{private_fs, state};

/// The person's explicit choice in the extension list, or the manifest's
/// default. A machine without a configuration directory keeps the default.
pub(super) fn enabled() -> bool {
    state::explicit_choice(&MANIFEST).unwrap_or(MANIFEST.default_enabled)
}

/// Saved chats live beside the rest of Automexia's files.
pub(super) fn folder() -> Option<PathBuf> {
    Some(rio_backend::config::product::try_config_dir_path()?.join("chats"))
}

pub(super) const FILES: Files = Files {
    ensure_folder: private_fs::extension_folder,
    read: private_fs::extension_read,
    write: private_fs::extension_write,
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
        decisions: None,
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
}
