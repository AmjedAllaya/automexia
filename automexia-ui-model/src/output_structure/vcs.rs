//! Version-control output: changed-file listings, short status codes, push
//! and fetch result rows, commit ranges and diffstats.
//!
//! The shapes are the ones every tool of the kind prints (`modified:   path`,
//! ` M path`, `a1b2c3d..e4f5a6b  main -> main`, ` path | 12 +++---`), read from
//! the words alone.

use super::{
    lexer::Word,
    lines::{cover, merge, Tok},
    FieldRole,
};

/// What a changed-file label says happened to the file.
fn status_label(label: &str) -> Option<FieldRole> {
    Some(match label {
        "modified" | "typechange" => FieldRole::Warning,
        "new file" => FieldRole::Success,
        "renamed" | "copied" => FieldRole::Info,
        "deleted" | "both modified" | "both added" | "both deleted" | "added by us"
        | "added by them" | "deleted by us" | "deleted by them" => FieldRole::Error,
        _ => return None,
    })
}

fn tok_at(toks: &[Tok], start: u32) -> Option<usize> {
    toks.iter().position(|t| t.start == start)
}

/// `modified:   src/main.rs`, `new file:   a.txt`, `renamed:    a -> b`,
/// `both modified:   f`: an indented label of one to three words, a colon,
/// then what changed. The label takes the outcome's color, the files are paths.
/// Returns whether the row was read as one.
pub(super) fn changed_file(text: &str, words: &[Word], toks: &mut Vec<Tok>) -> bool {
    let Some(first) = words.first() else {
        return false;
    };
    // Only an indented, lower-case label can be one: `Label: value` facts are
    // handled elsewhere and `Modified: yesterday` is a fact.
    if first.start == 0
        || !first
            .core(text)
            .starts_with(|c: char| c.is_ascii_lowercase())
    {
        return false;
    }
    let Some(colon) = words.iter().take(3).position(|w| w.colon) else {
        return false;
    };
    // What changed: one file, or `old -> new`.
    let rest = &words[colon + 1..];
    let arrow = |w: &Word| matches!(w.raw(text), "->" | "=>");
    if !(rest.len() == 1 || (rest.len() == 3 && arrow(&rest[1]))) {
        return false;
    }
    let (start, end) = (first.core_start, words[colon].core_end);
    let Some(label) = text.get(start as usize..end as usize) else {
        return false;
    };
    let mut buffer = [0u8; 16];
    if label.len() > buffer.len() || !label.is_ascii() {
        return false;
    }
    for (slot, byte) in buffer.iter_mut().zip(label.bytes()) {
        *slot = byte.to_ascii_lowercase();
    }
    let Ok(label) = std::str::from_utf8(&buffer[..label.len()]) else {
        return false;
    };
    let Some(role) = status_label(label) else {
        return false;
    };
    let (Some(a), Some(b)) = (tok_at(toks, start), tok_at(toks, words[colon].core_start))
    else {
        return false;
    };
    let colon_end = toks[b].end + 1;
    merge(toks, a, b, role, colon_end.min(text.len() as u32));
    for file in rest.iter().filter(|w| !arrow(w)) {
        if let Some(index) = tok_at(toks, file.core_start) {
            if toks[index].plain() {
                toks[index].role = Some(FieldRole::Path);
            }
        }
    }
    true
}

fn short_code_role(code: u8) -> Option<FieldRole> {
    match code {
        b'M' | b'T' => Some(FieldRole::Warning),
        b'A' => Some(FieldRole::Success),
        b'D' | b'U' => Some(FieldRole::Error),
        b'R' | b'C' => Some(FieldRole::Info),
        b'?' | b'!' => Some(FieldRole::Muted),
        _ => None,
    }
}

/// ` M src/main.rs`, `A  new.rs`, `?? notes.md`, `UU conflict.rs`, `R  a -> b`:
/// a one- or two-letter status code, then a file. A single letter needs a
/// leading space or two spaces after it, so `A README.md` in a sentence is
/// not one. Each letter takes the color of what it says.
pub(super) fn short_status(text: &str, words: &[Word], toks: &mut Vec<Tok>) -> bool {
    let (Some(first), Some(second)) = (words.first(), words.get(1)) else {
        return false;
    };
    let code = first.raw(text).as_bytes();
    if words.len() > 4
        || code.is_empty()
        || code.len() > 2
        || !code.iter().all(|&b| short_code_role(b).is_some())
    {
        return false;
    }
    let marks = code.iter().filter(|b| matches!(b, b'?' | b'!')).count();
    if marks == 1 || (marks == 2 && code[0] != code[1]) {
        return false;
    }
    let name = second.core(text);
    if code.len() == 1 {
        let gap = text
            .get(first.end as usize..second.start as usize)
            .map_or(0, str::len);
        if (first.start == 0 && gap < 2) || !name.contains(['/', '.']) {
            return false;
        }
    }
    if name.is_empty() {
        return false;
    }
    for (offset, &byte) in code.iter().enumerate() {
        if let Some(role) = short_code_role(byte) {
            let at = first.start + offset as u32;
            cover(toks, at, at + 1, role);
        }
    }
    if let Some(index) = tok_at(toks, second.core_start) {
        if toks[index].plain() {
            toks[index].role = Some(FieldRole::Path);
        }
    }
    true
}

/// What a bracketed result in a push or fetch row says: `[rejected]`,
/// `[new branch]`, `[up to date]`.
fn ref_summary(phrase: &str) -> Option<FieldRole> {
    Some(match phrase {
        "rejected" | "remote rejected" | "deleted" => FieldRole::Error,
        "new branch" | "new tag" | "new ref" => FieldRole::Success,
        "forced update" => FieldRole::Warning,
        "tag update" => FieldRole::Info,
        "up to date" => FieldRole::Muted,
        _ => return None,
    })
}

/// ` ! [rejected]        main -> main (non-fast-forward)`,
/// ` * [new branch]      feature -> origin/feature`: a bracketed result near
/// the start of the row. A `!` in front of it is an error too.
pub(super) fn ref_result(text: &str, words: &[Word], toks: &mut Vec<Tok>) -> bool {
    // The result opens the row, or follows a one-character flag or a range.
    let open = match words.first().map(|w| w.raw(text)) {
        Some(first) if first.starts_with('[') => 0,
        Some("!" | "*" | "+" | "-" | "=") => 1,
        Some(first) if is_commit_range(first) => 1,
        _ => return false,
    };
    if !words
        .get(open)
        .is_some_and(|w| w.raw(text).starts_with('['))
    {
        return false;
    }
    let Some(close) =
        (open..words.len().min(open + 3)).find(|&i| words[i].raw(text).ends_with(']'))
    else {
        return false;
    };
    let (start, end) = (words[open].core_start, words[close].core_end);
    let Some(phrase) = text.get(start as usize..end as usize) else {
        return false;
    };
    let mut buffer = [0u8; 16];
    if phrase.len() > buffer.len() || !phrase.is_ascii() {
        return false;
    }
    for (slot, byte) in buffer.iter_mut().zip(phrase.bytes()) {
        *slot = byte.to_ascii_lowercase();
    }
    let Some(role) = std::str::from_utf8(&buffer[..phrase.len()])
        .ok()
        .and_then(ref_summary)
    else {
        return false;
    };
    let (Some(a), Some(b)) = (tok_at(toks, start), tok_at(toks, words[close].core_start))
    else {
        return false;
    };
    merge(toks, a, b, role, end);
    if open == 1 && words[0].raw(text) == "!" {
        cover(toks, words[0].start, words[0].end, FieldRole::Error);
    }
    true
}

/// `12 insertions(+)` and `4 deletions(-)` in a diffstat summary.
pub(super) fn change_word(word: &str) -> Option<FieldRole> {
    match word {
        "insertion(+" | "insertions(+" => Some(FieldRole::Added),
        "deletion(-" | "deletions(-" => Some(FieldRole::Removed),
        _ => None,
    }
}

/// The bar of a diffstat row, ` src/main.rs | 12 +++++-----`: a run of `+`
/// then a run of `-` right after a count that follows a `|`.
pub(super) fn stat_bar(text: &str, word: &Word, toks: &mut Vec<Tok>) -> bool {
    let raw = word.raw(text);
    let bytes = raw.as_bytes();
    if bytes.len() < 2
        || bytes.len() > 120
        || !matches!(bytes[0], b'+' | b'-')
        || !bytes.iter().all(|b| matches!(b, b'+' | b'-'))
    {
        return false;
    }
    let count = toks.len();
    if count < 2
        || toks[count - 1].role != Some(FieldRole::Number)
        || text.get(toks[count - 2].start as usize..toks[count - 2].end as usize)
            != Some("|")
    {
        return false;
    }
    let plus = bytes.iter().take_while(|&&b| b == b'+').count();
    let mut push = |from: usize, to: usize, role: FieldRole| {
        if to > from {
            toks.push(Tok {
                start: word.start + from as u32,
                end: word.start + to as u32,
                role: Some(role),
                colon: false,
                comma: false,
                quoted: false,
            });
        }
    };
    push(0, plus, FieldRole::Added);
    push(plus, bytes.len(), FieldRole::Removed);
    true
}

/// `1a2b3c4..5d6e7f8` and `1a2b3c4...5d6e7f8`: the range a push or fetch moved.
pub(super) fn is_commit_range(text: &str) -> bool {
    // Two hashes of at least seven digits and the dots between them; this runs
    // for every word, so reject by length and first byte before searching.
    if !(16..=81).contains(&text.len()) || !text.as_bytes()[0].is_ascii_hexdigit() {
        return false;
    }
    let Some((left, right)) = text.split_once("..") else {
        return false;
    };
    let right = right.strip_prefix('.').unwrap_or(right);
    let hex = |part: &str| {
        (7..=40).contains(&part.len()) && part.bytes().all(|b| b.is_ascii_hexdigit())
    };
    hex(left) && hex(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_commit_range_is_two_hashes_joined_by_dots() {
        assert!(is_commit_range("1a2b3c4..5d6e7f8"));
        assert!(is_commit_range("1a2b3c4...5d6e7f8"));
        assert!(!is_commit_range("1a2b3c4.5d6e7f8"));
        assert!(!is_commit_range("abc..def"));
        assert!(!is_commit_range("main..feature"));
    }

    #[test]
    fn status_labels_have_outcomes() {
        assert_eq!(status_label("modified"), Some(FieldRole::Warning));
        assert_eq!(status_label("new file"), Some(FieldRole::Success));
        assert_eq!(status_label("both modified"), Some(FieldRole::Error));
        assert_eq!(status_label("Modified"), None);
        assert_eq!(status_label("note"), None);
    }
}
