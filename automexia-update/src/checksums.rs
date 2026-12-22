//! Strict parsing of the signed `SHA256SUMS` file.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

/// Larger inputs are refused before any parsing.
pub const MAX_CHECKSUMS_BYTES: usize = 64 * 1024;
const MAX_NAME_BYTES: usize = 180;
const HEX_DIGEST_BYTES: usize = 64;

pub type Digest = [u8; 32];

/// File names and their SHA-256 digests.
#[derive(Debug, Eq, PartialEq)]
pub struct Checksums {
    entries: BTreeMap<String, Digest>,
}

/// The file does not have the exact `sha256sum` shape the pipeline writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MalformedChecksums;

impl fmt::Display for MalformedChecksums {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the checksum list is not in the expected form")
    }
}

impl std::error::Error for MalformedChecksums {}

impl Checksums {
    /// Accepts only lines of `<64 lowercase hex>  <plain file name>`, each
    /// ending in a line feed, with no repeated name.
    pub fn parse(bytes: &[u8]) -> Result<Self, MalformedChecksums> {
        if bytes.len() > MAX_CHECKSUMS_BYTES || !bytes.is_ascii() {
            return Err(MalformedChecksums);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| MalformedChecksums)?;
        let body = text.strip_suffix('\n').ok_or(MalformedChecksums)?;
        let mut entries = BTreeMap::new();
        let mut folded = BTreeSet::new();
        for line in body.split('\n') {
            let (digest, rest) = line
                .split_at_checked(HEX_DIGEST_BYTES)
                .ok_or(MalformedChecksums)?;
            let name = rest.strip_prefix("  ").ok_or(MalformedChecksums)?;
            let digest = parse_digest(digest).ok_or(MalformedChecksums)?;
            if !is_plain_file_name(name)
                || !folded.insert(name.to_ascii_lowercase())
                || entries.insert(name.to_owned(), digest).is_some()
            {
                return Err(MalformedChecksums);
            }
        }
        Ok(Self { entries })
    }

    pub fn get(&self, name: &str) -> Option<&Digest> {
        self.entries.get(name)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// A name that cannot leave a folder: no separators, no leading dot.
pub(crate) fn is_plain_file_name(name: &str) -> bool {
    name.len() <= MAX_NAME_BYTES
        && name.starts_with(|first: char| first.is_ascii_alphanumeric())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.+-".contains(&byte))
}

/// Parses exactly 64 lowercase hexadecimal digits.
pub(crate) fn parse_digest(text: &str) -> Option<Digest> {
    if text.len() != HEX_DIGEST_BYTES {
        return None;
    }
    let mut digest = [0; 32];
    for (slot, pair) in digest.iter_mut().zip(text.as_bytes().chunks_exact(2)) {
        let [high, low] = pair else { return None };
        *slot = (nibble(*high)? << 4) | nibble(*low)?;
    }
    Some(digest)
}

fn nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DIGEST: &str =
        "3b9bb1cab0f28bc1cf9f1995afdf24010f5a4f226ce5d84b084ec1f87eedc708";

    fn line(name: &str) -> String {
        format!("{DIGEST}  {name}\n")
    }

    #[test]
    fn reads_every_entry() {
        let text = line("a.msi") + &line("b.zip");
        let checksums = Checksums::parse(text.as_bytes()).unwrap();
        assert_eq!(checksums.len(), 2);
        assert_eq!(checksums.get("a.msi"), parse_digest(DIGEST).as_ref());
        assert_eq!(checksums.get("c.msi"), None);
    }

    #[test]
    fn refuses_anything_but_the_exact_shape() {
        let upper = format!("{}  a.msi\n", DIGEST.to_uppercase());
        let short = format!("{}  a.msi\n", &DIGEST[..63]);
        let one_space = format!("{DIGEST} a.msi\n");
        let binary_marker = format!("{DIGEST} *a.msi\n");
        let cases = [
            String::new(),
            "\n".to_owned(),
            line("a.msi").trim_end().to_owned(),
            line("a.msi") + "\n",
            line("a.msi").replace('\n', "\r\n"),
            line(""),
            line(".hidden"),
            line("../up"),
            line("dir/file"),
            line("dir\\file"),
            line("a b"),
            line(&"a".repeat(MAX_NAME_BYTES + 1)),
            line("a.msi") + &line("a.msi"),
            line("a.msi") + &line("A.MSI"),
            line("caf\u{e9}"),
            upper,
            short,
            one_space,
            binary_marker,
        ];
        for case in cases {
            assert_eq!(
                Checksums::parse(case.as_bytes()),
                Err(MalformedChecksums),
                "accepted {case:?}"
            );
        }
    }

    #[test]
    fn refuses_an_oversized_list_before_parsing() {
        let text = (0..2_000)
            .map(|index| line(&format!("file-{index}")))
            .collect::<String>();
        assert!(text.len() > MAX_CHECKSUMS_BYTES);
        assert_eq!(Checksums::parse(text.as_bytes()), Err(MalformedChecksums));
    }
}
