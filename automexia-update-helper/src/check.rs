//! One update check: list releases, pick a candidate, verify its signed files.

use std::io::Write;

use automexia_update::checksums::MAX_CHECKSUMS_BYTES;
use automexia_update::discovery::{MAX_LISTING_BYTES, RELEASES_API_URL};
use automexia_update::protocol::{CheckReport, CheckResult, Failure};
use automexia_update::release::{MAX_MANIFEST_BYTES, MAX_SIGNATURE_BYTES};
use automexia_update::{
    updates, Candidate, Channel, ReleaseKey, VerifiedRelease, Version,
};

use crate::stage::Proof;

/// Where bytes come from: HTTPS in the helper, memory in tests.
pub trait Fetch {
    /// The whole body at `url`, refused when longer than `limit` bytes.
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError>;

    /// Writes the body at `url` into `sink` as it arrives, refused when longer
    /// than `limit` bytes.
    fn download(
        &self,
        url: &str,
        limit: u64,
        sink: &mut dyn Write,
    ) -> Result<(), FetchError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FetchError {
    Unreachable,
    UntrustedConnection,
    RateLimited {
        retry_after_seconds: Option<u64>,
    },
    Refused,
    TooLarge,
    Status(u16),
    /// The download could not be written to its sink.
    Storage,
}

/// Why a check or a download could not finish.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Problem {
    pub failure: Failure,
    pub retry_after_seconds: Option<u64>,
}

impl From<Failure> for Problem {
    fn from(failure: Failure) -> Self {
        Self {
            failure,
            retry_after_seconds: None,
        }
    }
}

impl From<FetchError> for Problem {
    fn from(error: FetchError) -> Self {
        let failure = match error {
            FetchError::Unreachable => Failure::Unreachable,
            FetchError::UntrustedConnection => Failure::UntrustedConnection,
            FetchError::RateLimited {
                retry_after_seconds,
            } => {
                return Self {
                    failure: Failure::RateLimited,
                    retry_after_seconds,
                }
            }
            FetchError::Refused => Failure::Refused,
            FetchError::TooLarge => Failure::TooLarge,
            FetchError::Status(_) => Failure::ServerError,
            FetchError::Storage => Failure::Storage,
        };
        failure.into()
    }
}

/// Answers whether a verified release newer than `installed` is published.
pub fn check(fetch: &dyn Fetch, installed: Version, keys: &[ReleaseKey]) -> CheckReport {
    let result = match newest_verified(fetch, installed, keys) {
        Ok(None) => CheckResult::Current,
        Ok(Some(found)) => CheckResult::Available {
            version: found.release.version().to_string(),
            source_commit: found.release.source_commit().to_owned(),
        },
        Err(problem) => CheckResult::Failed {
            failure: problem.failure,
            retry_after_seconds: problem.retry_after_seconds,
        },
    };
    CheckReport::new(installed, result)
}

/// A release that is an update and verified, with the files that proved it.
pub(crate) struct Found {
    pub candidate: Candidate,
    pub release: VerifiedRelease,
    pub proof: Proof,
    /// The other releases that are updates, newest first and not yet verified.
    pub earlier: Vec<Candidate>,
}

/// The newest release that is an update and whose signed files verify.
pub(crate) fn newest_verified(
    fetch: &dyn Fetch,
    installed: Version,
    keys: &[ReleaseKey],
) -> Result<Option<Found>, Problem> {
    let listing = fetch.get(RELEASES_API_URL, MAX_LISTING_BYTES)?;
    let mut newer = updates(&listing, installed, Channel::of(installed))
        .map_err(|_| Failure::BadListing)?
        .into_iter();
    let Some(candidate) = newer.next() else {
        return Ok(None);
    };
    let (release, proof) = verified(fetch, candidate, keys)?;
    Ok(Some(Found {
        candidate,
        release,
        proof,
        earlier: newer.collect(),
    }))
}

/// One release whose signed files verify, with those files.
pub(crate) fn verified(
    fetch: &dyn Fetch,
    candidate: Candidate,
    keys: &[ReleaseKey],
) -> Result<(VerifiedRelease, Proof), Problem> {
    let proof = Proof {
        checksums: asset(fetch, candidate, "SHA256SUMS", MAX_CHECKSUMS_BYTES)?,
        signature: asset(fetch, candidate, "SHA256SUMS.minisig", MAX_SIGNATURE_BYTES)?,
        manifest: asset(
            fetch,
            candidate,
            "release-manifest.json",
            MAX_MANIFEST_BYTES,
        )?,
    };
    let release = candidate
        .verify(keys, proof.release())
        .map_err(|_| Failure::VerificationFailed)?;
    Ok((release, proof))
}

pub(crate) fn asset(
    fetch: &dyn Fetch,
    candidate: Candidate,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>, Problem> {
    let url = candidate
        .asset_url(name)
        .ok_or(Failure::VerificationFailed)?;
    Ok(fetch.get(&url, limit)?)
}
