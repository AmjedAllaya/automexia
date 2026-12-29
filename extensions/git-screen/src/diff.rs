//! The change shown beside the list.
//!
//! External diff programs and text converters are switched off, so looking at a
//! file never runs a program the repository named.

use std::ffi::OsString;
use std::io::Read;

use crate::conflict::{Conflicted, Names};
use crate::git::{Git, GitError};
use crate::patch::{Hunk, Op, Patch, PatchLine};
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
    /// A line of the first side of a conflict.
    Ours,
    /// A line of the second side of a conflict.
    Theirs,
    /// The name of the file whose lines follow.
    File,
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
    /// The same change with its exact bytes, when single lines of it can be
    /// picked.
    pub patch: Option<Patch>,
    /// The conflicts shown, when a side of each can be taken.
    pub conflict: Option<Box<Conflict>>,
}

/// The conflicts of the shown file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub file: Conflicted,
    pub names: Vec<Names>,
    /// The line of each conflict's heading.
    pub starts: Vec<usize>,
}

impl Conflict {
    /// The conflict the cursor on `line` is in, or else the first one.
    pub fn at(&self, line: usize) -> usize {
        self.starts
            .iter()
            .rposition(|start| *start <= line)
            .unwrap_or(0)
    }
}

/// The first line number on the new side of a `@@ -a,b +c,d @@` header.
fn new_side(header: &str) -> Option<u32> {
    let after = header.split(" +").nth(1)?;
    after.split([',', ' ']).next()?.parse().ok()
}

impl Diff {
    pub fn note(text: impl Into<String>) -> Self {
        Self {
            lines: vec![DiffLine {
                kind: LineKind::Note,
                text: text.into(),
            }],
            patch: None,
            conflict: None,
        }
    }

    pub fn is_change(&self, index: usize) -> bool {
        self.lines
            .get(index)
            .is_some_and(|line| matches!(line.kind, LineKind::Added | LineKind::Removed))
    }

    pub fn first_change(&self) -> usize {
        if let Some(conflict) = &self.conflict {
            return conflict.starts.first().copied().unwrap_or(0);
        }
        (0..self.lines.len())
            .find(|index| self.is_change(*index))
            .unwrap_or(0)
    }

    /// Every changed line: its place on screen, then its hunk and line as
    /// `Patch` counts them.
    pub fn changes(&self) -> impl Iterator<Item = (usize, (usize, usize))> + '_ {
        let (mut hunks, mut line) = (0_usize, 0_usize);
        self.lines
            .iter()
            .enumerate()
            .filter_map(move |(at, entry)| match entry.kind {
                LineKind::Hunk => {
                    hunks += 1;
                    line = 0;
                    None
                }
                LineKind::Note => None,
                kind => {
                    // A new file is shown without a hunk header.
                    let place = (hunks.saturating_sub(1), line);
                    line += 1;
                    (kind != LineKind::Context).then_some((at, place))
                }
            })
    }

    /// The first and last changed line of the hunk that holds `index`.
    pub fn hunk_around(&self, index: usize) -> Option<(usize, usize)> {
        let is_header = |line: &DiffLine| line.kind == LineKind::Hunk;
        let start = self
            .lines
            .iter()
            .take(index.saturating_add(1))
            .rposition(is_header)
            .unwrap_or(0);
        let end = self
            .lines
            .iter()
            .enumerate()
            .skip(start + 1)
            .find(|(_, line)| is_header(line))
            .map_or(self.lines.len(), |(at, _)| at);
        let mut changes = (start..end).filter(|at| self.is_change(*at));
        let first = changes.next()?;
        Some((first, changes.next_back().unwrap_or(first)))
    }

    /// The line of the file on disk that `index` shows, for opening an editor.
    pub fn file_line(&self, index: usize) -> u32 {
        let mut next = 1;
        let mut found = 1;
        for (at, line) in self.lines.iter().enumerate() {
            match line.kind {
                LineKind::Hunk => next = new_side(&line.text).unwrap_or(next),
                LineKind::Note => {}
                kind => {
                    found = next;
                    if kind != LineKind::Removed {
                        next = next.saturating_add(1);
                    }
                }
            }
            if at >= index && !matches!(line.kind, LineKind::Hunk | LineKind::Note) {
                break;
            }
        }
        found.max(1)
    }

    /// Add lines of a file as they are on disk, endings left out.
    pub(crate) fn extend(&mut self, kind: LineKind, found: Option<&[&[u8]]>) {
        for line in found.unwrap_or_default() {
            if self.lines.len() >= MAX_DIFF_LINES {
                return;
            }
            let line = line.strip_suffix(b"\n").unwrap_or(line);
            self.push(kind, line.strip_suffix(b"\r").unwrap_or(line));
        }
    }

    pub(crate) fn push(&mut self, kind: LineKind, bytes: &[u8]) {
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
            // A submodule's commits, gained and lost.
            Some(b' ') if !in_hunk && line.starts_with(b"  > ") => LineKind::Added,
            Some(b' ') if !in_hunk && line.starts_with(b"  < ") => LineKind::Removed,
            // Git's own remarks, such as a missing line feed at the end.
            Some(b'\\') if in_hunk => LineKind::Note,
            Some(b'+') if in_hunk => LineKind::Added,
            Some(b'-') if in_hunk => LineKind::Removed,
            _ if in_hunk => LineKind::Context,
            // Outside a hunk only these say something the list does not.
            _ if line.starts_with(b"Binary files")
                || line.starts_with(b"old mode")
                || line.starts_with(b"new mode")
                || line.starts_with(b"rename ")
                || line.starts_with(b"Subproject")
                || line.starts_with(b"Submodule ") =>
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

/// The diff of several files, as one commit changes them, each under its name.
pub fn parse_files(output: &[u8], truncated: bool) -> Diff {
    let mut all = Diff::default();
    let mut start = 0;
    let mut starts: Vec<usize> = Vec::new();
    for line in output.split_inclusive(|byte| *byte == b'\n') {
        if line.starts_with(b"diff --git ") {
            starts.push(start);
        }
        start += line.len();
    }
    // What comes before the first file is the summary of all of them.
    let summary = output.get(..*starts.first().unwrap_or(&output.len()));
    for line in split_lines(summary.unwrap_or_default()) {
        if !line.is_empty() && all.lines.len() < MAX_DIFF_LINES {
            all.push(LineKind::Context, line);
        }
    }
    for (number, from) in starts.iter().enumerate() {
        let to = starts.get(number + 1).copied().unwrap_or(output.len());
        let file = output.get(*from..to).unwrap_or_default();
        if all.lines.len() >= MAX_DIFF_LINES {
            return truncate(all);
        }
        all.push(LineKind::File, file_name(file));
        let room = MAX_DIFF_LINES - all.lines.len();
        let mut lines = parse(file, false).lines;
        let cut = lines.len() > room;
        lines.truncate(room);
        all.lines.append(&mut lines);
        if cut {
            return truncate(all);
        }
    }
    if truncated {
        return truncate(all);
    }
    all
}

/// The name in a `diff --git a/x b/x` line, or the whole of an unusual one.
fn file_name(file: &[u8]) -> &[u8] {
    let line = split_lines(file).next().unwrap_or_default();
    let names = line.strip_prefix(b"diff --git ").unwrap_or(line);
    // Unrenamed, the line is `a/NAME b/NAME`.
    let length = names.len().saturating_sub(5) / 2;
    let first = names.get(2..2 + length);
    let second = names.get(5 + length..);
    match (first, second) {
        (Some(first), Some(second)) if first == second => first,
        _ => names,
    }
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
    diff.patch = Some(all_added(&bytes));
    diff
}

/// A whole new file as one hunk, its lines as they are on disk.
fn all_added(bytes: &[u8]) -> Patch {
    let lines = bytes
        .split_inclusive(|byte| *byte == b'\n')
        .map(|line| {
            let text = line.strip_suffix(b"\n");
            PatchLine {
                op: Op::Add,
                text: text.unwrap_or(line).to_vec(),
                newline: text.is_some(),
            }
        })
        .collect();
    Patch {
        header: Vec::new(),
        hunks: vec![Hunk {
            old_start: 1,
            new_start: 1,
            lines,
        }],
    }
}

/// The options that make Git's diff one that `git apply` takes back, whatever
/// the person's configuration says.
pub const PATCH_OPTIONS: [&str; 6] = [
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--src-prefix=a/",
    "--dst-prefix=b/",
    "--unified=3",
];

/// The change to `entry`: what is staged, or what is on disk and not staged.
pub fn read(git: &Git, entry: &Entry, staged: bool) -> Result<Diff, GitError> {
    if entry.untracked {
        return Ok(new_file(git, &entry.path));
    }
    // A submodule is shown as the commits it gained and lost.
    let mut arguments: Vec<OsString> = ["diff", "-M", "--submodule=log"]
        .iter()
        .chain(&PATCH_OPTIONS)
        .map(OsString::from)
        .collect();
    if staged {
        arguments.push("--cached".into());
    }
    arguments.push("--".into());
    arguments.push(entry.path.pathspec());
    if let Some(original) = &entry.original {
        arguments.push(original.pathspec());
    }
    let captured = git.read(arguments, MAX_DIFF_BYTES)?;
    let mut diff = parse(&captured.stdout, captured.truncated);
    if !captured.truncated && diff.lines.len() <= MAX_DIFF_LINES {
        diff.patch = Patch::parse(&captured.stdout);
    }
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
    fn a_submodule_shows_the_commits_it_gained_and_lost() {
        let diff = parse(b"Submodule lib 111..222:\n  > Two\n  < One\n", false);
        let kinds: Vec<_> = diff.lines.iter().map(|line| line.kind).collect();
        assert_eq!(kinds, [LineKind::Note, LineKind::Added, LineKind::Removed]);
    }

    #[test]
    fn a_commit_names_each_file_above_its_lines() {
        let diff = parse_files(
            b" 2 files changed\n\ndiff --git a/one two b/one two\n@@ -1 +1 @@\n-a\n+b\n\
              diff --git a/old b/new\nrename from old\nrename to new\n",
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
                (LineKind::Context, " 2 files changed"),
                (LineKind::File, "one two"),
                (LineKind::Hunk, "@@ -1 +1 @@"),
                (LineKind::Removed, "-a"),
                (LineKind::Added, "+b"),
                (LineKind::File, "a/old b/new"),
                (LineKind::Note, "rename from old"),
                (LineKind::Note, "rename to new"),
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
