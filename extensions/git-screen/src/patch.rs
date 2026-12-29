//! A smaller patch for the lines a person marked, for `git apply`.
//!
//! Staging applies it to the index. Unstaging and discarding apply it in
//! reverse, to the index and to the file. The rules are those of `git add -p`:
//! a change that was not marked is left out, or kept as an unchanged line,
//! depending on which side the patch has to match.

use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Context,
    Add,
    Remove,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchLine {
    pub op: Op,
    /// The line's bytes without its marker and line feed.
    pub text: Vec<u8>,
    /// Whether a line feed follows it in the file.
    pub newline: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    /// The number of the hunk's first line on each side, counting from one.
    pub old_start: usize,
    pub new_start: usize,
    pub lines: Vec<PatchLine>,
}

/// One file's diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patch {
    /// The lines before the first hunk.
    pub header: Vec<Vec<u8>>,
    pub hunks: Vec<Hunk>,
}

/// `12,3` or `12` as start and count.
fn range(text: &[u8]) -> Option<(usize, usize)> {
    let text = std::str::from_utf8(text).ok()?;
    let (start, count) = text.split_once(',').unwrap_or((text, "1"));
    let (start, count) = (start.parse::<usize>().ok()?, count.parse::<usize>().ok()?);
    // For an empty side Git names the line before the change.
    Some((start.checked_add(usize::from(count == 0))?, count))
}

fn hunk_header(line: &[u8]) -> Option<((usize, usize), (usize, usize))> {
    let mut words = line.split(|byte| *byte == b' ');
    if words.next()? != b"@@" {
        return None;
    }
    let old = range(words.next()?.strip_prefix(b"-")?)?;
    let new = range(words.next()?.strip_prefix(b"+")?)?;
    Some((old, new))
}

fn without_newline(lines: &mut [PatchLine]) -> Option<()> {
    lines.last_mut()?.newline = false;
    Some(())
}

impl Patch {
    /// Read the diff of one file. `None` for anything without line changes,
    /// such as a binary file, or for output that is not one whole diff.
    pub fn parse(diff: &[u8]) -> Option<Self> {
        let diff = diff.strip_suffix(b"\n").unwrap_or(diff);
        let mut input = diff.split(|byte| *byte == b'\n').peekable();
        let mut header = Vec::new();
        while let Some(line) = input.next_if(|line| !line.starts_with(b"@@ ")) {
            header.push(line.to_vec());
        }
        let mut hunks = Vec::new();
        while let Some(line) = input.next() {
            let ((old_start, mut old_left), (new_start, mut new_left)) =
                hunk_header(line)?;
            let mut lines: Vec<PatchLine> = Vec::new();
            while old_left > 0 || new_left > 0 {
                let line = input.next()?;
                let (op, text) = match line.split_first() {
                    // Git may write an empty unchanged line with no marker.
                    None => (Op::Context, line),
                    Some((b' ', text)) => (Op::Context, text),
                    Some((b'+', text)) => (Op::Add, text),
                    Some((b'-', text)) => (Op::Remove, text),
                    Some((b'\\', _)) => {
                        without_newline(&mut lines)?;
                        continue;
                    }
                    Some(_) => return None,
                };
                if op != Op::Add {
                    old_left = old_left.checked_sub(1)?;
                }
                if op != Op::Remove {
                    new_left = new_left.checked_sub(1)?;
                }
                lines.push(PatchLine {
                    op,
                    text: text.to_vec(),
                    newline: true,
                });
            }
            if input.next_if(|line| line.starts_with(b"\\")).is_some() {
                without_newline(&mut lines)?;
            }
            hunks.push(Hunk {
                old_start,
                new_start,
                lines,
            });
        }
        (!hunks.is_empty()).then_some(Self { header, hunks })
    }

    /// Whether the file is a link or another repository, which has no lines
    /// to choose between.
    pub fn is_whole_only(&self) -> bool {
        self.header
            .iter()
            .any(|line| line.ends_with(b" 120000") || line.ends_with(b" 160000"))
    }

    /// The patch holding only the `chosen` lines, named by hunk and line.
    /// `reverse` says it will be applied backwards. `None` when nothing chosen
    /// is a change.
    pub fn partial(
        &self,
        chosen: &BTreeSet<(usize, usize)>,
        reverse: bool,
    ) -> Option<Vec<u8>> {
        let mut body = Vec::new();
        // How many more lines the new side has than the old one so far.
        let mut grown = 0_isize;
        let mut kept_context = false;
        for (number, hunk) in self.hunks.iter().enumerate() {
            let lines = choose(hunk, number, chosen, reverse);
            if lines.iter().all(|line| line.op == Op::Context) {
                continue;
            }
            let lines = end_lines(lines);
            let old = lines.iter().filter(|line| line.op != Op::Add).count();
            let new = lines.iter().filter(|line| line.op != Op::Remove).count();
            // The side the patch must match keeps its line numbers.
            let (old_start, new_start) = if reverse {
                let new_start = hunk.new_start;
                (new_start.checked_add_signed(-grown)?, new_start)
            } else {
                let old_start = hunk.old_start;
                (old_start, old_start.checked_add_signed(grown)?)
            };
            grown = grown.checked_add_unsigned(new)?.checked_sub_unsigned(old)?;
            kept_context |= if reverse { old > 0 } else { new > 0 };
            let start = |first: usize, count: usize| {
                first.saturating_sub(usize::from(count == 0))
            };
            body.extend_from_slice(
                format!(
                    "@@ -{},{old} +{},{new} @@\n",
                    start(old_start, old),
                    start(new_start, new)
                )
                .as_bytes(),
            );
            for line in lines {
                write_line(&mut body, &line);
            }
        }
        if body.is_empty() {
            return None;
        }
        let mut patch = self.header_for(reverse, kept_context);
        patch.extend(body);
        Some(patch)
    }

    /// The header of a partial patch. Choosing only part of a new or deleted
    /// file leaves a file on the side that had none, so it becomes a change.
    fn header_for(&self, reverse: bool, other_side_has_lines: bool) -> Vec<u8> {
        let find = |start: &[u8]| self.header.iter().find(|line| line.starts_with(start));
        let was_new = find(b"new file mode").is_some();
        let was_deleted = find(b"deleted file mode").is_some();
        let becomes_change =
            other_side_has_lines && ((reverse && was_new) || (!reverse && was_deleted));
        let renamed = |line: &[u8], from: &[u8], to: &[u8]| {
            // `+++ b/name` and `+++ "b/name"`, as Git quotes unusual names.
            let rest = line.get(from.len()..)?;
            let (quote, rest) = match rest.strip_prefix(b"\"") {
                Some(rest) => (&b"\""[..], rest),
                None => (&b""[..], rest),
            };
            let rest = rest.get(2..)?;
            let side: &[u8] = if to == b"--- " { b"a/" } else { b"b/" };
            Some([to, quote, side, rest].concat())
        };
        let mut patch = Vec::new();
        for line in &self.header {
            let mode = line.starts_with(b"new file mode")
                || line.starts_with(b"deleted file mode");
            let names = line.starts_with(b"--- ") || line.starts_with(b"+++ ");
            if !(line.starts_with(b"diff --git") || mode || names) {
                continue;
            }
            if becomes_change && mode {
                continue;
            }
            let written = if becomes_change && line == b"--- /dev/null" {
                find(b"+++ ").and_then(|other| renamed(other, b"+++ ", b"--- "))
            } else if becomes_change && line == b"+++ /dev/null" {
                find(b"--- ").and_then(|other| renamed(other, b"--- ", b"+++ "))
            } else {
                None
            };
            patch.extend_from_slice(written.as_deref().unwrap_or(line));
            patch.push(b'\n');
        }
        patch
    }
}

/// The lines of one hunk as the partial patch keeps them.
fn choose(
    hunk: &Hunk,
    number: usize,
    chosen: &BTreeSet<(usize, usize)>,
    reverse: bool,
) -> Vec<PatchLine> {
    let unchanged = |line: &PatchLine| PatchLine {
        op: Op::Context,
        ..line.clone()
    };
    hunk.lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            let picked = chosen.contains(&(number, index));
            match line.op {
                Op::Context => Some(line.clone()),
                _ if picked => Some(line.clone()),
                // Not picked: the side the patch must match still has it.
                Op::Remove => (!reverse).then(|| unchanged(line)),
                Op::Add => reverse.then(|| unchanged(line)),
            }
        })
        .collect()
}

/// A line without a line feed can only be the last one of its side. Leaving
/// lines out or keeping them may put lines after it, so give it one there.
fn end_lines(lines: Vec<PatchLine>) -> Vec<PatchLine> {
    let last_old = lines.iter().rposition(|line| line.op != Op::Add);
    let last_new = lines.iter().rposition(|line| line.op != Op::Remove);
    let mut ended = Vec::with_capacity(lines.len() + 1);
    for (index, mut line) in lines.into_iter().enumerate() {
        if line.newline {
            ended.push(line);
            continue;
        }
        let more_old = last_old.is_some_and(|last| last > index);
        let more_new = last_new.is_some_and(|last| last > index);
        match line.op {
            Op::Add => {
                line.newline = more_new;
                ended.push(line);
            }
            Op::Remove => {
                line.newline = more_old;
                ended.push(line);
            }
            Op::Context if more_old == more_new => {
                line.newline = more_old;
                ended.push(line);
            }
            // Only one side goes on: the line changes by gaining a line feed.
            Op::Context => {
                ended.push(PatchLine {
                    op: Op::Remove,
                    text: line.text.clone(),
                    newline: more_old,
                });
                ended.push(PatchLine {
                    op: Op::Add,
                    newline: more_new,
                    ..line
                });
            }
        }
    }
    ended
}

fn write_line(patch: &mut Vec<u8>, line: &PatchLine) {
    patch.push(match line.op {
        Op::Context => b' ',
        Op::Add => b'+',
        Op::Remove => b'-',
    });
    patch.extend_from_slice(&line.text);
    patch.push(b'\n');
    if !line.newline {
        patch.extend_from_slice(b"\\ No newline at end of file\n");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CHANGE: &[u8] = b"diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n\
        @@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n@@ -10,2 +10,3 @@\n j\n+new\n k\n";

    fn chosen(lines: &[(usize, usize)]) -> BTreeSet<(usize, usize)> {
        lines.iter().copied().collect()
    }

    fn partial(diff: &[u8], lines: &[(usize, usize)], reverse: bool) -> String {
        let patch = Patch::parse(diff).expect("a diff");
        let bytes = patch.partial(&chosen(lines), reverse).expect("a patch");
        String::from_utf8(bytes).expect("text")
    }

    #[test]
    fn a_line_not_chosen_stays_on_the_side_that_must_match() {
        assert_eq!(
            partial(CHANGE, &[(0, 2)], false),
            "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,3 +1,4 @@\n a\n b\n+B\n c\n"
        );
        assert_eq!(
            partial(CHANGE, &[(0, 1)], true),
            "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -1,4 +1,3 @@\n a\n-b\n B\n c\n"
        );
    }

    #[test]
    fn later_hunks_move_by_what_was_chosen_before_them() {
        let both = partial(CHANGE, &[(0, 2), (1, 1)], false);
        assert!(both.contains("@@ -10,2 +11,3 @@\n j\n+new\n k\n"), "{both}");
        let second = partial(CHANGE, &[(1, 1)], false);
        assert!(
            second.ends_with("@@ -10,2 +10,3 @@\n j\n+new\n k\n"),
            "{second}"
        );
        assert!(!second.contains("-b"), "{second}");
    }

    #[test]
    fn part_of_a_new_or_deleted_file_becomes_a_change_where_needed() {
        let added = b"diff --git a/n b/n\nnew file mode 100644\nindex 0..1\n\
            --- /dev/null\n+++ b/n\n@@ -0,0 +1,2 @@\n+one\n+two\n";
        assert_eq!(
            partial(added, &[(0, 0)], false),
            "diff --git a/n b/n\nnew file mode 100644\n--- /dev/null\n+++ b/n\n\
             @@ -0,0 +1,1 @@\n+one\n"
        );
        assert_eq!(
            partial(added, &[(0, 0)], true),
            "diff --git a/n b/n\n--- a/n\n+++ b/n\n@@ -1,1 +1,2 @@\n+one\n two\n"
        );
        let deleted = b"diff --git \"a/n\\t\" \"b/n\\t\"\ndeleted file mode 100644\n\
            --- \"a/n\\t\"\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-one\n-two\n";
        assert_eq!(
            partial(deleted, &[(0, 1)], false),
            "diff --git \"a/n\\t\" \"b/n\\t\"\n--- \"a/n\\t\"\n+++ \"b/n\\t\"\n\
             @@ -1,2 +1,1 @@\n one\n-two\n"
        );
        assert!(partial(deleted, &[(0, 1)], true).contains("deleted file mode"));
    }

    #[test]
    fn a_missing_last_line_feed_is_kept_only_at_the_end() {
        let diff =
            b"--- a/x\n+++ b/x\n@@ -1 +1,2 @@\n-old\n\\ No newline at end of file\n\
            +old\n+more\n\\ No newline at end of file\n";
        assert_eq!(
            partial(diff, &[(0, 2)], false),
            "--- a/x\n+++ b/x\n@@ -1,1 +1,2 @@\n-old\n\\ No newline at end of file\n\
             +old\n+more\n\\ No newline at end of file\n"
        );
    }

    #[test]
    fn what_is_not_one_text_diff_is_refused() {
        assert_eq!(Patch::parse(b"Binary files a/x and b/x differ\n"), None);
        assert_eq!(Patch::parse(b""), None);
        assert_eq!(Patch::parse(b"@@ -1 +1 @@\n-a\n"), None);
        assert_eq!(Patch::parse(b"@@ -x +1 @@\n-a\n+b\n"), None);
        assert_eq!(Patch::parse(b"@@ -1 +1 @@\nwhat\n"), None);
        let patch = Patch::parse(CHANGE).expect("a diff");
        assert!(!patch.is_whole_only());
        assert_eq!(patch.partial(&chosen(&[(0, 0), (7, 7)]), false), None);
        let link = b"index 1..2 120000\n@@ -1 +1 @@\n-a\n+b\n";
        assert!(Patch::parse(link).expect("a diff").is_whole_only());
    }
}
