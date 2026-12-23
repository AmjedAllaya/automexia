//! Pull requests waiting for you, in the terminal.
//!
//! `automexia review` (or `amx review`) lists the pull requests that need your
//! review, your own and those you take part in, across every account signed
//! in, searches for others, and reads one: what it is for, its checks and
//! discussion, and its changes in an order that makes sense. Comments are
//! written on lines and sent as a review, failed checks are read and run
//! again, and it can be merged. Each change is made only when asked for.
//!
//! GitHub is reached through the GitHub CLI (`gh`), so the sign-in you already
//! have is used and no token is stored. Everything GitHub answers is treated
//! as text from a stranger.
//!
//! Layout of the crate:
//!
//! * [`gh`] runs the GitHub CLI with typed arguments, a deadline and a limit,
//!   once for each account.
//! * [`inbox`] asks which pull requests concern you, and searches.
//! * [`pull`] reads one of them.
//! * [`reading`] orders its files and marks the ones to look at closely.
//! * [`submit`] holds a review being written and sends it.
//! * [`merge`] says whether and how one can be merged, and merges it.
//! * [`checks`] reads why a check failed and runs failed jobs again.
//! * [`threads`] replies to conversations on lines and resolves them.
//! * `markup` takes out what a description holds for a web page only.
//! * [`screen`] is the keyboard screen, and [`command`] the command line.

pub mod checks;
pub mod command;
pub mod forge;
pub mod gh;
pub mod github;
pub mod gitlab;
pub mod inbox;
mod markup;
pub mod merge;
pub mod pull;
pub mod reading;
mod run;
pub mod screen;
pub mod submit;
pub mod threads;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod property_tests;

use automexia_extension_api::{Capability, ExtensionManifest};

/// Stable identity of this extension in the built-in catalog.
pub const ID: &str = "automexia.review";

/// Version of the extension, which is the version of the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the extension is and the authority it asks the host for.
///
/// * `ProcessSpawn` covers running `gh`.
/// * `Network` covers what `gh` asks GitHub on the person's behalf.
///
/// It is off until the person turns it on, because it talks to a service with
/// their sign-in.
pub const MANIFEST: ExtensionManifest = ExtensionManifest {
    id: ID,
    name: "Reviews",
    description: "Pull requests waiting for you: read them and send your review.",
    version: VERSION,
    default_enabled: false,
    capabilities: &[Capability::ProcessSpawn, Capability::Network],
};
