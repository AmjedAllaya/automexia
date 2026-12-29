//! Comments an AI app drafted for the person, kept until they are sent or
//! deleted.
//!
//! Nothing here sends anything. The review screen adds them to the review
//! being written, where the person reads, changes or deletes each one before
//! sending it under their own name.
//!
//! Each comment is one private file, so that the app drafting and the screen
//! removing never rewrite each other's work.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use automexia_git_screen::text::printable;
use serde::{Deserialize, Serialize};

use crate::submit::{Anchor, Origin, Remark};

/// Most comments waiting on one pull request.
pub const MAX_PER_PULL: usize = 100;
/// Most comments waiting on all of them.
pub const MAX_COMMENTS: usize = 1_000;
/// Most bytes of one comment.
pub const MAX_BODY_BYTES: usize = 8 * 1024;
/// Most characters kept of an app's name.
const MAX_NAME_CHARS: usize = 40;
const MAX_FILE_BYTES: u64 = 64 * 1024;

/// How private files are made, read and replaced. The application supplies
/// these, so every feature protects its files the same way.
#[derive(Clone, Copy, Debug)]
pub struct Files {
    /// Make a folder, with its parents, that only this user can read.
    pub ensure_folder: fn(&Path) -> Result<(), String>,
    /// Read a file of at most this many bytes.
    pub read: fn(&Path, u64) -> Result<Vec<u8>, String>,
    /// Replace a private file in one step.
    pub write: fn(&Path, &[u8]) -> Result<(), String>,
}

/// One drafted comment, as it is kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Suggestion {
    /// Unique among the comments kept.
    pub id: u64,
    /// The server and pull request, such as `github.com acme/web#41`.
    pull: String,
    /// The AI app that drafted it, as it calls itself.
    pub by: String,
    pub path: String,
    pub renamed_from: Option<String>,
    pub line: u64,
    /// The line is numbered in the old file.
    pub old_side: bool,
    pub old_line: Option<u64>,
    /// The line as it read, with its sign, so that it can be found again.
    pub text: String,
    pub body: String,
}

impl Suggestion {
    /// The comment as part of a review not sent yet.
    pub fn remark(&self) -> Remark {
        Remark {
            on: Anchor {
                path: self.path.clone(),
                renamed_from: self.renamed_from.clone(),
                line: self.line,
                old_side: self.old_side,
                old_line: self.old_line,
                text: self.text.clone(),
            },
            body: self.body.clone(),
            from: Some(Origin {
                id: self.id,
                by: self.by.clone(),
                edited: false,
            }),
        }
    }
}

/// The comments waiting in one folder.
#[derive(Clone, Debug)]
pub struct Suggestions {
    folder: PathBuf,
    files: Files,
}

/// What names a pull request across servers.
fn key(host: &str, reference: &str) -> String {
    format!("{} {reference}", host.to_ascii_lowercase())
}

/// The start of the file names of a pull request's comments.
fn prefix(pull: &str) -> String {
    // FNV-1a, which is stable across releases, unlike the standard hasher.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in pull.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}-")
}

/// `text` without the characters that could steer a terminal or reorder what
/// is read. Line breaks stay.
fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .split('\n')
        .map(|line| printable(line.as_bytes()))
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned()
}

impl Suggestions {
    pub fn new(folder: PathBuf, files: Files) -> Self {
        Self { folder, files }
    }

    /// The names of the files that hold comments, whichever their pull
    /// request.
    fn names(&self) -> Result<Vec<String>, String> {
        let entries = match fs::read_dir(&self.folder) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Vec::new())
            }
            Err(error) => {
                return Err(format!("drafted comments cannot be listed: {error}"))
            }
        };
        Ok(entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .filter(|name| name.ends_with(".json") && !name.starts_with('.'))
            .collect())
    }

    /// The comments waiting on the pull request `reference` of `host`, the
    /// oldest first. A file that cannot be read is left out.
    pub fn list(&self, host: &str, reference: &str) -> Result<Vec<Suggestion>, String> {
        let pull = key(host, reference);
        let start = prefix(&pull);
        let mut held: Vec<Suggestion> = self
            .names()?
            .iter()
            .filter(|name| name.starts_with(&start))
            .take(MAX_PER_PULL)
            .filter_map(|name| {
                let bytes = (self.files.read)(&self.folder.join(name), MAX_FILE_BYTES);
                serde_json::from_slice::<Suggestion>(&bytes.ok()?).ok()
            })
            .filter(|suggestion| suggestion.pull == pull)
            .collect();
        held.sort_by_key(|suggestion| suggestion.id);
        Ok(held)
    }

    /// Keep `body` as a comment `by` drafted on `on`. One already drafted on
    /// that line is replaced. Returns how many now wait on the pull request.
    pub fn add(
        &self,
        host: &str,
        reference: &str,
        by: &str,
        on: &Anchor,
        body: &str,
    ) -> Result<usize, String> {
        let body = clean(body);
        if body.is_empty() {
            return Err("the comment is empty".to_owned());
        }
        if body.len() > MAX_BODY_BYTES {
            return Err(format!(
                "the comment is longer than {} KiB",
                MAX_BODY_BYTES / 1024
            ));
        }
        let held = self.list(host, reference)?;
        let replaced: Vec<u64> = held
            .iter()
            .filter(|other| {
                other.path == on.path
                    && other.line == on.line
                    && other.old_side == on.old_side
            })
            .map(|other| other.id)
            .collect();
        if replaced.is_empty()
            && (held.len() >= MAX_PER_PULL || self.names()?.len() >= MAX_COMMENTS)
        {
            return Err(
                "too many drafted comments are waiting; send or delete some first"
                    .to_owned(),
            );
        }
        let pull = key(host, reference);
        // Time orders them, and no two drafts of one run can share it.
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| u64::try_from(elapsed.as_nanos()).ok())
            .unwrap_or_default();
        let id = held
            .last()
            .map_or(now, |last| now.max(last.id.saturating_add(1)));
        let name: String = printable(by.as_bytes())
            .chars()
            .take(MAX_NAME_CHARS)
            .collect();
        let suggestion = Suggestion {
            id,
            pull: pull.clone(),
            by: if name.trim().is_empty() {
                "An AI app".to_owned()
            } else {
                name
            },
            path: on.path.clone(),
            renamed_from: on.renamed_from.clone(),
            line: on.line,
            old_side: on.old_side,
            old_line: on.old_line,
            text: on.text.clone(),
            body,
        };
        let bytes = serde_json::to_vec(&suggestion).map_err(|error| error.to_string())?;
        (self.files.ensure_folder)(&self.folder)?;
        (self.files.write)(&self.file(&prefix(&pull), id), &bytes)?;
        self.remove(host, reference, &replaced)?;
        Ok(held.len() + 1 - replaced.len())
    }

    fn file(&self, start: &str, id: u64) -> PathBuf {
        self.folder.join(format!("{start}{id}.json"))
    }

    /// Forget the comments `ids`, which were sent or deleted.
    pub fn remove(&self, host: &str, reference: &str, ids: &[u64]) -> Result<(), String> {
        let start = prefix(&key(host, reference));
        for id in ids {
            match fs::remove_file(self.file(&start, *id)) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => {
                    return Err(format!("a drafted comment cannot be removed: {error}"))
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    fn anchor(line: u64) -> Anchor {
        Anchor {
            path: "src/a.rs".to_owned(),
            renamed_from: None,
            line,
            old_side: false,
            old_line: None,
            text: "+let a = 1;".to_owned(),
        }
    }

    #[test]
    fn a_comment_is_kept_replaced_on_its_line_and_forgotten() {
        let home = tempfile::tempdir().expect("a folder");
        let held = Suggestions::new(home.path().join("drafts"), fixtures::files());
        assert!(held
            .list("github.com", "acme/web#1")
            .expect("none")
            .is_empty());
        let on = anchor(3);
        let count = held
            .add(
                "GitHub.com",
                "acme/web#1",
                "codex",
                &on,
                "Why one?\r\nUse two.",
            )
            .expect("kept");
        assert_eq!(count, 1);
        held.add("github.com", "acme/web#1", "codex", &anchor(9), "And here.")
            .expect("kept");
        let count = held
            .add("github.com", "acme/web#1", "gemini", &on, "Better: none.")
            .expect("replaced");
        assert_eq!(count, 2);
        let listed = held.list("github.com", "acme/web#1").expect("listed");
        let said: Vec<_> = listed.iter().map(|one| one.body.as_str()).collect();
        assert_eq!(said, ["And here.", "Better: none."]);
        assert!(held
            .list("ghe.example", "acme/web#1")
            .expect("none")
            .is_empty());
        assert!(held
            .list("github.com", "acme/web#2")
            .expect("none")
            .is_empty());
        let remark = listed.last().expect("one").remark();
        assert_eq!(remark.on, on);
        assert_eq!(remark.from.expect("an origin").by, "gemini");
        let ids: Vec<_> = listed.iter().map(|one| one.id).collect();
        held.remove("github.com", "acme/web#1", &ids).expect("gone");
        held.remove("github.com", "acme/web#1", &ids)
            .expect("twice is fine");
        assert!(held
            .list("github.com", "acme/web#1")
            .expect("none")
            .is_empty());
    }

    #[test]
    fn a_damaged_file_is_left_out_and_the_others_are_read() {
        let home = tempfile::tempdir().expect("a folder");
        let folder = home.path().join("drafts");
        let held = Suggestions::new(folder.clone(), fixtures::files());
        held.add("github.com", "acme/web#1", "codex", &anchor(1), "kept")
            .expect("kept");
        let start = prefix(&key("github.com", "acme/web#1"));
        std::fs::write(folder.join(format!("{start}1.json")), b"{not json")
            .expect("written");
        let listed = held.list("github.com", "acme/web#1").expect("listed");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed.first().map(|one| one.body.as_str()), Some("kept"));
    }

    #[test]
    fn hostile_text_is_defused_and_sizes_are_bounded() {
        let home = tempfile::tempdir().expect("a folder");
        let held = Suggestions::new(home.path().join("drafts"), fixtures::files());
        held.add(
            "github.com",
            "acme/web#1",
            "\u{1b}[31mbad\u{202e}name and much more than forty characters long",
            &anchor(1),
            "red \u{1b}[31m\u{202e}text\nnext",
        )
        .expect("kept");
        let listed = held.list("github.com", "acme/web#1").expect("listed");
        let one = listed.first().expect("one");
        assert_eq!(one.body, "red ·[31m·text\nnext");
        assert!(one.by.starts_with("·[31mbad·name"), "{}", one.by);
        assert_eq!(one.by.chars().count(), 40);
        let add = |line, body: &str| {
            held.add("github.com", "acme/web#1", "", &anchor(line), body)
        };
        assert!(add(2, "  \n ").unwrap_err().contains("empty"));
        assert!(add(2, &"a".repeat(MAX_BODY_BYTES + 1))
            .unwrap_err()
            .contains("longer"));
        for line in 2..=MAX_PER_PULL as u64 {
            add(line, "one").expect("room");
        }
        assert!(add(500, "one").unwrap_err().contains("too many"));
        // A line that has one still takes a new one.
        assert_eq!(add(2, "two").expect("replaced"), MAX_PER_PULL);
        assert_eq!(
            held.list("github.com", "acme/web#1")
                .expect("listed")
                .iter()
                .find(|one| one.line == 2)
                .map(|one| (one.by.as_str(), one.body.as_str())),
            Some(("An AI app", "two"))
        );
    }
}
