//! The only part of Automexia that uses the network for updates and the only one
//! that changes an installation.
//!
//! It runs as its own short-lived process. It sends no credential and nothing that
//! identifies a person or machine, talks only to GitHub over HTTPS and bounds
//! every answer. What it reads is trusted only after `automexia-update` verifies
//! it. A check writes nothing. A download is kept only through the
//! [`Installation`] the program gives it. Applying uses no network: a portable
//! package replaces only the files it ships, and a Windows installer package is
//! given to Windows Installer.

#![forbid(unsafe_code)]

mod apply;
mod check;
mod entry;
mod https;
mod installer;
mod portable;
mod stage;

pub use apply::{apply, rollback, started_version, System, VersionOf};
pub use check::{check, Fetch, FetchError};
pub use entry::run;
pub use https::{user_agent, Https};
pub use installer::{finish, open_unchangeable, run_installer, start_detached};
pub use stage::{installs_itself, stage, Download, Held, Installation, Proof, Stored};
