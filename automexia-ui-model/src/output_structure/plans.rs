//! Infrastructure plans and applies: `# addr will be created`, the `+`, `-`,
//! `~` and `-/+` symbols of a plan, `1 to add, 0 to change, 1 to destroy`,
//! `Creating...` and `Creation complete after 12s`.
//!
//! The shapes come from the tools that print a plan before changing anything
//! (Terraform, OpenTofu, Pulumi and the like), read from the words alone. The
//! symbols are only read inside a plan: after a resource-opening row, or under
//! a line that introduces them, so ordinary bullets are never recolored.

use super::{
    lexer::Word,
    lines::{merge, Tok},
    FieldRole,
};

/// Where the rows being read sit in a plan.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Plan {
    #[default]
    None,
    /// Rows that start with a symbol are legend or output entries.
    Symbols,
    /// Inside a resource block opened at this indent.
    Block(u16),
}

/// What a plan symbol means: `+` creates, `-` destroys, `~` updates in place,
/// `-/+` and `+/-` replace, `<=` reads.
pub(super) fn symbol_role(word: &str) -> Option<FieldRole> {
    match word {
        "+" => Some(FieldRole::Added),
        "-" => Some(FieldRole::Removed),
        "~" => Some(FieldRole::Warning),
        "-/+" | "+/-" => Some(FieldRole::Error),
        "<=" => Some(FieldRole::Info),
        _ => None,
    }
}

/// How a plan says what will happen to a resource, as the end of the row.
const PHRASES: [(&[&str], FieldRole); 8] = [
    (&["will", "be", "created"], FieldRole::Success),
    (&["will", "be", "destroyed"], FieldRole::Error),
    (&["will", "be", "updated", "in-place"], FieldRole::Warning),
    (&["must", "be", "replaced"], FieldRole::Error),
    (&["will", "be", "replaced"], FieldRole::Error),
    (&["will", "be", "read", "during", "apply"], FieldRole::Info),
    (&["has", "been", "deleted"], FieldRole::Error),
    (&["has", "changed"], FieldRole::Warning),
];

fn tok_at(toks: &[Tok], start: u32) -> Option<usize> {
    toks.iter().position(|t| t.start == start)
}

/// `# aws_instance.web will be created`: the outcome phrase takes the color of
/// what will happen. `# (3 unchanged attributes hidden)` is quiet.
fn comment_row(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    if words.len() < 3 || words[0].raw(text) != "#" {
        return;
    }
    let last = words.len() - 1;
    for (phrase, role) in PHRASES {
        let n = phrase.len();
        if words.len() < n + 2 {
            continue;
        }
        let tail = &words[words.len() - n..];
        if tail
            .iter()
            .zip(phrase)
            .all(|(word, expected)| !word.quoted && word.core(text) == *expected)
        {
            let (Some(first), Some(end)) = (
                tok_at(toks, tail[0].core_start),
                tok_at(toks, words[last].core_start),
            ) else {
                return;
            };
            let end_at = toks[end].end;
            merge(toks, first, end, role, end_at);
            return;
        }
    }
    // `# (3 unchanged attributes hidden)`.
    let rest = text.get(words[1].start as usize..).unwrap_or("").trim_end();
    if rest.starts_with('(')
        && rest.ends_with("hidden)")
        && rest.contains(" unchanged ")
        && rest.len() <= 64
    {
        if let Some(first) = tok_at(toks, words[1].core_start) {
            let end_at = toks.last().map_or(0, |t| t.end);
            let last = toks.len() - 1;
            merge(toks, first, last, FieldRole::Muted, end_at);
        }
    }
}

/// `(known after apply)`, `(sensitive value)`, `(sensitive)`: placeholders,
/// not values. The parentheses are part of the field.
fn placeholders(text: &str, toks: &mut Vec<Tok>) {
    let word = |toks: &[Tok], i: usize| -> &str {
        toks.get(i)
            .filter(|t| t.plain())
            .and_then(|t| text.get(t.start as usize..t.end as usize))
            .unwrap_or("")
    };
    let mut i = 0;
    while i < toks.len() {
        let opens = toks[i].start > 0
            && text.as_bytes().get(toks[i].start as usize - 1) == Some(&b'(');
        if !opens {
            i += 1;
            continue;
        }
        let last = match word(toks, i) {
            "known" if word(toks, i + 1) == "after" && word(toks, i + 2) == "apply" => {
                Some(i + 2)
            }
            "sensitive" if word(toks, i + 1) == "value" => Some(i + 1),
            "sensitive" => Some(i),
            _ => None,
        };
        if let Some(last) = last {
            if text.as_bytes().get(toks[last].end as usize) == Some(&b')') {
                toks[i].start -= 1;
                let end = toks[last].end + 1;
                merge(toks, i, last, FieldRole::Muted, end);
            }
        }
        i += 1;
    }
}

/// Symbols at the start of a row, read only inside a plan. Returns nothing:
/// it updates `state` and the row's first token.
#[inline(never)]
pub(super) fn symbols(
    state: &mut Plan,
    text: &str,
    words: &[Word],
    indent: u16,
    toks: &mut Vec<Tok>,
) {
    let Some(first) = words.first() else {
        return;
    };
    let raw = first.raw(text);
    let symbol = symbol_role(raw).filter(|_| words.len() >= 2);
    let paint = |toks: &mut Vec<Tok>, role: FieldRole| {
        if let Some(at) = tok_at(toks, first.core_start) {
            toks[at].role = Some(role);
            toks[at].colon = false;
            toks[at].comma = false;
        } else if let Some(at) = toks.iter().position(|t| t.start >= first.start) {
            // A word the lexer split or merged: re-range its token.
            if toks[at].start < first.end {
                toks[at].start = first.start;
                toks[at].end = first.end;
                toks[at].role = Some(role);
                toks[at].colon = false;
                toks[at].comma = false;
            }
        }
    };
    match *state {
        Plan::Block(base) => {
            if raw == "}" && indent <= base.saturating_add(2) {
                *state = Plan::None;
                return;
            }
            if indent <= base {
                *state = Plan::None;
            } else {
                if let Some(role) = symbol {
                    paint(toks, role);
                }
                return;
            }
        }
        Plan::Symbols => {
            if let Some(role) = symbol {
                paint(toks, role);
                return;
            }
            *state = Plan::None;
        }
        Plan::None => {}
    }
    if let Some(role) = symbol {
        // Pulumi's summary: `+ 3 created`, `- 1 deleted`.
        if words.len() == 3
            && count_word(text, &words[1])
            && outcome(words[2].core(text)).is_some()
        {
            paint(toks, role);
            return;
        }
        // `+ resource "aws_instance" "web" {`, `~ data "x" "y" {`.
        let opener = words.len() >= 4
            && matches!(words[1].raw(text), "resource" | "data")
            && words[words.len() - 1].raw(text) == "{";
        if opener {
            paint(toks, role);
            *state = Plan::Block(indent);
            return;
        }
    }
    let last = words[words.len() - 1].raw(text);
    if last == "symbols:" || (last == "Outputs:" && text.trim() == "Changes to Outputs:")
    {
        *state = Plan::Symbols;
    }
}

/// What a count of this word means in a plan: `1 added`, `0 to change`.
fn outcome(word: &str) -> Option<FieldRole> {
    match word {
        "added" | "created" | "imported" => Some(FieldRole::Success),
        "changed" | "updated" | "modified" | "replaced" => Some(FieldRole::Warning),
        "destroyed" | "deleted" | "removed" | "forgotten" => Some(FieldRole::Error),
        "unchanged" => Some(FieldRole::Muted),
        _ => None,
    }
}

fn planned(word: &str) -> Option<FieldRole> {
    match word {
        "add" | "create" | "import" => Some(FieldRole::Success),
        "change" | "update" | "replace" => Some(FieldRole::Warning),
        "destroy" | "delete" | "remove" | "forget" => Some(FieldRole::Error),
        _ => None,
    }
}

/// A word of one to nine digits, checked on bytes: this runs on every word.
#[inline]
fn count_word(text: &str, word: &Word) -> bool {
    let (start, end) = (word.core_start as usize, word.core_end as usize);
    !word.quoted
        && (start + 1..=start + 9).contains(&end)
        && text
            .as_bytes()
            .get(start..end)
            .is_some_and(|bytes| bytes.iter().all(u8::is_ascii_digit))
}

/// `Plan: 1 to add, 0 to change, 1 to destroy.`, `Resources: 1 added, 0
/// changed, 1 destroyed.`, `+ 3 created`: a count and what happened to that
/// many resources, colored by what happened. One pair alone is only read after
/// a plan symbol, so `3 added to the list` stays a sentence.
#[inline]
fn counts(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    // A count is followed by another word; almost no row has one.
    if words.windows(2).any(|pair| count_word(text, &pair[0])) {
        counts_in_row(text, words, toks);
    }
}

#[inline(never)]
fn counts_in_row(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    let mut pairs: [(usize, usize, FieldRole); 8] = [(0, 0, FieldRole::Muted); 8];
    let mut found = 0;
    let mut i = 0;
    while i + 1 < words.len() && found < pairs.len() {
        if !count_word(text, &words[i]) {
            i += 1;
            continue;
        }
        let next = words[i + 1].core(text);
        let pair = if words[i + 1].quoted {
            None
        } else if let Some(role) = outcome(next) {
            Some((i + 1, role))
        } else if next == "to" {
            words
                .get(i + 2)
                .and_then(|w| planned(w.core(text)))
                .map(|role| (i + 2, role))
        } else {
            None
        };
        if let Some((end, role)) = pair {
            let zero = words[i].core(text).bytes().all(|b| b == b'0');
            let role = if zero { FieldRole::Zero } else { role };
            pairs[found] = (i, end, role);
            found += 1;
            i = end + 1;
        } else {
            i += 1;
        }
    }
    let after_symbol =
        found == 1 && pairs[0].0 == 1 && matches!(words[0].raw(text), "+" | "-" | "~");
    let unchanged = found == 1 && words.len() == 2 && pairs[0].2 == FieldRole::Muted;
    if found < 2 && !after_symbol && !unchanged {
        return;
    }
    for &(start, end, role) in pairs[..found].iter().rev() {
        let (Some(first), Some(last)) = (
            tok_at(toks, words[start].core_start),
            tok_at(toks, words[end].core_start),
        ) else {
            continue;
        };
        if first >= last || !toks[first..=last].iter().skip(1).all(Tok::plain) {
            continue;
        }
        let end_at = toks[last].end;
        merge(toks, first, last, role, end_at);
    }
}

/// `Creating...`, `Still creating...` after a label, and `Creation complete
/// after 12s`.
fn progress(text: &str, toks: &mut Vec<Tok>) {
    let word = |toks: &[Tok], i: usize| -> &str {
        toks.get(i)
            .and_then(|t| text.get(t.start as usize..t.end as usize))
            .unwrap_or("")
    };
    let mut i = 1;
    while i < toks.len() {
        let tok = toks[i];
        // Cheap guards first: a label before it, or the 8 bytes of `complete`.
        let after_label = tok.plain() && toks[i - 1].colon && !tok.colon;
        let maybe_complete = tok.plain()
            && tok.end - tok.start == 8
            && text.as_bytes().get(tok.start as usize) == Some(&b'c');
        if !after_label && !maybe_complete {
            i += 1;
            continue;
        }
        let w = word(toks, i);
        if after_label {
            let gerund = |s: &str| {
                s.strip_suffix("...").is_some_and(|stem| {
                    stem.len() >= 5
                        && stem.ends_with("ing")
                        && stem.bytes().all(|b| b.is_ascii_alphabetic())
                })
            };
            if w.as_bytes().first().is_some_and(u8::is_ascii_uppercase) && gerund(w) {
                toks[i].role = Some(FieldRole::Phase);
            } else if w == "Still" && gerund(word(toks, i + 1)) && toks[i + 1].plain() {
                let end = toks[i + 1].end;
                merge(toks, i, i + 1, FieldRole::Phase, end);
            }
        }
        if maybe_complete
            && w == "complete"
            && toks[i - 1].plain()
            && word(toks, i + 1) == "after"
            && toks.get(i + 1).is_some_and(Tok::plain)
            && word(toks, i - 1)
                .as_bytes()
                .first()
                .is_some_and(u8::is_ascii_uppercase)
        {
            let end = toks[i].end;
            merge(toks, i - 1, i, FieldRole::Success, end);
            continue;
        }
        i += 1;
    }
}

/// All the row-level plan rules except the symbols (which need row context).
#[inline(never)]
pub(super) fn row(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    comment_row(text, words, toks);
    counts(text, words, toks);
    placeholders(text, toks);
    progress(text, toks);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn symbols_say_what_happens() {
        assert_eq!(symbol_role("+"), Some(FieldRole::Added));
        assert_eq!(symbol_role("-"), Some(FieldRole::Removed));
        assert_eq!(symbol_role("~"), Some(FieldRole::Warning));
        assert_eq!(symbol_role("-/+"), Some(FieldRole::Error));
        assert_eq!(symbol_role("<="), Some(FieldRole::Info));
        assert_eq!(symbol_role("*"), None);
    }

    #[test]
    fn outcomes_and_plans_are_counted_words() {
        assert_eq!(outcome("added"), Some(FieldRole::Success));
        assert_eq!(outcome("changed"), Some(FieldRole::Warning));
        assert_eq!(outcome("destroyed"), Some(FieldRole::Error));
        assert_eq!(outcome("passed"), None);
        assert_eq!(planned("destroy"), Some(FieldRole::Error));
        assert_eq!(planned("passed"), None);
    }
}
