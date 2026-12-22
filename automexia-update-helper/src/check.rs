//! One update check: list releases, pick a candidate, verify its signed files.

use automexia_update::checksums::MAX_CHECKSUMS_BYTES;
use automexia_update::discovery::{MAX_LISTING_BYTES, RELEASES_API_URL};
use automexia_update::protocol::{CheckReport, CheckResult, Failure};
use automexia_update::release::{MAX_MANIFEST_BYTES, MAX_SIGNATURE_BYTES};
use automexia_update::{
    newest_update, Candidate, Channel, ReleaseKey, SignedRelease, Version,
};

/// Where bytes come from: HTTPS in the helper, memory in tests.
pub trait Fetch {
    /// The whole body at `url`, refused when longer than `limit` bytes.
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FetchError {
    Unreachable,
    UntrustedConnection,
    RateLimited { retry_after_seconds: Option<u64> },
    Refused,
    TooLarge,
    Status(u16),
}

impl From<FetchError> for CheckResult {
    fn from(error: FetchError) -> Self {
        let (failure, retry_after_seconds) = match error {
            FetchError::Unreachable => (Failure::Unreachable, None),
            FetchError::UntrustedConnection => (Failure::UntrustedConnection, None),
            FetchError::RateLimited {
                retry_after_seconds,
            } => (Failure::RateLimited, retry_after_seconds),
            FetchError::Refused => (Failure::Refused, None),
            FetchError::TooLarge => (Failure::TooLarge, None),
            FetchError::Status(_) => (Failure::ServerError, None),
        };
        Self::Failed {
            failure,
            retry_after_seconds,
        }
    }
}

/// Answers whether a verified release newer than `installed` is published.
pub fn check(fetch: &dyn Fetch, installed: Version, keys: &[ReleaseKey]) -> CheckReport {
    let result = run(fetch, installed, keys).unwrap_or_else(|result| result);
    CheckReport::new(installed, result)
}

fn run(
    fetch: &dyn Fetch,
    installed: Version,
    keys: &[ReleaseKey],
) -> Result<CheckResult, CheckResult> {
    let listing = fetch.get(RELEASES_API_URL, MAX_LISTING_BYTES)?;
    let candidate =
        newest_update(&listing, installed, Channel::of(installed)).map_err(|_| {
            CheckResult::Failed {
                failure: Failure::BadListing,
                retry_after_seconds: None,
            }
        })?;
    let Some(candidate) = candidate else {
        return Ok(CheckResult::Current);
    };
    let checksums = asset(fetch, candidate, "SHA256SUMS", MAX_CHECKSUMS_BYTES)?;
    let signature = asset(fetch, candidate, "SHA256SUMS.minisig", MAX_SIGNATURE_BYTES)?;
    let manifest = asset(
        fetch,
        candidate,
        "release-manifest.json",
        MAX_MANIFEST_BYTES,
    )?;
    let verified = candidate
        .verify(
            keys,
            SignedRelease {
                checksums: &checksums,
                signature: &signature,
                manifest: &manifest,
            },
        )
        .map_err(|_| unverified())?;
    Ok(CheckResult::Available {
        version: verified.version().to_string(),
        source_commit: verified.source_commit().to_owned(),
    })
}

fn asset(
    fetch: &dyn Fetch,
    candidate: Candidate,
    name: &str,
    limit: usize,
) -> Result<Vec<u8>, CheckResult> {
    let url = candidate.asset_url(name).ok_or_else(unverified)?;
    Ok(fetch.get(&url, limit)?)
}

fn unverified() -> CheckResult {
    CheckResult::Failed {
        failure: Failure::VerificationFailed,
        retry_after_seconds: None,
    }
}
