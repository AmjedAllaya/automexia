//! Host bindings for the first-party Git screen extension.
//!
//! The extension lives in its own crate and knows nothing of this application.
//! This file is the whole of what the application says to it: whether its
//! switch in the extension list is on, how help text is wrapped, which editor
//! preference opens a file, and the one registration the extension host
//! accepts. It offers the `git` command and nothing else, so it runs only when
//! the person types it.

pub use automexia_git_screen::{ID, MANIFEST};

use std::path::{Path, PathBuf};

use automexia_git_screen::command::{provider, HostFacts};
use rio_backend::config::product;

use crate::automexia::extension_host::Registration;
use crate::automexia::{editor, state};

/// The person's explicit choice in the extension list, or the manifest's
/// default. A machine without a configuration directory keeps the default.
fn enabled() -> bool {
    state::explicit_choice(&MANIFEST).unwrap_or(MANIFEST.default_enabled)
}

/// Open a file the way `automexia edit` does.
fn open_file(path: &Path, line: u32) -> Result<(), String> {
    let file = path
        .to_str()
        .ok_or_else(|| "the file name is not readable text".to_owned())?;
    let command = crate::cli::EditCommand {
        file: file.to_owned(),
        line,
        column: 1,
        editor: None,
        preview: false,
    };
    editor::execute(&command, &Default::default()).map_err(|error| error.to_string())
}

/// Where practice repositories are made: a folder of the application's own.
/// Without a configuration directory the system's temporary folder is used.
fn practice_home() -> Option<PathBuf> {
    product::try_config_dir_path().map(|folder| folder.join("git-practice"))
}

/// The extension's offer to the extension host.
pub fn registration() -> Registration {
    Registration {
        extension_id: ID,
        environment: None,
        command: Some(provider(HostFacts {
            enabled,
            present_help: crate::cli::present_help,
            open_file,
            practice_home,
        })),
        decisions: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automexia::extension_host::ExtensionHost;

    #[test]
    fn it_offers_the_git_command_and_no_pane_variables() {
        let host = ExtensionHost::new(vec![registration()]).expect("a registry");
        let names: Vec<_> = host.commands().map(|surface| surface.name).collect();
        assert_eq!(names, ["git"]);
        assert_eq!(host.assigned_variable_names().count(), 0);
    }

    #[test]
    fn a_file_that_is_not_there_is_reported_not_opened() {
        let folder = tempfile::tempdir().expect("a folder");
        assert!(open_file(&folder.path().join("missing.rs"), 1).is_err());
    }
}
