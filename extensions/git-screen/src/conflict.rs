//! Conflicts in one file, read from the markers Git left, so that a side can be
//! taken with one key instead of editing by hand.
//!
//! A file whose markers cannot be told apart from its content is left to the
//! editor rather than guessed at.

use std::fs;
use std::io::Read;

use crate::actions::{self, Failure};
use crate::diff::{Conflict, Diff, LineKind, MAX_DIFF_BYTES, MAX_DIFF_LINES};
use crate::git::Git;
use crate::status::RepoPath;
use crate::text::printable;
use crate::undo::{FileState, Journal, Record};

/// Lines of the file shown around each conflict.
const AROUND: usize = 3;
/// Git's marker length unless the repository sets `conflict-marker-size`.
const MARKER_SIZE: usize = 7;
/// Longest side name shown.
const MAX_NAME: usize = 40;

/// Which lines of a conflict to keep.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    First,
    Second,
    Both,
}

/// One conflict, as line numbers from 0 of its markers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    open: usize,
    /// The common ancestor's marker, when Git wrote one.
    base: Option<usize>,
    divider: usize,
    close: usize,
    /// The words after the opening and the closing marker.
    first: String,
    second: String,
}

/// A conflicted file and where its conflicts are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflicted {
    content: Vec<u8>,
    blocks: Vec<Block>,
}

/// What to call the two sides of one conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Names {
    pub first: String,
    pub second: String,
}

/// The words after a marker of `size` times `byte`, when `line` is one.
fn marker(line: &[u8], byte: u8, size: usize) -> Option<&[u8]> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let (head, rest) = line.split_at_checked(size)?;
    if !head.iter().all(|found| *found == byte) {
        return None;
    }
    match rest.split_first() {
        None => Some(rest),
        Some((b' ', words)) => Some(words),
        Some(_) => None,
    }
}

fn lines(content: &[u8]) -> Vec<&[u8]> {
    content.split_inclusive(|byte| *byte == b'\n').collect()
}

/// A conflict whose closing marker is not yet read.
struct Open {
    at: usize,
    base: Option<usize>,
    divider: Option<usize>,
    first: String,
}

/// Find the conflicts. `None` when the markers do not pair up, or a line could
/// be either a marker or content.
fn find(content: &[u8], size: usize) -> Option<Vec<Block>> {
    let words = |found: &[u8]| printable(found);
    let mut blocks = Vec::new();
    let mut open: Option<Open> = None;
    for (at, line) in lines(content).into_iter().enumerate() {
        let opening = marker(line, b'<', size);
        let base = marker(line, b'|', size);
        let divider = marker(line, b'=', size).filter(|words| words.is_empty());
        let closing = marker(line, b'>', size);
        let Some(current) = &mut open else {
            if let Some(found) = opening {
                open = Some(Open {
                    at,
                    base: None,
                    divider: None,
                    first: words(found),
                });
            }
            continue;
        };
        if opening.is_some() {
            return None;
        }
        match (current.divider, divider, closing) {
            (None, Some(_), _) => current.divider = Some(at),
            (None, None, Some(_)) => return None,
            (None, None, None) => {
                if base.is_some() && current.base.replace(at).is_some() {
                    return None;
                }
            }
            (Some(_), Some(_), _) => return None,
            (Some(divider), None, Some(found)) => {
                blocks.push(Block {
                    open: current.at,
                    base: current.base,
                    divider,
                    close: at,
                    first: std::mem::take(&mut current.first),
                    second: words(found),
                });
                open = None;
            }
            (Some(_), None, None) => {}
        }
    }
    open.is_none().then_some(blocks)
}

impl Conflicted {
    pub fn parse(content: Vec<u8>, size: usize) -> Option<Self> {
        let blocks = find(&content, size)?;
        Some(Self { content, blocks })
    }

    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// The line of the file, from 1, where a conflict starts.
    pub fn line_of(&self, block: usize) -> u32 {
        let open = self.blocks.get(block).map_or(0, |block| block.open);
        u32::try_from(open + 1).unwrap_or(u32::MAX)
    }

    /// The file with one conflict replaced by the chosen lines.
    pub fn take(&self, block: usize, side: Side) -> Option<Vec<u8>> {
        let block = self.blocks.get(block)?;
        let lines = lines(&self.content);
        let first = lines.get(block.open + 1..block.base.unwrap_or(block.divider))?;
        let second = lines.get(block.divider + 1..block.close)?;
        let (first, second) = match side {
            Side::First => (first, &second[..0]),
            Side::Second => (&first[..0], second),
            Side::Both => (first, second),
        };
        Some(
            [
                lines.get(..block.open)?,
                first,
                second,
                lines.get(block.close + 1..)?,
            ]
            .concat()
            .concat(),
        )
    }

    /// The conflicts with a few lines around each, and where each one starts.
    pub fn show(&self, names: &[Names]) -> (Diff, Vec<usize>) {
        let lines = lines(&self.content);
        let mut diff = Diff::default();
        let mut starts = Vec::new();
        let mut shown = 0;
        let count = self.blocks.len();
        for (number, (block, names)) in self.blocks.iter().zip(names).enumerate() {
            if diff.lines.len() >= MAX_DIFF_LINES {
                break;
            }
            let from = block.open.saturating_sub(AROUND).max(shown);
            left_out(&mut diff, from - shown);
            diff.extend(LineKind::Context, lines.get(from..block.open));
            starts.push(diff.lines.len());
            let title = format!("conflict {} of {count}", number + 1);
            diff.push(LineKind::File, title.as_bytes());
            let first_end = block.base.unwrap_or(block.divider);
            diff.push(LineKind::Note, format!("── {}", names.first).as_bytes());
            diff.extend(LineKind::Ours, lines.get(block.open + 1..first_end));
            if let Some(base) = block.base {
                diff.push(LineKind::Note, "── before both changes".as_bytes());
                diff.extend(LineKind::Context, lines.get(base + 1..block.divider));
            }
            diff.push(LineKind::Note, format!("── {}", names.second).as_bytes());
            diff.extend(LineKind::Theirs, lines.get(block.divider + 1..block.close));
            diff.push(LineKind::Note, "──".as_bytes());
            let next = self
                .blocks
                .get(number + 1)
                .map_or(lines.len(), |next| next.open);
            shown = (block.close + 1 + AROUND).min(next);
            diff.extend(LineKind::Context, lines.get(block.close + 1..shown));
        }
        if starts.len() == count {
            left_out(&mut diff, lines.len().saturating_sub(shown));
        }
        (diff, starts)
    }
}

/// Say where lines of the file are not shown.
fn left_out(diff: &mut Diff, lines: usize) {
    let text = match lines {
        0 => return,
        1 => "⋯ 1 line not shown".to_owned(),
        _ => format!("⋯ {lines} lines not shown"),
    };
    diff.push(LineKind::Note, text.as_bytes());
}

/// Cut a name to what a key bar can hold.
fn short(name: &str) -> String {
    let full_commit = name.len() >= 40 && name.bytes().all(|b| b.is_ascii_hexdigit());
    if full_commit {
        return name.chars().take(7).collect();
    }
    if name.chars().count() <= MAX_NAME {
        return name.to_owned();
    }
    let mut cut: String = name.chars().take(MAX_NAME - 1).collect();
    cut.push('…');
    cut
}

/// Name the sides by branch, not by "ours" and "theirs", which swap meaning
/// during a rebase.
pub fn names(operation: Option<&str>, branch: Option<&str>, block: &Block) -> Names {
    let branch = branch.map(|name| printable(name.as_bytes()));
    let first_label = block.first.as_str();
    let second_label = block.second.as_str();
    let current = || match (&branch, first_label) {
        (Some(branch), "HEAD") => branch.clone(),
        _ => first_label.to_owned(),
    };
    let (first, second) = match operation {
        Some("rebase") => (
            "the new base".to_owned(),
            format!("your commit {second_label}"),
        ),
        Some("cherry-pick") => (current(), format!("picked {second_label}")),
        Some("revert") => (current(), "the revert".to_owned()),
        _ => (current(), second_label.to_owned()),
    };
    let named = |name: String, fallback: &str| {
        if name.trim().is_empty() {
            fallback.to_owned()
        } else {
            short(&name)
        }
    };
    Names {
        first: named(first, "first side"),
        second: named(second, "second side"),
    }
}

/// The marker length the repository asks for this file.
fn marker_size(git: &Git, path: &RepoPath) -> usize {
    // `check-attr` takes names, not pathspecs.
    let name = path.to_path();
    let asked = git.read(
        [
            "check-attr".as_ref(),
            "-z".as_ref(),
            "conflict-marker-size".as_ref(),
            "--".as_ref(),
            name.as_os_str(),
        ],
        4096,
    );
    asked
        .ok()
        .and_then(|answer| {
            let value = answer.stdout.split(|byte| *byte == 0).nth(2)?;
            std::str::from_utf8(value).ok()?.parse().ok()
        })
        .filter(|size| (1..=200).contains(size))
        .unwrap_or(MARKER_SIZE)
}

/// The file, or one byte more than the screen reads when it is larger.
fn bounded(full: &std::path::Path) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(full)?
        .take(MAX_DIFF_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Read a conflicted file, or say why it can only be solved by hand.
pub fn read(git: &Git, path: &RepoPath) -> Result<Conflicted, &'static str> {
    const GONE: &str = "One side removed this file. e edits it, space marks it solved.";
    let full = actions::inside(git, path).map_err(|_| GONE)?;
    let metadata = full.symlink_metadata().map_err(|_| GONE)?;
    if !metadata.is_file() {
        return Err("This conflict is not in a plain file. Solve it with git.");
    }
    let bytes = bounded(&full).map_err(|_| "This file cannot be read.")?;
    if bytes.len() > MAX_DIFF_BYTES || bytes.contains(&0) {
        return Err("This file is binary or too large here. e edits it.");
    }
    Conflicted::parse(bytes, marker_size(git, path))
        .ok_or("The conflict markers cannot be told apart here. e edits the file.")
}

/// What the screen shows beside a conflicted file. `operation` is what was
/// interrupted and `branch` the one checked out.
pub fn shown(
    git: &Git,
    path: &RepoPath,
    operation: Option<&str>,
    branch: Option<&str>,
) -> Diff {
    let file = match read(git, path) {
        Ok(file) => file,
        Err(why) => return Diff::note(why),
    };
    if file.blocks.is_empty() {
        return Diff::note("No conflicts are left in this file. Space marks it solved.");
    }
    let names: Vec<Names> = file
        .blocks
        .iter()
        .map(|block| names(operation, branch, block))
        .collect();
    let (mut diff, starts) = file.show(&names);
    diff.conflict = Some(Box::new(Conflict {
        file,
        names,
        starts,
    }));
    diff
}

/// Replace one conflict of the file as it was shown, keeping a copy.
pub fn apply(
    git: &Git,
    journal: &mut Journal,
    path: &RepoPath,
    shown: &Conflicted,
    block: usize,
    side: Side,
    name: &str,
) -> Result<String, Failure> {
    let before = actions::file_state(git, path)?;
    let full = actions::inside(git, path)?;
    if bounded(&full).ok().as_ref() != Some(&shown.content) {
        return Err(Failure(format!(
            "{} changed since it was shown. Look again.",
            path.shown()
        )));
    }
    let (Some(content), FileState::File { executable, .. }) =
        (shown.take(block, side), &before)
    else {
        return Err(Failure("There is no such conflict.".to_owned()));
    };
    let after = FileState::File {
        blob: actions::store(git, &content)?,
        executable: *executable,
    };
    actions::restore_state(git, path, &after)?;
    journal.push(Record::Take {
        path: path.clone(),
        before,
        after,
        side: name.to_owned(),
    })?;
    let left = shown.blocks.len().saturating_sub(1);
    Ok(if left == 0 {
        "No conflicts are left in this file. Space marks it solved.".to_owned()
    } else {
        format!("Took {name}. Conflicts left here: {left}.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO: &[u8] = b"a\n<<<<<<< HEAD\nours 1\n=======\ntheirs 1\n>>>>>>> side\nb\n\
<<<<<<< HEAD\nours 2\n||||||| base\nold 2\n=======\ntheirs 2\n>>>>>>> side\nc";

    fn parsed(content: &[u8]) -> Option<Conflicted> {
        Conflicted::parse(content.to_vec(), MARKER_SIZE)
    }

    #[test]
    fn each_side_and_both_replace_one_conflict_exactly() {
        let file = parsed(TWO).expect("conflicts");
        assert_eq!(file.blocks().len(), 2);
        let taken = |block, side| {
            String::from_utf8(file.take(block, side).expect("a block")).expect("text")
        };
        let second = "<<<<<<< HEAD\nours 2\n||||||| base\nold 2\n=======\ntheirs 2\n\
                      >>>>>>> side\nc";
        assert_eq!(taken(0, Side::First), format!("a\nours 1\nb\n{second}"));
        assert_eq!(taken(0, Side::Second), format!("a\ntheirs 1\nb\n{second}"));
        assert_eq!(
            taken(0, Side::Both),
            format!("a\nours 1\ntheirs 1\nb\n{second}")
        );
        let first = "a\n<<<<<<< HEAD\nours 1\n=======\ntheirs 1\n>>>>>>> side\nb\n";
        assert_eq!(taken(1, Side::Both), format!("{first}ours 2\ntheirs 2\nc"));
        assert_eq!(file.take(2, Side::First), None);
    }

    #[test]
    fn line_endings_and_longer_markers_are_kept() {
        let file = Conflicted::parse(
            b"<<<<<<<<< HEAD\r\n=======\r\n=========\r\nb\r\n>>>>>>>>> side\r\n".to_vec(),
            9,
        )
        .expect("a conflict");
        assert_eq!(file.take(0, Side::First).expect("first"), b"=======\r\n");
        assert_eq!(file.take(0, Side::Second).expect("second"), b"b\r\n");
    }

    #[test]
    fn unclear_markers_are_left_to_the_editor() {
        for content in [
            &b"<<<<<<< a\nx\n"[..],
            b"<<<<<<< a\n>>>>>>> b\n",
            b"<<<<<<< a\n<<<<<<< a\n=======\n>>>>>>> b\n",
            b"<<<<<<< a\nTitle\n=======\n=======\n>>>>>>> b\n",
            b"<<<<<<< a\n||||||| o\n||||||| o\n=======\n>>>>>>> b\n",
        ] {
            assert_eq!(parsed(content), None, "{content:?}");
        }
        // Lines that only look like markers outside a conflict are content.
        let plain = parsed(b"Title\n=======\n>>>>>>> quoted\n<<<<<<<<\n").expect("text");
        assert!(plain.blocks().is_empty());
    }

    #[test]
    fn lines_left_out_around_conflicts_are_counted() {
        let far = b"1\n2\n3\n4\n<<<<<<< a\n=======\n>>>>>>> b\n5\n6\n7\n8\n9\n10\n\
11\n<<<<<<< a\n=======\n>>>>>>> b\n12\n13\n14\n15\n16\n";
        let file = parsed(far).expect("conflicts");
        let names: Vec<Names> = file
            .blocks()
            .iter()
            .map(|block| names(None, None, block))
            .collect();
        let (diff, _) = file.show(&names);
        let left: Vec<&str> = diff
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .filter(|text| text.starts_with('⋯'))
            .collect();
        assert_eq!(
            left,
            [
                "⋯ 1 line not shown",
                "⋯ 1 line not shown",
                "⋯ 2 lines not shown",
            ]
        );
    }

    /// The largest file the screen reads, with a conflict every hundred lines.
    #[test]
    #[ignore = "benchmark: run with --release -- --ignored --nocapture"]
    fn benchmark_reading_the_largest_conflicted_file() {
        let block = format!(
            "{}<<<<<<< HEAD\nours\n=======\ntheirs\n>>>>>>> side\n",
            "a line of ordinary source code\n".repeat(95)
        );
        let content = block.repeat(MAX_DIFF_BYTES / block.len()).into_bytes();
        let rounds: u32 = 100;
        let start = std::time::Instant::now();
        for _ in 0..rounds {
            let file = parsed(std::hint::black_box(&content)).expect("conflicts");
            let names: Vec<Names> = file
                .blocks()
                .iter()
                .map(|block| names(Some("merge"), Some("main"), block))
                .collect();
            std::hint::black_box(file.show(&names));
            std::hint::black_box(file.take(0, Side::Both));
        }
        println!(
            "{} bytes, {} conflicts: {:?} to read, show and take one",
            content.len(),
            parsed(&content).map_or(0, |file| file.blocks().len()),
            start.elapsed() / rounds
        );
    }

    #[test]
    fn sides_are_named_by_branch_or_role() {
        let file = parsed(b"<<<<<<< HEAD\n=======\n>>>>>>> feature\n").expect("one");
        let block = &file.blocks()[0];
        let named = |operation, branch| {
            let names = names(operation, branch, block);
            (names.first, names.second)
        };
        let pair = |first: &str, second: &str| (first.to_owned(), second.to_owned());
        assert_eq!(named(Some("merge"), Some("main")), pair("main", "feature"));
        assert_eq!(
            named(Some("rebase"), None),
            pair("the new base", "your commit feature")
        );
        assert_eq!(
            named(Some("cherry-pick"), Some("main")),
            pair("main", "picked feature")
        );
        assert_eq!(named(None, None), pair("HEAD", "feature"));
        assert_eq!(short(&"a".repeat(40)), "aaaaaaa");
        assert_eq!(short(&"long name ".repeat(9)).chars().count(), MAX_NAME);
    }

    #[test]
    fn the_shown_lines_start_each_conflict_at_its_heading() {
        let file = parsed(TWO).expect("conflicts");
        let names: Vec<Names> = file
            .blocks()
            .iter()
            .map(|block| names(Some("merge"), Some("main"), block))
            .collect();
        let (diff, starts) = file.show(&names);
        assert_eq!(starts.len(), 2);
        for (number, start) in starts.iter().enumerate() {
            assert_eq!(
                diff.lines[*start].text,
                format!("conflict {} of 2", number + 1)
            );
        }
        let text: Vec<&str> = diff.lines.iter().map(|line| line.text.as_str()).collect();
        assert_eq!(
            text,
            [
                "a",
                "conflict 1 of 2",
                "── main",
                "ours 1",
                "── side",
                "theirs 1",
                "──",
                "b",
                "conflict 2 of 2",
                "── main",
                "ours 2",
                "── before both changes",
                "old 2",
                "── side",
                "theirs 2",
                "──",
                "c",
            ]
        );
    }
}
