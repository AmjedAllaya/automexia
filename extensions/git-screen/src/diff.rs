//! The change shown beside the list.
//!
//! External diff programs and text converters are switched off, so looking at a
//! file never runs a program the repository named.

use std::ffi::OsString;
use std::io::Read;

use crate::git::{Git, GitError};
use crate::status::{Entry, RepoPath};
use crate::text::printable;

/// Most bytes and lines of one diff kept.
pub const MAX_DIFF_BYTES: usize = 1024 * 1024;
pub const MAX_DIFF_LINES: usize = 5_000;
/// Most bytes of one line shown.
const MAX_LINE_BYTES: usize = 2_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    Added,
    Removed,
    Hunk,
    Context,
    /// A sentence from the screen, not part of the file.
    Note,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    pub lines: Vec<DiffLine>,
}

impl Diff {
    pub fn note(text: impl Into<String>) -> Self {
        Self {
            lines: vec![DiffLine {
                kind: LineKind::Note,
                text: text.into(),
            }],
        }
    }

    fn push(&mut self, kind: LineKind, bytes: &[u8]) {
        let kept = bytes.get(..MAX_LINE_BYTES).unwrap_or(bytes);
        self.lines.push(DiffLine {
            kind,
            text: printable(kept),
        });
    }
}

fn split_lines(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    bytes
        .split(|byte| *byte == b'\n')
        .map(|line| line.strip_suffix(b"\r").unwrap_or(line))
}

/// Turn Git's unified diff into lines, leaving out the file header the screen
/// already shows.
pub fn parse(output: &[u8], truncated: bool) -> Diff {
    let mut diff = Diff::default();
    let mut in_hunk = false;
    for line in split_lines(output) {
        if diff.lines.len() >= MAX_DIFF_LINES {
            return truncate(diff);
        }
        let kind = match line.first() {
            Some(b'@') => {
                in_hunk = true;
                LineKind::Hunk
            }
            Some(b'd') if line.starts_with(b"diff --") => {
                in_hunk = false;
                continue;
            }
            Some(b'+') if in_hunk => LineKind::Added,
            Some(b'-') if in_hunk => LineKind::Removed,
            _ if in_hunk => LineKind::Context,
            // Outside a hunk only these say something the list does not.
            _ if line.starts_with(b"Binary files")
                || line.starts_with(b"old mode")
                || line.starts_with(b"new mode")
                || line.starts_with(b"rename ")
                || line.starts_with(b"Subproject") =>
            {
                LineKind::Note
            }
            _ => continue,
        };
        diff.push(kind, line);
    }
    if truncated {
        return truncate(diff);
    }
    diff
}

fn truncate(mut diff: Diff) -> Diff {
    diff.lines.push(DiffLine {
        kind: LineKind::Note,
        text: "The rest of this change is too long to show here.".to_owned(),
    });
    diff
}

/// A file Git does not track yet, shown as all new lines.
fn new_file(git: &Git, path: &RepoPath) -> Diff {
    let full = git.root().join(path.to_path());
    let Ok(metadata) = full.symlink_metadata() else {
        return Diff::note("This file is no longer there.");
    };
    if metadata.file_type().is_symlink() {
        let target = std::fs::read_link(&full)
            .map(|target| printable(target.to_string_lossy().as_bytes()))
            .unwrap_or_default();
        return Diff::note(format!("A new link to {target}"));
    }
    if !metadata.is_file() {
        return Diff::note("A folder with its own repository.");
    }
    let mut bytes = Vec::new();
    let read = std::fs::File::open(&full)
        .and_then(|file| file.take(MAX_DIFF_BYTES as u64 + 1).read_to_end(&mut bytes));
    if let Err(error) = read {
        return Diff::note(format!("This file cannot be read: {error}"));
    }
    let truncated = bytes.len() > MAX_DIFF_BYTES;
    bytes.truncate(MAX_DIFF_BYTES);
    if bytes.contains(&0) {
        return Diff::note(format!("A new binary file of {} bytes.", metadata.len()));
    }
    if bytes.is_empty() {
        return Diff::note("A new, empty file.");
    }
    let mut diff = Diff::default();
    for line in split_lines(&bytes) {
        if diff.lines.len() >= MAX_DIFF_LINES {
            return truncate(diff);
        }
        let mut marked = vec![b'+'];
        marked.extend_from_slice(line);
        diff.push(LineKind::Added, &marked);
    }
    if truncated {
        return truncate(diff);
    }
    diff
}

/// The change to `entry`: what is staged, or what is on disk and not staged.
pub fn read(git: &Git, entry: &Entry, staged: bool) -> Result<Diff, GitError> {
    if entry.untracked {
        return Ok(new_file(git, &entry.path));
    }
    let mut arguments: Vec<OsString> =
        ["diff", "--no-color", "--no-ext-diff", "--no-textconv", "-M"]
            .map(OsString::from)
            .to_vec();
    if staged {
        arguments.push("--cached".into());
    }
    arguments.push("--".into());
    arguments.push(entry.path.pathspec());
    if let Some(original) = &entry.original {
        arguments.push(original.pathspec());
    }
    let captured = git.read(arguments, MAX_DIFF_BYTES)?;
    let diff = parse(&captured.stdout, captured.truncated);
    Ok(if diff.lines.is_empty() {
        Diff::note("Nothing to show: only the file's details changed.")
    } else {
        diff
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_count_only_inside_a_hunk() {
        let diff = parse(
            b"diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-old\n+new\r\n same\n",
            false,
        );
        let seen: Vec<_> = diff
            .lines
            .iter()
            .map(|line| (line.kind, line.text.as_str()))
            .collect();
        assert_eq!(
            seen,
            [
                (LineKind::Hunk, "@@ -1 +1 @@"),
                (LineKind::Removed, "-old"),
                (LineKind::Added, "+new"),
                (LineKind::Context, " same"),
            ]
        );
    }

    #[test]
    fn hostile_content_is_defused_and_long_output_says_so() {
        let mut output = b"@@ -0,0 +1 @@\n".to_vec();
        for _ in 0..MAX_DIFF_LINES + 10 {
            output.extend_from_slice(b"+\x1b]0;title\x07\n");
        }
        let diff = parse(&output, false);
        assert_eq!(diff.lines.len(), MAX_DIFF_LINES + 1);
        assert!(diff
            .lines
            .iter()
            .all(|line| !line.text.chars().any(char::is_control)));
        assert_eq!(
            diff.lines.last().map(|line| line.kind),
            Some(LineKind::Note)
        );
    }
}
