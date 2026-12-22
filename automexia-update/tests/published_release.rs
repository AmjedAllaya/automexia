//! Verifies the files of a real published release, byte for byte, then shows
//! that each way of tampering with them is refused.
//!
//! The fixtures are the public `SHA256SUMS`, its signature and the manifest of
//! an earlier alpha. They never change, so these tests stay valid when the
//! product version moves on.

use automexia_update::{
    verify_release, Arch, Package, ReleaseKey, SignedRelease, VerifiedRelease,
    VerifyError, RELEASE_KEYS,
};

const CHECKSUMS: &[u8] = include_bytes!("fixtures/v0.0.6-alpha/SHA256SUMS");
const SIGNATURE: &str = include_str!("fixtures/v0.0.6-alpha/SHA256SUMS.minisig");
const MANIFEST: &str = include_str!("fixtures/v0.0.6-alpha/release-manifest.json");

fn published() -> SignedRelease<'static> {
    SignedRelease {
        checksums: CHECKSUMS,
        signature: SIGNATURE.as_bytes(),
        manifest: MANIFEST.as_bytes(),
    }
}

fn verify(release: SignedRelease<'_>) -> Result<VerifiedRelease, VerifyError> {
    verify_release(RELEASE_KEYS, release)
}

fn verify_with(key: ReleaseKey) -> Result<VerifiedRelease, VerifyError> {
    verify_release(&[key], published())
}

fn pinned() -> ReleaseKey {
    RELEASE_KEYS[0]
}

#[test]
fn a_published_release_verifies() {
    let release = verify(published()).unwrap();
    assert_eq!(release.version().to_string(), "0.0.6-alpha");
    assert_eq!(
        release.source_commit(),
        "f8d0ed5d617de260a39a8fcc33b42649d8cab33c"
    );
    assert_eq!(release.artifacts().len(), 13);
    for arch in [Arch::X64, Arch::Arm64] {
        for package in [
            Package::WindowsMsi(arch),
            Package::WindowsPortable(arch),
            Package::LinuxDeb(arch),
            Package::LinuxRpm(arch),
            Package::LinuxPortable(arch),
            Package::MacOsDmg,
        ] {
            let artifact = release.package(package).unwrap();
            assert!(artifact.size() > 0);
        }
    }
}

#[test]
fn a_changed_checksum_list_breaks_the_signature() {
    let mut checksums = CHECKSUMS.to_vec();
    checksums[0] = if checksums[0] == b'0' { b'1' } else { b'0' };
    let release = SignedRelease {
        checksums: &checksums,
        ..published()
    };
    assert_eq!(verify(release), Err(VerifyError::UntrustedSignature));
}

#[test]
fn the_version_in_the_signed_comment_cannot_be_changed() {
    let signature = SIGNATURE.replace("v0.0.6-alpha", "v0.0.7-alpha");
    assert_ne!(signature, SIGNATURE);
    let release = SignedRelease {
        signature: signature.as_bytes(),
        ..published()
    };
    assert_eq!(verify(release), Err(VerifyError::UntrustedSignature));
}

#[test]
fn a_signature_relabelled_as_legacy_is_refused() {
    // "RUT" begins the pre-hashed form; "RWT" claims the older, unhashed one,
    // which the verifier is told never to accept.
    let signature = SIGNATURE.replacen("\nRUT", "\nRWT", 1);
    assert_ne!(signature, SIGNATURE);
    let release = SignedRelease {
        signature: signature.as_bytes(),
        ..published()
    };
    assert_eq!(verify(release), Err(VerifyError::UntrustedSignature));
}

#[test]
fn a_truncated_or_binary_signature_is_refused() {
    for signature in [&b""[..], &SIGNATURE.as_bytes()[..60], &[0xff, 0xfe, 0x00]] {
        let release = SignedRelease {
            signature,
            ..published()
        };
        assert_eq!(verify(release), Err(VerifyError::MalformedSignature));
    }
}

#[test]
fn a_changed_manifest_no_longer_matches_its_signed_digest() {
    let manifest = MANIFEST.replacen("\"size\": ", "\"size\": 1", 1);
    assert_ne!(manifest, MANIFEST);
    let release = SignedRelease {
        manifest: manifest.as_bytes(),
        ..published()
    };
    assert_eq!(verify(release), Err(VerifyError::ManifestDigestMismatch));
}

#[test]
fn only_a_pinned_key_is_trusted() {
    // A different, well-formed public key.
    let other = ReleaseKey {
        public_key: "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3",
        ..pinned()
    };
    assert_eq!(verify_with(other), Err(VerifyError::UntrustedSignature));
    assert_eq!(
        verify_release(&[], published()),
        Err(VerifyError::UntrustedSignature)
    );
}

#[test]
fn a_revoked_key_is_refused() {
    let revoked = ReleaseKey {
        revoked: true,
        ..pinned()
    };
    assert_eq!(verify_with(revoked), Err(VerifyError::RevokedKey));
}

#[test]
fn a_key_outside_its_version_range_is_refused() {
    for key in [
        ReleaseKey {
            first_version: "0.0.7-alpha",
            ..pinned()
        },
        ReleaseKey {
            last_version: Some("0.0.5-alpha"),
            ..pinned()
        },
    ] {
        assert_eq!(verify_with(key), Err(VerifyError::KeyNotAllowedForVersion));
    }
}

#[test]
fn oversized_files_are_refused_before_any_work() {
    let large = vec![b'a'; automexia_update::release::MAX_MANIFEST_BYTES + 1];
    for release in [
        SignedRelease {
            checksums: &large,
            ..published()
        },
        SignedRelease {
            signature: &large,
            ..published()
        },
        SignedRelease {
            manifest: &large,
            ..published()
        },
    ] {
        assert_eq!(verify(release), Err(VerifyError::TooLarge));
    }
}
