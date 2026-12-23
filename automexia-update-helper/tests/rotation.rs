//! The signing key drill: the procedures in `docs/RELEASE-TRUST.md`, run against
//! releases signed by two keys that were discarded after signing.
//!
//! 1.1.0 is signed by the current key, 1.2.0 by its successor, and 1.3.0 by the
//! current key again, as a stolen copy of it would after the change.

mod common;

use automexia_update::discovery::{RELEASES_API_URL, SIGNED_FILES};
use automexia_update::protocol::{CheckResult, Failure};
use automexia_update::{ReleaseKey, Version};
use automexia_update_helper::check;
use common::{tagged_url, Memory};

const CURRENT: ReleaseKey = ReleaseKey {
    public_key: "RWSR6walu8uye2mibKFE5sAOKkqyi5a7Nz7OQkSdzmIOfofsVb0uyzzx",
    first_version: "1.0.0-alpha",
    last_version: None,
    revoked: false,
};
const SUCCESSOR: ReleaseKey = ReleaseKey {
    public_key: "RWTcHL8A14zTTobs11zAZwllWrrFxqL8hxJC3zUK/1ZgZF8vqy4R0kmf",
    first_version: "1.1.0-alpha",
    last_version: None,
    revoked: false,
};
/// The current key once a build knows 1.1.0 was the last it signs.
const RETIRED: ReleaseKey = ReleaseKey {
    last_version: Some("1.1.0-alpha"),
    ..CURRENT
};

macro_rules! release {
    ($version:literal) => {
        (
            concat!("v", $version),
            [
                include_bytes!(concat!("fixtures/rotation/", $version, "/SHA256SUMS"))
                    as &[u8],
                include_bytes!(concat!(
                    "fixtures/rotation/",
                    $version,
                    "/SHA256SUMS.minisig"
                )),
                include_bytes!(concat!(
                    "fixtures/rotation/",
                    $version,
                    "/release-manifest.json"
                )),
            ],
        )
    };
}

type Release = (&'static str, [&'static [u8]; 3]);
const BRIDGE: Release = release!("1.1.0-alpha");
const AFTER_CHANGE: Release = release!("1.2.0-alpha");
const FORGED: Release = release!("1.3.0-alpha");

fn publishing(releases: &[Release]) -> Memory {
    let assets: Vec<String> = SIGNED_FILES
        .iter()
        .map(|name| format!(r#"{{"name":"{name}","state":"uploaded"}}"#))
        .collect();
    let listed: Vec<String> = releases
        .iter()
        .map(|(tag, _)| {
            format!(
                r#"{{"tag_name":"{tag}","draft":false,"assets":[{}]}}"#,
                assets.join(",")
            )
        })
        .collect();
    let mut memory = Memory::default();
    memory.serve(
        RELEASES_API_URL,
        format!("[{}]", listed.join(",")).as_bytes(),
    );
    for (tag, files) in releases {
        for (name, bytes) in SIGNED_FILES.iter().zip(files) {
            memory.serve(&tagged_url(tag, name), bytes);
        }
    }
    memory
}

/// The version a build with `keys` is offered, or `None` when the check fails
/// its signature checks.
fn offered(memory: &Memory, installed: &str, keys: &[ReleaseKey]) -> Option<String> {
    let installed = Version::parse(installed).unwrap();
    match check(memory, installed, keys).result {
        CheckResult::Available { version, .. } => Some(version),
        CheckResult::Failed {
            failure: Failure::VerificationFailed,
            ..
        } => None,
        other => panic!("unexpected answer: {other:?}"),
    }
}

#[test]
fn a_planned_change_reaches_an_older_copy_in_two_steps() {
    let published = publishing(&[AFTER_CHANGE, BRIDGE]);
    // A copy from before the successor was pinned passes over what it cannot
    // verify and takes the release that carries the successor.
    assert_eq!(
        offered(&published, "1.0.0-alpha", &[CURRENT]).as_deref(),
        Some("1.1.0-alpha")
    );
    // That release knows both keys, so the next check reaches the newest one.
    assert_eq!(
        offered(&published, "1.1.0-alpha", &[RETIRED, SUCCESSOR]).as_deref(),
        Some("1.2.0-alpha")
    );
}

#[test]
fn a_retired_key_cannot_sign_a_newer_release() {
    let published = publishing(&[FORGED, AFTER_CHANGE, BRIDGE]);
    for old in [
        RETIRED,
        ReleaseKey {
            revoked: true,
            ..CURRENT
        },
    ] {
        assert_eq!(
            offered(&published, "1.1.0-alpha", &[old, SUCCESSOR]).as_deref(),
            Some("1.2.0-alpha")
        );
    }
    let forged_only = publishing(&[FORGED]);
    assert_eq!(
        offered(&forged_only, "1.1.0-alpha", &[RETIRED, SUCCESSOR]),
        None
    );
}

#[test]
fn a_standby_key_takes_over_from_a_lost_one_without_a_step() {
    let published = publishing(&[AFTER_CHANGE]);
    assert_eq!(
        offered(&published, "1.0.0-alpha", &[CURRENT, SUCCESSOR]).as_deref(),
        Some("1.2.0-alpha")
    );
    // Without one, the copy has to be replaced by hand.
    assert_eq!(offered(&published, "1.0.0-alpha", &[CURRENT]), None);
}

#[test]
fn a_damaged_release_is_reported_and_not_passed_over() {
    let mut published = publishing(&[AFTER_CHANGE, BRIDGE]);
    let mut altered = AFTER_CHANGE.1[2].to_vec();
    altered.push(b' ');
    published.serve(
        &tagged_url(AFTER_CHANGE.0, "release-manifest.json"),
        &altered,
    );
    assert_eq!(
        offered(&published, "1.0.0-alpha", &[CURRENT, SUCCESSOR]),
        None
    );
}

#[test]
fn the_search_for_a_known_signer_is_bounded() {
    let tags: Vec<String> = (2..14).map(|minor| format!("v1.{minor}.0-alpha")).collect();
    let releases: Vec<Release> = tags
        .iter()
        .map(|tag| (&*tag.clone().leak(), AFTER_CHANGE.1))
        .collect();
    let published = publishing(&releases);
    assert_eq!(offered(&published, "1.0.0-alpha", &[CURRENT]), None);
    // The list, then three files for each of ten releases.
    assert_eq!(published.asked.borrow().len(), 1 + 3 * 10);
}
