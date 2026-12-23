//! Staging against a tiny signed release held in memory.

mod common;

use std::io;

use automexia_update::notes::parse_kept;
use automexia_update::protocol::{Failure, StageResult};
use automexia_update::Version;
use automexia_update_helper::{stage, FetchError};
use common::*;

fn run(memory: &Memory, copy: &Installed) -> StageResult {
    let installed = Version::parse("1.2.2-alpha").unwrap();
    stage(memory, copy, installed, KEYS).result
}

fn failed(failure: Failure) -> StageResult {
    StageResult::Failed {
        failure,
        retry_after_seconds: None,
    }
}

fn staged() -> StageResult {
    StageResult::Staged {
        version: "1.2.3-alpha".to_owned(),
    }
}

fn expected_download() -> Vec<(String, Vec<u8>)> {
    vec![(TARBALL.to_owned(), TARBALL_BYTES.to_vec())]
}

fn downloads(memory: &Memory) -> usize {
    let package = url(TARBALL);
    memory
        .asked
        .borrow()
        .iter()
        .filter(|asked| **asked == package)
        .count()
}

#[test]
fn the_package_for_this_installation_is_downloaded_and_kept() {
    let (memory, copy) = (release(), Installed::with(LINUX));
    assert_eq!(run(&memory, &copy), staged());
    assert_eq!(copy.kept(), expected_download());
    assert_eq!(downloads(&memory), 1);
    // The signed files are kept with it, so it can be verified again offline.
    let proof = copy.proof.borrow().clone().unwrap();
    assert_eq!(proof.checksums, CHECKSUMS);
    assert_eq!(proof.signature, SIGNATURE);
    assert_eq!(proof.manifest, MANIFEST);
}

#[test]
fn each_installation_gets_its_own_kind_of_package() {
    let (memory, copy) = (release(), Installed::with(WINDOWS));
    assert_eq!(run(&memory, &copy), staged());
    assert_eq!(copy.kept(), [(ZIP.to_owned(), ZIP_BYTES.to_vec())]);
}

#[test]
fn a_verified_download_is_not_fetched_twice() {
    let (memory, copy) = (release(), Installed::holding(LINUX, TARBALL, TARBALL_BYTES));
    assert_eq!(run(&memory, &copy), staged());
    assert_eq!(downloads(&memory), 0);
    assert_eq!(*copy.created.borrow(), 0);
}

#[test]
fn a_changed_or_partial_earlier_download_is_replaced() {
    let mut altered = TARBALL_BYTES.to_vec();
    altered[20] ^= 1;
    let longer = [TARBALL_BYTES, b"plus"].concat();
    for earlier in [&altered[..], &TARBALL_BYTES[..10], &longer] {
        let (memory, copy) = (release(), Installed::holding(LINUX, TARBALL, earlier));
        assert_eq!(run(&memory, &copy), staged());
        assert_eq!(copy.kept(), expected_download());
        assert_eq!(downloads(&memory), 1);
    }
}

#[test]
fn bytes_that_are_not_the_signed_file_are_never_kept() {
    let mut altered = TARBALL_BYTES.to_vec();
    altered[20] ^= 1;
    let longer = [TARBALL_BYTES, b"and more"].concat();
    for (served, failure) in [
        (&altered[..], Failure::DownloadMismatch),
        (b"short", Failure::DownloadMismatch),
        (&longer, Failure::TooLarge),
    ] {
        let (mut memory, copy) = (release(), Installed::with(LINUX));
        memory.serve(&url(TARBALL), served);
        assert_eq!(run(&memory, &copy), failed(failure), "{served:?}");
        assert!(copy.kept().is_empty(), "{served:?}");
    }
}

#[test]
fn an_installation_that_is_updated_by_hand_downloads_nothing() {
    for receipt in [
        None,
        Some("not a receipt"),
        Some(r#"{"schema":9}"#),
        // Packages the release does not hold.
        Some(r#"{"schema":1,"package":"linux-rpm","arch":"x64"}"#),
        Some(r#"{"schema":1,"package":"windows-msi","arch":"arm64"}"#),
        Some(r#"{"schema":1,"package":"linux-portable","arch":"arm64"}"#),
    ] {
        let memory = release();
        let copy = Installed {
            receipt,
            ..Installed::default()
        };
        assert_eq!(
            run(&memory, &copy),
            StageResult::Manual {
                version: "1.2.3-alpha".to_owned()
            },
            "{receipt:?}"
        );
        assert_eq!(*copy.created.borrow(), 0);
        assert_eq!(memory.asked.borrow().len(), 4);
    }
}

#[test]
fn nothing_is_created_without_a_verified_update() {
    let copy = Installed::with(LINUX);
    let installed = Version::parse("1.2.3-alpha").unwrap();
    let current = stage(&release(), &copy, installed, KEYS);
    assert_eq!(current.result, StageResult::Current);

    let mut altered = release();
    altered.serve(&url("release-manifest.json"), b"{}");
    assert_eq!(run(&altered, &copy), failed(Failure::VerificationFailed));
    assert_eq!(*copy.created.borrow(), 0);
}

#[test]
fn storage_and_network_problems_are_told_apart() {
    let busy = Installed {
        create_error: Some(io::ErrorKind::WouldBlock),
        ..Installed::with(LINUX)
    };
    assert_eq!(run(&release(), &busy), failed(Failure::Busy));
    let unwritable = Installed {
        create_error: Some(io::ErrorKind::PermissionDenied),
        ..Installed::with(LINUX)
    };
    assert_eq!(run(&release(), &unwritable), failed(Failure::Storage));
    let unkept = Installed {
        keep_error: true,
        ..Installed::with(LINUX)
    };
    assert_eq!(run(&release(), &unkept), failed(Failure::Storage));
    assert!(unkept.kept().is_empty());

    let mut offline = release();
    offline.fail(TARBALL, FetchError::Unreachable);
    let copy = Installed::with(LINUX);
    assert_eq!(run(&offline, &copy), failed(Failure::Unreachable));
    assert!(copy.kept().is_empty());
}

fn kept_versions(copy: &Installed) -> Vec<String> {
    let notes = copy.notes.borrow().clone().unwrap();
    parse_kept(&notes)
        .unwrap()
        .iter()
        .map(|notes| notes.version().unwrap().to_string())
        .collect()
}

#[test]
fn the_notes_of_every_release_being_crossed_are_kept() {
    let (memory, copy) = (two_releases(), Installed::with(LINUX));
    let installed = Version::parse("1.2.1-alpha").unwrap();
    assert_eq!(stage(&memory, &copy, installed, KEYS).result, staged());
    assert_eq!(kept_versions(&copy), ["1.2.3-alpha", "1.2.2-alpha"]);

    // A release that was already passed is not shown again.
    let (memory, copy) = (two_releases(), Installed::with(LINUX));
    assert_eq!(run(&memory, &copy), staged());
    assert_eq!(kept_versions(&copy), ["1.2.3-alpha"]);
}

#[test]
fn unreadable_notes_never_stop_an_update() {
    let installed = Version::parse("1.2.1-alpha").unwrap();
    let altered = [NOTES, b" "].concat();
    for newest in [None, Some(&altered[..])] {
        let (mut memory, copy) = (two_releases(), Installed::with(LINUX));
        match newest {
            Some(bytes) => memory.serve(&url("update-info.json"), bytes),
            None => memory.fail("update-info.json", FetchError::Unreachable),
        }
        assert_eq!(stage(&memory, &copy, installed, KEYS).result, staged());
        let expected: &[&str] = match newest {
            // Only the unsigned file is left out.
            Some(_) => &["1.2.2-alpha"],
            None => &[],
        };
        assert_eq!(kept_versions(&copy), expected);
        assert_eq!(copy.kept(), expected_download());
    }

    let copy = Installed {
        notes_error: true,
        ..Installed::with(LINUX)
    };
    assert_eq!(run(&release(), &copy), staged());
    assert_eq!(copy.kept(), expected_download());
}
