//! Stack traces and how a program ended: `File "app.py", line 12, in main`,
//! `at handler (/srv/app/index.js:14:22)`, `at pkg.Class.method(Main.java:42)`,
//! `ValueError: bad input`, `exit status 2`, `Segmentation fault (core dumped)`.
//!
//! A frame is recognised by its own shape, an `at` or `File` marker followed by
//! a callee and a `path:line[:column]` location, never by the language that
//! printed it. A frame names its callee (subject), its file (path) and its
//! position (numbers), and keeps its marker quiet, so a long trace reads as a
//! column of function names and places instead of a wall of identical bold
//! words.

use super::{
    lexer::Word,
    lines::{push_field, Tok},
    Field, FieldRole, LineKind,
};

/// A frame longer than this is prose.
const MAX_FRAME_BYTES: usize = 400;

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Byte ranges (relative to `text`) of the path, line and optional column of a
/// `path:line[:column]` location.
struct Location {
    path: (usize, usize),
    line: (usize, usize),
    column: Option<(usize, usize)>,
}

fn location(text: &str) -> Option<Location> {
    if text.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    let (before, last) = text.rsplit_once(':')?;
    if !digits(last) {
        return None;
    }
    let tail = text.len() - last.len();
    let (path_end, line, column) = match before.rsplit_once(':') {
        Some((path, line)) if digits(line) && !path.is_empty() => (
            path.len(),
            (path.len() + 1, before.len()),
            Some((tail, text.len())),
        ),
        _ => (before.len(), (tail, text.len()), None),
    };
    let path = &text[..path_end];
    // A bare `foo:12` is a label and a number, not a place.
    if !path.contains(['.', '/', '\\']) {
        return None;
    }
    Some(Location {
        path: (0, path_end),
        line,
        column,
    })
}

fn push_location(out: &mut Vec<Field>, base: usize, loc: &Location) {
    let at = |(start, end): (usize, usize)| ((base + start) as u32, (base + end) as u32);
    let (s, e) = at(loc.path);
    push_field(out, s, e, FieldRole::Path);
    let (s, e) = at(loc.line);
    push_field(out, s, e, FieldRole::Number);
    if let Some(column) = loc.column {
        let (s, e) = at(column);
        push_field(out, s, e, FieldRole::Number);
    }
}

/// Rows that are one frame of a stack trace or one signal death.
pub(super) fn trace_row(
    text: &str,
    words: &[Word],
    out: &mut Vec<Field>,
) -> Option<LineKind> {
    out.clear();
    let (first, last) = (words.first()?, words.last()?);
    if (last.end - first.start) as usize > MAX_FRAME_BYTES {
        return None;
    }
    let raw = first.raw(text);
    let (claimed, kind) = match raw {
        "at" => (at_frame(text, words, out), LineKind::Diagnostic),
        "File" => (python_frame(text, words, out), LineKind::Diagnostic),
        "goroutine" => (goroutine(text, words, out), LineKind::Heading),
        // A signal death opens with a capital, a backtrace index with a digit;
        // everything else ends here after one byte test.
        _ => match raw.as_bytes().first() {
            Some(b) if b.is_ascii_uppercase() => {
                (signal_death(text, words, out), LineKind::Diagnostic)
            }
            Some(b) if b.is_ascii_digit() => {
                (backtrace_index(text, words, out), LineKind::Diagnostic)
            }
            _ => (false, LineKind::Plain),
        },
    };
    if !claimed {
        out.clear();
    }
    claimed.then_some(kind)
}

/// `at handler (/srv/app/index.js:14:22)`, `at pkg.Class.method(Main.java:42)`,
/// `at App.Main(String[] args) in /srv/app/Program.cs:line 14`, `at src/main.rs:12:5`.
fn at_frame(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    if words.len() < 2 {
        return false;
    }
    let start = words[1].start as usize;
    let end = words[words.len() - 1].end as usize;
    let Some(rest) = text.get(start..end) else {
        return false;
    };
    push_field(out, words[0].start, words[0].end, FieldRole::Muted);
    let subject = |out: &mut Vec<Field>, callee: &str| {
        let callee = callee.trim_end();
        if !callee.is_empty() {
            push_field(
                out,
                start as u32,
                (start + callee.len()) as u32,
                FieldRole::Subject,
            );
        }
    };

    // `callee (path:line:col)` and `pkg.Class.method(File.java:42)`.
    if rest.ends_with(')') {
        if let Some(open) = rest.rfind('(') {
            let inner = &rest[open + 1..rest.len() - 1];
            if let Some(loc) = location(inner) {
                subject(out, &rest[..open]);
                push_location(out, start + open + 1, &loc);
                return true;
            }
            if matches!(
                inner,
                "Native Method" | "Unknown Source" | "<anonymous>" | "native"
            ) {
                subject(out, &rest[..open]);
                let from = (start + open + 1) as u32;
                push_field(out, from, from + inner.len() as u32, FieldRole::Muted);
                return true;
            }
        }
    }
    // `callee in path:line 14`.
    if let Some(at) = rest.rfind(" in ") {
        let after = &rest[at + 4..];
        if let Some((path, line)) = after.rsplit_once(":line ") {
            if digits(line)
                && !path.is_empty()
                && !path.contains(char::is_whitespace)
                && path.contains(['.', '/', '\\'])
            {
                subject(out, &rest[..at]);
                let word = (start + at + 1) as u32;
                push_field(out, word, word + 2, FieldRole::Muted);
                let path_at = start + at + 4;
                push_field(
                    out,
                    path_at as u32,
                    (path_at + path.len()) as u32,
                    FieldRole::Path,
                );
                let line_at = path_at + path.len() + ":line ".len();
                push_field(
                    out,
                    line_at as u32,
                    (line_at + line.len()) as u32,
                    FieldRole::Number,
                );
                return true;
            }
        }
    }
    // A bare location: `at ./src/main.rs:12:5`.
    if let Some(loc) = location(rest) {
        push_location(out, start, &loc);
        return true;
    }
    false
}

/// `File "app.py", line 12, in main`.
fn python_frame(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    let first = words[0];
    let start = first.start as usize;
    let end = words[words.len() - 1].end as usize;
    let Some(body) = text.get(start..end) else {
        return false;
    };
    let Some(rest) = body.strip_prefix("File \"") else {
        return false;
    };
    let Some(close) = rest.find('"') else {
        return false;
    };
    let after = &rest[close + 1..];
    let Some(tail) = after.strip_prefix(", line ") else {
        return false;
    };
    let line_len = tail.bytes().take_while(u8::is_ascii_digit).count();
    if line_len == 0 {
        return false;
    }
    let path_at = start + "File \"".len();
    push_field(out, first.start, first.end, FieldRole::Muted);
    if close > 0 {
        push_field(
            out,
            path_at as u32,
            (path_at + close) as u32,
            FieldRole::Path,
        );
    }
    let line_word = path_at + close + 1 + ", ".len();
    push_field(
        out,
        line_word as u32,
        (line_word + "line".len()) as u32,
        FieldRole::Muted,
    );
    let number = line_word + "line ".len();
    push_field(
        out,
        number as u32,
        (number + line_len) as u32,
        FieldRole::Number,
    );
    // `, in main`
    if let Some(name) = tail[line_len..].strip_prefix(", in ") {
        let lead = name.len() - name.trim_start().len();
        let name = name.trim();
        if !name.is_empty() {
            let in_at = number + line_len + ", ".len();
            push_field(out, in_at as u32, (in_at + 2) as u32, FieldRole::Muted);
            let name_at = in_at + 3 + lead;
            push_field(
                out,
                name_at as u32,
                (name_at + name.len()) as u32,
                FieldRole::Subject,
            );
        }
    }
    true
}

/// `goroutine 1 [running]:` opens a block of frames.
fn goroutine(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    let (Some(number), Some(state)) = (words.get(1), words.get(2)) else {
        return false;
    };
    let last = &words[words.len() - 1];
    let raw = state.raw(text);
    if words.len() > 5
        || !digits(number.raw(text))
        || !raw.starts_with('[')
        || !last.raw(text).ends_with(':')
    {
        return false;
    }
    push_field(out, words[0].start, last.end, FieldRole::Heading);
    true
}

/// `   2: app::main`: the index and symbol of one backtrace frame.
fn backtrace_index(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    if words.len() != 2 {
        return false;
    }
    let index = words[0].raw(text);
    let symbol = words[1].raw(text);
    let Some(number) = index.strip_suffix(':') else {
        return false;
    };
    if !digits(number) || number.len() > 4 || !symbol.contains("::") {
        return false;
    }
    push_field(out, words[0].start, words[0].end, FieldRole::Muted);
    push_field(out, words[1].start, words[1].end, FieldRole::Subject);
    true
}

/// `Killed`, `Segmentation fault (core dumped)`, `Cancelled by user`: how a
/// program was stopped.
fn signal_death(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    if words.len() > 5 {
        return false;
    }
    let first = words[0].raw(text);
    let (count, role) = match first {
        "Killed" | "Terminated" | "Aborted" | "Hangup" => (1, FieldRole::Error),
        "Cancelled" | "Canceled" | "Interrupted" => (1, FieldRole::Warning),
        "Segmentation" if words.get(1).is_some_and(|w| w.raw(text) == "fault") => {
            (2, FieldRole::Error)
        }
        "Bus" if words.get(1).is_some_and(|w| w.raw(text) == "error") => {
            (2, FieldRole::Error)
        }
        "Illegal" if words.get(1).is_some_and(|w| w.raw(text) == "instruction") => {
            (2, FieldRole::Error)
        }
        "Broken" if words.get(1).is_some_and(|w| w.raw(text) == "pipe") => {
            (2, FieldRole::Error)
        }
        _ => return false,
    };
    // Whatever follows is a short note (`(core dumped)`, `by user`, `.`).
    let phrase_end = words[count - 1].end;
    let trimmed = text
        .get(words[count - 1].start as usize..phrase_end as usize)
        .map_or(phrase_end, |word| {
            words[count - 1].start
                + word.trim_end_matches(['.', '!', ',', ':']).len() as u32
        });
    // Only a bare phrase, a `(note)` or `by <who>` may follow: `Killed the
    // process` is a sentence.
    if let Some(next) = words.get(count) {
        let raw = next.raw(text);
        if !(raw.starts_with('(') || raw == "by") {
            return false;
        }
    }
    push_field(out, words[0].start, trimmed, role);
    if let Some(note) = words.get(count).filter(|w| w.raw(text).starts_with('(')) {
        if let Some(close) = words
            .iter()
            .skip(count)
            .find(|w| w.raw(text).trim_end_matches(['.', '!']).ends_with(')'))
        {
            let end =
                close.start + close.raw(text).trim_end_matches(['.', '!']).len() as u32;
            push_field(out, note.start, end, FieldRole::Muted);
        }
    }
    true
}

/// Token-level exit states: `exit status 2`, `exited with code 1`, `Error 2`
/// at the end of a make failure, `thread 'main' panicked at …`.
pub(super) fn exit_states(text: &str, toks: &mut Vec<Tok>) {
    let word = |tok: &Tok| text.get(tok.start as usize..tok.end as usize).unwrap_or("");
    let count = toks.len();
    for index in 0..count {
        let current = word(&toks[index]);
        // Only a few words matter; skip the rest after one byte test.
        if !matches!(current.as_bytes().first(), Some(b'c' | b's' | b'p')) {
            continue;
        }
        // `exit status N`, `exit code N`, `exited with code N`, with or without
        // a colon after `code`.
        if matches!(current.trim_end_matches(':'), "code" | "status") && index >= 1 {
            let previous = word(&toks[index - 1]);
            let named = matches!(previous, "exit" | "Exit" | "exited")
                || (previous == "with"
                    && index >= 2
                    && matches!(word(&toks[index - 2]), "exited" | "Exited"));
            if named {
                if let Some(next) = toks.get_mut(index + 1) {
                    let value = text
                        .get(next.start as usize..next.end as usize)
                        .unwrap_or("");
                    if matches!(next.role, Some(FieldRole::Number | FieldRole::Zero))
                        && value.bytes().all(|b| b.is_ascii_digit())
                    {
                        next.role = Some(if value.bytes().all(|b| b == b'0') {
                            FieldRole::Success
                        } else {
                            FieldRole::Error
                        });
                    }
                }
            }
        }
        // `panicked at src/main.rs:12:5:`
        if current == "panicked"
            && toks[index].plain()
            && toks.get(index + 1).is_some_and(|next| word(next) == "at")
        {
            toks[index].role = Some(FieldRole::Error);
        }
    }
    // `make: *** [Makefile:12: all] Error 2`: the stars and the `Error 2` that
    // ends the row are one failure. Stars alone (`[***]`) are not.
    if count >= 4 && matches!(toks[count - 1].role, Some(FieldRole::Number)) {
        let star = toks
            .iter()
            .take(count - 2)
            .position(|t| t.plain() && word(t) == "***");
        let (before, last) = (&toks[count - 2], &toks[count - 1]);
        let ends_in_error = word(before) == "Error"
            && before.plain()
            && matches!(last.role, Some(FieldRole::Number))
            && word(last).bytes().all(|b| b.is_ascii_digit());
        if let (Some(star), true) = (star, ends_in_error) {
            let end = last.end;
            let first = count - 2;
            toks[star].role = Some(FieldRole::Error);
            toks[first].end = end;
            toks[first].role = Some(FieldRole::Error);
            toks[first].colon = false;
            toks[first].comma = false;
            // The number is now part of the span.
            toks.pop();
        }
    }
}
