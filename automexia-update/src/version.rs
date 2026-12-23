//! Release version grammar and ordering.
//!
//! The rules are the ones in `tools/ci/release_identity.py`, which decides what
//! the release pipeline publishes. Both read the same conformance vectors in
//! `tests/fixtures/release-conformance.json`, so they cannot disagree about
//! which release is newer.

use std::fmt;

const ALPHA_SUFFIX: &str = "-alpha";
/// The first alpha predates the "v" tag convention.
const FIRST_ALPHA_TAG: &str = "0.0.1_alpha";
const FIRST_ALPHA_VERSION: &str = "0.0.1-alpha";
/// Limits of the native installers.
const MAX_MAJOR: u32 = 255;
const MAX_MINOR: u32 = 255;
const MAX_PATCH: u32 = 65_535;

/// A release version: `X.Y.Z` or `X.Y.Z-alpha`.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Version {
    major: u32,
    minor: u32,
    patch: u32,
    // Declared last: the derived order then sorts an alpha below its own stable
    // release, as SemVer does.
    stable: bool,
}

/// The text is not a supported release version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidVersion;

impl fmt::Display for InvalidVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("unsupported release version (expected X.Y.Z or X.Y.Z-alpha)")
    }
}

impl std::error::Error for InvalidVersion {}

impl Version {
    /// Parses a version with no leading zeros, within the installer limits.
    pub fn parse(text: &str) -> Result<Self, InvalidVersion> {
        let (numeric, stable) = match text.strip_suffix(ALPHA_SUFFIX) {
            Some(numeric) => (numeric, false),
            None => (text, true),
        };
        let mut parts = numeric.split('.');
        let (Some(major), Some(minor), Some(patch), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(InvalidVersion);
        };
        Ok(Self {
            major: number(major, MAX_MAJOR)?,
            minor: number(minor, MAX_MINOR)?,
            patch: number(patch, MAX_PATCH)?,
            stable,
        })
    }

    pub fn is_alpha(self) -> bool {
        !self.stable
    }

    /// The Git tag that names this release.
    pub fn tag(self) -> String {
        let version = self.to_string();
        if version == FIRST_ALPHA_VERSION {
            FIRST_ALPHA_TAG.to_owned()
        } else {
            format!("v{version}")
        }
    }

    /// The version a published tag names, or `None` for any other tag.
    pub fn from_tag(tag: &str) -> Option<Self> {
        let text = if tag == FIRST_ALPHA_TAG {
            FIRST_ALPHA_VERSION
        } else {
            tag.strip_prefix('v')?
        };
        let version = Self::parse(text).ok()?;
        (version.tag() == tag).then_some(version)
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if !self.stable {
            f.write_str(ALPHA_SUFFIX)?;
        }
        Ok(())
    }
}

fn number(text: &str, maximum: u32) -> Result<u32, InvalidVersion> {
    let digits = !text.is_empty()
        && text.len() <= 5
        && text.bytes().all(|byte| byte.is_ascii_digit())
        && (text.len() == 1 || !text.starts_with('0'));
    if !digits {
        return Err(InvalidVersion);
    }
    match text.parse::<u32>() {
        Ok(value) if value <= maximum => Ok(value),
        _ => Err(InvalidVersion),
    }
}

/// Which releases an installation follows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Channel {
    /// Stable releases only.
    Stable,
    /// Alpha and stable releases.
    Alpha,
}

impl Channel {
    /// The channel a build of this version follows unless the person chooses.
    pub fn of(installed: Version) -> Self {
        if installed.is_alpha() {
            Self::Alpha
        } else {
            Self::Stable
        }
    }

    /// Whether `candidate` is an update for `installed`. Only a strictly newer
    /// release counts, so a replayed older release is never offered.
    pub fn offers(self, installed: Version, candidate: Version) -> bool {
        candidate > installed && (self == Self::Alpha || !candidate.is_alpha())
    }
}
