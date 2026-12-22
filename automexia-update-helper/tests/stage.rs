//! Staging against a tiny release held in memory. Its files were signed with a
//! throwaway key that was discarded after signing.

mod common;

use std::cell::RefCell;
use std::io::{self, Read, Write};
use std::rc::Rc;

use automexia_update::discovery::{RELEASES_API_URL, SIGNED_FILES};
use automexia_update::protocol::{Failure, StageResult};
use automexia_update::{ReleaseKey, Version};
use automexia_update_helper::{stage, Download, FetchError, Installation};
use common::Memory;

const KEYS: &[ReleaseKey] = &[ReleaseKey {
    public_key: "RWQPEJzsXcYxz/35cF6e6d5tHJLOtZYUOqAdWXFDqnf9yQ2INn7P4+5z",
    first_version: "1.0.0-alpha",
    last_version: None,
    revoked: false,
}];
const CHECKSUMS: &[u8] = include_bytes!("fixtures/throwaway-release/SHA256SUMS");
const SIGNATURE: &[u8] = include_bytes!("fixtures/throwaway-release/SHA256SUMS.minisig");
const MANIFEST: &[u8] =
    include_bytes!("fixtures/throwaway-release/release-manifest.json");
const TAG: &str = "v1.2.3-alpha";
const MSI: &str = "automexia-1.2.3-alpha-windows-x64-installer.msi";
const PACKAGE: &[u8] = b"fake msi package\n";
const RECEIPT: &str = r#"{"schema":1,"package":"windows-msi","arch":"x64"}"#;

fn url(name: &str) -> String {
    format!("https://github.com/AmjedAllaya/automexia/releases/download/{TAG}/{name}")
}

fn release() -> Memory {
    let assets: Vec<String> = SIGNED_FILES
        .iter()
        .map(|name| format!(r#"{{"name":"{name}","state":"uploaded"}}"#))
        .collect();
    let listing = format!(
        r#"[{{"tag_name":"{TAG}","draft":false,"assets":[{}]}}]"#,
        assets.join(",")
    );
    let mut memory = Memory::default();
    memory.serve(RELEASES_API_URL, listing.as_bytes());
    for (name, bytes) in SIGNED_FILES.iter().zip([CHECKSUMS, SIGNATURE, MANIFEST]) {
        memory.serve(&url(name), bytes);
    }
    memory.serve(&url(MSI), PACKAGE);
    memory
}

/// Kept downloads as name and bytes, shared with the download that adds one.
type Kept = Rc<RefCell<Vec<(String, Vec<u8>)>>>;

/// What the installation holds and what it was asked to do.
#[derive(Default)]
struct Installed {
    receipt: Option<&'static str>,
    kept: Kept,
    created: RefCell<usize>,
    create_error: Option<io::ErrorKind>,
    keep_error: bool,
}

impl Installed {
    fn msi() -> Self {
        Self {
            receipt: Some(RECEIPT),
            ..Self::default()
        }
    }

    fn holding(bytes: &[u8]) -> Self {
        let copy = Self::msi();
        copy.kept
            .borrow_mut()
            .push((MSI.to_owned(), bytes.to_vec()));
        copy
    }

    fn kept(&self) -> Vec<(String, Vec<u8>)> {
        self.kept.borrow().clone()
    }
}

impl Installation for Installed {
    fn receipt(&self) -> io::Result<Option<Vec<u8>>> {
        Ok(self.receipt.map(|text| text.as_bytes().to_vec()))
    }

    fn staged(&self, name: &str) -> io::Result<Option<Box<dyn Read>>> {
        Ok(self
            .kept
            .borrow()
            .iter()
            .find(|(kept, _)| kept == name)
            .map(|(_, bytes)| Box::new(io::Cursor::new(bytes.clone())) as Box<dyn Read>))
    }

    fn create(&self, name: &str) -> io::Result<Box<dyn Download>> {
        if let Some(kind) = self.create_error {
            return Err(kind.into());
        }
        *self.created.borrow_mut() += 1;
        self.kept.borrow_mut().clear();
        Ok(Box::new(Partial {
            name: name.to_owned(),
            bytes: Vec::new(),
            kept: Rc::clone(&self.kept),
            fail: self.keep_error,
        }))
    }
}

struct Partial {
    name: String,
    bytes: Vec<u8>,
    kept: Kept,
    fail: bool,
}

impl Write for Partial {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // A short write, which the caller has to finish.
        let taken = bytes.len().min(3);
        self.bytes.extend_from_slice(&bytes[..taken]);
        Ok(taken)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Download for Partial {
    fn keep(self: Box<Self>) -> io::Result<()> {
        if self.fail {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.kept.borrow_mut().push((self.name, self.bytes));
        Ok(())
    }
}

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

fn expected() -> Vec<(String, Vec<u8>)> {
    vec![(MSI.to_owned(), PACKAGE.to_vec())]
}

fn downloads(memory: &Memory) -> usize {
    let package = url(MSI);
    memory
        .asked
        .borrow()
        .iter()
        .filter(|asked| **asked == package)
        .count()
}

#[test]
fn the_package_for_this_installation_is_downloaded_and_kept() {
    let (memory, copy) = (release(), Installed::msi());
    assert_eq!(run(&memory, &copy), staged());
    assert_eq!(copy.kept(), expected());
    assert_eq!(downloads(&memory), 1);
}

#[test]
fn a_verified_download_is_not_fetched_twice() {
    let (memory, copy) = (release(), Installed::holding(PACKAGE));
    assert_eq!(run(&memory, &copy), staged());
    assert_eq!(downloads(&memory), 0);
    assert_eq!(*copy.created.borrow(), 0);
}

#[test]
fn a_changed_or_partial_earlier_download_is_replaced() {
    for earlier in [
        &b"fake msi packagX\n"[..],
        b"fake msi",
        b"fake msi package\nplus",
    ] {
        let (memory, copy) = (release(), Installed::holding(earlier));
        assert_eq!(run(&memory, &copy), staged());
        assert_eq!(copy.kept(), expected());
        assert_eq!(downloads(&memory), 1);
    }
}

#[test]
fn bytes_that_are_not_the_signed_file_are_never_kept() {
    for (served, failure) in [
        (&b"evil msi package\n"[..], Failure::DownloadMismatch),
        (b"short", Failure::DownloadMismatch),
        (b"fake msi package\nand more", Failure::TooLarge),
    ] {
        let (mut memory, copy) = (release(), Installed::msi());
        memory.serve(&url(MSI), served);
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
        // Signed releases that do not ship this installation's kind of package.
        Some(r#"{"schema":1,"package":"macos-dmg"}"#),
        Some(r#"{"schema":1,"package":"windows-msi","arch":"arm64"}"#),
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
    let copy = Installed::msi();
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
        ..Installed::msi()
    };
    assert_eq!(run(&release(), &busy), failed(Failure::Busy));
    let unwritable = Installed {
        create_error: Some(io::ErrorKind::PermissionDenied),
        ..Installed::msi()
    };
    assert_eq!(run(&release(), &unwritable), failed(Failure::Storage));
    let unkept = Installed {
        keep_error: true,
        ..Installed::msi()
    };
    assert_eq!(run(&release(), &unkept), failed(Failure::Storage));
    assert!(unkept.kept().is_empty());

    let mut offline = release();
    offline.fail(MSI, FetchError::Unreachable);
    let copy = Installed::msi();
    assert_eq!(run(&offline, &copy), failed(Failure::Unreachable));
    assert!(copy.kept().is_empty());
}
