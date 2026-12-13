//! Progress bars and spinners: `[=====>    ] 45%`, `45%|████▌     | 450/1000`,
//! `████████░░░░ 60%`, `⠋ Installing dependencies...`.
//!
//! A bar is recognised by its own characters, never by the program that drew
//! it: a filled run of `=`, `#` or block glyphs, optionally ending in `>`,
//! followed by an empty run, inside brackets or pipes (or, for block glyphs
//! alone, on its own). The filled part takes the percent role so it reads with
//! the `45%` beside it; the brackets and the empty part are muted.

use super::{lexer::Word, lines::Tok, FieldRole};

/// Longer words are never a bar.
const MAX_BAR_BYTES: usize = 200;
/// A bar needs at least this many filled characters (fewer reads as a marker).
const MIN_FILL: usize = 3;

fn is_fill(ch: char) -> bool {
    matches!(ch, '=' | '#')
        || matches!(
            ch,
            '\u{2588}'..='\u{258f}' | '\u{2592}' | '\u{2593}' | '\u{25a0}' | '\u{25b0}'
        )
}

fn is_empty(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '.' | '-' | '_' | '\u{2591}' | '\u{25b1}' | '\u{25a1}' | '\u{00b7}'
    )
}

/// A glyph that animates in place while a program works.
pub(super) fn is_spinner(ch: char) -> bool {
    matches!(
        ch,
        '\u{2801}'..='\u{28ff}'
            | '\u{25d0}'..='\u{25d3}'
            | '\u{25dc}'..='\u{25e1}'
            | '\u{25f4}'..='\u{25f7}'
            | '\u{2596}'
            | '\u{2597}'
            | '\u{2598}'
            | '\u{259d}'
            | '\u{2736}'..='\u{273a}'
    )
}

/// Byte length of the filled prefix of a bar body, or `None` when the body is
/// not a bar. A body is a filled run (optionally ending in `>`, or made of
/// dashes ending in `>`) followed only by empty characters.
fn body_fill(body: &str) -> Option<usize> {
    let mut fill = 0;
    let mut count = 0;
    let mut chars = body.char_indices().peekable();
    // `---->` style: dashes are fill only when they lead into an arrow head.
    let dashes = body.bytes().take_while(|&b| b == b'-').count();
    if dashes >= MIN_FILL && body.as_bytes().get(dashes) == Some(&b'>') {
        fill = dashes + 1;
        count = dashes;
        chars.nth(dashes);
    } else {
        while let Some(&(index, ch)) = chars.peek() {
            if !is_fill(ch) {
                break;
            }
            fill = index + ch.len_utf8();
            count += 1;
            chars.next();
        }
        if let Some(&(index, '>')) = chars.peek() {
            fill = index + 1;
            chars.next();
        }
    }
    if count < MIN_FILL && !(count >= 2 && body.chars().count() >= 6) {
        return None;
    }
    chars.all(|(_, ch)| is_empty(ch)).then_some(fill)
}

/// A word made only of block glyphs: `████████░░░░░░░░`.
fn is_block_run(word: &str) -> bool {
    let mut fill = 0;
    let mut total = 0;
    for ch in word.chars() {
        if matches!(ch, '\u{2588}'..='\u{258f}' | '\u{2593}' | '\u{2592}') {
            fill += 1;
        } else if !matches!(ch, '\u{2591}' | '\u{25b1}') {
            return false;
        }
        total += 1;
    }
    fill >= 1 && total >= 4
}

fn tok(start: usize, end: usize, role: FieldRole) -> Tok {
    Tok {
        start: start as u32,
        end: end as u32,
        role: Some(role),
        colon: false,
        comma: false,
        quoted: false,
    }
}

/// Recognise a progress bar starting at word `at`, push its tokens, and return
/// the number of words it used (0 when there is no bar).
pub(super) fn bar(text: &str, words: &[Word], at: usize, toks: &mut Vec<Tok>) -> usize {
    let word = words[at];
    let raw = word.raw(text);
    if raw.len() > MAX_BAR_BYTES {
        return 0;
    }
    // Every bar opens with a bracket, a pipe, a digit (a percent in front) or
    // a block glyph, so almost every word ends here.
    let lead = raw.as_bytes().first().copied().unwrap_or(b' ');
    if !(matches!(lead, b'[' | b'|') || lead.is_ascii_digit() || lead >= 0x80) {
        return 0;
    }
    let base = word.start as usize;
    let trimmed = raw.trim_end_matches([',', ';', ':']);

    if is_block_run(trimmed) {
        let fill = trimmed
            .char_indices()
            .find(|&(_, ch)| !is_fill(ch))
            .map_or(trimmed.len(), |(index, _)| index);
        toks.push(tok(base, base + fill, FieldRole::Percent));
        if fill < trimmed.len() {
            toks.push(tok(base + fill, base + trimmed.len(), FieldRole::Muted));
        }
        return 1;
    }

    // An optional percent in front of the opener: `45%|████▌`, `45%[====>`.
    let digits = trimmed
        .bytes()
        .take_while(|b| b.is_ascii_digit() || *b == b'.')
        .count();
    let pct = if digits > 0 && trimmed.as_bytes().get(digits) == Some(&b'%') {
        digits + 1
    } else {
        0
    };
    let rest = &trimmed[pct..];
    let close = match rest.as_bytes().first() {
        Some(b'[') => ']',
        Some(b'|') => '|',
        _ => return 0,
    };
    let inner = &rest[1..];
    let (body, closed) = match inner.strip_suffix(close) {
        Some(body) if !body.is_empty() => (body, true),
        _ => (inner, false),
    };
    // A bare `%|` or `[` is the start of a bar only when its end is on the next
    // word; an empty body (`0%|` then `|`) is a bar at zero.
    let fill = if body.is_empty() && pct > 0 {
        0
    } else {
        match body_fill(body) {
            Some(fill) => fill,
            None => return 0,
        }
    };
    let closer = if closed {
        None
    } else {
        // The closing character is the next word on its own.
        match words.get(at + 1) {
            Some(next)
                if next.raw(text).len() == 1 && next.raw(text).starts_with(close) =>
            {
                Some(*next)
            }
            _ => return 0,
        }
    };
    if pct > 0 {
        toks.push(tok(base, base + pct, FieldRole::Percent));
    }
    let open_at = base + pct;
    toks.push(tok(open_at, open_at + 1, FieldRole::Muted));
    let body_at = open_at + 1;
    if fill > 0 {
        toks.push(tok(body_at, body_at + fill, FieldRole::Percent));
    }
    let empty_start = body_at + fill;
    let body_end = body_at + body.len();
    let spaced = text
        .get(empty_start..body_end)
        .is_some_and(|empties| empties.bytes().all(|b| b == b' '));
    if empty_start < body_end && !spaced {
        toks.push(tok(empty_start, body_end, FieldRole::Muted));
    }
    if closed {
        toks.push(tok(body_end, body_end + 1, FieldRole::Muted));
        return 1;
    }
    match closer {
        Some(next) => {
            toks.push(tok(
                next.start as usize,
                next.start as usize + 1,
                FieldRole::Muted,
            ));
            2
        }
        None => 1,
    }
}
