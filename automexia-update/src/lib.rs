//! Rules for in-app updates, as recorded in ADR 0114.
//!
//! This crate performs no network, file system, process, clock or terminal I/O.
//! The caller hands it bytes it fetched or read; the crate decides whether they
//! describe a release Automexia signed, and whether that release is an update.
//! Downloading, staging and replacing files belong to other owners.
#![forbid(unsafe_code)]

pub mod artifact;
pub mod checksums;
pub mod discovery;
pub mod keys;
pub mod notes;
pub mod protocol;
pub mod receipt;
pub mod release;
pub mod version;

pub use artifact::{Arch, Package};
pub use checksums::Checksums;
pub use discovery::{newest_update, updates, Candidate, ListingError};
pub use keys::{ReleaseKey, RELEASE_KEYS};
pub use notes::{Change, NotesError, ReleaseNotes};
pub use receipt::{parse_receipt, ReceiptError, MAX_RECEIPT_BYTES, RECEIPT_FILE};
pub use release::{
    verify_release, Artifact, ArtifactCheck, SignedRelease, VerifiedRelease, VerifyError,
};
pub use version::{Channel, Version};
