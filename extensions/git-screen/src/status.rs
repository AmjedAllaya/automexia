//! What changed, read from `git status --porcelain=v2 -z`.
//!
//! That format is stable and unaffected by the user's configuration, and `-z`
//! keeps file names exactly as they are on disk.

use std::ffi::OsString;
use std::path::PathBuf;

use crate::git::{os_from_bytes, path_from_bytes, Git, GitError};
use crate::text::printable;

/// Most bytes of status output read, and most files listed.
pub const MAX_STATUS_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 20_000;

/// The arguments that produce what [`parse`] reads.
pub const ARGUMENTS: [&str; 6] = [
    "status",
    "--porcelain=v2",
    "--branch",
    "--ahead-behind",
    "--untracked-files=all",
    "-z",
];

/// A file name relative to the top of the working files, byte for byte.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RepoPath(pub Vec<u8>);

impl RepoPath {
    pub fn new(path: &str) -> Self {
        Self(path.as_bytes().to_vec())
    }

    /// The name as it can be shown.
    pub fn shown(&self) -> String {
        printable(&self.0)
    }

    /// The name as a relative path.
    pub fn to_path(&self) -> PathBuf {
        path_from_bytes(&self.0)
    }

    /// The name as an argument Git matches literally, so `*` or `:` in a file
    /// name never selects other files.
    pub fn pathspec(&self) -> OsString {
        let mut bytes = b":(literal)".to_vec();
        bytes.extend_from_slice(&self.0);
        os_from_bytes(&bytes)
    }
}

/// What happened to a file on one side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
}

impl Change {
    fn from_code(code: u8) -> Option<Self> {
        match code {
            b'A' => Some(Self::Added),
            b'M' => Some(Self::Modified),
            b'D' => Some(Self::Deleted),
            b'R' => Some(Self::Renamed),
            b'C' => Some(Self::Copied),
            b'T' => Some(Self::TypeChanged),
            _ => None,
        }
    }
}

/// One file Git reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: RepoPath,
    /// The earlier name of a renamed or copied file.
    pub original: Option<RepoPath>,
    /// The difference between the last commit and what is staged.
    pub index: Option<Change>,
    /// The difference between what is staged and the file on disk.
    pub worktree: Option<Change>,
    pub untracked: bool,
    pub conflicted: bool,
    pub submodule: bool,
    /// A submodule whose checked out commit is not the one staged here.
    pub submodule_moved: bool,
}

/// The state of a repository's branch and files.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// The branch name, or `None` when a single commit is checked out.
    pub branch: Option<String>,
    /// The commit that is checked out, or `None` before the first one.
    pub commit: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub entries: Vec<Entry>,
    /// More files changed than are listed.
    pub truncated: bool,
}

impl Status {
    pub fn read(git: &Git) -> Result<Self, GitError> {
        let captured = git.read(ARGUMENTS, MAX_STATUS_BYTES)?;
        let mut status = parse(&captured.stdout);
        status.truncated |= captured.truncated;
        Ok(status)
    }

    pub fn has_conflicts(&self) -> bool {
        self.entries.iter().any(|entry| entry.conflicted)
    }

    pub fn has_staged(&self) -> bool {
        self.entries.iter().any(|entry| entry.index.is_some())
    }
}

/// The record after `count` space-separated fields, which may hold spaces.
fn after_fields(record: &[u8], count: usize) -> Option<&[u8]> {
    record.splitn(count + 1, |byte| *byte == b' ').nth(count)
}

fn tracked(record: &[u8], fields_before_path: usize) -> Option<Entry> {
    let codes = record.get(2..4)?;
    let submodule = record.get(5) == Some(&b'S');
    let path = after_fields(record, fields_before_path)?;
    Some(Entry {
        path: RepoPath(path.to_vec()),
        original: None,
        index: codes.first().copied().and_then(Change::from_code),
        worktree: codes.get(1).copied().and_then(Change::from_code),
        untracked: false,
        conflicted: false,
        submodule,
        submodule_moved: submodule && record.get(6) == Some(&b'C'),
    })
}

/// Read the NUL-separated records of [`ARGUMENTS`]. Records that do not fit are
/// skipped rather than guessed at.
pub fn parse(output: &[u8]) -> Status {
    let mut status = Status::default();
    let mut records = output
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty());
    while let Some(record) = records.next() {
        let entry = match record.first() {
            Some(b'#') => {
                header(&mut status, record);
                continue;
            }
            Some(b'1') => tracked(record, 8),
            Some(b'2') => {
                // The earlier name is the next record.
                let original = records.next().map(|name| RepoPath(name.to_vec()));
                tracked(record, 9).map(|entry| Entry { original, ..entry })
            }
            Some(b'u') => after_fields(record, 10).map(|path| Entry {
                path: RepoPath(path.to_vec()),
                original: None,
                index: None,
                worktree: None,
                untracked: false,
                conflicted: true,
                submodule: record.get(5) == Some(&b'S'),
                submodule_moved: false,
            }),
            Some(b'?') => record.get(2..).map(|path| Entry {
                path: RepoPath(path.to_vec()),
                original: None,
                index: None,
                worktree: Some(Change::Added),
                untracked: true,
                conflicted: false,
                submodule: false,
                submodule_moved: false,
            }),
            _ => continue,
        };
        if let Some(entry) = entry.filter(|entry| !entry.path.0.is_empty()) {
            if status.entries.len() >= MAX_ENTRIES {
                status.truncated = true;
                break;
            }
            status.entries.push(entry);
        }
    }
    status
}

fn header(status: &mut Status, record: &[u8]) {
    let line = String::from_utf8_lossy(record);
    let mut words = line.split(' ').skip(1);
    let (Some(key), Some(value)) = (words.next(), words.next()) else {
        return;
    };
    match key {
        "branch.oid" if value != "(initial)" => status.commit = Some(value.to_owned()),
        "branch.head" if value != "(detached)" => {
            status.branch = Some(printable(value.as_bytes()));
        }
        "branch.upstream" => status.upstream = Some(printable(value.as_bytes())),
        "branch.ab" => {
            let number = |text: &str| text.get(1..).and_then(|n| n.parse().ok());
            status.ahead = number(value).unwrap_or(0);
            status.behind = words.next().and_then(number).unwrap_or(0);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(lines: &[&str]) -> Vec<u8> {
        let mut bytes = Vec::new();
        for line in lines {
            bytes.extend_from_slice(line.as_bytes());
            bytes.push(0);
        }
        bytes
    }

    const HASHES: &str = "100644 100644 100644 1111111 2222222";

    #[test]
    fn a_submodule_moved_only_when_its_commit_changed() {
        let status = parse(&records(&[
            &format!("1 .M SC.. {HASHES} moved"),
            &format!("1 .M S.M. {HASHES} edited"),
            &format!("1 M. S... {HASHES} staged"),
        ]));
        let seen: Vec<_> = status
            .entries
            .iter()
            .map(|entry| (entry.submodule, entry.submodule_moved))
            .collect();
        assert_eq!(seen, [(true, true), (true, false), (true, false)]);
    }

    #[test]
    fn a_branch_and_every_kind_of_record_are_read() {
        let status = parse(&records(&[
            "# branch.oid 0123456789abcdef",
            "# branch.head fix-login",
            "# branch.upstream origin/fix-login",
            "# branch.ab +3 -2",
            &format!("1 M. N... {HASHES} src/a file.rs"),
            &format!("1 .D N... {HASHES} gone.rs"),
            &format!("1 AM N... {HASHES} both.rs"),
            &format!("2 R. N... {HASHES} R100 new name.rs"),
            "old name.rs",
            "u UU N... 100644 100644 100644 100644 1 2 3 clash.rs",
            "? notes/todo.txt",
            "! ignored.log",
        ]));
        assert_eq!(status.branch.as_deref(), Some("fix-login"));
        assert_eq!(status.upstream.as_deref(), Some("origin/fix-login"));
        assert_eq!((status.ahead, status.behind), (3, 2));
        let seen: Vec<_> = status
            .entries
            .iter()
            .map(|entry| {
                (
                    entry.path.shown(),
                    entry.index,
                    entry.worktree,
                    entry.untracked,
                    entry.conflicted,
                )
            })
            .collect();
        use Change::{Added, Deleted, Modified, Renamed};
        assert_eq!(
            seen,
            [
                (
                    "src/a file.rs".to_owned(),
                    Some(Modified),
                    None,
                    false,
                    false
                ),
                ("gone.rs".to_owned(), None, Some(Deleted), false, false),
                (
                    "both.rs".to_owned(),
                    Some(Added),
                    Some(Modified),
                    false,
                    false
                ),
                ("new name.rs".to_owned(), Some(Renamed), None, false, false),
                ("clash.rs".to_owned(), None, None, false, true),
                ("notes/todo.txt".to_owned(), None, Some(Added), true, false),
            ]
        );
        assert_eq!(
            status.entries[3].original,
            Some(RepoPath::new("old name.rs"))
        );
        assert!(status.has_conflicts() && status.has_staged());
    }

    #[test]
    fn before_the_first_commit_and_on_a_single_commit() {
        let unborn = parse(&records(&["# branch.oid (initial)", "# branch.head main"]));
        assert_eq!(
            (unborn.commit, unborn.branch.as_deref()),
            (None, Some("main"))
        );
        let detached = parse(&records(&["# branch.oid abc", "# branch.head (detached)"]));
        assert_eq!(
            (detached.commit.as_deref(), detached.branch),
            (Some("abc"), None)
        );
    }

    #[test]
    fn damaged_records_are_skipped() {
        for damaged in [&b"1 M"[..], b"2 R.", b"u", b"?", b"# branch.ab", b"zzz"] {
            let mut bytes = damaged.to_vec();
            bytes.push(0);
            assert!(parse(&bytes).entries.is_empty(), "{damaged:?}");
        }
    }

    #[test]
    fn a_pathspec_is_literal() {
        assert_eq!(RepoPath::new("*.rs").pathspec(), ":(literal)*.rs");
    }
}
