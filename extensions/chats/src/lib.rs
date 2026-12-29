//! Saved AI chats: import them, read them, search them and mark what matters.
//!
//! `automexia chat` (or `amx chat`) keeps a copy of chats from the export files
//! that ChatGPT, Claude and Gemini offer. A saved chat stays on this computer.
//! It is a copy as of the day it was exported, and changes only when a newer
//! export is imported.
//!
//! Nothing here signs in anywhere or opens a connection, and an export file is
//! treated as text from a stranger: sizes are bounded, control characters are
//! never shown, and no name from the file becomes part of a path.
//!
//! Layout of the crate:
//!
//! * [`model`] is a saved chat.
//! * [`import`] finds the chats in a file, folder or archive, and [`formats`]
//!   reads each service's records.
//! * [`store`] keeps them, and [`export`] writes one back out as Markdown.
//! * [`screen`] is the keyboard screen, and [`command`] the command line.

pub mod command;
pub mod export;
pub mod formats;
mod html;
pub mod import;
pub mod model;
pub mod screen;
pub mod store;
mod time_text;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod import_tests;
#[cfg(test)]
mod property_tests;
#[cfg(test)]
mod store_tests;

use automexia_extension_api::{Capability, ExtensionManifest};

/// Stable identity of this extension in the built-in catalog.
pub const ID: &str = "automexia.chats";

/// Version of the extension, which is the version of the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the extension is and the authority it asks the host for.
///
/// `FilesystemRead` covers reading the export file the user names. It is on by
/// default because it does nothing until the user types its command, and it has
/// no network and no process authority.
pub const MANIFEST: ExtensionManifest = ExtensionManifest {
    id: ID,
    name: "Chats",
    description: "Keep, search and mark your AI chats on this computer.",
    version: VERSION,
    default_enabled: true,
    capabilities: &[Capability::FilesystemRead],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_asks_for_no_network_and_no_process() {
        let manifest = std::hint::black_box(MANIFEST);
        assert_eq!(manifest.id, ID);
        assert_eq!(manifest.capabilities, &[Capability::FilesystemRead]);
        assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
    }
}
