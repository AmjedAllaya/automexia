//! The only part of Automexia that uses the network for updates.
//!
//! It runs as its own short-lived process. It sends no credential and nothing that
//! identifies a person or machine, talks only to GitHub over HTTPS, bounds every
//! answer and writes nothing to disk. What it reads is trusted only after
//! `automexia-update` verifies it.

#![forbid(unsafe_code)]

mod check;
mod entry;
mod https;

pub use check::{check, Fetch, FetchError};
pub use entry::run;
pub use https::{user_agent, Https};
