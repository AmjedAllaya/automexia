//! The Git screen: daily Git work from the keyboard, in any terminal.
//!
//! `automexia git` (or `amx git`) shows the changed files of the repository the
//! shell is in, their diffs, and the problems worth knowing about before a
//! mistake: conflicts, things that look like secrets, very large files, a
//! branch that is behind. It stages, commits, pushes and pulls, and keeps a
//! journal so that what it did can be undone.
//!
//! The screen drives the installed `git`, so hooks, signing, credentials and
//! configuration behave as they do on the command line. It opens no socket, and
//! opening a repository runs nothing the repository asked for beyond what
//! `git status` itself does with its file system monitor turned off.
//!
//! Layout of the crate:
//!
//! * [`git`] finds Git and runs it with typed arguments and bounded output.
//! * [`status`], [`diff`] and [`checks`] read a repository.
//! * [`undo`] and [`actions`] change it, and record how to change it back.
//! * [`pick`] takes only the marked lines of a change, with [`patch`].
//! * [`conflict`] reads a conflicted file and takes one side of a conflict.
//! * [`history`] reads the commits, and [`branches`] reads and changes branches.
//! * [`sync`] fetches, rebases, updates a branch and safely replaces a remote one.
//! * [`stash`] sets changes aside and brings them back.
//! * [`blame`] says who last changed each line.
//! * [`tidy`] reorders, joins, rewords or drops the newest commits.
//! * [`worktree`] makes and removes more folders of one repository.
//! * [`overview`] lists the repositories under a folder and what is only there.
//! * [`practice`] makes a made-up repository for learning the keys.
//! * [`propose`] opens a pull request with the person's GitHub CLI.
//! * [`screen`] is the keyboard screen, and [`command`] the command line.

pub mod actions;
pub mod blame;
pub mod branches;
pub mod checks;
pub mod command;
pub mod compare;
pub mod conflict;
pub mod diff;
pub mod git;
pub mod history;
pub mod overview;
pub mod patch;
pub mod pick;
pub mod practice;
pub mod propose;
pub mod screen;
pub mod stash;
pub mod status;
pub mod storage;
pub mod submodule;
pub mod sync;
pub mod text;
pub mod tidy;
pub mod undo;
pub mod worktree;

#[cfg(test)]
mod property_tests;

use automexia_extension_api::{Capability, ExtensionManifest};

/// Stable identity of this extension in the built-in catalog.
pub const ID: &str = "automexia.git-screen";

/// Version of the extension, which is the version of the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the extension is and the authority it asks the host for.
///
/// * `FilesystemRead` covers reading the files of the repository it is shown.
/// * `ProcessSpawn` covers running `git`, and on request the user's editor and
///   GitHub CLI.
///
/// It is on by default because it does nothing until the user types its
/// command; the switch in the extension list turns the command off. It writes
/// only what the user asks for on the screen, and it has no network authority:
/// `git push` and `git pull` are Git's own connections, and a pull request is
/// opened by the user's `gh`.
pub const MANIFEST: ExtensionManifest = ExtensionManifest {
    id: ID,
    name: "Git screen",
    description: "Review, stage, commit, push and undo from the keyboard.",
    version: VERSION,
    default_enabled: true,
    capabilities: &[Capability::FilesystemRead, Capability::ProcessSpawn],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_asks_for_no_network_and_no_more_than_it_uses() {
        let manifest = std::hint::black_box(MANIFEST);
        assert_eq!(manifest.id, ID);
        assert_eq!(
            manifest.capabilities,
            &[Capability::FilesystemRead, Capability::ProcessSpawn]
        );
        assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
    }
}
