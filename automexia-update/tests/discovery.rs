//! The listing only proposes: ordering, filtering, addresses and the check that
//! the served files are the proposed version.

use automexia_update::discovery::{MAX_LISTING_BYTES, SIGNED_FILES};
use automexia_update::{
    newest_update, updates, Candidate, Channel, ListingError, SignedRelease, VerifyError,
    Version, RELEASE_KEYS,
};
use proptest::prelude::*;
use serde_json::{json, Value};

fn version(text: &str) -> Version {
    Version::parse(text).unwrap()
}

/// A release entry shaped like the public API's, with all signed files.
fn release(tag: &str) -> Value {
    let assets: Vec<Value> = SIGNED_FILES
        .iter()
        .map(|name| json!({"name": name, "state": "uploaded", "size": 1}))
        .collect();
    json!({"tag_name": tag, "draft": false, "prerelease": true, "assets": assets, "body": "notes"})
}

fn newest(releases: &[Value], installed: &str) -> Option<String> {
    let listing = serde_json::to_vec(releases).unwrap();
    let installed = version(installed);
    newest_update(&listing, installed, Channel::of(installed))
        .unwrap()
        .map(|candidate| candidate.version().to_string())
}

#[test]
fn the_newest_release_wins_whatever_the_order() {
    let releases = [
        release("v0.0.6-alpha"),
        release("v0.0.8-alpha"),
        release("0.0.1_alpha"),
        release("v0.0.7-alpha"),
    ];
    assert_eq!(
        newest(&releases, "0.0.5-alpha").as_deref(),
        Some("0.0.8-alpha")
    );
    assert_eq!(newest(&releases, "0.0.8-alpha"), None);
    assert_eq!(newest(&releases, "0.1.0-alpha"), None);
}

#[test]
fn every_newer_release_is_listed_once_newest_first() {
    let releases = [
        release("v0.0.6-alpha"),
        release("v0.0.8-alpha"),
        release("v0.0.5-alpha"),
        release("v0.0.7-alpha"),
        release("v0.0.8-alpha"),
    ];
    let listing = serde_json::to_vec(&releases).unwrap();
    let installed = version("0.0.5-alpha");
    let newer: Vec<String> = updates(&listing, installed, Channel::of(installed))
        .unwrap()
        .into_iter()
        .map(|candidate| candidate.version().to_string())
        .collect();
    assert_eq!(newer, ["0.0.8-alpha", "0.0.7-alpha", "0.0.6-alpha"]);
}

#[test]
fn a_stable_build_is_not_offered_an_alpha() {
    let releases = [release("v1.3.0-alpha"), release("v1.2.4")];
    assert_eq!(newest(&releases, "1.2.3").as_deref(), Some("1.2.4"));
    assert_eq!(newest(&releases, "1.2.4"), None);
}

#[test]
fn unusable_entries_are_skipped() {
    let mut draft = release("v9.0.0");
    draft["draft"] = json!(true);
    let mut unsigned = release("v9.0.1");
    unsigned["assets"].as_array_mut().unwrap().remove(1);
    let mut uploading = release("v9.0.2");
    uploading["assets"][0]["state"] = json!("starter");
    let releases = [
        draft,
        unsigned,
        uploading,
        release("v9.0.3-rc1"),
        release("nightly"),
        release("v0.0.7-alpha"),
    ];
    assert_eq!(
        newest(&releases, "0.0.6-alpha").as_deref(),
        Some("0.0.7-alpha")
    );
}

#[test]
fn boundary_and_malformed_listings_are_refused() {
    let installed = version("0.0.1-alpha");
    let check = |bytes: &[u8]| newest_update(bytes, installed, Channel::Alpha);
    assert_eq!(check(b"[]"), Ok(None));
    for bytes in [
        &b""[..],
        b"{}",
        b"[1]",
        br#"[{"tag_name":"v1.0.0"}]"#,
        b"<html>",
    ] {
        assert_eq!(check(bytes), Err(ListingError::Malformed));
    }
    assert_eq!(
        check(&vec![b' '; MAX_LISTING_BYTES + 1]),
        Err(ListingError::TooLarge)
    );
    let many = serde_json::to_vec(&vec![release("v1.0.0"); 101]).unwrap();
    assert_eq!(check(&many), Err(ListingError::TooLarge));
    let mut crowded = release("v1.0.0");
    crowded["assets"] = json!(vec![json!({"name": "x", "state": "uploaded"}); 101]);
    let crowded = serde_json::to_vec(&[crowded]).unwrap();
    assert_eq!(check(&crowded), Err(ListingError::TooLarge));
}

fn candidate(tag: &str, installed: &str) -> Candidate {
    let listing = serde_json::to_vec(&[release(tag)]).unwrap();
    newest_update(&listing, version(installed), Channel::Alpha)
        .unwrap()
        .unwrap()
}

#[test]
fn addresses_come_from_the_repository_and_tag_only() {
    let candidate = candidate("v0.0.6-alpha", "0.0.5-alpha");
    assert_eq!(
        Candidate::release_page(candidate.version()),
        "https://github.com/AmjedAllaya/automexia/releases/tag/v0.0.6-alpha"
    );
    assert_eq!(
        candidate.asset_url("SHA256SUMS").as_deref(),
        Some("https://github.com/AmjedAllaya/automexia/releases/download/v0.0.6-alpha/SHA256SUMS")
    );
    for name in ["", "../x", "a/b", "?q", "a#b", "a%2F"] {
        assert_eq!(candidate.asset_url(name), None, "{name}");
    }
}

fn published() -> SignedRelease<'static> {
    SignedRelease {
        checksums: include_bytes!("fixtures/v0.0.6-alpha/SHA256SUMS"),
        signature: include_bytes!("fixtures/v0.0.6-alpha/SHA256SUMS.minisig"),
        manifest: include_bytes!("fixtures/v0.0.6-alpha/release-manifest.json"),
    }
}

#[test]
fn an_older_signed_release_cannot_stand_in_for_a_newer_one() {
    let listed = candidate("v0.0.6-alpha", "0.0.5-alpha");
    assert!(listed.verify(RELEASE_KEYS, published()).is_ok());
    let replayed = candidate("v0.0.7-alpha", "0.0.5-alpha");
    assert_eq!(
        replayed.verify(RELEASE_KEYS, published()),
        Err(VerifyError::UnexpectedVersion)
    );
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic(bytes in proptest::collection::vec(any::<u8>(), 0..2048)) {
        let _ = newest_update(&bytes, version("0.0.1-alpha"), Channel::Alpha);
    }
}
