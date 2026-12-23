//! Which published release, if any, to fetch and verify next.
//!
//! The listing is untrusted: it only proposes a candidate. Download addresses are
//! built here from the repository and the tag, never read from the listing, and a
//! candidate becomes a release only if the files it serves verify as exactly that
//! version.

use std::fmt;

use serde::Deserialize;

use crate::checksums::is_plain_file_name;
use crate::keys::ReleaseKey;
use crate::release::{verify_release, SignedRelease, VerifiedRelease, VerifyError};
use crate::version::{Channel, Version};

/// The public releases list. It needs no credential.
pub const RELEASES_API_URL: &str =
    "https://api.github.com/repos/AmjedAllaya/automexia/releases?per_page=10";
const DOWNLOAD_BASE: &str = "https://github.com/AmjedAllaya/automexia/releases/download";
const RELEASE_PAGE_BASE: &str = "https://github.com/AmjedAllaya/automexia/releases/tag";

/// Larger responses are refused before parsing.
pub const MAX_LISTING_BYTES: usize = 4 * 1024 * 1024;
const MAX_RELEASES: usize = 100;
const MAX_ASSETS: usize = 100;

/// The files without which a release cannot be verified.
pub const SIGNED_FILES: [&str; 3] =
    ["SHA256SUMS", "SHA256SUMS.minisig", "release-manifest.json"];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListingError {
    TooLarge,
    Malformed,
}

impl fmt::Display for ListingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "the release list is larger than allowed",
            Self::Malformed => "the release list is not readable",
        })
    }
}

impl std::error::Error for ListingError {}

/// A release the listing proposes. Nothing about it is trusted yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Candidate {
    version: Version,
}

impl Candidate {
    pub fn version(self) -> Version {
        self.version
    }

    /// The page where a person can read about and download this release.
    pub fn release_page(version: Version) -> String {
        format!("{RELEASE_PAGE_BASE}/{}", version.tag())
    }

    /// The address of one asset of this release, or `None` for a name that is not
    /// a plain file name.
    pub fn asset_url(self, name: &str) -> Option<String> {
        is_plain_file_name(name)
            .then(|| format!("{DOWNLOAD_BASE}/{}/{name}", self.version.tag()))
    }

    /// Verifies the downloaded files and refuses a signed release of any other
    /// version, so a listing cannot pass an old release off as a new one.
    pub fn verify(
        self,
        keys: &[ReleaseKey],
        release: SignedRelease<'_>,
    ) -> Result<VerifiedRelease, VerifyError> {
        let verified = verify_release(keys, release)?;
        if verified.version() != self.version {
            return Err(VerifyError::UnexpectedVersion);
        }
        Ok(verified)
    }
}

#[derive(Deserialize)]
struct ListedRelease {
    tag_name: String,
    draft: bool,
    assets: Vec<ListedAsset>,
}

#[derive(Deserialize)]
struct ListedAsset {
    name: String,
    state: String,
}

/// The newest release in a GitHub releases listing that is an update for
/// `installed` on `channel`.
pub fn newest_update(
    listing: &[u8],
    installed: Version,
    channel: Channel,
) -> Result<Option<Candidate>, ListingError> {
    Ok(updates(listing, installed, channel)?.first().copied())
}

/// Every release in the listing that is an update for `installed` on `channel`,
/// newest first. Drafts, unknown tags and releases whose signed files are not
/// all uploaded are skipped. The listing's own order is not relied on.
pub fn updates(
    listing: &[u8],
    installed: Version,
    channel: Channel,
) -> Result<Vec<Candidate>, ListingError> {
    if listing.len() > MAX_LISTING_BYTES {
        return Err(ListingError::TooLarge);
    }
    let releases: Vec<ListedRelease> =
        serde_json::from_slice(listing).map_err(|_| ListingError::Malformed)?;
    if releases.len() > MAX_RELEASES
        || releases
            .iter()
            .any(|release| release.assets.len() > MAX_ASSETS)
    {
        return Err(ListingError::TooLarge);
    }
    let mut versions: Vec<Version> = releases
        .iter()
        .filter(|release| !release.draft && has_signed_files(release))
        .filter_map(|release| Version::from_tag(&release.tag_name))
        .filter(|version| channel.offers(installed, *version))
        .collect();
    versions.sort_unstable_by(|left, right| right.cmp(left));
    versions.dedup();
    Ok(versions
        .into_iter()
        .map(|version| Candidate { version })
        .collect())
}

fn has_signed_files(release: &ListedRelease) -> bool {
    SIGNED_FILES.iter().all(|wanted| {
        release
            .assets
            .iter()
            .any(|asset| asset.name == *wanted && asset.state == "uploaded")
    })
}
