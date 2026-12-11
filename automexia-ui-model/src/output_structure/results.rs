//! Test and build results: `5 passed, 1 failed`, `..F.s..`, `ok 3 - adds`,
//! `test it_works ... ok`, `--- PASS: TestAdd`.
//!
//! Everything here goes by the shape of the words, never by the program that
//! printed them. A count followed by a result word is one measurement colored
//! by what it counts; a run of progress characters is colored one outcome at a
//! time; a few leading markers (`ok`, `not ok`, `===`, `---`) say how a test
//! ended. A zero count is dimmed, because nothing happened.

use super::{
    lexer::Word,
    lines::{merge, Tok},
    FieldRole, MAX_FIELDS_PER_ROW,
};

/// Longest run of progress characters that is styled outcome by outcome.
const MAX_DOT_BYTES: usize = 400;
/// Runs styled in one word; the rest stay plain so the row's field budget is
/// never spent on one word.
const MAX_DOT_RUNS: usize = MAX_FIELDS_PER_ROW * 3 / 4;

/// What a counted result word means: `passed` is good, `failed` is bad,
/// `skipped` is neither. `Error(s)` and `Warning(s)` count too.
pub(super) fn result_word(word: &str) -> Option<FieldRole> {
    let word = word
        .strip_suffix("(s)")
        .or_else(|| word.strip_suffix("(s"))
        .unwrap_or(word);
    if !(5..=10).contains(&word.len()) {
        return None;
    }
    let mut buffer = [0u8; 10];
    for (slot, byte) in buffer.iter_mut().zip(word.bytes()) {
        *slot = byte.to_ascii_lowercase();
    }
    match &buffer[..word.len()] {
        b"passed" | b"passing" | b"succeeded" => Some(FieldRole::Success),
        b"failed" | b"failing" | b"failure" | b"failures" | b"error" | b"errors" => {
            Some(FieldRole::Error)
        }
        b"warning" | b"warnings" | b"skipped" | b"ignored" | b"pending"
        | b"deselected" | b"xfailed" | b"xpassed" | b"flaky" => Some(FieldRole::Warning),
        _ => None,
    }
}

/// `5 passed`, `1 failed`, `2 warnings`: the role of the pair, or `Zero` when
/// the count is zero. The count must be plain digits.
pub(super) fn count_pair(count: &str, word: &str) -> Option<FieldRole> {
    if count.is_empty() || count.len() > 9 || !count.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let role = result_word(word)?;
    Some(if count.bytes().all(|b| b == b'0') {
        FieldRole::Zero
    } else {
        role
    })
}

fn is_dot_char(byte: u8) -> bool {
    matches!(byte, b'.' | b'F' | b'E' | b's' | b'S' | b'x' | b'X' | b'*')
}

fn dot_role(byte: u8) -> FieldRole {
    match byte {
        b'.' => FieldRole::Success,
        b'F' | b'E' => FieldRole::Error,
        _ => FieldRole::Warning,
    }
}

/// A test runner's progress word, one character per test: `..F.s...x..`.
/// `.` passed, `F` and `E` failed, `s`, `x` and `*` were skipped or pending.
/// `raw` is the whole word (the lexer trims a lone trailing dot from a core).
/// Returns whether it styled the word.
pub(super) fn dot_progress(
    raw: &str,
    base: u32,
    whole_row: bool,
    toks: &mut Vec<Tok>,
) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() < 3
        || bytes.len() > MAX_DOT_BYTES
        || !is_dot_char(bytes[0])
        || !bytes.iter().all(|&b| is_dot_char(b))
    {
        return false;
    }
    let dots = bytes.iter().filter(|&&b| b == b'.').count();
    let failed = bytes.iter().any(|&b| matches!(b, b'F' | b'E'));
    let doubled = raw.contains("..");
    // `x.x.x`, `S.S.` and `...` are not progress; a run of dots, or a failure
    // among them, is.
    if dots < 2 || !(doubled || failed) || (bytes.len() < 5 && !(whole_row && failed)) {
        return false;
    }
    let mut run_start = 0;
    let mut runs = 0;
    while run_start < bytes.len() {
        let role = dot_role(bytes[run_start]);
        let mut run_end = run_start + 1;
        while run_end < bytes.len() && dot_role(bytes[run_end]) == role {
            run_end += 1;
        }
        if runs == MAX_DOT_RUNS {
            break;
        }
        toks.push(Tok {
            start: base + run_start as u32,
            end: base + run_end as u32,
            role: Some(role),
            colon: false,
            comma: false,
            quoted: false,
        });
        runs += 1;
        run_start = run_end;
    }
    if run_start < bytes.len() {
        toks.push(Tok {
            start: base + run_start as u32,
            end: base + bytes.len() as u32,
            role: None,
            colon: false,
            comma: false,
            quoted: false,
        });
    }
    true
}

fn tok_at(toks: &[Tok], start: u32) -> Option<usize> {
    toks.iter().position(|t| t.start == start)
}

fn is_count(word: &str) -> bool {
    !word.is_empty() && word.len() <= 6 && word.bytes().all(|b| b.is_ascii_digit())
}

/// A counted label: `Failures: 1`, `errors=2`, `Skipped: 3`. The number takes
/// the role of the label's outcome; zero stays dim.
pub(super) fn label_counts(text: &str, toks: &mut [Tok]) {
    for index in 0..toks.len().saturating_sub(1) {
        let labelled = toks[index].role == Some(FieldRole::Label)
            || (toks[index].plain() && toks[index].colon);
        if !labelled || toks[index + 1].role != Some(FieldRole::Number) {
            continue;
        }
        let label = text
            .get(toks[index].start as usize..toks[index].end as usize)
            .unwrap_or("")
            .trim_end_matches([':', '=']);
        if let Some(role) = result_word(label) {
            toks[index + 1].role = Some(role);
        }
    }
}

/// Rows that say how one test or one package ended.
///
/// * TAP: `ok 3 - adds`, `not ok 4 - fails`.
/// * Package results: `ok  pkg  0.004s`, `?   pkg  [no test files]`.
/// * Start/outcome markers: `=== RUN   TestAdd`, `--- PASS: TestAdd`.
/// * Suite results: `test result: ok.`, and `... ok` ending a test row.
pub(super) fn result_row(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    let Some(first) = words.first() else {
        return;
    };
    let count = words.len();
    let second = words.get(1);
    match first.raw(text) {
        "ok" if count >= 2 => {
            let Some(second) = second else { return };
            let tap = is_count(second.core(text))
                && (count == 2 || matches!(words[2].raw(text), "-" | "#"));
            let package = count >= 3
                && (words[2].raw(text) == "(cached)"
                    || tok_at(toks, words[2].core_start)
                        .is_some_and(|i| toks[i].role == Some(FieldRole::Duration)));
            if tap || package {
                if let Some(i) = tok_at(toks, first.core_start) {
                    toks[i].role = Some(FieldRole::Success);
                }
            }
        }
        "not" if count >= 3 && words[1].raw(text) == "ok" => {
            let tap = is_count(words[2].core(text))
                && (count == 3 || matches!(words[3].raw(text), "-" | "#"));
            if tap {
                if let (Some(a), Some(b)) = (
                    tok_at(toks, first.core_start),
                    tok_at(toks, words[1].core_start),
                ) {
                    let end = toks[b].end;
                    merge(toks, a, b, FieldRole::Error, end);
                }
            }
        }
        "?" if count >= 5 => {
            let tail = &words[count - 3..];
            if tail[0].raw(text) == "[no"
                && tail[1].raw(text) == "test"
                && tail[2].raw(text) == "files]"
            {
                if let (Some(a), Some(b)) = (
                    tok_at(toks, tail[0].core_start),
                    tok_at(toks, tail[2].core_start),
                ) {
                    let end = toks[b].end;
                    merge(toks, a, b, FieldRole::Muted, end);
                }
                match tok_at(toks, first.start) {
                    Some(i) => toks[i].role = Some(FieldRole::Muted),
                    // A lone `?` has no core, so the lexer made no token.
                    None => toks.insert(
                        0,
                        Tok {
                            start: first.start,
                            end: first.end,
                            role: Some(FieldRole::Muted),
                            colon: false,
                            comma: false,
                            quoted: false,
                        },
                    ),
                }
            }
        }
        "===" if count >= 3 => {
            if matches!(words[1].raw(text), "RUN" | "PAUSE" | "CONT" | "NAME") {
                if let (Some(a), Some(b)) = (
                    tok_at(toks, first.core_start),
                    tok_at(toks, words[1].core_start),
                ) {
                    toks[a].role = Some(FieldRole::Muted);
                    toks[b].role = Some(FieldRole::Phase);
                }
            }
        }
        "---" if count >= 3 => {
            if let Some(b) = tok_at(toks, words[1].core_start) {
                if toks[b].colon
                    && matches!(
                        toks[b].role,
                        Some(FieldRole::Success | FieldRole::Error | FieldRole::Warning)
                    )
                {
                    if let Some(a) = tok_at(toks, first.core_start) {
                        toks[a].role = Some(FieldRole::Muted);
                    }
                }
            }
        }
        "test"
            if count >= 3
                && words[1].raw(text) == "result:"
                && words[2].core(text) == "ok" =>
        {
            if let Some(i) = tok_at(toks, words[2].core_start) {
                toks[i].role = Some(FieldRole::Success);
            }
        }
        _ => {}
    }
    // `test it_works ... ok`, `test slow ... ignored`.
    if count >= 3 {
        let last = words[count - 1];
        let role = match last.core(text) {
            "ok" => Some(FieldRole::Success),
            "ignored" | "skipped" => Some(FieldRole::Warning),
            _ => None,
        };
        if let (Some(role), Some(dots)) = (role, words.get(count - 2)) {
            if matches!(dots.raw(text), "..." | "\u{2026}") {
                if let Some(i) = tok_at(toks, last.core_start) {
                    toks[i].role = Some(role);
                }
            }
        }
    }
}

/// The fields of a `=== 1 failed, 10 passed in 0.5s ===` banner when it holds
/// counts: each count in its own color, the rest the heading's. Returns
/// whether it wrote any; otherwise the caller colors the whole text.
pub(super) fn banner_counts(
    text: &str,
    toks: &[Tok],
    start: u32,
    end: u32,
    out: &mut Vec<super::Field>,
) -> bool {
    let counts = |t: &&Tok| {
        t.start >= start
            && t.end <= end
            && matches!(
                t.role,
                Some(FieldRole::Success | FieldRole::Error | FieldRole::Warning)
            )
            && text
                .as_bytes()
                .get(t.start as usize)
                .is_some_and(u8::is_ascii_digit)
    };
    if !toks.iter().any(|t| counts(&t)) {
        return false;
    }
    // Fields never carry surrounding whitespace: the heading text between two
    // counts is trimmed, and a gap of only spaces is not a field.
    let gap = |out: &mut Vec<super::Field>, from: u32, to: u32| {
        let Some(slice) = text.get(from as usize..to as usize) else {
            return;
        };
        let lead = slice.len() - slice.trim_start().len();
        let trimmed = slice.trim();
        if !trimmed.is_empty() {
            let at = from + lead as u32;
            super::lines::push_field(
                out,
                at,
                at + trimmed.len() as u32,
                FieldRole::Heading,
            );
        }
    };
    let mut cursor = start;
    for tok in toks.iter().filter(|t| t.start >= start && t.end <= end) {
        let Some(role) = tok.role else { continue };
        if !matches!(
            role,
            FieldRole::Success
                | FieldRole::Error
                | FieldRole::Warning
                | FieldRole::Zero
                | FieldRole::Duration
        ) {
            continue;
        }
        gap(out, cursor, tok.start);
        super::lines::push_field(out, tok.start, tok.end, role);
        cursor = tok.end;
    }
    gap(out, cursor, end);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn result_words_are_matched_in_any_case_and_with_a_plural_suffix() {
        assert_eq!(result_word("passed"), Some(FieldRole::Success));
        assert_eq!(result_word("Failed"), Some(FieldRole::Error));
        assert_eq!(result_word("Error(s)"), Some(FieldRole::Error));
        assert_eq!(result_word("Warning(s)"), Some(FieldRole::Warning));
        assert_eq!(result_word("skipped"), Some(FieldRole::Warning));
        assert_eq!(result_word("total"), None);
        assert_eq!(result_word("fail"), None);
        assert_eq!(result_word("a-very-long-word"), None);
    }

    #[test]
    fn a_count_pair_needs_plain_digits_and_dims_zero() {
        assert_eq!(count_pair("3", "failed"), Some(FieldRole::Error));
        assert_eq!(count_pair("0", "failed"), Some(FieldRole::Zero));
        assert_eq!(count_pair("1.5", "failed"), None);
        assert_eq!(count_pair("x", "failed"), None);
        assert_eq!(count_pair("", "failed"), None);
    }
}
