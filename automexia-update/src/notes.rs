//! What changed in a release, read from its signed `update-info.json`.
//!
//! The file is listed in `SHA256SUMS`, so the release signature covers it. Its
//! text reaches the person's screen, so it is bounded here and refused when it
//! holds characters that are not plain text. A terminal about to restart into a
//! newer version keeps the notes of every release it is crossing; the second
//! half of this module writes and reads that copy.

use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

use crate::checksums::Digest;
use crate::release::VerifiedRelease;
use crate::version::Version;

/// The release asset that describes a release.
pub const NOTES_ASSET: &str = "update-info.json";
/// Larger files are refused before parsing.
pub const MAX_NOTES_BYTES: usize = 64 * 1024;
/// The notes kept for one update, newest first.
pub const MAX_KEPT_RELEASES: usize = 5;
pub const MAX_KEPT_BYTES: usize = MAX_KEPT_RELEASES * MAX_NOTES_BYTES;

const NOTES_SCHEMA: u32 = 1;
const PRODUCT: &str = "automexia-terminal";
// The limits the release tooling writes within.
const MAX_CHANGES: usize = 32;
const MAX_TITLE_CHARS: usize = 120;
const MAX_SUMMARY_CHARS: usize = 2000;
const MAX_TEXT_CHARS: usize = 4000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NotesError {
    TooLarge,
    /// The file is not the one the release signed.
    NotSigned,
    Malformed,
    /// The notes describe another release.
    IdentityMismatch,
}

impl fmt::Display for NotesError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TooLarge => "the release notes are larger than allowed",
            Self::NotSigned => "the release notes are not the signed file",
            Self::Malformed => "the release notes are not readable",
            Self::IdentityMismatch => "the release notes describe another release",
        })
    }
}

impl std::error::Error for NotesError {}

/// One change, with the title the notes gave it, if any.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct Change {
    pub title: Option<String>,
    pub text: String,
}

/// The notes of one release, as inert bounded text.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ReleaseNotes {
    version: String,
    security: bool,
    summary: String,
    changes: Vec<Change>,
}

impl ReleaseNotes {
    pub fn version(&self) -> Option<Version> {
        Version::parse(&self.version).ok()
    }

    /// Whether the release fixes a security problem.
    pub fn security(&self) -> bool {
        self.security
    }

    pub fn summary(&self) -> &str {
        &self.summary
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    fn is_plain(&self) -> bool {
        self.version().is_some()
            && bounded(&self.summary, MAX_SUMMARY_CHARS)
            && self.changes.len() <= MAX_CHANGES
            && self.changes.iter().all(|change| {
                bounded(&change.text, MAX_TEXT_CHARS)
                    && change
                        .title
                        .as_deref()
                        .is_none_or(|title| bounded(title, MAX_TITLE_CHARS))
            })
    }
}

/// One line of ordinary text: nothing that moves the cursor, starts another
/// line or reorders what is shown.
fn bounded(text: &str, limit: usize) -> bool {
    !text.is_empty()
        && text.chars().count() <= limit
        && !text.chars().any(|character| {
            character.is_control()
                || matches!(
                    character,
                    '\u{061c}'
                        | '\u{200b}'..='\u{200f}'
                        | '\u{2028}'..='\u{202e}'
                        | '\u{2060}'..='\u{206f}'
                        | '\u{feff}'
                )
        })
}

#[derive(Deserialize)]
struct Document {
    schema: u32,
    product: String,
    version: String,
    tag: String,
    source_commit: String,
    urgency: Urgency,
    notes: Body,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Urgency {
    Normal,
    Security,
}

#[derive(Deserialize)]
struct Body {
    summary: String,
    #[serde(rename = "sections")]
    changes: Vec<Change>,
}

impl VerifiedRelease {
    /// The notes in `bytes`, refused unless they are exactly the file this
    /// release signed and describe this release.
    pub fn notes(&self, bytes: &[u8]) -> Result<ReleaseNotes, NotesError> {
        if bytes.len() > MAX_NOTES_BYTES {
            return Err(NotesError::TooLarge);
        }
        let digest: Digest = Sha256::digest(bytes).into();
        if self.notes_digest() != Some(&digest) {
            return Err(NotesError::NotSigned);
        }
        let document: Document =
            serde_json::from_slice(bytes).map_err(|_| NotesError::Malformed)?;
        if document.schema != NOTES_SCHEMA || document.product != PRODUCT {
            return Err(NotesError::Malformed);
        }
        if document.version != self.version().to_string()
            || document.tag != self.version().tag()
            || document.source_commit != self.source_commit()
        {
            return Err(NotesError::IdentityMismatch);
        }
        let notes = ReleaseNotes {
            version: document.version,
            security: matches!(document.urgency, Urgency::Security),
            summary: document.notes.summary,
            changes: document.notes.changes,
        };
        if notes.is_plain() {
            Ok(notes)
        } else {
            Err(NotesError::Malformed)
        }
    }
}

#[derive(Deserialize, Serialize)]
struct Kept {
    schema: u32,
    releases: Vec<ReleaseNotes>,
}

/// The copy that waits for the next start: the first `MAX_KEPT_RELEASES`.
pub fn encode_kept(releases: &[ReleaseNotes]) -> Option<Vec<u8>> {
    let kept = Kept {
        schema: NOTES_SCHEMA,
        releases: releases.iter().take(MAX_KEPT_RELEASES).cloned().collect(),
    };
    serde_json::to_vec(&kept)
        .ok()
        .filter(|bytes| bytes.len() <= MAX_KEPT_BYTES)
}

/// Reads that copy, holding it to the same limits as a downloaded file.
pub fn parse_kept(bytes: &[u8]) -> Result<Vec<ReleaseNotes>, NotesError> {
    if bytes.len() > MAX_KEPT_BYTES {
        return Err(NotesError::TooLarge);
    }
    let kept: Kept = serde_json::from_slice(bytes).map_err(|_| NotesError::Malformed)?;
    if kept.schema != NOTES_SCHEMA
        || kept.releases.len() > MAX_KEPT_RELEASES
        || !kept.releases.iter().all(ReleaseNotes::is_plain)
    {
        return Err(NotesError::Malformed);
    }
    Ok(kept.releases)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    // What `tools/ci/update_info.py` writes for a release.
    const PUBLISHED: &[u8] = include_bytes!("../tests/fixtures/update-info.json");
    const VERSION: &str = "1.2.3-alpha";
    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

    fn read(bytes: &[u8]) -> Result<ReleaseNotes, NotesError> {
        VerifiedRelease::signing_notes(VERSION, COMMIT, bytes).notes(bytes)
    }

    fn changed(change: impl FnOnce(&mut Value)) -> Vec<u8> {
        let mut document: Value = serde_json::from_slice(PUBLISHED).unwrap();
        change(&mut document);
        serde_json::to_vec(&document).unwrap()
    }

    #[test]
    fn the_file_the_release_tool_writes_is_read() {
        let notes = read(PUBLISHED).unwrap();
        assert_eq!(notes.version(), Version::parse(VERSION).ok());
        assert!(notes.security());
        assert_eq!(notes.summary(), "A small release for testing the notes.");
        assert_eq!(
            notes.changes(),
            [
                Change {
                    title: Some("Themes".to_owned()),
                    text: "Adds obsidian and more.".to_owned(),
                },
                Change {
                    title: Some("Fixes".to_owned()),
                    text: "One fix, with a link.".to_owned(),
                },
            ]
        );
    }

    #[test]
    fn only_the_signed_file_is_read() {
        let release = VerifiedRelease::signing_notes(VERSION, COMMIT, PUBLISHED);
        let altered = changed(|document| document["urgency"] = json!("normal"));
        assert_eq!(release.notes(&altered), Err(NotesError::NotSigned));
        let longer = vec![b' '; MAX_NOTES_BYTES + 1];
        assert_eq!(release.notes(&longer), Err(NotesError::TooLarge));
    }

    #[test]
    fn notes_of_another_release_are_refused() {
        for (field, value) in [
            ("version", "1.2.4-alpha"),
            ("tag", "v1.2.4-alpha"),
            ("source_commit", "1123456789abcdef0123456789abcdef01234567"),
        ] {
            let other = changed(|document| document[field] = json!(value));
            assert_eq!(read(&other), Err(NotesError::IdentityMismatch), "{field}");
        }
    }

    #[test]
    fn another_shape_or_unsafe_text_is_refused() {
        let section = |text: &str| json!({"title": null, "text": text});
        for (label, bytes) in [
            ("schema", changed(|d| d["schema"] = json!(2))),
            ("product", changed(|d| d["product"] = json!("other"))),
            ("urgency", changed(|d| d["urgency"] = json!("critical"))),
            ("empty", changed(|d| d["notes"]["summary"] = json!(""))),
            (
                "escape",
                changed(|d| d["notes"]["summary"] = json!("a\u{1b}[2J")),
            ),
            ("line", changed(|d| d["notes"]["summary"] = json!("a\nb"))),
            (
                "bidi",
                changed(|d| d["notes"]["summary"] = json!("a\u{202e}b")),
            ),
            (
                "long title",
                changed(|d| {
                    d["notes"]["sections"][0]["title"] =
                        json!("x".repeat(MAX_TITLE_CHARS + 1));
                }),
            ),
            (
                "long text",
                changed(|d| {
                    d["notes"]["sections"] =
                        json!([section(&"x".repeat(MAX_TEXT_CHARS + 1))]);
                }),
            ),
            (
                "too many",
                changed(|d| {
                    d["notes"]["sections"] = json!(vec![section("x"); MAX_CHANGES + 1]);
                }),
            ),
            ("not json", b"notes".to_vec()),
        ] {
            assert_eq!(read(&bytes), Err(NotesError::Malformed), "{label}");
        }
    }

    #[test]
    fn a_later_field_and_text_in_other_languages_are_accepted() {
        let notes = read(&changed(|document| {
            document["added_later"] = json!(true);
            document["notes"]["summary"] = json!("Überarbeitet — 改进 ✓");
        }))
        .unwrap();
        assert_eq!(notes.summary(), "Überarbeitet — 改进 ✓");
    }

    #[test]
    fn kept_notes_come_back_and_stay_within_limits() {
        let one = read(PUBLISHED).unwrap();
        let many = vec![one.clone(); MAX_KEPT_RELEASES + 2];
        let kept = encode_kept(&many).unwrap();
        assert_eq!(parse_kept(&kept).unwrap(), many[..MAX_KEPT_RELEASES]);
        assert_eq!(parse_kept(&encode_kept(&[]).unwrap()).unwrap(), []);

        // A copy on disk is held to the same limits as a download.
        for unsafe_change in [
            ("\"summary\":\"A", "\"summary\":\"\\u001bA"),
            ("\"version\":\"1.2.3-alpha\"", "\"version\":\"later\""),
            ("\"schema\":1", "\"schema\":2"),
        ] {
            let text = String::from_utf8(kept.clone()).unwrap();
            let text = text.replacen(unsafe_change.0, unsafe_change.1, 1);
            assert_eq!(parse_kept(text.as_bytes()), Err(NotesError::Malformed));
        }
        let longer = vec![b' '; MAX_KEPT_BYTES + 1];
        assert_eq!(parse_kept(&longer), Err(NotesError::TooLarge));
    }
}
