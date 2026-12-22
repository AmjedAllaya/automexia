#![no_main]

//! Every byte of a release is hostile until it verifies.

use automexia_update::protocol::CheckReport;
use automexia_update::{
    newest_update, verify_release, Channel, Checksums, SignedRelease, Version, RELEASE_KEYS,
};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = Checksums::parse(data);
    let _ = CheckReport::parse(data);
    if let Ok(installed) = Version::parse("0.0.1-alpha") {
        let _ = newest_update(data, installed, Channel::Alpha);
    }
    if let Ok(text) = std::str::from_utf8(data) {
        let _ = Version::parse(text);
        let _ = Version::from_tag(text);
    }
    // The first two zero bytes split the input into the three release files.
    let mut parts = data.splitn(3, |byte| *byte == 0);
    let release = SignedRelease {
        checksums: parts.next().unwrap_or_default(),
        signature: parts.next().unwrap_or_default(),
        manifest: parts.next().unwrap_or_default(),
    };
    let _ = verify_release(RELEASE_KEYS, release);
});
