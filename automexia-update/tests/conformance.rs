//! The library and the release tooling read the same vectors, so they cannot
//! disagree about which release is newer or what a package is called.
//! `tools/ci/test_update_conformance.py` checks the Python side.

use automexia_update::{Arch, Channel, Package, Version, RELEASE_KEYS};
use proptest::prelude::*;
use serde_json::Value;

fn vectors() -> Value {
    serde_json::from_str(include_str!("fixtures/release-conformance.json")).unwrap()
}

fn strings(value: &Value) -> Vec<&str> {
    let list = value.as_array().unwrap();
    assert!(!list.is_empty());
    list.iter().map(|item| item.as_str().unwrap()).collect()
}

fn version(text: &str) -> Version {
    Version::parse(text).unwrap_or_else(|error| panic!("{text}: {error}"))
}

#[test]
fn pinned_key_is_the_published_one() {
    assert_eq!(
        RELEASE_KEYS[0].public_key,
        vectors()["public_key"].as_str().unwrap()
    );
}

#[test]
fn versions_parse_print_and_order_like_the_release_tooling() {
    let vectors = vectors();
    for text in strings(&vectors["invalid_versions"]) {
        assert!(Version::parse(text).is_err(), "accepted {text:?}");
    }
    let ordered = strings(&vectors["ordered_versions"]);
    for text in &ordered {
        assert_eq!(version(text).to_string(), *text);
    }
    for pair in ordered.windows(2) {
        assert!(version(pair[0]) < version(pair[1]), "{pair:?}");
    }
}

#[test]
fn tags_round_trip() {
    let vectors = vectors();
    for (text, tag) in vectors["tags"].as_object().unwrap() {
        let tag = tag.as_str().unwrap();
        assert_eq!(version(text).tag(), tag);
        assert_eq!(Version::from_tag(tag), Some(version(text)));
    }
    for tag in strings(&vectors["rejected_tags"]) {
        assert_eq!(Version::from_tag(tag), None, "accepted {tag:?}");
    }
}

#[test]
fn package_names_match_the_release_assets() {
    let vectors = vectors();
    let release = version(vectors["package_version"].as_str().unwrap());
    let packages = [Arch::X64, Arch::Arm64]
        .into_iter()
        .flat_map(|arch| {
            [
                Package::WindowsMsi(arch),
                Package::WindowsPortable(arch),
                Package::LinuxDeb(arch),
                Package::LinuxRpm(arch),
                Package::LinuxPortable(arch),
            ]
        })
        .chain([Package::MacOsDmg]);
    let mut names: Vec<String> =
        packages.map(|package| package.file_name(release)).collect();
    let mut expected: Vec<&str> = strings(&vectors["package_names"]);
    names.sort();
    expected.sort_unstable();
    assert_eq!(names, expected);
}

#[test]
fn only_a_strictly_newer_release_on_the_channel_is_an_update() {
    let alpha = version("1.2.3-alpha");
    let stable = version("1.2.3");
    assert_eq!(Channel::of(alpha), Channel::Alpha);
    assert_eq!(Channel::of(stable), Channel::Stable);
    assert!(Channel::Alpha.offers(alpha, stable));
    assert!(Channel::Alpha.offers(alpha, version("1.2.4-alpha")));
    assert!(!Channel::Alpha.offers(alpha, alpha));
    assert!(!Channel::Alpha.offers(stable, alpha));
    assert!(Channel::Stable.offers(stable, version("1.2.4")));
    assert!(!Channel::Stable.offers(stable, version("1.3.0-alpha")));
}

proptest! {
    #[test]
    fn any_text_parses_without_panicking(text in ".{0,64}") {
        if let Ok(parsed) = Version::parse(&text) {
            prop_assert_eq!(parsed.to_string(), text.as_str());
        }
        let _ = Version::from_tag(&text);
    }

    #[test]
    fn printed_versions_parse_back(
        major in 0_u32..=255,
        minor in 0_u32..=255,
        patch in 0_u32..=65_535,
        alpha in any::<bool>(),
    ) {
        let suffix = if alpha { "-alpha" } else { "" };
        let text = format!("{major}.{minor}.{patch}{suffix}");
        let parsed = version(&text);
        prop_assert_eq!(parsed.to_string(), text);
        prop_assert_eq!(Version::from_tag(&parsed.tag()), Some(parsed));
    }
}
