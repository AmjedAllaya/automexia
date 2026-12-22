//! A whole check against files held in memory, using a published release's own
//! signed files.

use std::cell::RefCell;
use std::collections::HashMap;

use automexia_update::discovery::{RELEASES_API_URL, SIGNED_FILES};
use automexia_update::protocol::{CheckReport, CheckResult, Failure};
use automexia_update::{Version, RELEASE_KEYS};
use automexia_update_helper::{check, Fetch, FetchError};

const CHECKSUMS: &[u8] =
    include_bytes!("../../automexia-update/tests/fixtures/v0.0.6-alpha/SHA256SUMS");
const SIGNATURE: &[u8] = include_bytes!(
    "../../automexia-update/tests/fixtures/v0.0.6-alpha/SHA256SUMS.minisig"
);
const MANIFEST: &[u8] = include_bytes!(
    "../../automexia-update/tests/fixtures/v0.0.6-alpha/release-manifest.json"
);

#[derive(Default)]
struct Memory {
    files: HashMap<String, Result<Vec<u8>, FetchError>>,
    asked: RefCell<Vec<String>>,
}

impl Memory {
    /// A listing of one release, serving the v0.0.6-alpha files under its tag.
    fn publishing(tag: &str) -> Self {
        let assets: Vec<String> = SIGNED_FILES
            .iter()
            .map(|name| format!(r#"{{"name":"{name}","state":"uploaded"}}"#))
            .collect();
        let listing = format!(
            r#"[{{"tag_name":"{tag}","draft":false,"assets":[{}]}}]"#,
            assets.join(",")
        );
        let mut memory = Self::default();
        memory.serve(RELEASES_API_URL, listing.as_bytes());
        let base =
            format!("https://github.com/AmjedAllaya/automexia/releases/download/{tag}");
        for (name, bytes) in SIGNED_FILES.iter().zip([CHECKSUMS, SIGNATURE, MANIFEST]) {
            memory.serve(&format!("{base}/{name}"), bytes);
        }
        memory
    }

    fn serve(&mut self, url: &str, bytes: &[u8]) {
        self.files.insert(url.to_owned(), Ok(bytes.to_vec()));
    }

    fn fail(&mut self, url_end: &str, error: FetchError) {
        for (url, answer) in &mut self.files {
            if url.ends_with(url_end) {
                *answer = Err(error);
            }
        }
    }
}

impl Fetch for Memory {
    fn get(&self, url: &str, limit: usize) -> Result<Vec<u8>, FetchError> {
        self.asked.borrow_mut().push(url.to_owned());
        let body = self
            .files
            .get(url)
            .cloned()
            .unwrap_or(Err(FetchError::Status(404)))?;
        if body.len() > limit {
            return Err(FetchError::TooLarge);
        }
        Ok(body)
    }
}

fn run(memory: &Memory, installed: &str) -> CheckResult {
    let installed = Version::parse(installed).unwrap();
    let report = check(memory, installed, RELEASE_KEYS);
    // Whatever happens, the terminal must be able to read the answer.
    let line = serde_json::to_vec(&report).unwrap();
    assert_eq!(CheckReport::parse(&line).as_ref(), Ok(&report));
    report.result
}

fn failed(failure: Failure) -> CheckResult {
    CheckResult::Failed {
        failure,
        retry_after_seconds: None,
    }
}

#[test]
fn a_newer_signed_release_is_reported() {
    let memory = Memory::publishing("v0.0.6-alpha");
    let CheckResult::Available {
        version,
        source_commit,
    } = run(&memory, "0.0.5-alpha")
    else {
        panic!("the published release was not offered");
    };
    assert_eq!(version, "0.0.6-alpha");
    assert_eq!(source_commit.len(), 40);
    let asked = memory.asked.borrow();
    assert_eq!(asked.len(), 4, "{asked:?}");
    assert_eq!(asked[0], RELEASES_API_URL);
}

#[test]
fn a_current_build_downloads_only_the_list() {
    let memory = Memory::publishing("v0.0.6-alpha");
    assert_eq!(run(&memory, "0.0.6-alpha"), CheckResult::Current);
    assert_eq!(*memory.asked.borrow(), [RELEASES_API_URL]);
}

#[test]
fn a_release_that_does_not_verify_is_not_offered() {
    // The list claims a version the signed files are not.
    let replayed = Memory::publishing("v0.0.9-alpha");
    assert_eq!(
        run(&replayed, "0.0.5-alpha"),
        failed(Failure::VerificationFailed)
    );

    let mut altered = Memory::publishing("v0.0.6-alpha");
    let mut manifest = MANIFEST.to_vec();
    manifest.push(b' ');
    altered.serve(
        "https://github.com/AmjedAllaya/automexia/releases/download/v0.0.6-alpha/release-manifest.json",
        &manifest,
    );
    assert_eq!(
        run(&altered, "0.0.5-alpha"),
        failed(Failure::VerificationFailed)
    );
}

#[test]
fn network_failures_are_reported_as_what_they_were() {
    let cases = [
        (FetchError::Unreachable, Failure::Unreachable),
        (
            FetchError::UntrustedConnection,
            Failure::UntrustedConnection,
        ),
        (FetchError::Refused, Failure::Refused),
        (FetchError::TooLarge, Failure::TooLarge),
        (FetchError::Status(500), Failure::ServerError),
    ];
    for (error, failure) in cases {
        let mut memory = Memory::publishing("v0.0.6-alpha");
        memory.fail("per_page=10", error);
        assert_eq!(run(&memory, "0.0.5-alpha"), failed(failure), "{error:?}");
    }

    let mut limited = Memory::publishing("v0.0.6-alpha");
    limited.fail(
        "SHA256SUMS.minisig",
        FetchError::RateLimited {
            retry_after_seconds: Some(90),
        },
    );
    assert_eq!(
        run(&limited, "0.0.5-alpha"),
        CheckResult::Failed {
            failure: Failure::RateLimited,
            retry_after_seconds: Some(90),
        }
    );
}

#[test]
fn an_unreadable_list_is_reported() {
    let mut memory = Memory::default();
    memory.serve(RELEASES_API_URL, b"<html>sign in to continue</html>");
    assert_eq!(run(&memory, "0.0.5-alpha"), failed(Failure::BadListing));
}
