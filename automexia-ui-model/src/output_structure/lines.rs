//! Row-level rules: turn the words of one logical row into tagged fields.
//!
//! The order is deliberate. Strong structural evidence (rule, diff, prompt,
//! diagnostic gutter) is checked before weak evidence (leading verb). A row is
//! owned by the first rule that claims it; later rules only refine the roles
//! of words that are still unstyled.

use super::{
    credentials, data, diagnostics,
    lexer::{self, Word},
    listings, network, pipes, plans, progress, prompts, results, shapes, tables, traces,
    vcs, Analyzer, Field, FieldRole, LineKind, Row, FLAG_DENSE_DATA, FLAG_DENSE_HEADER,
    FLAG_HEADING_CANDIDATE, FLAG_ITEM_CANDIDATE, FLAG_MENU_SELECTED, FLAG_MENU_STRICT,
    FLAG_PIPE_KEY, FLAG_PIPE_ROW, FLAG_PIPE_RULE, FLAG_RULE_UNDERLINE, FLAG_TABLE_DATA,
    FLAG_TABLE_HEADER, FLAG_TABLE_RULE, FLAG_TREE_ROW, MAX_FIELDS_PER_ROW,
};

#[derive(Clone, Copy, Debug)]
pub(super) struct Tok {
    pub start: u32,
    pub end: u32,
    pub role: Option<FieldRole>,
    /// The word ended in `:` (a label or heading candidate).
    pub colon: bool,
    /// The word ended in `,` (a list separator).
    pub comma: bool,
    pub quoted: bool,
}

impl Tok {
    pub(super) fn plain(&self) -> bool {
        self.role.is_none() && !self.quoted
    }
}

fn tok_str<'a>(text: &'a str, tok: &Tok) -> &'a str {
    text.get(tok.start as usize..tok.end as usize).unwrap_or("")
}

fn indent_width(text: &str, first: usize) -> u16 {
    let mut width = 0u32;
    for ch in text.get(..first).unwrap_or("").chars() {
        width += if ch == '\t' { 4 } else { 1 };
    }
    width.min(u32::from(u16::MAX)) as u16
}

fn is_rule_char(ch: char) -> bool {
    matches!(ch, '-' | '=' | '_' | '*' | '~' | '#')
        || ('\u{2500}'..='\u{257f}').contains(&ch)
}

/// A row made only of one repeated rule character.
fn rule_line(text: &str, words: &[Word]) -> Option<char> {
    let first = words.first()?;
    let last = words.last()?;
    let trimmed = text.get(first.start as usize..last.end as usize)?;
    let mut chars = trimmed.chars().filter(|c| !c.is_whitespace());
    let lead = chars.next()?;
    if !is_rule_char(lead) {
        return None;
    }
    let mut count = 1;
    for ch in chars {
        if ch != lead {
            return None;
        }
        count += 1;
    }
    (count >= 3 && words.len() <= 3).then_some(lead)
}

pub(super) fn push_field(out: &mut Vec<Field>, start: u32, end: u32, role: FieldRole) {
    if end > start && out.len() < MAX_FIELDS_PER_ROW {
        out.push(Field { start, end, role });
    }
}

fn is_hunk_header(text: &str) -> bool {
    // @@ -12,6 +12,8 @@
    let Some(rest) = text.strip_prefix("@@ -") else {
        return false;
    };
    let Some((ranges, _)) = rest.split_once(" @@") else {
        return false;
    };
    let Some((old, new)) = ranges.split_once(" +") else {
        return false;
    };
    let range = |r: &str| {
        let mut parts = r.split(',');
        parts
            .next()
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            && parts
                .next()
                .is_none_or(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            && parts.next().is_none()
    };
    range(old) && range(new)
}

/// Returns the diff outcome for a row, or `None` when the row is not part of a
/// unified diff. Strong signals start a diff; its body lines then style whole.
fn diff_row(
    a: &mut Analyzer,
    text: &str,
    first: &Word,
    last: &Word,
    indent: u16,
) -> Option<(LineKind, Option<Field>)> {
    let trimmed = text.get(first.start as usize..last.end as usize)?;
    let whole = |role| Field {
        start: first.start,
        end: last.end,
        role,
    };
    if indent == 0 {
        if trimmed.starts_with("diff --git ") {
            a.diff_active = true;
            return Some((LineKind::Diff, Some(whole(FieldRole::Heading))));
        }
        if is_hunk_header(trimmed) {
            a.diff_active = true;
            let close = trimmed.rfind(" @@").map_or(trimmed.len(), |at| at + 3);
            let end = first.start + close as u32;
            return Some((
                LineKind::Diff,
                Some(Field {
                    start: first.start,
                    end,
                    role: FieldRole::Hunk,
                }),
            ));
        }
    }
    if !a.diff_active {
        return None;
    }
    if indent >= 1 {
        // A context line keeps its own text; styling code inside would be noise.
        return Some((LineKind::Diff, None));
    }
    if trimmed.starts_with("+++ ") || trimmed.starts_with("--- ") {
        return Some((LineKind::Diff, Some(whole(FieldRole::Muted))));
    }
    if trimmed.starts_with('+') {
        return Some((LineKind::Diff, Some(whole(FieldRole::Added))));
    }
    if trimmed.starts_with('-') {
        return Some((LineKind::Diff, Some(whole(FieldRole::Removed))));
    }
    if trimmed.starts_with('\\')
        || [
            "index ",
            "new file",
            "deleted file",
            "similarity",
            "rename ",
            "old mode",
            "new mode",
            "Binary files",
        ]
        .iter()
        .any(|p| trimmed.starts_with(p))
    {
        return Some((LineKind::Diff, Some(whole(FieldRole::Muted))));
    }
    a.diff_active = false;
    None
}

fn is_bullet(raw: &str) -> bool {
    matches!(
        raw,
        "-" | "*"
            | "+"
            | "\u{2022}"
            | "\u{25e6}"
            | "\u{25aa}"
            | "\u{2023}"
            | "\u{00b7}"
            | "\u{203a}"
            | ">"
            | "="
            | "|"
            | "--->"
    ) || shapes::is_glue(raw) && raw != "..." && raw != "\u{2026}" && raw != "|"
}

fn is_numbered_marker(raw: &str) -> bool {
    let body = raw.strip_suffix('.').or_else(|| raw.strip_suffix(')'));
    body.is_some_and(|b| {
        (1..=3).contains(&b.len()) && b.bytes().all(|c| c.is_ascii_digit())
    })
}

/// Words that a verb leaves alone when they follow it (`Setting up`).
fn is_particle(word: &str) -> bool {
    matches!(
        word,
        "up" | "down"
            | "to"
            | "for"
            | "in"
            | "on"
            | "out"
            | "over"
            | "from"
            | "with"
            | "into"
            | "of"
            | "at"
            | "by"
    )
}

fn is_stopword(word: &str) -> bool {
    matches!(
        word,
        "a" | "an"
            | "the"
            | "to"
            | "of"
            | "at"
            | "in"
            | "on"
            | "for"
            | "from"
            | "by"
            | "with"
            | "and"
            | "or"
            | "over"
            | "as"
            | "is"
            | "are"
            | "was"
            | "be"
            | "version"
            | "ver"
            | "v"
            | "now"
            | "new"
            | "old"
            | "than"
            | "until"
            | "since"
            | "this"
            | "that"
            | "it"
            | "not"
            | "will"
            | "up"
            | "down"
            | "using"
            | "release"
            | "build"
            | "tag"
            | "rev"
            | "revision"
            | "commit"
            | "before"
            | "after"
    )
}

fn name_like(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() >= 2
        && bytes[0].is_ascii_alphanumeric()
        && bytes.iter().any(u8::is_ascii_alphabetic)
        && bytes.iter().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'.' | b'_' | b'+' | b'-' | b'@' | b'/' | b':')
        })
}

fn key_like(word: &str) -> bool {
    let bytes = word.as_bytes();
    !bytes.is_empty()
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn push_tok(
    toks: &mut Vec<Tok>,
    start: usize,
    end: usize,
    role: Option<FieldRole>,
    word: &Word,
    comma: bool,
    colon: bool,
    quoted: bool,
) {
    if end > start {
        toks.push(Tok {
            start: start as u32,
            end: end as u32,
            role,
            colon: colon && word.colon,
            comma,
            quoted,
        });
    }
}

/// Split `name@1.2.3`, `name==1.2.3`, `name-1.2.3` into subject + version, and
/// `key=value` into label + value. Returns whether it produced tokens.
fn split_word(word: &Word, core: &str, comma: bool, toks: &mut Vec<Tok>) -> bool {
    let base = word.core_start as usize;
    let version_split = |at: usize, skip: usize, toks: &mut Vec<Tok>| -> bool {
        let (left, right) = (&core[..at], &core[at + skip..]);
        if name_like(left)
            && !left.starts_with('-')
            && shapes::version_shape(right) == shapes::VersionShape::Version
        {
            push_tok(
                toks,
                base,
                base + at,
                Some(FieldRole::Subject),
                word,
                false,
                false,
                false,
            );
            push_tok(
                toks,
                base + at + skip,
                base + core.len(),
                Some(FieldRole::Version),
                word,
                comma,
                word.colon,
                false,
            );
            true
        } else {
            false
        }
    };
    if let Some(at) = core.rfind('@').filter(|at| *at > 0) {
        if version_split(at, 1, toks) {
            return true;
        }
    }
    if let Some(at) = core.find("==").filter(|at| *at > 0) {
        if version_split(at, 2, toks) {
            return true;
        }
    }
    // `name-1.2.3`: the version starts after a hyphen that precedes a digit.
    if core.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) {
        for (at, _) in core.match_indices('-') {
            let rest = &core[at + 1..];
            if rest.as_bytes().first().is_some_and(u8::is_ascii_digit)
                && shapes::version_shape(rest) == shapes::VersionShape::Version
                && version_split(at, 1, toks)
            {
                return true;
            }
        }
    }
    // `key=value` (logfmt, env style). Flags handle their own `=`.
    if !core.starts_with('-') {
        if let Some(at) = core
            .find('=')
            .filter(|at| *at > 0 && !core[..*at].contains(['/', ':']))
        {
            let key = &core[..at];
            if key_like(key) && !core[at..].starts_with("==") {
                push_tok(
                    toks,
                    base,
                    base + at,
                    Some(FieldRole::Label),
                    word,
                    false,
                    false,
                    false,
                );
                let value = &core[at + 1..];
                if !value.is_empty() {
                    let role = if matches!(
                        key,
                        "level" | "lvl" | "severity" | "loglevel" | "log_level"
                    ) {
                        shapes::label_level(value)
                            .or_else(|| shapes::classify_word(value))
                    } else {
                        shapes::classify_word(value)
                    };
                    push_tok(
                        toks,
                        base + at + 1,
                        base + core.len(),
                        role,
                        word,
                        comma,
                        word.colon,
                        false,
                    );
                }
                return true;
            }
        }
    }
    false
}

pub(super) fn build_toks(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    toks.clear();
    let mut w = 0;
    while w < words.len() {
        let word = words[w];
        let core = word.core(text);
        let comma = text
            .get(word.core_end as usize..word.end as usize)
            .is_some_and(|tail| tail.contains(','));
        if core.is_empty() {
            w += 1;
            continue;
        }
        let (start, end) = (word.core_start as usize, word.core_end as usize);
        if word.quoted {
            let inner = core.get(1..core.len().saturating_sub(1)).unwrap_or("");
            let role = if data::is_key(text, words, w, inner) {
                FieldRole::Label
            } else if shapes::classify_word(inner) == Some(FieldRole::Url) {
                FieldRole::Url
            } else if shapes::path_len(inner).is_some() {
                FieldRole::Path
            } else {
                FieldRole::Quoted
            };
            push_tok(toks, start, end, Some(role), &word, comma, false, true);
            w += 1;
            continue;
        }
        // Progress bars: `[=====>    ]`, `45%|████▌     |`.
        let used = progress::bar(text, words, w, toks);
        if used > 0 {
            w += used;
            continue;
        }
        // Timestamps may span several words (`2026-12-10 09:36:35 UTC`).
        let first = core.as_bytes()[0];
        if first.is_ascii_digit() || first.is_ascii_uppercase() {
            if let Some(count) = shapes::match_timestamp(|i| {
                words.get(w + i).filter(|x| !x.quoted).map(|x| x.core(text))
            }) {
                let last = words[w + count - 1];
                toks.push(Tok {
                    start: word.core_start,
                    end: last.core_end,
                    role: Some(FieldRole::Timestamp),
                    colon: last.colon,
                    comma: false,
                    quoted: false,
                });
                w += count;
                continue;
            }
        }
        // A number followed by a unit word is one measurement.
        if shapes::is_number(core) {
            if let Some(next) = words.get(w + 1).filter(|n| !n.quoted) {
                let unit = next.core(text);
                let role = if shapes::size_unit_word(unit) {
                    Some(FieldRole::Size)
                } else if shapes::duration_unit_word(unit) {
                    Some(FieldRole::Duration)
                } else if shapes::rate_unit_word(unit) {
                    Some(FieldRole::Number)
                } else {
                    // `5, Failures: 1` is two labels, and a count and a word a
                    // column apart (`2          failed`) are two cells.
                    if comma || word.colon || next.colon || next.start != word.end + 1 {
                        None
                    } else {
                        results::count_pair(core, unit).or_else(|| {
                            core.bytes()
                                .all(|b| b.is_ascii_digit())
                                .then(|| vcs::change_word(unit))
                                .flatten()
                        })
                    }
                };
                if let Some(role) = role {
                    toks.push(Tok {
                        start: word.core_start,
                        end: next.core_end
                            + u32::from(
                                ["(s", "(+", "(-"]
                                    .iter()
                                    .any(|tail| unit.ends_with(tail))
                                    && text.as_bytes().get(next.core_end as usize)
                                        == Some(&b')'),
                            ),
                        role: Some(role),
                        colon: next.colon,
                        comma: text
                            .get(next.core_end as usize..next.end as usize)
                            .is_some_and(|tail| tail.contains(',')),
                        quoted: false,
                    });
                    w += 2;
                    continue;
                }
            }
        }
        // Status words and glyphs, level labels (`ERROR`, `[warn]`, `error:`).
        let bracketed = word.core_start > word.start
            && matches!(
                text.as_bytes().get(word.core_start as usize - 1),
                Some(b'[' | b'(')
            );
        let mut status = None;
        let mut status_end = end;
        if core.chars().count() == 1 {
            status = core.chars().next().and_then(shapes::status_glyph);
        }
        if status.is_none() && (w < 6 || bracketed) {
            status = shapes::level_word(core);
        }
        if status.is_none() && (bracketed || (word.colon && w <= 2)) {
            status = shapes::label_level(core);
        }
        if status.is_none() && word.colon && w <= 3 {
            status = shapes::exception_label(core);
        }
        if status.is_none() && word.colon && w <= 2 {
            let raw = word.raw(text);
            if raw.starts_with("error[") {
                status = Some(FieldRole::Error);
                status_end = word.end as usize;
            } else if raw.starts_with("warning[") {
                status = Some(FieldRole::Warning);
                status_end = word.end as usize;
            }
        }
        if let Some(role) = status {
            if word.colon && status_end == end {
                status_end = end + 1;
            }
            push_tok(
                toks,
                start,
                status_end,
                Some(role),
                &word,
                comma,
                word.colon,
                false,
            );
            w += 1;
            continue;
        }
        if shapes::is_glue(core) {
            push_tok(
                toks,
                start,
                end,
                Some(FieldRole::Muted),
                &word,
                comma,
                false,
                false,
            );
            w += 1;
            continue;
        }
        // Single-word shapes.
        if vcs::stat_bar(text, &word, toks) {
            w += 1;
            continue;
        }
        if diagnostics::paren_locator(text, &word, toks) {
            w += 1;
            continue;
        }
        let role = shapes::classify_word(core);
        match role {
            Some(FieldRole::Path) => {
                let path = shapes::path_len(core).unwrap_or(core.len());
                push_tok(
                    toks,
                    start,
                    start + path,
                    Some(FieldRole::Path),
                    &word,
                    false,
                    false,
                    false,
                );
                if path < core.len() {
                    for (a, b) in shapes::line_columns(core, path).into_iter().flatten() {
                        push_tok(
                            toks,
                            start + a,
                            start + b,
                            Some(FieldRole::Number),
                            &word,
                            false,
                            false,
                            false,
                        );
                    }
                }
                if let Some(last) = toks.last_mut() {
                    last.comma = comma;
                    last.colon = word.colon;
                }
            }
            Some(role) => push_tok(
                toks,
                start,
                end,
                Some(role),
                &word,
                comma,
                word.colon,
                false,
            ),
            None => {
                if let Some(role) = data::literal(text, &word, core, toks) {
                    push_tok(
                        toks,
                        start,
                        end,
                        Some(role),
                        &word,
                        comma,
                        word.colon,
                        false,
                    );
                } else if !results::dot_progress(
                    word.raw(text),
                    word.start,
                    words.len() == 1,
                    toks,
                ) && !split_word(&word, core, comma, toks)
                {
                    push_tok(toks, start, end, None, &word, comma, word.colon, false);
                }
            }
        }
        w += 1;
    }
}

fn morphology_is_verb(word: &str) -> bool {
    let bytes = word.as_bytes();
    bytes.len() >= 5
        && bytes[0].is_ascii_uppercase()
        && bytes[1..].iter().all(u8::is_ascii_lowercase)
        && (word.ends_with("ing") || word.ends_with("ed"))
}

fn has_structure(toks: &[Tok]) -> bool {
    toks.iter().any(|t| {
        matches!(
            t.role,
            Some(
                FieldRole::Subject
                    | FieldRole::Path
                    | FieldRole::Url
                    | FieldRole::Version
                    | FieldRole::Number
                    | FieldRole::Size
                    | FieldRole::Duration
                    | FieldRole::Percent
                    | FieldRole::Counter
                    | FieldRole::Network
                    | FieldRole::Identifier
                    | FieldRole::Quoted
                    | FieldRole::Timestamp
            )
        )
    })
}

/// Merge toks `first..=last` into one token with `role`, ending at `end`.
pub(super) fn merge(
    toks: &mut Vec<Tok>,
    first: usize,
    last: usize,
    role: FieldRole,
    end: u32,
) {
    if first > last || last >= toks.len() {
        return;
    }
    let tail = toks[last];
    toks[first].end = end.max(toks[first].start);
    toks[first].role = Some(role);
    toks[first].colon = tail.colon;
    toks[first].comma = tail.comma;
    toks[first].quoted = false;
    toks.drain(first + 1..=last);
}

/// Replace whatever tokens overlap `start..end` with one token of `role`, and
/// return its index. Tokens are kept sorted by position.
pub(super) fn cover(toks: &mut Vec<Tok>, start: u32, end: u32, role: FieldRole) -> usize {
    let first = toks
        .iter()
        .position(|t| t.end > start)
        .unwrap_or(toks.len());
    let mut last = first;
    while last < toks.len() && toks[last].start < end {
        last += 1;
    }
    toks.drain(first..last);
    toks.insert(
        first,
        Tok {
            start,
            end,
            role: Some(role),
            colon: false,
            comma: false,
            quoted: false,
        },
    );
    first
}

/// Words that open a numbered step: `Step 3/9`, `Attempt 2/5`.
const STEP_WORDS: [&str; 9] = [
    "Step", "Stage", "Phase", "Task", "Attempt", "Pass", "Round", "Layer", "Retry",
];

/// A bracketed counter or percent at the start of a row (`[1/4]`, `(2/3)`,
/// `[ 45%]`) or a `#5` step number: the prefix of a progress line.
fn step_prefix(text: &str, tok: &Tok, index: usize) -> bool {
    if !matches!(tok.role, Some(FieldRole::Counter | FieldRole::Percent)) {
        return false;
    }
    let before = text.get(..tok.start as usize).unwrap_or("").trim_end();
    let after = text.get(tok.end as usize..).unwrap_or("");
    if before.ends_with(['[', '(']) && after.starts_with([']', ')']) {
        return true;
    }
    index == 0 && tok_str(text, tok).starts_with('#')
}

/// Completion words that no log level covers: `Done.`, `Done in 3.4s.`,
/// `All done!`, `Pull complete`, `transferring context: 2B done`.
fn completion(text: &str, toks: &mut [Tok]) {
    if toks.is_empty() || toks.len() > 6 {
        return;
    }
    let last = toks.len() - 1;
    let word = tok_str(text, &toks[0]);
    if toks[0].plain()
        && word == "Done"
        && (toks.len() == 1 || tok_str(text, &toks[1]) == "in")
    {
        toks[0].role = Some(FieldRole::Success);
        return;
    }
    if !toks[last].plain() || toks[last].colon {
        return;
    }
    let tail = tok_str(text, &toks[last]);
    let capitalised = toks
        .iter()
        .find(|t| t.plain())
        .and_then(|t| tok_str(text, t).chars().next())
        .is_some_and(char::is_uppercase);
    let ends_a_phrase = match tail {
        "complete" | "completed" | "finished" => toks.len() <= 4 && capitalised,
        "done" => {
            (toks.len() <= 3 && word == "All")
                || (last > 0
                    && matches!(
                        toks[last - 1].role,
                        Some(FieldRole::Size | FieldRole::Duration | FieldRole::Number)
                    ))
        }
        _ => false,
    };
    if ends_a_phrase {
        toks[last].role = Some(FieldRole::Success);
    }
}

/// `Label: value` facts and comma lists of them. Returns whether any label was
/// found. Label spans are merged into one `Label` token each.
fn key_values(text: &str, toks: &mut Vec<Tok>, lead: usize) -> bool {
    let mut spans: [(usize, usize); 8] = [(0, 0); 8];
    let mut count = 0;
    let mut start = Some(lead);
    for index in lead..toks.len() {
        let tok = toks[index];
        if tok.colon && start.is_some() {
            let from = start.unwrap_or(lead);
            let length = index - from + 1;
            let label_words_plain = toks[from..=index].iter().all(|t| {
                t.plain()
                    || (t.role.is_some_and(|r| {
                        matches!(
                            r,
                            FieldRole::Info | FieldRole::Warning | FieldRole::Error
                        )
                    }) && length == 1)
            });
            let label_text_ok = toks[from..=index].iter().all(|t| {
                let s = tok_str(text, t);
                s.chars().next().is_some_and(char::is_alphanumeric)
            });
            let first_char = tok_str(text, &toks[from]).chars().next();
            let cased = length == 1 || first_char.is_some_and(char::is_uppercase);
            let has_value = index + 1 < toks.len();
            let level = length == 1 && toks[index].role.is_some();
            if length <= 4
                && (label_words_plain || level)
                && label_text_ok
                && cased
                && has_value
                && (toks[index].end - toks[from].start) <= 48
                && count < spans.len()
            {
                spans[count] = (from, index);
                count += 1;
                start = None;
                continue;
            }
            break;
        }
        if tok.comma && count > 0 {
            start = Some(index + 1);
        } else if tok.comma {
            break;
        }
    }
    // Merge from the last to the first so earlier indices stay valid.
    for &(from, to) in spans[..count].iter().rev() {
        if toks[to].role.is_some() {
            // A level label (`error:`, `note:`) keeps its status role.
            continue;
        }
        let colon_end = toks[to].end + 1;
        merge(toks, from, to, FieldRole::Label, colon_end);
    }
    count > 0
}

fn attach_subjects(text: &str, toks: &mut [Tok], lead: usize) {
    for index in lead + 1..toks.len() {
        if toks[index].role != Some(FieldRole::Version) {
            continue;
        }
        let mut prev = index - 1;
        // Allow one platform name between a package and its version.
        if toks[prev].role == Some(FieldRole::Muted)
            && prev > lead
            && shapes::is_architecture(tok_str(text, &toks[prev]))
        {
            prev -= 1;
        }
        let tok = toks[prev];
        let word = tok_str(text, &tok);
        if tok.role.is_none()
            && !tok.quoted
            && !tok.colon
            && prev >= lead
            && name_like(word)
            && !is_stopword(&word.to_ascii_lowercase())
        {
            toks[prev].role = Some(FieldRole::Subject);
        }
    }
}

fn item_word(word: &str) -> bool {
    let bytes = word.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_alphanumeric()
        && bytes.iter().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'.' | b'_' | b'+' | b'-' | b':' | b'@' | b'/' | b'~')
        })
}

fn prose_like(text: &str, toks: &[Tok]) -> bool {
    if toks.iter().any(|t| t.comma) {
        return true;
    }
    // `name   Description of the name`: a capitalised word after the first
    // marks a description column, not a list of names.
    if toks.len() >= 3
        && toks.iter().skip(1).any(|t| {
            tok_str(text, t)
                .chars()
                .next()
                .is_some_and(char::is_uppercase)
        })
    {
        return true;
    }
    if toks
        .iter()
        .any(|t| tok_str(text, t).ends_with(['.', '!', '?', ';']))
    {
        return true;
    }
    toks.len() >= 3
        && toks
            .iter()
            .any(|t| is_stopword(&tok_str(text, t).to_ascii_lowercase()))
}

fn shape_signature(toks: &[Tok], lead: usize) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    let mut roles = 0;
    for tok in toks.iter().skip(lead + 1) {
        if let Some(role) = tok.role {
            hash ^= u32::from(role as u8) + 1;
            hash = hash.wrapping_mul(0x0100_0193);
            roles += 1;
        }
    }
    if roles >= 2 {
        hash | 1
    } else {
        0
    }
}

/// Record what a row could be in a table drawn with separators: a border, a
/// row of cells, or the `key | value` row of expanded output. `finish` decides.
fn pipe_candidate(a: &mut Analyzer, row: &mut Row, text: &str, rule: bool, key: bool) {
    let mut fields = Vec::new();
    let store = |a: &mut Analyzer, fields: &[Field]| {
        let start = a.alt.len() as u32;
        a.alt.extend_from_slice(fields);
        (start, a.alt.len() as u32)
    };
    if rule {
        row.flags |= FLAG_PIPE_RULE;
        push_field(&mut fields, row.text.0, row.text.1, FieldRole::Muted);
        row.pipe_data = store(a, &fields);
    } else if row.seps > 0 && a.words.len() >= 2 {
        if key {
            row.flags |= FLAG_PIPE_KEY;
            pipes::cell_fields(text, &a.words, pipes::Cells::Key, &mut fields);
            row.pipe_head = store(a, &fields);
        } else {
            row.flags |= FLAG_PIPE_ROW;
            pipes::cell_fields(text, &a.words, pipes::Cells::Header, &mut fields);
            row.pipe_head = store(a, &fields);
            fields.clear();
            pipes::cell_fields(text, &a.words, pipes::Cells::Data, &mut fields);
            row.pipe_data = store(a, &fields);
        }
    }
}

pub(super) fn analyze_row(a: &mut Analyzer, text: &str) -> Row {
    if !lexer::split_words(text, &mut a.words) {
        return Row::blank(LineKind::Opaque);
    }
    let (Some(&first), Some(&last)) = (a.words.first(), a.words.last()) else {
        a.pipe_table = false;
        a.record = false;
        a.dense = None;
        a.tree = false;
        return Row::blank(LineKind::Blank);
    };
    let mut row = Row::blank(LineKind::Plain);
    row.indent = indent_width(text, first.start as usize);
    row.text = (first.start, last.end);
    let base_start = a.base.len() as u32;
    let mut out: Vec<Field> = Vec::new();
    let finish_with = |a: &mut Analyzer, row: &mut Row, fields: &[Field]| {
        a.base.extend_from_slice(fields);
        row.base = (base_start, a.base.len() as u32);
    };

    // Tables drawn with separators (see `pipes`): what the rows above were
    // decides how this one reads; a border starts or continues a table.
    row.seps = pipes::separators(text, &a.words);
    let pipe_rule = pipes::is_rule(text, &first, &last);
    let (in_table, in_record) = (a.pipe_table, a.record);
    a.pipe_table = (in_table && row.seps > 0) || pipe_rule;
    a.record = in_record && row.seps > 0;

    // 1. Rule lines.
    if let Some(ch) = rule_line(text, &a.words) {
        row.kind = LineKind::Rule;
        pipe_candidate(a, &mut row, text, pipe_rule, false);
        row.rule_len = text
            .get(first.start as usize..last.end as usize)
            .map_or(0, |t| {
                t.chars()
                    .filter(|c| !c.is_whitespace())
                    .count()
                    .min(usize::from(u16::MAX)) as u16
            });
        if matches!(ch, '=' | '-') {
            row.flags |= FLAG_RULE_UNDERLINE;
        }
        push_field(&mut out, first.start, last.end, FieldRole::Muted);
        finish_with(a, &mut row, &out);
        a.diag = None;
        return row;
    }

    // 1b. The dashed underline of table titles: `----  ------  ----`.
    if let Some(cols) = tables::underline(text, &a.words) {
        for word in &a.words {
            push_field(&mut out, word.start, word.end, FieldRole::Muted);
        }
        row.flags |= FLAG_TABLE_RULE;
        row.cols = cols;
        finish_with(a, &mut row, &out);
        a.diag = None;
        return row;
    }

    // 2. Unified diffs.
    if let Some((kind, field)) = diff_row(a, text, &first, &last, row.indent) {
        row.kind = kind;
        if let Some(field) = field {
            push_field(&mut out, field.start, field.end, field.role);
        }
        finish_with(a, &mut row, &out);
        return row;
    }

    // A row of `tree` output: trunks, a connector and a name.
    out.clear();
    let in_tree = a.tree;
    a.tree = a.words.len() == 1;
    if let Some(tree) = listings::tree_row(text, &a.words, in_tree, &mut out) {
        a.tree = true;
        row.kind = LineKind::ListItem;
        row.seps = 0;
        row.flags |= FLAG_TREE_ROW;
        row.depth = tree.depth;
        if let Some((start, end)) = tree.directory {
            let at = a.alt.len() as u32;
            a.alt.push(Field {
                start,
                end,
                role: FieldRole::Heading,
            });
            row.pipe_head = (at, a.alt.len() as u32);
        }
        finish_with(a, &mut row, &out);
        return row;
    }

    // A border or a row of cells; the record line of expanded output.
    pipe_candidate(a, &mut row, text, pipe_rule, in_record);
    if pipes::record_header(text, &a.words, &mut out) {
        a.record = true;
        a.pipe_table = false;
        row.kind = LineKind::Heading;
        row.seps = 0;
        finish_with(a, &mut row, &out);
        return row;
    }

    let mut toks = std::mem::take(&mut a.toks);

    // 3. Credential prompts. Only the label is read; see `credentials`.
    if let Some(found) = credentials::credential_prompt(text, &a.words, &mut toks) {
        out.clear();
        for tok in &toks {
            if let Some(role) = tok.role {
                push_field(&mut out, tok.start, tok.end, role);
            }
        }
        row.kind = LineKind::Credential;
        row.credential = Some(found.prompt);
        a.gutter = false;
        a.diag = None;
        finish_with(a, &mut row, &out);
        a.toks = toks;
        return row;
    }

    build_toks(text, &a.words, &mut toks);
    traces::exit_states(text, &mut toks);
    results::result_row(text, &a.words, &mut toks);
    plans::row(text, &a.words, &mut toks);
    network::row(text, &a.words, &mut toks);
    listings::row(text, &a.words, &mut toks);
    if !vcs::ref_result(text, &a.words, &mut toks) {
        vcs::short_status(text, &a.words, &mut toks);
    }
    let words_len = a.words.len();

    // 4. Confirmation prompts: `Proceed? [Y/n]`.
    let mut kind = LineKind::Plain;
    let choice = a
        .words
        .iter()
        .enumerate()
        .rev()
        .take(2)
        .find(|(_, word)| {
            prompts::is_choice_group(prompts::trim_prompt_tail(word.raw(text)))
        })
        .map(|(index, _)| index);
    if let Some(choice) = choice {
        let word = a.words[choice];
        let question_end = a.words[..choice]
            .last()
            .map_or(word.start, |previous| previous.end);
        out.clear();
        if (1..=14).contains(&choice) {
            push_field(&mut out, first.start, question_end, FieldRole::Phase);
        }
        let group_end =
            word.start + prompts::trim_prompt_tail(word.raw(text)).len() as u32;
        push_field(&mut out, word.start, group_end, FieldRole::Prompt);
        row.kind = LineKind::Prompt;
        finish_with(a, &mut row, &out);
        a.toks = toks;
        return row;
    }

    // 4b. Other prompts: requests, key presses, questions, `? question`.
    if prompts::prompt_row(text, &a.words, &mut out) {
        row.kind = LineKind::Prompt;
        a.gutter = false;
        finish_with(a, &mut row, &out);
        a.toks = toks;
        return row;
    }

    // 4c. Stack frames and signal deaths.
    if let Some(kind) = traces::trace_row(text, &a.words, &mut out) {
        row.kind = kind;
        a.gutter = false;
        finish_with(a, &mut row, &out);
        a.toks = toks;
        return row;
    }

    // 5. Diagnostics: `--> path:line:col`, gutters, carets.
    let raw_first = first.raw(text);
    // A numbered row inside a table drawn with separators is a data row.
    let numbered_gutter = words_len >= 2
        && raw_first.bytes().all(|b| b.is_ascii_digit())
        && a.words[1].raw(text) == "|"
        && !in_table
        && !in_record;
    // A bare `|` only continues a gutter that a locator or numbered line began;
    // otherwise it is a table border or a pipe in prose.
    let was_gutter = a.gutter;
    let bare_gutter = raw_first == "|" && was_gutter;
    if numbered_gutter || bare_gutter {
        let bar = if numbered_gutter { a.words[1] } else { first };
        out.clear();
        push_field(&mut out, first.start, bar.end, FieldRole::Muted);
        let severity = a.diag.unwrap_or(FieldRole::Error);
        if bare_gutter {
            // The underline row: `^^^` under the problem, `---` under related
            // code, then the label.
            diagnostics::underline_runs(text, &a.words, 1, severity, &mut out);
        } else if let Some(next) = a.words.get(2) {
            // A caret/tilde run after a numbered line's bar.
            let run = next.raw(text);
            if !run.is_empty() && run.chars().all(|c| matches!(c, '^' | '~')) {
                push_field(&mut out, next.start, next.end, severity);
            }
        }
        a.gutter = true;
        row.kind = LineKind::Diagnostic;
        finish_with(a, &mut row, &out);
        a.toks = toks;
        return row;
    }
    let locator = raw_first == "-->" && words_len >= 2;
    a.gutter = locator;

    // 6. Leading markers: bullets, arrows, numbered steps, `=>`, `-->`.
    let mut lead = 0;
    let mut marker_row = false;
    // The first word may have an empty core (`(`); only a token that starts
    // inside it can be re-ranged to cover the whole word.
    let first_tok_is_first_word = toks
        .first()
        .is_some_and(|t| t.start >= first.start && t.start < first.end);
    if first_tok_is_first_word {
        let raw = first.raw(text);
        if words_len >= 2 && (is_bullet(raw) || is_numbered_marker(raw)) {
            toks[0].role = Some(FieldRole::Marker);
            toks[0].start = first.start;
            toks[0].end = first.end;
            toks[0].colon = false;
            lead = 1;
            marker_row = true;
            if raw == "-->" || (raw == "=" && was_gutter) {
                kind = LineKind::Diagnostic;
            }
        }
    }

    // A checkbox or radio marker, alone or after a bullet: `[x] done`,
    // `- [ ] todo`, `( ) other`.
    let box_at = usize::from(marker_row);
    if let Some((mark, last_word)) = prompts::checkbox(text, &a.words, box_at) {
        let (start, end) = (a.words[box_at].start, a.words[last_word].end);
        let role = match mark {
            prompts::Mark::On => FieldRole::Success,
            prompts::Mark::Off => FieldRole::Muted,
        };
        lead = cover(&mut toks, start, end, role) + 1;
        marker_row = true;
    }

    // Progress prefixes: a spinner glyph, `[1/4]`, `(2/3)`, `[ 45%]`, `#5`. What
    // follows one is the step's action.
    let mut prefix = false;
    if !marker_row {
        if words_len >= 2
            && first.raw(text).chars().count() == 1
            && first
                .raw(text)
                .chars()
                .next()
                .is_some_and(progress::is_spinner)
        {
            lead = 1;
            prefix = true;
        } else {
            while lead < 3 && toks.get(lead).is_some_and(|t| step_prefix(text, t, lead)) {
                lead += 1;
                prefix = true;
            }
        }
    }

    // A highlighted menu entry (`❯ React`). Whether it really is one depends on
    // its neighbours; `Analyzer::finish` decides. See `promote_menus`.
    let mut menu = false;
    if let Some(need) = prompts::selection_marker(first.raw(text)) {
        if words_len >= 2 && a.alt.len() + 2 <= u32::MAX as usize {
            let start = a.alt.len() as u32;
            let rest = a.words[1];
            a.alt.push(Field {
                start: first.start,
                end: first.end,
                role: FieldRole::Prompt,
            });
            a.alt.push(Field {
                start: rest.start,
                end: last.end,
                role: FieldRole::Prompt,
            });
            row.alt = (start, a.alt.len() as u32);
            row.flags |= FLAG_MENU_SELECTED;
            if need > 1 {
                row.flags |= FLAG_MENU_STRICT;
            }
            menu = true;
        }
    }

    // 7. Heading markers: `# Title`, `==> Title`, `=== Title ===`, `[section]`.
    let mut heading_row = false;
    {
        let raw = first.raw(text);
        let hashes = !raw.is_empty() && raw.len() <= 6 && raw.bytes().all(|b| b == b'#');
        let arrow = raw == "==>";
        if first_tok_is_first_word && words_len >= 2 && (hashes || arrow) {
            toks[0].role = Some(FieldRole::Marker);
            toks[0].start = first.start;
            toks[0].end = first.end;
            toks[0].colon = false;
            lead = 1;
            // The plain words right after the marker are the heading text;
            // a URL or version later in the row keeps its own role.
            let run = toks[lead..].iter().take_while(|t| t.plain()).count();
            if run >= 1 {
                let end = toks[lead + run - 1].end;
                merge(&mut toks, lead, lead + run - 1, FieldRole::Heading, end);
            }
            kind = LineKind::Heading;
            heading_row = true;
        }
        if words_len >= 3
            && raw.len() >= 3
            && raw.bytes().all(|b| matches!(b, b'=' | b'-'))
        {
            let tail = last.raw(text);
            if tail.len() >= 3 && tail.bytes().all(|b| matches!(b, b'=' | b'-')) {
                let second = a.words[1];
                let before_last = a.words[words_len - 2];
                out.clear();
                push_field(&mut out, first.start, first.end, FieldRole::Muted);
                if !results::banner_counts(
                    text,
                    &toks,
                    second.start,
                    before_last.end,
                    &mut out,
                ) {
                    push_field(
                        &mut out,
                        second.start,
                        before_last.end,
                        FieldRole::Heading,
                    );
                }
                push_field(&mut out, last.start, last.end, FieldRole::Muted);
                row.kind = LineKind::Heading;
                finish_with(a, &mut row, &out);
                a.toks = toks;
                return row;
            }
        }
        if words_len == 1
            && raw.len() >= 3
            && raw.len() <= 40
            && raw.starts_with('[')
            && raw.ends_with(']')
        {
            let inner = &raw[1..raw.len() - 1];
            let section = !inner.is_empty()
                && inner.bytes().all(|b| {
                    b.is_ascii_alphanumeric()
                        || matches!(b, b'_' | b'.' | b'-' | b' ' | b'/')
                })
                && shapes::level_word(inner).is_none()
                && shapes::label_level(inner).is_none()
                && !inner.bytes().all(|b| b.is_ascii_digit());
            if section {
                out.clear();
                push_field(&mut out, first.start, last.end, FieldRole::Heading);
                row.kind = LineKind::Heading;
                finish_with(a, &mut row, &out);
                a.toks = toks;
                return row;
            }
        }
    }

    // 7b. The symbols of an infrastructure plan, after the markers above.
    plans::symbols(&mut a.plan, text, &a.words, row.indent, &mut toks);

    // 8. `Label: value` facts.
    if lead == 0 {
        vcs::changed_file(text, &a.words, &mut toks);
        if !diagnostics::stylish(text, &a.words, &mut toks) {
            if let Some(role) = diagnostics::locator_tail(text, &mut toks) {
                a.diag = Some(role);
            }
        }
    }
    let mut facts = key_values(text, &mut toks, lead);
    if !facts && lead == 0 && !heading_row && data::assignment(text, &a.words, &mut toks)
    {
        facts = true;
    }
    results::label_counts(text, &mut toks);
    if facts {
        kind = LineKind::KeyValue;
    }
    let logfmt = !facts
        && toks
            .iter()
            .filter(|t| t.role == Some(FieldRole::Label))
            .count()
            >= 1;
    if logfmt {
        kind = LineKind::KeyValue;
    }

    // 9. Leading action verb, then subjects beside versions.
    let mut action = false;
    if !facts && !heading_row {
        if let Some(tok) = toks.get(lead).copied() {
            let word = tok_str(text, &tok);
            let counter = word.split_once(':').is_some_and(|(label, n)| {
                (2..=8).contains(&label.len())
                    && label.as_bytes()[0].is_ascii_uppercase()
                    && label.as_bytes()[1..].iter().all(u8::is_ascii_lowercase)
                    && !n.is_empty()
                    && n.bytes().all(|b| b.is_ascii_digit())
            });
            if tok.plain() && counter && toks.len() >= 2 {
                toks[lead].role = Some(FieldRole::Phase);
                action = true;
            } else if tok.plain()
                && !tok.colon
                && STEP_WORDS.contains(&word)
                && toks
                    .get(lead + 1)
                    .is_some_and(|next| next.role == Some(FieldRole::Counter))
            {
                // `Step 3/9`, `Attempt 2/5`.
                toks[lead].role = Some(FieldRole::Phase);
                action = true;
            } else if prefix
                && tok.plain()
                && !tok.colon
                && (3..=12).contains(&word.len())
                && word.bytes().all(|b| b.is_ascii_uppercase())
            {
                // `RUN` in `[2/4] RUN apt-get update`, `CACHED` in `#5 CACHED`.
                toks[lead].role = Some(FieldRole::Phase);
                action = true;
            } else if tok.plain()
                && !tok.colon
                && morphology_is_verb(word)
                && (prefix || has_structure(&toks[lead + 1..]))
            {
                let mut end_tok = lead;
                // Particles extend the phrase (`Setting up`, `Preparing to unpack`).
                let mut extra = 0;
                while extra < 2 {
                    let Some(next) = toks.get(end_tok + 1) else {
                        break;
                    };
                    if next.plain() && is_particle(tok_str(text, next)) {
                        end_tok += 1;
                        extra += 1;
                    } else {
                        break;
                    }
                }
                let end = toks[end_tok].end;
                merge(&mut toks, lead, end_tok, FieldRole::Phase, end);
                action = true;
            }
        }
    }
    attach_subjects(text, &mut toks, lead);
    if !heading_row {
        completion(text, &mut toks);
    }

    if action {
        kind = LineKind::Action;
    }
    if kind == LineKind::Plain {
        let has_timestamp = toks
            .iter()
            .take(3)
            .any(|t| t.role == Some(FieldRole::Timestamp));
        let has_level = toks.iter().take(6).any(|t| {
            matches!(
                t.role,
                Some(
                    FieldRole::Error
                        | FieldRole::Warning
                        | FieldRole::Success
                        | FieldRole::Info
                        | FieldRole::Debug
                )
            )
        });
        if has_timestamp && has_level {
            kind = LineKind::Log;
        } else if marker_row {
            kind = LineKind::ListItem;
        }
    }

    // Diagnostic severity carries onto following gutter and caret lines.
    if let Some(tok) = toks.get(lead) {
        if matches!(
            tok.role,
            Some(FieldRole::Error | FieldRole::Warning | FieldRole::Info)
        ) {
            a.diag = tok.role;
        }
    }
    if kind == LineKind::Diagnostic && toks.len() >= 2 {
        // keep severity
    } else if toks.is_empty() {
        a.diag = None;
    }

    // Emit fields.
    out.clear();
    for tok in &toks {
        if let Some(role) = tok.role {
            push_field(&mut out, tok.start, tok.end, role);
        }
    }
    row.kind = kind;
    finish_with(a, &mut row, &out);

    // Block-context candidates, resolved by `Analyzer::finish`.
    let all_plain = !toks.is_empty() && toks.iter().all(Tok::plain);
    if let Some(tok) = toks.last() {
        let single_colon = toks.iter().filter(|t| t.colon).count() == 1;
        if tok.colon && single_colon && toks.len() <= 16 && lead == 0 && !facts {
            row.flags |= FLAG_HEADING_CANDIDATE;
        }
    }
    if all_plain
        && !menu
        && row.indent > 0
        && kind == LineKind::Plain
        && !prose_like(text, &toks)
        && toks.iter().all(|t| item_word(tok_str(text, t)))
    {
        let start = a.alt.len() as u32;
        for tok in &toks {
            if a.alt.len() - start as usize >= MAX_FIELDS_PER_ROW {
                break;
            }
            a.alt.push(Field {
                start: tok.start,
                end: tok.end,
                role: FieldRole::Item,
            });
        }
        row.alt = (start, a.alt.len() as u32);
        row.flags |= FLAG_ITEM_CANDIDATE;
    }
    if lead == 0
        && toks
            .first()
            .is_some_and(|t| t.plain() && !t.colon && !t.quoted)
    {
        let tok = toks[0];
        if tok_str(text, &tok)
            .chars()
            .next()
            .is_some_and(char::is_alphabetic)
        {
            row.first_word = Some((tok.start, tok.end));
            row.signature = shape_signature(&toks, 0);
        }
    }
    // Table candidates: a row of two or more cells is judged in `finish`.
    if !menu
        && matches!(
            kind,
            LineKind::Plain
                | LineKind::Action
                | LineKind::KeyValue
                | LineKind::ListItem
                | LineKind::Items
                | LineKind::Log
        )
    {
        // A table's fields are kept apart from the pool until the row is
        // known to have any: the pool also holds the fields of other rows.
        let mut cell_fields = Vec::new();
        if let Some(scan) =
            tables::scan(text, &a.words, &toks, &mut cell_fields, &mut a.dense)
        {
            let start = a.alt.len();
            a.alt.extend_from_slice(&cell_fields);
            row.cols = scan.cols;
            row.cells = (start as u32, a.alt.len() as u32);
            row.flags |= match scan.class {
                tables::Class::Header => FLAG_TABLE_HEADER,
                tables::Class::Data => FLAG_TABLE_DATA,
                tables::Class::DenseHeader => FLAG_DENSE_HEADER,
                tables::Class::DenseData => FLAG_DENSE_DATA,
            };
        }
    } else {
        a.dense = None;
    }
    a.toks = toks;
    row
}
