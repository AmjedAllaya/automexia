//! Pull requests and merge requests waiting for you, in the terminal.
//!
//! `automexia review` (or `amx review`) lists the requests that need your
//! review, your own and those you take part in, across every account signed
//! in, searches for others, and reads one: what it is for, its checks and
//! discussion, and its changes in an order that makes sense. Comments are
//! written on lines and sent as a review, failed checks are read and run
//! again, and it can be merged. Each change is made only when asked for.
//!
//! GitHub is reached through the GitHub CLI (`gh`), GitLab through the GitLab
//! CLI (`glab`) and Azure DevOps through the Azure CLI (`az`), so the sign-in
//! you already have is used and no token is stored. Everything they answer is
//! treated as text from a stranger.
//!
//! Layout of the crate:
//!
//! * [`forge`] is what the screen asks of any of the services.
//! * [`gh`] runs the GitHub CLI with typed arguments, a deadline and a limit,
//!   once for each account, and [`github`] asks it.
//! * [`gitlab`] does the same for GitLab, and [`azure`] for Azure DevOps.
//! * [`inbox`] asks which pull requests concern you, and searches.
//! * [`pull`] reads one of them.
//! * [`reading`] orders its files and marks the ones to look at closely.
//! * [`submit`] holds a review being written and sends it.
//! * [`merge`] says whether and how one can be merged, and merges it.
//! * [`checks`] reads why a check failed and runs failed jobs again.
//! * [`threads`] replies to conversations on lines and resolves them.
//! * [`suggest`] keeps comments an AI app drafted until you send or delete them.
//! * `markup` takes out what a description holds for a web page only.
//! * [`screen`] is the keyboard screen, and [`command`] the command line.

pub mod accounts;
pub mod alerts;
pub mod azure;
pub mod checks;
pub mod command;
pub mod commits;
pub mod decision;
pub mod deployments;
pub mod fix;
pub mod forge;
pub mod gh;
pub mod github;
mod github_deployments;
mod github_issues;
pub mod gitlab;
pub mod inbox;
pub mod issues;
mod markup;
pub mod merge;
pub mod pull;
pub mod reading;
mod run;
pub mod screen;
pub mod search;
pub mod stack;
pub mod submit;
pub mod suggest;
pub mod threads;
pub mod trial;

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
/// * `ProcessSpawn` covers running `gh`, `glab` and `az`.
/// * `Network` covers what they ask the services on the person's behalf.
///
/// It is off until the person turns it on, because it talks to services with
/// their sign-in.
pub const MANIFEST: ExtensionManifest = ExtensionManifest {
    id: ID,
    name: "Reviews",
    description: "Pull and merge requests waiting for you: read and review them.",
    version: VERSION,
    default_enabled: false,
    capabilities: &[Capability::ProcessSpawn, Capability::Network],
};
