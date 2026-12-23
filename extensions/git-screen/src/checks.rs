//! Problems worth knowing about before they are committed or pushed.
//!
//! These are warnings, not a scanner: they catch the common accidents (a key
//! file, a token pasted into source, a video added by mistake) and never block.

use std::path::Path;

use crate::git::{Git, GitError};
use crate::status::{RepoPath, Status};
use crate::submodule;

/// A file larger than this is worth a second look before it is committed.
pub const LARGE_FILE_BYTES: u64 = 5 * 1024 * 1024;
/// Most bytes of the staged change searched for secrets.
const MAX_SCAN_BYTES: usize = 4 * 1024 * 1024;

/// Whether a file of this name usually holds a key or a password.
pub fn is_secret_name(path: &RepoPath) -> bool {
    let shown = path.shown().to_ascii_lowercase();
    let name = shown.rsplit('/').next().unwrap_or_default();
    let example = [".example", ".sample", ".template", ".dist"]
        .iter()
        .any(|suffix| name.ends_with(suffix));
    if name == ".env" || (name.starts_with(".env.") && !example) {
        return true;
    }
    matches!(
        name,
        "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | ".netrc" | ".pgpass"
    ) || [".pem", ".p12", ".pfx", ".keystore", ".jks"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
}

/// Token shapes: a fixed start followed by at least `length` token characters.
const TOKENS: [(&[u8], usize); 10] = [
    (b"AKIA", 16),
    (b"ghp_", 36),
    (b"gho_", 36),
    (b"ghs_", 36),
    (b"github_pat_", 40),
    (b"glpat-", 20),
    (b"xoxb-", 20),
    (b"xoxp-", 20),
    (b"sk-ant-", 40),
    (b"AIza", 35),
];

/// Whether one added line looks like it holds a secret.
pub fn has_secret(line: &[u8]) -> bool {
    if contains(line, b"-----BEGIN ") && contains(line, b"PRIVATE KEY-----") {
        return true;
    }
    TOKENS.iter().any(|(start, length)| {
        line.windows(start.len())
            .enumerate()
            .filter(|(_, window)| window == start)
            .any(|(at, _)| {
                line.get(at + start.len()..)
                    .unwrap_or_default()
                    .iter()
                    .take_while(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
                    })
                    .count()
                    >= *length
            })
    })
}

fn contains(line: &[u8], needle: &[u8]) -> bool {
    line.windows(needle.len()).any(|window| window == needle)
}

/// The files whose added lines in `diff` look like they hold a secret.
pub fn secrets_in_diff(diff: &[u8]) -> Vec<RepoPath> {
    let mut found: Vec<RepoPath> = Vec::new();
    let mut file: Option<RepoPath> = None;
    let mut in_hunk = false;
    for line in diff.split(|byte| *byte == b'\n') {
        if line.starts_with(b"diff --git ") {
            in_hunk = false;
            file = None;
        } else if !in_hunk && line.starts_with(b"+++ ") {
            let name = line.get(4..).unwrap_or_default();
            // Git ends a name holding a space with a tab.
            let name = name.strip_suffix(b"\t").unwrap_or(name);
            file = name.strip_prefix(b"b/").map(|name| RepoPath(name.to_vec()));
        } else if line.starts_with(b"@@") {
            in_hunk = true;
        } else if in_hunk && line.starts_with(b"+") && has_secret(line) {
            if let Some(file) = &file {
                if found.last() != Some(file) {
                    found.push(file.clone());
                }
            }
        }
    }
    found
}

/// What the screen warns about.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Findings {
    /// Files that look like they hold a secret, by name or staged content.
    pub secrets: Vec<RepoPath>,
    /// Changed files over [`LARGE_FILE_BYTES`], with their size.
    pub large: Vec<(RepoPath, u64)>,
    /// A merge, rebase or similar that stopped part way.
    pub unfinished: Option<&'static str>,
    /// Submodules that are not as the branch records them.
    pub submodules: Vec<submodule::Finding>,
}

impl Findings {
    /// Whether staging `path` would take back commits the branch records.
    pub fn is_stale(&self, path: &RepoPath) -> bool {
        self.submodules
            .iter()
            .any(|found| found.path == *path && found.is_stale())
    }
}

/// The operation a repository is in the middle of, if any.
pub fn unfinished_operation(git_dir: &Path) -> Option<&'static str> {
    [
        ("MERGE_HEAD", "merge"),
        ("rebase-merge", "rebase"),
        ("rebase-apply", "rebase"),
        ("CHERRY_PICK_HEAD", "cherry-pick"),
        ("REVERT_HEAD", "revert"),
        ("BISECT_LOG", "bisect"),
    ]
    .into_iter()
    .find(|(marker, _)| git_dir.join(marker).exists())
    .map(|(_, name)| name)
}

pub fn read(git: &Git, status: &Status) -> Result<Findings, GitError> {
    let mut findings = Findings {
        unfinished: unfinished_operation(git.git_dir()),
        // A list that cannot be read must not hide the other warnings.
        submodules: submodule::findings(git, status).unwrap_or_default(),
        ..Findings::default()
    };
    for entry in &status.entries {
        let deleted = entry.worktree == Some(crate::status::Change::Deleted)
            || entry.index == Some(crate::status::Change::Deleted);
        if deleted {
            continue;
        }
        if is_secret_name(&entry.path) {
            findings.secrets.push(entry.path.clone());
        }
        if let Ok(metadata) = git.root().join(entry.path.to_path()).symlink_metadata() {
            if metadata.is_file() && metadata.len() > LARGE_FILE_BYTES {
                findings.large.push((entry.path.clone(), metadata.len()));
            }
        }
    }
    if status.has_staged() {
        let staged = git.read(
            [
                // Names outside ASCII stay readable in the headers.
                "-c",
                "core.quotePath=false",
                "diff",
                "--cached",
                "--unified=0",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--src-prefix=a/",
                "--dst-prefix=b/",
            ],
            MAX_SCAN_BYTES,
        )?;
        for path in secrets_in_diff(&staged.stdout) {
            if !findings.secrets.contains(&path) {
                findings.secrets.push(path);
            }
        }
    }
    Ok(findings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_files_are_recognised_and_examples_are_not() {
        for name in [".env", "a/.env.local", "id_ed25519", "cert.PEM", "x/.netrc"] {
            assert!(is_secret_name(&RepoPath::new(name)), "{name}");
        }
        for name in [
            ".env.example",
            "env.rs",
            "id_rsa.pub",
            "pem/readme.md",
            ".environment",
        ] {
            assert!(!is_secret_name(&RepoPath::new(name)), "{name}");
        }
    }

    #[test]
    fn tokens_need_their_full_shape() {
        let token = format!("key = \"ghp_{}\"", "a1".repeat(18));
        assert!(has_secret(token.as_bytes()));
        assert!(has_secret(format!("AKIA{}", "Q".repeat(16)).as_bytes()));
        // Joined here so that secret scanners do not read a key in the source.
        let header = concat!("-----BEGIN OPENSSH ", "PRIVATE ", "KEY-----");
        assert!(has_secret(header.as_bytes()));
        assert!(!has_secret(b"see ghp_ tokens in the guide"));
        assert!(!has_secret(b"-----BEGIN PUBLIC KEY-----"));
        assert!(!has_secret(b"AKIAshort"));
    }

    #[test]
    fn only_added_lines_are_reported_with_their_file() {
        let secret = format!("AKIA{}", "Z".repeat(16));
        let diff = format!(
            "diff --git a/old b/old\n--- a/old\n+++ b/old\n@@ -1 +0,0 @@\n-{secret}\n\
             diff --git a/my file b/my file\n--- /dev/null\n+++ b/my file\t\n@@ -0,0 +1,2 @@\n+{secret}\n+{secret}\n"
        );
        assert_eq!(secrets_in_diff(diff.as_bytes()), [RepoPath::new("my file")]);
    }
}
