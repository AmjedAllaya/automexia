//! Changes suggested in comments: reading one, and making the file it asks
//! for.
//!
//! A comment's text is written by other people. Only a change that can be
//! shown exactly as it would be written is offered, and it is applied only to
//! the commit that was read.

use automexia_git_screen::text::is_direction_control;

/// Lines of a file a comment asks to replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The first and last line replaced, counted from one in the new file.
    pub first: u64,
    pub last: u64,
    /// What goes there instead; none removes them.
    pub lines: Vec<String>,
}

impl Change {
    /// Such as `line 4` or `lines 4-6`.
    pub fn range(&self) -> String {
        if self.first == self.last {
            format!("line {}", self.first)
        } else {
            format!("lines {}-{}", self.first, self.last)
        }
    }
}

/// What a comment suggests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Suggested {
    Change(Change),
    /// Why it cannot be applied from here.
    Unfit(&'static str),
}

pub const SEVERAL: &str = "It suggests more than one change; apply them on the web (o).";
pub const HIDDEN: &str =
    "It holds characters that do not show, so check and apply it on the web (o).";
pub const OLDER: &str =
    "It was written before the newest commit; apply it on the web (o).";
pub const OUTDATED: &str = "The lines it was written for have changed since.";
pub const UNCLOSED: &str = "Its code block is not closed; apply it on the web (o).";

/// A fenced block of a comment.
struct Block<'a> {
    info: &'a str,
    lines: Vec<&'a str>,
    closed: bool,
}

/// The mark, its length and the indentation of a line that opens or closes a
/// fence, with what follows it.
fn fence(line: &str) -> Option<(char, usize, usize, &str)> {
    let indent = line.len() - line.trim_start_matches(' ').len();
    let rest = line.get(indent..)?;
    let mark = rest
        .chars()
        .next()
        .filter(|mark| matches!(mark, '`' | '~'))?;
    let length = rest.len() - rest.trim_start_matches(mark).len();
    let info = rest.get(length..)?.trim();
    let opens = indent <= 3 && length >= 3 && !(mark == '`' && info.contains('`'));
    opens.then_some((mark, length, indent, info))
}

fn blocks(text: &str) -> Vec<Block<'_>> {
    let mut found = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some((mark, length, indent, info)) = fence(line) else {
            continue;
        };
        let mut block = Block {
            info,
            lines: Vec::new(),
            closed: false,
        };
        for line in lines.by_ref() {
            let closes = fence(line).is_some_and(|(other, long, _, rest)| {
                other == mark && long >= length && rest.is_empty()
            });
            if closes {
                block.closed = true;
                break;
            }
            let spaces = line.len() - line.trim_start_matches(' ').len();
            block
                .lines
                .push(line.get(spaces.min(indent)..).unwrap_or(line));
        }
        found.push(block);
    }
    found
}

/// The lines before and after the commented one that a block replaces, when it
/// is a suggestion. `relative` also reads GitLab's `suggestion:-2+1`.
fn reach(info: &str, relative: bool) -> Option<(u64, u64)> {
    let rest = info.strip_prefix("suggestion")?;
    if rest.is_empty() {
        return Some((0, 0));
    }
    let (before, after) = rest.strip_prefix(":-")?.split_once('+')?;
    relative.then_some(())?;
    Some((before.parse().ok()?, after.parse().ok()?))
}

fn hidden(character: char) -> bool {
    (character.is_control() && character != '\t') || is_direction_control(character)
}

/// The change `text` suggests for the lines `on` of the new file at `path`, or
/// `None` for a comment that suggests none. `on` is `None` once those lines
/// are gone.
pub fn suggested(
    text: &str,
    path: &str,
    on: Option<(u64, u64)>,
    relative: bool,
) -> Option<Suggested> {
    let mut found = blocks(text)
        .into_iter()
        .filter_map(|block| Some((reach(block.info, relative)?, block)));
    let ((before, after), block) = found.next()?;
    let unfit = |why| Some(Suggested::Unfit(why));
    if found.next().is_some() {
        return unfit(SEVERAL);
    }
    if !block.closed {
        return unfit(UNCLOSED);
    }
    let unseen = |line: &str| line.chars().any(hidden);
    if unseen(path) || block.lines.iter().any(|line| unseen(line)) {
        return unfit(HIDDEN);
    }
    let Some((first, last)) = on else {
        return unfit(OUTDATED);
    };
    let (Some(first), Some(last)) = (first.checked_sub(before), last.checked_add(after))
    else {
        return unfit(OUTDATED);
    };
    if first == 0 || last < first {
        return unfit(OUTDATED);
    }
    Some(Suggested::Change(Change {
        first,
        last,
        lines: block.lines.into_iter().map(str::to_owned).collect(),
    }))
}

fn ending(line: &[u8]) -> &'static [u8] {
    if line.ends_with(b"\r\n") {
        b"\r\n"
    } else if line.ends_with(b"\n") {
        b"\n"
    } else {
        b""
    }
}

/// `path` as part of a request path, or `None` for one that could name
/// something else. `keep` says that `/` separates parts of the request too.
pub fn requested(path: &str, keep: bool) -> Option<String> {
    let plain = path
        .split('/')
        .all(|part| !part.is_empty() && part != "." && part != "..");
    plain.then(|| {
        path.bytes()
            .map(|byte| {
                let unchanged = byte.is_ascii_alphanumeric()
                    || b"-_.~".contains(&byte)
                    || (keep && byte == b'/');
                if unchanged {
                    char::from(byte).to_string()
                } else {
                    format!("%{byte:02X}")
                }
            })
            .collect()
    })
}

/// `content` with the lines `change` names replaced, its line endings kept.
/// `None` when it is not text or has no such lines.
pub fn replaced(content: &[u8], change: &Change) -> Option<Vec<u8>> {
    if content.contains(&0) {
        return None;
    }
    let lines: Vec<&[u8]> = content.split_inclusive(|byte| *byte == b'\n').collect();
    let first = usize::try_from(change.first).ok()?.checked_sub(1)?;
    let end = usize::try_from(change.last).ok()?;
    let (kept, rest) = lines.split_at_checked(first)?;
    let (old, after) = rest.split_at_checked(end.checked_sub(first)?)?;
    let between = match ending(old.first()?) {
        b"\r\n" => b"\r\n".as_slice(),
        _ => b"\n",
    };
    let at_end = ending(old.last()?);
    let mut made = kept.concat();
    for (at, line) in change.lines.iter().enumerate() {
        made.extend_from_slice(line.as_bytes());
        let last = at + 1 == change.lines.len();
        made.extend_from_slice(if last { at_end } else { between });
    }
    made.extend(after.concat());
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(first: u64, last: u64, lines: &[&str]) -> Suggested {
        Suggested::Change(Change {
            first,
            last,
            lines: lines.iter().map(|line| (*line).to_owned()).collect(),
        })
    }

    #[test]
    fn a_suggestion_names_its_lines_and_what_goes_there() {
        let text = "Better:\n\n```suggestion\nlet a = 1;\n\tlet b;\n```\nThanks";
        assert_eq!(
            suggested(text, "a.rs", Some((4, 6)), false),
            Some(change(4, 6, &["let a = 1;", "\tlet b;"]))
        );
        // A longer fence holds a shorter one, and an empty one removes.
        assert_eq!(
            suggested("````suggestion\n```\n````", "a.rs", Some((2, 2)), false),
            Some(change(2, 2, &["```"]))
        );
        assert_eq!(
            suggested("```suggestion\r\n```\r\n", "a.rs", Some((2, 3)), false),
            Some(change(2, 3, &[]))
        );
        // GitLab counts lines around the commented one.
        assert_eq!(
            suggested("~~~suggestion:-2+1\nx\n~~~", "a.rs", Some((9, 9)), true),
            Some(change(7, 10, &["x"]))
        );
    }

    #[test]
    fn only_a_suggestion_block_counts() {
        for text in [
            "Use `suggestion` here",
            "```rust\nlet a;\n```",
            // Quoted inside another block, it is only shown.
            "````markdown\n```suggestion\nx\n```\n````",
            "```suggestions\nx\n```",
            "    ```suggestion\n    x\n    ```",
        ] {
            assert_eq!(
                suggested(text, "a.rs", Some((1, 1)), true),
                None,
                "{text:?}"
            );
        }
        // Offsets mean something to GitLab only.
        assert_eq!(
            suggested("```suggestion:-1+0\nx\n```", "a.rs", Some((3, 3)), false),
            None
        );
    }

    #[test]
    fn what_cannot_be_shown_or_placed_is_not_offered() {
        let unfit = |why| Some(Suggested::Unfit(why));
        let one = "```suggestion\nx\n```";
        let two = format!("{one}\nor\n{one}");
        assert_eq!(suggested(&two, "a.rs", Some((1, 1)), false), unfit(SEVERAL));
        assert_eq!(
            suggested("```suggestion\nx", "a.rs", Some((1, 1)), false),
            unfit(UNCLOSED)
        );
        for character in ['\u{202e}', '\u{200b}', '\u{1b}', '\r'] {
            let text = format!("```suggestion\na{character}b\n```");
            assert_eq!(suggested(&text, "a.rs", Some((1, 1)), false), unfit(HIDDEN));
        }
        assert_eq!(suggested(one, "a.rs", None, false), unfit(OUTDATED));
        assert_eq!(
            suggested(one, "a\u{202e}.rs", Some((1, 1)), false),
            unfit(HIDDEN)
        );
        assert_eq!(
            suggested("```suggestion:-5+0\nx\n```", "a.rs", Some((3, 3)), true),
            unfit(OUTDATED)
        );
    }

    #[test]
    fn a_path_is_sent_as_one_name() {
        assert_eq!(
            requested("src/a b#?.rs", true).as_deref(),
            Some("src/a%20b%23%3F.rs")
        );
        assert_eq!(requested("src/a.rs", false).as_deref(), Some("src%2Fa.rs"));
        for path in ["", "/etc", "a//b", "a/../b", "./a"] {
            assert_eq!(requested(path, true), None, "{path:?}");
        }
    }

    #[test]
    fn lines_are_replaced_and_the_endings_kept() {
        let apply = |content: &str, first, last, lines: &[&str]| {
            let Suggested::Change(change) = change(first, last, lines) else {
                return None;
            };
            replaced(content.as_bytes(), &change)
                .map(|made| String::from_utf8_lossy(&made).into_owned())
        };
        let some = |text: &str| Some(text.to_owned());
        assert_eq!(
            apply("a\nb\nc\n", 2, 2, &["B", "B2"]),
            some("a\nB\nB2\nc\n")
        );
        assert_eq!(
            apply("a\r\nb\r\n", 1, 1, &["A", "A2"]),
            some("A\r\nA2\r\nb\r\n")
        );
        // No line feed is added at the end of a file that had none.
        assert_eq!(apply("a\nb", 2, 2, &["B"]), some("a\nB"));
        assert_eq!(apply("a\nb\nc\n", 1, 2, &[]), some("c\n"));
        assert_eq!(apply("a\n", 2, 2, &["x"]), None);
        assert_eq!(apply("a\n", 0, 1, &["x"]), None);
        assert_eq!(apply("a\0\n", 1, 1, &["x"]), None);
    }
}
