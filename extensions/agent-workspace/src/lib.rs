//! AI coding agent workspace extension for Automexia.
//!
//! This crate is a first-party optional extension (ADR 0035). It declares its
//! identity and authority in [`MANIFEST`], and the terminal core holds none of
//! its logic. It is off unless the user enables it.
//!
//! Automexia does not become an agent. It is the place where agents run, with a
//! thin layer that observes and gates them through the hooks the agents already
//! expose. This crate owns that layer as a small hexagon:
//!
//! * **Domain (pure):** [`agent`], [`event`], [`command`], [`policy`],
//!   [`approval`], [`registry`] and the hash chain in [`audit`]. They perform no
//!   I/O, read no clock and discover nothing from the environment.
//! * **Ports:** [`audit::AuditSink`], [`service::Clock`] and the
//!   [`adapter::AgentAdapter`] trait.
//! * **Adapters:** one [`adapter`] per agent (wire format only),
//!   [`spool`] (a filesystem mailbox between the hook process and the host),
//!   [`audit::FileAuditLog`] and [`installer`] (hook configuration edits). Every
//!   adapter works on an explicit path handed in by the caller.
//! * **Application:** [`service::Workspace`] combines the pieces into use cases
//!   and [`board`] renders them as text.
//!
//! Operator tools sit beside that core and follow the same rules:
//!
//! * [`doctor`] turns facts about a machine into a graded report ([`Report`]
//!   is pure; the `gather_*` helpers read explicit paths).
//! * [`managed`] verifies a signed rule file that an administrator distributes,
//!   and [`policy::RuleSet::layered`] combines it with a person's rules so the
//!   most restrictive answer wins.
//! * [`export`] verifies the audit log and streams it as JSON lines or CSV.
//! * [`worktree`] gives each task a Git worktree, reaching Git through the
//!   [`worktree::Git`] port.
//! * [`checkpoint`] saves a copy of the project's files before each prompt and
//!   puts them back on request.
//! * [`handoff`] writes the text that hands a command's failure to an agent.
//! * [`past`] reads the session files an agent saved, for `automexia agent
//!   history` and `usage`.
//!
//! The modules above open no socket and read no environment variable. The one
//! place they start a process is [`worktree::SystemGit`], the adapter that runs
//! the `git` program for `automexia agent worktree` and for checkpoints.
//!
//! The one layer that does look at the machine is [`integration`]. It connects
//! the extension to the application through the hosting points of the
//! extension API: the environment a new pane receives, and the `automexia
//! agent` command line. The application hands it the few facts it needs
//! ([`integration::HostFacts`]) and the user's settings
//! ([`integration::Settings`]); the extension names nothing else of the
//! application.
//!
//! [`Report`]: doctor::Report

pub mod adapter;
pub mod agent;
pub mod alert;
pub mod approval;
pub mod audit;
pub mod board;
pub mod cadence;
pub mod checkpoint;
pub mod command;
pub mod doctor;
pub mod event;
pub mod export;
pub mod handoff;
pub mod hook;
pub mod host;
pub mod installer;
pub mod integration;
pub mod managed;
pub mod past;
pub mod policy;
pub mod protocol;
pub mod registry;
pub mod service;
pub mod spool;
pub mod worktree;

/// Largest command or hook payload text the crate will inspect, in bytes.
pub const MAX_COMMAND_BYTES: usize = 16 * 1024;
/// Largest proposed plan kept for its card, in bytes.
pub const MAX_PLAN_BYTES: usize = 16 * 1024;
/// Largest text field retained from an agent event (paths, session ids), in bytes.
pub const MAX_FIELD_BYTES: usize = 4 * 1024;
/// Largest serialized hook request or response, in bytes.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;

use automexia_extension_api::{Capability, ExtensionManifest};

/// Stable identity of this extension in the built-in catalog.
pub const ID: &str = "automexia.agent-workspace";

/// Version of the extension, which is the version of the workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// What the extension is and the authority it asks the host for.
///
/// * `FilesystemRead` covers reading an agent's settings, the user's rule file
///   and the spool and audit files.
/// * `ProcessSpawn` covers the one process the extension starts: `git`, for
///   `automexia agent worktree`, only when the user runs that command.
///
/// Writing an agent's hook settings happens only when the user runs
/// `automexia agent hooks install`, with a backup. It is not a general
/// filesystem capability, and the extension keeps its own state under the
/// directories the host hands it. The extension has no network authority and
/// opens no socket.
pub const MANIFEST: ExtensionManifest = ExtensionManifest {
    id: ID,
    name: "Agent workspace",
    description:
        "Watch AI coding agents in your panes and answer their approvals in one place.",
    version: VERSION,
    default_enabled: false,
    capabilities: &[Capability::FilesystemRead, Capability::ProcessSpawn],
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_nonactivated_and_least_privilege() {
        let manifest = std::hint::black_box(MANIFEST);
        assert_eq!(manifest.id, ID);
        assert!(!manifest.default_enabled);
        assert_eq!(
            manifest.capabilities,
            &[Capability::FilesystemRead, Capability::ProcessSpawn]
        );
        assert!(
            !manifest.capabilities.contains(&Capability::Network),
            "the agent workspace must never ask for network authority"
        );
    }

    #[test]
    fn manifest_version_follows_the_workspace_package() {
        assert_eq!(MANIFEST.version, env!("CARGO_PKG_VERSION"));
    }
}
