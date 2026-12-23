//! The only part of Automexia that uses the network for updates and the only one
//! that changes an installation.
//!
//! It runs as its own short-lived process. It sends no credential and nothing that
//! identifies a person or machine, talks only to GitHub over HTTPS and bounds
//! every answer. What it reads is trusted only after `automexia-update` verifies
//! it. A check writes nothing. A download is kept only through the
//! [`Installation`] the program gives it. Applying uses no network: a portable
//! package replaces only the files it ships, a Windows installer package is given
//! to Windows Installer, a macOS disk image replaces the application bundle, and
//! a DEB or RPM package goes to the system's package tool, run by a second copy
//! of the helper that has administrator rights.

#![forbid(unsafe_code)]

mod apply;
mod bundle;
mod check;
mod entry;
mod https;
mod installer;
mod notes;
mod policy;
mod portable;
mod stage;
mod system_package;

pub use apply::{apply, rollback, started_version, System, VersionOf};
pub use bundle::{DiskImages, HostDiskImages};
pub use check::{check, Fetch, FetchError};
pub use entry::run;
pub use https::{user_agent, Https};
pub use installer::{finish, open_unchangeable, run_installer, start_detached};
pub use policy::{machine_policy, Policy};
pub use stage::{
    installs_itself, stage, Download, Held, Installation, Proof, Stored, PROOF_FILES,
};
pub use system_package::{
    elevate_with_pkexec, install_from, package_install_command, Elevated, SYSTEM_PROGRAMS,
};
