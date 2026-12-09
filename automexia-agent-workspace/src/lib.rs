//! AI coding agent workspace for Automexia.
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
//!
//! The crate opens no socket and reads no environment variable. The one place
//! it starts a process is [`worktree::SystemGit`], the adapter that runs the
//! `git` program for `automexia agent worktree`. The desktop application
//! composes the crate and owns discovery of directories, the clock and the
//! user interface.
//!
//! [`Report`]: doctor::Report

pub mod adapter;
pub mod agent;
pub mod approval;
pub mod audit;
pub mod board;
pub mod cadence;
pub mod command;
pub mod doctor;
pub mod event;
pub mod export;
pub mod hook;
pub mod host;
pub mod installer;
pub mod managed;
pub mod policy;
pub mod protocol;
pub mod registry;
pub mod service;
pub mod spool;
pub mod worktree;

/// Largest command or hook payload text the crate will inspect, in bytes.
pub const MAX_COMMAND_BYTES: usize = 16 * 1024;
/// Largest text field retained from an agent event (paths, session ids), in bytes.
pub const MAX_FIELD_BYTES: usize = 4 * 1024;
/// Largest serialized hook request or response, in bytes.
pub const MAX_MESSAGE_BYTES: usize = 64 * 1024;
