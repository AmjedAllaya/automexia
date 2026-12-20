//! Compiler and linter messages: `path(line,col): error CODE: message`,
//! `path:line:col: code message`, `12:5  error  message  rule-id` and the
//! underline runs of a source excerpt.
//!
//! These are the shapes every compiler, type checker and linter prints, read
//! from the words alone: a location, then what kind of message, then a code.

use super::{
    lexer::Word,
    lines::{push_field, push_tok, Tok},
    shapes, Field, FieldRole,
};

/// A letter code with digits, as compilers and linters number their messages:
/// `TS2322`, `CS1002`, `E501`, `C0114`, `F401`, `MSB3073`.
fn code_shape(word: &str) -> bool {
    let bytes = word.as_bytes();
    let letters = bytes.iter().take_while(|b| b.is_ascii_uppercase()).count();
    let digits = bytes.len() - letters;
    (1..=4).contains(&letters)
        && (2..=5).contains(&digits)
        && bytes[letters..].iter().all(u8::is_ascii_digit)
}

/// `app.ts(12,5)`, `src\Widget.cs(30)`: a file name with the line, or line and
/// column, in parentheses. The closing parenthesis is trimmed from the word's
/// core, so it is checked in the raw word. Pushes the path and the numbers.
#[inline]
pub(super) fn paren_locator(text: &str, word: &Word, toks: &mut Vec<Tok>) -> bool {
    // The closing parenthesis is trimmed from the core, so it is the byte
    // right after it. Checked first: this runs on every word.
    text.as_bytes().get(word.core_end as usize) == Some(&b')')
        && paren_locator_at(text, word, toks)
}

#[inline(never)]
fn paren_locator_at(text: &str, word: &Word, toks: &mut Vec<Tok>) -> bool {
    let core = word.core(text);
    let Some(open) = core.rfind('(') else {
        return false;
    };
    if open == 0 {
        return false;
    }
    let (body, args) = (&core[..open], &core[open + 1..]);
    let mut parts = args.split(',');
    let line = parts.next().unwrap_or("");
    let column = parts.next();
    let numeric =
        |s: &str| (1..=7).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !numeric(line) || column.is_some_and(|c| !numeric(c)) || parts.next().is_some() {
        return false;
    }
    let name = body.rsplit(['/', '\\']).next().unwrap_or("");
    let file_like = name.contains('.')
        && (shapes::path_len(body) == Some(body.len()) || shapes::source_file_name(body));
    if !file_like {
        return false;
    }
    let base = word.core_start as usize;
    let comma = text
        .get(word.core_end as usize..word.end as usize)
        .is_some_and(|tail| tail.contains(','));
    push_tok(
        toks,
        base,
        base + open,
        Some(FieldRole::Path),
        word,
        false,
        false,
        false,
    );
    let mut at = base + open + 1;
    let numbers = [Some(line), column];
    let count = numbers.iter().flatten().count();
    for (index, number) in numbers.iter().flatten().enumerate() {
        let last = index + 1 == count;
        push_tok(
            toks,
            at,
            at + number.len(),
            Some(FieldRole::Number),
            word,
            last && comma,
            last,
            false,
        );
        at += number.len() + 1;
    }
    true
}

/// What follows a leading `path:line:col:` or `path(line,col):` locator: a
/// lower-case severity with a code (`error TS2322:`) or a bare code
/// (`C0114:`, `F401`). Returns the severity of the message, which the rows
/// under it (gutters, carets) carry.
#[inline]
pub(super) fn locator_tail(text: &str, toks: &mut [Tok]) -> Option<FieldRole> {
    if toks.first()?.role != Some(FieldRole::Path) {
        return None;
    }
    locator_tail_after_path(text, toks)
}

#[inline(never)]
fn locator_tail_after_path(text: &str, toks: &mut [Tok]) -> Option<FieldRole> {
    let mut end = 1;
    while end < 3
        && toks.get(end).is_some_and(|t| {
            t.role == Some(FieldRole::Number) && t.start == toks[end - 1].end + 1
        })
    {
        end += 1;
    }
    if !toks[end - 1].colon {
        return None;
    }
    let tail = *toks.get(end)?;
    if matches!(
        tail.role,
        Some(FieldRole::Error | FieldRole::Warning | FieldRole::Info)
    ) {
        return tail.role;
    }
    if !tail.plain() {
        return None;
    }
    let word = text.get(tail.start as usize..tail.end as usize)?;
    if !tail.colon {
        if let Some(role) = shapes::label_level(word) {
            let next = *toks.get(end + 1)?;
            let code = text.get(next.start as usize..next.end as usize)?;
            if next.plain() && code_shape(code) {
                toks[end].role = Some(role);
                toks[end + 1].role = Some(FieldRole::Identifier);
                return Some(role);
            }
            return None;
        }
    }
    if code_shape(word) {
        toks[end].role = Some(FieldRole::Identifier);
    }
    None
}

/// eslint's stylish rows: `  12:5  error  'x' is not defined  no-undef`. The
/// position and the rule are quiet, the severity takes its color. Cells are
/// separated by two or more spaces, which keeps prose out.
#[inline]
pub(super) fn stylish(text: &str, words: &[Word], toks: &mut [Tok]) -> bool {
    // Indented, and the first word starts with a digit: cheap and decisive.
    let Some(first) = words.first().filter(|w| w.start >= 2 && words.len() >= 3) else {
        return false;
    };
    text.as_bytes()
        .get(first.start as usize)
        .is_some_and(u8::is_ascii_digit)
        && stylish_row(text, words, toks)
}

#[inline(never)]
fn stylish_row(text: &str, words: &[Word], toks: &mut [Tok]) -> bool {
    let [first, second, third, ..] = words else {
        return false;
    };
    let position = first.raw(text);
    let Some((line, column)) = position.split_once(':') else {
        return false;
    };
    let numeric =
        |s: &str| (1..=6).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !numeric(line) || !numeric(column) {
        return false;
    }
    let wide = |a: &Word, b: &Word| b.start >= a.end + 2;
    let Some(role) = shapes::label_level(second.raw(text))
        .filter(|r| matches!(r, FieldRole::Error | FieldRole::Warning | FieldRole::Info))
    else {
        return false;
    };
    if second.colon || !wide(first, second) || !wide(second, third) {
        return false;
    }
    let find =
        |toks: &[Tok], word: &Word| toks.iter().position(|t| t.start == word.core_start);
    let (Some(at_position), Some(at_severity)) = (find(toks, first), find(toks, second))
    else {
        return false;
    };
    // The rule is the last cell: set apart by two spaces, one lower-case word.
    let at_rule = match words {
        [.., before, last] if words.len() >= 4 && wide(before, last) => {
            let rule = last.raw(text);
            let looks_like_rule = rule.len() <= 64
                && rule.bytes().any(|b| b.is_ascii_lowercase())
                && rule.bytes().all(|b| {
                    b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || matches!(b, b'-' | b'_' | b'/' | b'@' | b'.')
                });
            find(toks, last).filter(|at| looks_like_rule && *at > at_severity)
        }
        _ => None,
    };
    toks[at_position].role = Some(FieldRole::Muted);
    toks[at_severity].role = Some(role);
    if let Some(at) = at_rule {
        toks[at].role = Some(FieldRole::Muted);
    }
    true
}

/// The underline runs after the bar of a gutter row: `^^^` under the problem
/// takes the message's color, `---` under related code is informational.
/// Reading stops at the first word that is not a run, where the label starts.
pub(super) fn underline_runs(
    text: &str,
    words: &[Word],
    from: usize,
    severity: FieldRole,
    out: &mut Vec<Field>,
) {
    for word in words.iter().skip(from) {
        let run = word.raw(text);
        let role = if run.bytes().all(|b| matches!(b, b'^' | b'~')) {
            severity
        } else if run.len() >= 2 && run.bytes().all(|b| b == b'-') {
            FieldRole::Info
        } else if run == "|" {
            continue;
        } else {
            break;
        };
        push_field(out, word.start, word.end, role);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_letters_then_digits() {
        for code in ["TS2322", "CS1002", "E501", "C0114", "F401", "MSB3073"] {
            assert!(code_shape(code), "{code}");
        }
        for word in ["error", "TS", "12345", "TOOLONG123", "a1234", "TS2322x"] {
            assert!(!code_shape(word), "{word}");
        }
    }
}
