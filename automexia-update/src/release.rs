//! The chain that turns downloaded bytes into a release worth offering.
//!
//! In order: the signature over `SHA256SUMS` must verify against a pinned key;
//! its trusted comment, which the signature also covers, names the version and
//! source commit; the key must be allowed to sign that version; the manifest
//! must match its signed digest; and the manifest must agree with the trusted
//! comment and with every digest in the signed list. Only then does a
//! [`VerifiedRelease`] exist.

use std::fmt;

use minisign_verify::{PublicKey, Signature};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::artifact::Package;
use crate::checksums::{
    is_plain_file_name, parse_digest, Checksums, Digest, MAX_CHECKSUMS_BYTES,
};
use crate::keys::ReleaseKey;
use crate::notes::NOTES_ASSET;
use crate::version::Version;

pub const MAX_SIGNATURE_BYTES: usize = 4 * 1024;
pub const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
pub const MAX_ARTIFACTS: usize = 64;
pub const MAX_ARTIFACT_BYTES: u64 = 512 * 1024 * 1024;

const MANIFEST_NAME: &str = "release-manifest.json";
const MANIFEST_SCHEMA: u32 = 1;
const PROJECT: &str = "automexia-terminal";
const SOURCE_REPOSITORY: &str = "https://github.com/AmjedAllaya/automexia";
const COMMENT_PREFIX: &str = "Automexia Terminal v";
const COMMENT_SEPARATOR: &str = " source ";

/// The three files of a release, as downloaded.
#[derive(Clone, Copy, Debug)]
pub struct SignedRelease<'a> {
    /// `SHA256SUMS`
    pub checksums: &'a [u8],
    /// `SHA256SUMS.minisig`
    pub signature: &'a [u8],
    /// `release-manifest.json`
    pub manifest: &'a [u8],
}

/// Why a release was refused. Every variant means "do not offer it".
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum VerifyError {
    TooLarge,
    MalformedSignature,
    /// No pinned key verifies the signature.
    UntrustedSignature,
    RevokedKey,
    /// The signing key may not sign this version.
    KeyNotAllowedForVersion,
    /// The signed comment does not name a release.
    UnrecognizedComment,
    MalformedChecksums,
    ManifestDigestMismatch,
    MalformedManifest,
    /// The manifest describes something other than what was signed.
    IdentityMismatch,
    ArtifactMismatch,
    /// A valid release, but not the version that was asked for.
    UnexpectedVersion,
}

impl VerifyError {
    /// The release may be genuine but signed by a key this build does not
    /// accept: a successor it has not learned yet, or a key it no longer
    /// trusts. An earlier release can still verify.
    pub fn is_unaccepted_signer(self) -> bool {
        matches!(
            self,
            Self::UntrustedSignature | Self::RevokedKey | Self::KeyNotAllowedForVersion
        )
    }
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "a release file is larger than allowed",
            Self::MalformedSignature => "the release signature is not readable",
            Self::UntrustedSignature => "the release is not signed by an Automexia key",
            Self::RevokedKey => "the release is signed by a revoked key",
            Self::KeyNotAllowedForVersion => "the signing key may not sign this version",
            Self::UnrecognizedComment => "the signature does not name a release",
            Self::MalformedChecksums => "the checksum list is not in the expected form",
            Self::ManifestDigestMismatch => {
                "the release manifest does not match its signed checksum"
            }
            Self::MalformedManifest => "the release manifest is not readable",
            Self::IdentityMismatch => "the release manifest does not match the signature",
            Self::ArtifactMismatch => {
                "the release manifest does not match the signed checksums"
            }
            Self::UnexpectedVersion => {
                "the downloaded release is not the version that was listed"
            }
        })
    }
}

impl std::error::Error for VerifyError {}

/// One file a verified release offers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Artifact {
    name: String,
    sha256: Digest,
    size: u64,
}

impl Artifact {
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The signed digest every download must match.
    pub fn sha256(&self) -> &Digest {
        &self.sha256
    }

    /// The exact size the download must have.
    pub fn size(&self) -> u64 {
        self.size
    }

    /// Starts checking downloaded bytes against the signed size and digest.
    pub fn check(&self) -> ArtifactCheck {
        ArtifactCheck {
            hasher: Sha256::new(),
            seen: 0,
            sha256: self.sha256,
            size: self.size,
        }
    }
}

/// The running check of one download, fed in the order the bytes arrive.
pub struct ArtifactCheck {
    hasher: Sha256,
    seen: u64,
    sha256: Digest,
    size: u64,
}

impl ArtifactCheck {
    pub fn update(&mut self, bytes: &[u8]) {
        self.seen = self.seen.saturating_add(bytes.len() as u64);
        self.hasher.update(bytes);
    }

    /// Whether exactly the signed bytes were seen.
    pub fn matches(self) -> bool {
        self.seen == self.size && Digest::from(self.hasher.finalize()) == self.sha256
    }
}

/// A release whose signature, identity and file list all agree. It can only be
/// built by [`verify_release`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedRelease {
    version: Version,
    source_commit: String,
    artifacts: Vec<Artifact>,
    /// The signed digest of `update-info.json`, for a release that has one.
    notes: Option<Digest>,
}

impl VerifiedRelease {
    pub(crate) fn notes_digest(&self) -> Option<&Digest> {
        self.notes.as_ref()
    }

    pub fn version(&self) -> Version {
        self.version
    }

    pub fn source_commit(&self) -> &str {
        &self.source_commit
    }

    pub fn artifacts(&self) -> &[Artifact] {
        &self.artifacts
    }

    /// The package for one kind of installation, if the release ships it.
    pub fn package(&self, package: Package) -> Option<&Artifact> {
        let name = package.file_name(self.version);
        self.artifacts.iter().find(|artifact| artifact.name == name)
    }
}

#[cfg(test)]
impl VerifiedRelease {
    /// A release whose signed list names `notes` as its `update-info.json`.
    pub(crate) fn signing_notes(version: &str, commit: &str, notes: &[u8]) -> Self {
        Self {
            version: Version::parse(version).unwrap(),
            source_commit: commit.to_owned(),
            artifacts: Vec::new(),
            notes: Some(Sha256::digest(notes).into()),
        }
    }
}

/// Verifies a downloaded release against the trusted keys.
pub fn verify_release(
    keys: &[ReleaseKey],
    release: SignedRelease<'_>,
) -> Result<VerifiedRelease, VerifyError> {
    if release.checksums.len() > MAX_CHECKSUMS_BYTES
        || release.signature.len() > MAX_SIGNATURE_BYTES
        || release.manifest.len() > MAX_MANIFEST_BYTES
    {
        return Err(VerifyError::TooLarge);
    }
    let text = std::str::from_utf8(release.signature)
        .map_err(|_| VerifyError::MalformedSignature)?;
    let signature =
        Signature::decode(text).map_err(|_| VerifyError::MalformedSignature)?;
    let key = signing_key(keys, release.checksums, &signature)?;
    // Read only after the signature verified: the comment is covered by it.
    let (version, source_commit) = parse_comment(signature.trusted_comment())
        .ok_or(VerifyError::UnrecognizedComment)?;
    if !key_may_sign(key, version) {
        return Err(VerifyError::KeyNotAllowedForVersion);
    }
    let checksums = Checksums::parse(release.checksums)
        .map_err(|_| VerifyError::MalformedChecksums)?;
    bind_manifest(version, source_commit, &checksums, release.manifest)
}

fn signing_key<'a>(
    keys: &'a [ReleaseKey],
    checksums: &[u8],
    signature: &Signature,
) -> Result<&'a ReleaseKey, VerifyError> {
    let mut revoked = false;
    for key in keys {
        let Ok(public) = PublicKey::from_base64(key.public_key) else {
            continue;
        };
        // Legacy signatures, which are not pre-hashed, are never accepted.
        if public.verify(checksums, signature, false).is_ok() {
            if key.revoked {
                revoked = true;
                continue;
            }
            return Ok(key);
        }
    }
    Err(if revoked {
        VerifyError::RevokedKey
    } else {
        VerifyError::UntrustedSignature
    })
}

fn key_may_sign(key: &ReleaseKey, version: Version) -> bool {
    let Ok(first) = Version::parse(key.first_version) else {
        return false;
    };
    let within_last = match key.last_version {
        Some(last) => Version::parse(last).is_ok_and(|last| version <= last),
        None => true,
    };
    version >= first && within_last
}

/// Reads `Automexia Terminal v<version> source <commit>`, the comment the
/// signing job writes.
fn parse_comment(comment: &str) -> Option<(Version, &str)> {
    let rest = comment.strip_prefix(COMMENT_PREFIX)?;
    let (version, commit) = rest.split_once(COMMENT_SEPARATOR)?;
    let version = Version::parse(version).ok()?;
    is_commit(commit).then_some((version, commit))
}

fn is_commit(text: &str) -> bool {
    text.len() == 40
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

#[derive(Deserialize)]
struct Manifest {
    schema: u32,
    project: String,
    version: String,
    tag: String,
    source_commit: String,
    source_repository: String,
    artifacts: Vec<ManifestArtifact>,
}

#[derive(Deserialize)]
struct ManifestArtifact {
    file: String,
    sha256: String,
    size: u64,
}

/// Ties the manifest to the signed identity and the signed digests.
fn bind_manifest(
    version: Version,
    source_commit: &str,
    checksums: &Checksums,
    bytes: &[u8],
) -> Result<VerifiedRelease, VerifyError> {
    let digest: Digest = Sha256::digest(bytes).into();
    if checksums.get(MANIFEST_NAME) != Some(&digest) {
        return Err(VerifyError::ManifestDigestMismatch);
    }
    let manifest: Manifest =
        serde_json::from_slice(bytes).map_err(|_| VerifyError::MalformedManifest)?;
    if manifest.schema != MANIFEST_SCHEMA
        || manifest.project != PROJECT
        || manifest.source_repository != SOURCE_REPOSITORY
        || manifest.version != version.to_string()
        || manifest.tag != version.tag()
        || manifest.source_commit != source_commit
    {
        return Err(VerifyError::IdentityMismatch);
    }
    if manifest.artifacts.is_empty() || manifest.artifacts.len() > MAX_ARTIFACTS {
        return Err(VerifyError::MalformedManifest);
    }
    let mut artifacts: Vec<Artifact> = Vec::with_capacity(manifest.artifacts.len());
    for entry in manifest.artifacts {
        let sha256 = parse_digest(&entry.sha256).ok_or(VerifyError::MalformedManifest)?;
        if !is_plain_file_name(&entry.file)
            || entry.size == 0
            || entry.size > MAX_ARTIFACT_BYTES
            || artifacts.iter().any(|seen| seen.name == entry.file)
        {
            return Err(VerifyError::MalformedManifest);
        }
        if checksums.get(&entry.file) != Some(&sha256) {
            return Err(VerifyError::ArtifactMismatch);
        }
        artifacts.push(Artifact {
            name: entry.file,
            sha256,
            size: entry.size,
        });
    }
    Ok(VerifiedRelease {
        version,
        source_commit: source_commit.to_owned(),
        artifacts,
        notes: checksums.get(NOTES_ASSET).copied(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const COMMIT: &str = "f8d0ed5d617de260a39a8fcc33b42649d8cab33c";
    const FILE: &str = "automexia-1.2.3-linux-debian-ubuntu-x64.deb";
    const DIGEST: &str =
        "31ae0232f9c538d0c7bb3bb596479bc71722afbeeaf2bf8def2290d564b3cecf";

    fn hex(digest: &Digest) -> String {
        digest.iter().map(|byte| format!("{byte:02x}")).collect()
    }

    fn manifest() -> serde_json::Value {
        serde_json::json!({
            "schema": 1,
            "project": "automexia-terminal",
            "version": "1.2.3",
            "tag": "v1.2.3",
            "source_commit": COMMIT,
            "source_repository": "https://github.com/AmjedAllaya/automexia",
            "channel": "ignored: unknown fields are allowed",
            "artifacts": [{"file": FILE, "sha256": DIGEST, "size": 7}],
        })
    }

    /// Binds `manifest` against a checksum list that signs exactly its bytes.
    fn bind(
        manifest: &serde_json::Value,
        listed: &str,
    ) -> Result<VerifiedRelease, VerifyError> {
        let bytes = manifest.to_string().into_bytes();
        let digest: Digest = Sha256::digest(&bytes).into();
        let text = format!("{}  {MANIFEST_NAME}\n{listed}", hex(&digest));
        let checksums = Checksums::parse(text.as_bytes()).unwrap();
        bind_manifest(Version::parse("1.2.3").unwrap(), COMMIT, &checksums, &bytes)
    }

    fn listed() -> String {
        format!("{DIGEST}  {FILE}\n")
    }

    #[test]
    fn a_matching_manifest_is_accepted() {
        let release = bind(&manifest(), &listed()).unwrap();
        assert_eq!(release.artifacts().len(), 1);
        assert_eq!(release.artifacts()[0].size(), 7);
        let package = Package::LinuxDeb(crate::artifact::Arch::X64);
        assert_eq!(release.package(package).map(Artifact::name), Some(FILE));
        assert!(release.package(Package::MacOsDmg).is_none());
    }

    #[test]
    fn every_identity_field_must_match_the_signature() {
        for (field, value) in [
            ("schema", serde_json::json!(2)),
            ("project", serde_json::json!("other")),
            ("version", serde_json::json!("1.2.4")),
            ("tag", serde_json::json!("v1.2.4")),
            ("source_commit", serde_json::json!("0".repeat(40))),
            (
                "source_repository",
                serde_json::json!("https://github.com/someone/fork"),
            ),
        ] {
            let mut value_manifest = manifest();
            value_manifest[field] = value;
            assert_eq!(
                bind(&value_manifest, &listed()),
                Err(VerifyError::IdentityMismatch),
                "{field}"
            );
        }
    }

    #[test]
    fn artifacts_must_appear_in_the_signed_list_with_the_same_digest() {
        assert_eq!(bind(&manifest(), ""), Err(VerifyError::ArtifactMismatch));
        let other = format!("{}  {FILE}\n", "0".repeat(64));
        assert_eq!(
            bind(&manifest(), &other),
            Err(VerifyError::ArtifactMismatch)
        );
    }

    #[test]
    fn only_the_signed_bytes_pass_the_download_check() {
        let artifact = Artifact {
            name: FILE.to_owned(),
            sha256: Sha256::digest(b"package").into(),
            size: 7,
        };
        let passes = |parts: &[&[u8]]| {
            let mut check = artifact.check();
            parts.iter().for_each(|part| check.update(part));
            check.matches()
        };
        assert!(passes(&[b"package"]));
        assert!(passes(&[b"pack", b"", b"age"]));
        assert!(!passes(&[b"packag"]));
        assert!(!passes(&[b"packages"]));
        assert!(!passes(&[b"Package"]));
        assert!(!passes(&[]));
    }

    #[test]
    fn hostile_artifact_entries_are_refused() {
        for artifacts in [
            serde_json::json!([]),
            serde_json::json!([{"file": "../up", "sha256": DIGEST, "size": 7}]),
            serde_json::json!([{"file": FILE, "sha256": "ff", "size": 7}]),
            serde_json::json!([{"file": FILE, "sha256": DIGEST, "size": 0}]),
            serde_json::json!([{"file": FILE, "sha256": DIGEST, "size": MAX_ARTIFACT_BYTES + 1}]),
            serde_json::json!([
                {"file": FILE, "sha256": DIGEST, "size": 7},
                {"file": FILE, "sha256": DIGEST, "size": 7},
            ]),
            serde_json::json!([{"file": FILE, "sha256": DIGEST}]),
            serde_json::json!(vec![
                serde_json::json!({"file": FILE, "sha256": DIGEST, "size": 7});
                MAX_ARTIFACTS + 1
            ]),
        ] {
            let mut value = manifest();
            value["artifacts"] = artifacts.clone();
            assert_eq!(
                bind(&value, &listed()),
                Err(VerifyError::MalformedManifest),
                "{artifacts}"
            );
        }
    }

    #[test]
    fn the_signed_comment_must_name_a_release_exactly() {
        let good = format!("Automexia Terminal v1.2.3-alpha source {COMMIT}");
        let (version, commit) = parse_comment(&good).unwrap();
        assert_eq!(version.to_string(), "1.2.3-alpha");
        assert_eq!(commit, COMMIT);
        for bad in [
            format!("Automexia Linux Early Access v1.2.3 source {COMMIT}"),
            format!("Automexia Terminal 1.2.3 source {COMMIT}"),
            format!("Automexia Terminal v1.2.3 source {COMMIT} extra"),
            format!("Automexia Terminal v1.2.3 source {}", COMMIT.to_uppercase()),
            format!("Automexia Terminal v1.2.3  source {COMMIT}"),
            "Automexia Terminal v1.2.3 source abc".to_owned(),
            String::new(),
        ] {
            assert!(parse_comment(&bad).is_none(), "accepted {bad:?}");
        }
    }

    #[test]
    fn a_key_signs_only_inside_its_version_range() {
        let key = ReleaseKey {
            public_key: "",
            first_version: "1.0.0",
            last_version: Some("1.2.3"),
            revoked: false,
        };
        let allowed = |text: &str| key_may_sign(&key, Version::parse(text).unwrap());
        assert!(!allowed("0.9.9"));
        assert!(!allowed("1.0.0-alpha"));
        assert!(allowed("1.0.0"));
        assert!(allowed("1.2.3"));
        assert!(!allowed("1.2.4-alpha"));
        let broken = ReleaseKey {
            first_version: "not a version",
            ..key
        };
        assert!(!key_may_sign(&broken, Version::parse("1.0.0").unwrap()));
    }
}
