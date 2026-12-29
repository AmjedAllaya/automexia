//! A connector for AI apps: they can read the reviews that wait for you, draft
//! comments for you to send, and save a chat into Automexia.
//!
//! `automexia mcp` speaks the Model Context Protocol over its standard input
//! and output, which Claude, Codex, Gemini and other apps can start. It does
//! nothing the person did not set up: the extension is off until turned on,
//! and each tool also needs the extension whose things it touches.
//!
//! What it cannot do matters as much: it has no way to approve, merge, comment,
//! reply or run anything, and it never sees a sign-in token. A drafted comment
//! waits in the review screen until the person sends or deletes it.
//!
//! Layout of the crate:
//!
//! * [`protocol`] reads the app's messages and answers them.
//! * [`tools`] is what an app can ask for.
//! * `render` writes a pull request as text an app can read.
//! * [`command`] is the command line.

pub mod command;
pub mod protocol;
mod render;
pub mod tools;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod tests;

use automexia_extension_api::{Capability, ExtensionManifest};

/// Stable identity of this extension in the built-in catalog.
pub const ID: &str = "automexia.connector";

/// Version of the extension, which is the version of the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the extension is and the authority it asks the host for.
///
/// * `FilesystemRead` covers the drafted comments and saved chats it keeps.
/// * `ProcessSpawn` and `Network` cover reading reviews through `gh`, `glab`
///   and `az`, as the Reviews extension does.
///
/// It is off until the person turns it on, because it lets another program see
/// what their sign-in can see.
pub const MANIFEST: ExtensionManifest = ExtensionManifest {
    id: ID,
    name: "AI app connector",
    description: "Let your AI apps read reviews, draft comments and save chats.",
    version: VERSION,
    default_enabled: false,
    capabilities: &[
        Capability::FilesystemRead,
        Capability::ProcessSpawn,
        Capability::Network,
    ],
};

#[cfg(test)]
mod manifest_tests {
    use super::*;

    #[test]
    fn it_is_off_until_turned_on() {
        let manifest = std::hint::black_box(MANIFEST);
        assert_eq!(manifest.id, ID);
        assert!(!manifest.default_enabled);
        assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
    }
}
