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

/// The most releases one check reads while it looks for one signed by a key this
/// build accepts. The list it asks for holds this many.
const MAX_SIGNERS_TRIED: usize = 10;

/// The newest release that is an update and whose signed files verify.
///
/// A release signed by a key this build does not accept is passed over for an
/// earlier one, so a copy that missed a key change still reaches the release
/// that teaches it the successor. Any other failed check stops the search.
pub(crate) fn newest_verified(
    fetch: &dyn Fetch,
    installed: Version,
    keys: &[ReleaseKey],
) -> Result<Option<Found>, Problem> {
    let listing = fetch.get(RELEASES_API_URL, MAX_LISTING_BYTES)?;
    let newer = updates(&listing, installed, Channel::of(installed))
        .map_err(|_| Failure::BadListing)?;
    for (place, &candidate) in newer.iter().take(MAX_SIGNERS_TRIED).enumerate() {
        let proof = signed_files(fetch, candidate)?;
        match candidate.verify(keys, proof.release()) {
            Ok(release) => {
                return Ok(Some(Found {
                    candidate,
                    release,
                    proof,
                    earlier: newer[place + 1..].to_vec(),
                }))
            }
            Err(error) if error.is_unaccepted_signer() => {}
            Err(_) => return Err(Failure::VerificationFailed.into()),
        }
    }
    if newer.is_empty() {
        Ok(None)
    } else {
        Err(Failure::VerificationFailed.into())
    }
}

/// One release whose signed files verify, with those files.
pub(crate) fn verified(
    fetch: &dyn Fetch,
    candidate: Candidate,
    keys: &[ReleaseKey],
) -> Result<(VerifiedRelease, Proof), Problem> {
    let proof = signed_files(fetch, candidate)?;
    let release = candidate
        .verify(keys, proof.release())
        .map_err(|_| Failure::VerificationFailed)?;
    Ok((release, proof))
}

fn signed_files(fetch: &dyn Fetch, candidate: Candidate) -> Result<Proof, Problem> {
    Ok(Proof {
        checksums: asset(fetch, candidate, "SHA256SUMS", MAX_CHECKSUMS_BYTES)?,
        signature: asset(fetch, candidate, "SHA256SUMS.minisig", MAX_SIGNATURE_BYTES)?,
        manifest: asset(
            fetch,
            candidate,
            "release-manifest.json",
            MAX_MANIFEST_BYTES,
        )?,
    })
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
