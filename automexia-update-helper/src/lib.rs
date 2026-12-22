//! The only part of Automexia that uses the network for updates.
//!
//! It runs as its own short-lived process. It sends no credential and nothing that
//! identifies a person or machine, talks only to GitHub over HTTPS and bounds
//! every answer. What it reads is trusted only after `automexia-update` verifies
//! it. The one thing it can write is a verified package, through the
//! [`Installation`] the program gives it; a check writes nothing.

#![forbid(unsafe_code)]

mod check;
mod entry;
mod https;
mod stage;

pub use check::{check, Fetch, FetchError};
pub use entry::run;
pub use https::{user_agent, Https};
pub use stage::{stage, Download, Installation};
