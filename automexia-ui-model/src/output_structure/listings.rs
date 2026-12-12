//! File listings: the rows of `ls -l` and the connectors of `tree`.
//!
//! A long listing row opens with a permission string (`drwxr-xr-x`), which says
//! what the entry is: a directory, a link, an executable or a plain file. The
//! name follows the date. A tree row is a run of trunks (`│`) and one connector
//! (`├──`, `└──`) and then a name; a name is a directory when the next row sits
//! deeper.

use super::{
    lexer::Word,
    lines::{push_field, Tok},
    Field, FieldRole,
};

/// What a permission string says the entry is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Entry {
    Plain,
    Directory,
    Link,
    Executable,
}

/// `drwxr-xr-x`, `-rw-r--r--.`, `lrwxrwxrwx@`: a type, nine permission
/// characters, and an optional marker for an access list or an attribute.
fn permissions(word: &str) -> Option<Entry> {
    let bytes = word.as_bytes();
    if !(10..=11).contains(&bytes.len()) {
        return None;
    }
    if !matches!(
        bytes[0],
        b'-' | b'd' | b'l' | b'c' | b'b' | b'p' | b's' | b'D' | b'?'
    ) || !bytes[1..10].iter().all(|b| {
        matches!(
            b,
            b'r' | b'w' | b'x' | b's' | b'S' | b't' | b'T' | b'-' | b'?'
        )
    }) || (bytes.len() == 11 && !matches!(bytes[10], b'.' | b'+' | b'@'))
    {
        return None;
    }
    Some(match bytes[0] {
        b'd' => Entry::Directory,
        b'l' => Entry::Link,
        b'-' if [3, 6, 9]
            .iter()
            .any(|&at| matches!(bytes[at], b'x' | b's' | b't')) =>
        {
            Entry::Executable
        }
        _ => Entry::Plain,
    })
}

/// A size or a count: `48`, `4.0K`.
fn is_total(word: &str) -> bool {
    let digits = word.trim_end_matches(['K', 'M', 'G', 'T', 'k']);
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit() || b == b'.')
}

/// `total 48` above a long listing.
fn total_row(text: &str, words: &[Word], toks: &mut [Tok]) {
    if let [first, second] = words {
        if first.core(text) == "total" && is_total(second.core(text)) {
            if let Some(tok) = toks.first_mut() {
                tok.role = Some(FieldRole::Muted);
            }
        }
    }
}

/// A long listing row: the permissions are quiet (a directory's and a link's
/// keep a color), and the name takes the color of what it is. A name is never a
/// number or a version, whatever it looks like.
fn long_row(text: &str, words: &[Word], toks: &mut [Tok]) {
    let Some(first) = words.first() else {
        return;
    };
    let Some(entry) = permissions(first.core(text)) else {
        return;
    };
    if toks.first().is_none_or(|t| t.start != first.core_start) {
        return;
    }
    // Without a date it is a word in a sentence, not a listing row.
    let Some(date) = toks
        .iter()
        .position(|t| t.role == Some(FieldRole::Timestamp))
    else {
        return;
    };
    toks[0].role = Some(match entry {
        Entry::Directory => FieldRole::Info,
        Entry::Link => FieldRole::Identifier,
        _ => FieldRole::Muted,
    });
    let name = match entry {
        Entry::Directory => Some(FieldRole::Heading),
        Entry::Link => Some(FieldRole::Identifier),
        Entry::Executable => Some(FieldRole::Success),
        Entry::Plain => None,
    };
    // The lexer trims the `>` of `->` as wrapping punctuation, so the arrow
    // is found by its word.
    let arrow = words.iter().find(|w| w.raw(text) == "->").and_then(|w| {
        let at = toks[date + 1..]
            .iter()
            .position(|t| t.start == w.core_start)?;
        Some((date + 1 + at, w.end))
    });
    let name_end = arrow.map_or(toks.len(), |(at, _)| at);
    for tok in &mut toks[date + 1..name_end] {
        tok.role = name;
        tok.quoted = false;
    }
    if let Some((arrow, end)) = arrow {
        toks[arrow].role = Some(FieldRole::Muted);
        toks[arrow].end = end;
        for tok in &mut toks[arrow + 1..] {
            tok.role = Some(FieldRole::Path);
            tok.quoted = false;
        }
    }
}

/// Style the rows of a long listing.
#[inline(never)]
pub(super) fn row(text: &str, words: &[Word], toks: &mut [Tok]) {
    long_row(text, words, toks);
    total_row(text, words, toks);
}

/// A trunk of a tree: the vertical line that continues a branch.
fn is_trunk(raw: &str) -> bool {
    matches!(raw, "\u{2502}" | "|")
}

/// The connector of a tree row. The ASCII ones (`tree` in a locale without
/// box-drawing characters) are only read inside a tree, see [`tree_row`].
fn connector_kind(raw: &str) -> Option<bool> {
    match raw {
        "\u{251c}\u{2500}\u{2500}"
        | "\u{2514}\u{2500}\u{2500}"
        | "\u{251c}\u{2500}"
        | "\u{2514}\u{2500}" => Some(false),
        "|--" | "`--" => Some(true),
        _ => None,
    }
}

/// What a tree row says: how deep its connector sits, and the fields it adds.
pub(super) struct Tree {
    /// Character column of the connector, capped at 255.
    pub depth: u8,
    /// The name, when it is a plain name that a deeper row below makes a
    /// directory.
    pub directory: Option<(u32, u32)>,
}

/// One row of `tree` output. The trunks and the connector are quiet. A name
/// before `->` is a link and the target a path.
pub(super) fn tree_row(
    text: &str,
    words: &[Word],
    in_tree: bool,
    out: &mut Vec<Field>,
) -> Option<Tree> {
    let first = words.first()?;
    // Trunks and connectors start with a box-drawing byte or an ASCII bar.
    if !matches!(
        text.as_bytes().get(first.start as usize),
        Some(0xE2 | b'|' | b'`' | b'+' | b'\\')
    ) {
        return None;
    }
    let mut at = 0;
    while words.get(at).is_some_and(|w| is_trunk(w.raw(text))) {
        at += 1;
    }
    let connector = words.get(at)?;
    // An ASCII connector needs a tree (or a lone word that may be its root)
    // above it: `|-- x` alone is a sentence.
    let ascii = connector_kind(connector.raw(text))?;
    if (ascii && !in_tree) || at + 1 >= words.len() {
        return None;
    }
    push_field(out, first.start, connector.end, FieldRole::Muted);
    let name = &words[at + 1];
    let last = &words[words.len() - 1];
    let column = text
        .get(..connector.start as usize)
        .map_or(0, |prefix| prefix.chars().count());
    let depth = column.min(255) as u8;
    let arrow = words[at + 1..]
        .iter()
        .position(|w| w.raw(text) == "->")
        .map(|found| at + 1 + found);
    match arrow {
        Some(arrow) if arrow > at + 1 && arrow + 1 < words.len() => {
            push_field(out, name.start, words[arrow - 1].end, FieldRole::Identifier);
            push_field(out, words[arrow].start, words[arrow].end, FieldRole::Muted);
            push_field(out, words[arrow + 1].start, last.end, FieldRole::Path);
            Some(Tree {
                depth,
                directory: None,
            })
        }
        _ => Some(Tree {
            depth,
            directory: Some((name.start, last.end)),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permissions_say_what_an_entry_is() {
        assert_eq!(permissions("drwxr-xr-x"), Some(Entry::Directory));
        assert_eq!(permissions("drwxr-xr-x."), Some(Entry::Directory));
        assert_eq!(permissions("lrwxrwxrwx@"), Some(Entry::Link));
        assert_eq!(permissions("-rwxr-xr-x"), Some(Entry::Executable));
        assert_eq!(permissions("-rw-r--r--"), Some(Entry::Plain));
        assert_eq!(permissions("crw-rw----"), Some(Entry::Plain));
        for word in [
            "-rw-r--r-",
            "-rw-r--r--x",
            "xrw-r--r--",
            "-rw-r--r-z",
            "drwxr-xr-",
            "--",
            "",
        ] {
            assert_eq!(permissions(word), None, "{word}");
        }
    }

    #[test]
    fn totals_are_counts_or_sizes() {
        assert!(is_total("48"));
        assert!(is_total("4.0K"));
        assert!(!is_total("K"));
        assert!(!is_total("x"));
    }
}
