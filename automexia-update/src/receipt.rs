//! What an installed copy says about how it was delivered.
//!
//! Each package will carry this file, so an update replaces like with like and
//! never guesses from paths or from the tools a machine happens to have.

use std::fmt;

use serde::Deserialize;

use crate::artifact::{Arch, Package};

/// The file name inside an installation.
pub const RECEIPT_FILE: &str = "install-receipt.json";
/// Larger files are refused before parsing.
pub const MAX_RECEIPT_BYTES: usize = 4 * 1024;
const SCHEMA: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReceiptError {
    TooLarge,
    Malformed,
    /// Written for a newer build than this one; update by hand.
    UnknownSchema,
}

impl fmt::Display for ReceiptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "the install receipt is larger than allowed",
            Self::Malformed => "the install receipt is not readable",
            Self::UnknownSchema => "the install receipt is from a newer version",
        })
    }
}

impl std::error::Error for ReceiptError {}

#[derive(Deserialize)]
struct Header {
    schema: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    #[serde(rename = "schema")]
    _schema: u32,
    package: String,
    arch: Option<String>,
}

/// Reads a receipt such as `{"schema":1,"package":"windows-msi","arch":"x64"}`.
pub fn parse_receipt(bytes: &[u8]) -> Result<Package, ReceiptError> {
    if bytes.len() > MAX_RECEIPT_BYTES {
        return Err(ReceiptError::TooLarge);
    }
    // The schema is read first: a newer one may add fields this build refuses.
    let header: Header =
        serde_json::from_slice(bytes).map_err(|_| ReceiptError::Malformed)?;
    if header.schema != SCHEMA {
        return Err(ReceiptError::UnknownSchema);
    }
    let receipt: Receipt =
        serde_json::from_slice(bytes).map_err(|_| ReceiptError::Malformed)?;
    let arch = match receipt.arch.as_deref() {
        Some("x64") => Some(Arch::X64),
        Some("arm64") => Some(Arch::Arm64),
        None => None,
        Some(_) => return Err(ReceiptError::Malformed),
    };
    match (receipt.package.as_str(), arch) {
        ("windows-msi", Some(arch)) => Ok(Package::WindowsMsi(arch)),
        ("windows-portable", Some(arch)) => Ok(Package::WindowsPortable(arch)),
        // One universal image serves both Mac processor families.
        ("macos-dmg", None) => Ok(Package::MacOsDmg),
        ("linux-deb", Some(arch)) => Ok(Package::LinuxDeb(arch)),
        ("linux-rpm", Some(arch)) => Ok(Package::LinuxRpm(arch)),
        ("linux-portable", Some(arch)) => Ok(Package::LinuxPortable(arch)),
        _ => Err(ReceiptError::Malformed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_package_kind_is_read() {
        for (package, arch, expected) in [
            ("windows-msi", "x64", Package::WindowsMsi(Arch::X64)),
            (
                "windows-portable",
                "arm64",
                Package::WindowsPortable(Arch::Arm64),
            ),
            ("linux-deb", "x64", Package::LinuxDeb(Arch::X64)),
            ("linux-rpm", "arm64", Package::LinuxRpm(Arch::Arm64)),
            ("linux-portable", "x64", Package::LinuxPortable(Arch::X64)),
        ] {
            let text = format!(r#"{{"schema":1,"package":"{package}","arch":"{arch}"}}"#);
            assert_eq!(parse_receipt(text.as_bytes()), Ok(expected), "{text}");
        }
        assert_eq!(
            parse_receipt(br#"{"schema":1,"package":"macos-dmg"}"#),
            Ok(Package::MacOsDmg)
        );
    }

    #[test]
    fn anything_unexpected_is_refused() {
        for text in [
            "",
            "[]",
            r#"{"package":"windows-msi","arch":"x64"}"#,
            r#"{"schema":1,"package":"windows-msi"}"#,
            r#"{"schema":1,"package":"macos-dmg","arch":"x64"}"#,
            r#"{"schema":1,"package":"snap","arch":"x64"}"#,
            r#"{"schema":1,"package":"linux-deb","arch":"mips"}"#,
            r#"{"schema":1,"package":"linux-deb","arch":"x64","path":"/tmp"}"#,
            r#"{"schema":1,"schema":1,"package":"macos-dmg"}"#,
        ] {
            assert_eq!(
                parse_receipt(text.as_bytes()),
                Err(ReceiptError::Malformed),
                "{text}"
            );
        }
        assert_eq!(
            parse_receipt(br#"{"schema":2,"package":"windows-msi","new":true}"#),
            Err(ReceiptError::UnknownSchema)
        );
        assert_eq!(
            parse_receipt(&vec![b' '; MAX_RECEIPT_BYTES + 1]),
            Err(ReceiptError::TooLarge)
        );
    }
}
