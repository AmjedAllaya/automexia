//! Tables printed as aligned columns: `kubectl get pods`, `docker ps`,
//! `systemctl list-units`, event listings with a dashed underline.
//!
//! A table is a header row of column titles followed by rows whose cells start
//! in the same columns (cells are separated by two or more spaces or a tab).
//! Per-row analysis only records what a row *could* be; `Analyzer::finish`
//! decides, because a header only counts when rows line up under it. Inside a
//! table the titles are headings and a cell that opens with a state word
//! (`Running`, `CrashLoopBackOff`, `Up`, `Exited`) takes that state's color.

use super::{
    lexer::Word,
    lines::{push_field, Tok},
    Field, FieldRole,
};

/// Most cells one row is split into; a wider row is not a table row.
const MAX_CELLS: usize = 32;
/// Most words in one title cell.
const MAX_TITLE_WORDS: usize = 3;
/// Longest state word.
const MAX_STATE_BYTES: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Class {
    /// Column titles: capitalised words, nothing else styled.
    Header,
    /// Any other row with two or more cells.
    Data,
    /// Titles whose columns line up with the next rows by their ends as well
    /// as their starts (`df`, `netstat`, `lsblk`), see [`Dense`].
    DenseHeader,
    /// A row under such titles.
    DenseData,
}

pub(super) struct Scan {
    pub class: Class,
    /// Bit `n` is set when a cell starts at character column `n` (below 128).
    pub cols: u128,
}

fn is_wide_gap(text: &str, left: &Word, right: &Word) -> bool {
    let gap = right.start.saturating_sub(left.end);
    gap >= 2 || (gap == 1 && text.as_bytes().get(left.end as usize) == Some(&b'\t'))
}

/// `[first, last]` word indices of each cell, or `None` for fewer than two
/// cells or more than [`MAX_CELLS`].
fn cells(text: &str, words: &[Word], out: &mut [(u16, u16); MAX_CELLS]) -> Option<usize> {
    let mut count = 1;
    out[0].0 = 0;
    for index in 0..words.len().saturating_sub(1) {
        if is_wide_gap(text, &words[index], &words[index + 1]) {
            out[count - 1].1 = index as u16;
            if count == MAX_CELLS {
                return None;
            }
            out[count].0 = index as u16 + 1;
            count += 1;
        }
    }
    out[count - 1].1 = words.len() as u16 - 1;
    (count >= 2).then_some(count)
}

fn column_mask(text: &str, words: &[Word], cells: &[(u16, u16)]) -> u128 {
    let mut mask = 0u128;
    let (mut column, mut at) = (0usize, 0usize);
    for &(first, _) in cells {
        let start = words[first as usize].start as usize;
        column += text.get(at..start).map_or(0, |gap| gap.chars().count());
        at = start;
        if column < 128 {
            mask |= 1 << column;
        }
    }
    mask
}

/// A run of at least two `-` or `=`.
fn is_dash_run(word: &str) -> bool {
    word.len() >= 2 && word.bytes().all(|b| matches!(b, b'-' | b'='))
}

fn is_title_word(word: &str) -> bool {
    let bytes = word.strip_prefix('%').unwrap_or(word).as_bytes();
    bytes.len() <= 24
        && bytes.first().is_some_and(u8::is_ascii_uppercase)
        && bytes.iter().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'%' | b'_' | b'/' | b'-' | b':' | b'.')
        })
        && bytes.iter().any(u8::is_ascii_alphabetic)
        && !bytes.iter().all(u8::is_ascii_digit)
}

/// The color a state word has in a table cell, in any case.
pub(super) fn state_role(word: &str) -> Option<FieldRole> {
    if word.is_empty() || word.len() > MAX_STATE_BYTES {
        return None;
    }
    // `Ready,SchedulingDisabled` is led by its first state.
    let word = word.split(',').next().unwrap_or(word);
    let word = word.strip_prefix("Init:").unwrap_or(word);
    let mut buffer = [0u8; MAX_STATE_BYTES];
    for (slot, byte) in buffer.iter_mut().zip(word.bytes()) {
        // `ss` prints `TIME-WAIT`, `netstat` prints `TIME_WAIT`.
        *slot = if byte == b'-' {
            b'_'
        } else {
            byte.to_ascii_lowercase()
        };
    }
    let lower = &buffer[..word.len().min(MAX_STATE_BYTES)];
    let role = match lower {
        b"running" | b"ready" | b"healthy" | b"active" | b"up" | b"completed"
        | b"complete" | b"succeeded" | b"success" | b"bound" | b"available"
        | b"online" | b"enabled" | b"synced" | b"connected" | b"established"
        | b"valid" | b"deployed" | b"estab" => FieldRole::Success,
        b"pending" | b"creating" | b"terminating" | b"starting" | b"waiting"
        | b"unknown" | b"degraded" | b"progressing" | b"containercreating"
        | b"podinitializing" | b"warning" | b"suspended" | b"paused" | b"stopping"
        | b"restarting" | b"updating" | b"scaling" | b"draining" | b"deploying"
        | b"initializing" | b"<pending>" | b"time_wait" | b"close_wait"
        | b"fin_wait1" | b"fin_wait2" | b"fin_wait_1" | b"fin_wait_2" | b"syn_sent"
        | b"syn_recv" | b"last_ack" | b"closing" => FieldRole::Warning,
        b"failed" | b"failing" | b"error" | b"crashloopbackoff" | b"errimagepull"
        | b"imagepullbackoff" | b"evicted" | b"oomkilled" | b"unhealthy" | b"exited"
        | b"dead" | b"down" | b"offline" | b"notready" | b"unavailable" | b"lost"
        | b"unschedulable" | b"invalid" | b"failure" | b"backoff"
        | b"errimageneverpull" => FieldRole::Error,
        b"<none>" | b"<unknown>" | b"inactive" | b"disabled" | b"stopped" | b"listen"
        | b"unconn" => FieldRole::Muted,
        _ => {
            // `CreateContainerConfigError`, `CrashLoopBackOff` variants.
            let starts_upper =
                word.as_bytes().first().is_some_and(u8::is_ascii_uppercase);
            if starts_upper && (word.ends_with("Error") || word.ends_with("BackOff")) {
                FieldRole::Error
            } else {
                return None;
            }
        }
    };
    Some(role)
}

/// A row made only of dash runs, at least one gap of two spaces: the underline
/// of table titles. Returns its column mask.
pub(super) fn underline(text: &str, words: &[Word]) -> Option<u128> {
    if words.len() < 2 || !words.iter().all(|w| is_dash_run(w.raw(text))) {
        return None;
    }
    let mut spans = [(0u16, 0u16); MAX_CELLS];
    let count = cells(text, words, &mut spans)?;
    Some(column_mask(text, words, &spans[..count]))
}

/// The columns of the titles of a table that has right-aligned numbers: the
/// titles and the cells under them end in the same column even when they do not
/// start in it (`Size`, `Used`, `Avail`, `Use%` over `50G`, `30G`, `18G`, `63%`).
#[derive(Clone, Copy, Debug)]
pub(super) struct Dense {
    starts: u128,
    ends: u128,
    /// Character columns `[start, end)` of the title of a usage percentage
    /// (`Use%`, `Capacity`).
    usage: Option<(u16, u16)>,
}

/// Shared column boundaries needed for a row to sit under dense titles.
const DENSE_ALIGNED: u32 = 3;
/// Most words in dense titles.
const MAX_DENSE_WORDS: usize = 16;
/// A usage percentage at or above this is a warning, and at or above the next
/// an error.
const USAGE_WARNING: u32 = 75;
const USAGE_ERROR: u32 = 90;

/// The titles of a usage percentage.
fn is_usage_title(word: &str) -> bool {
    matches!(
        word,
        "Use%" | "Capacity" | "Usage" | "Used%" | "%Used" | "%Use"
    )
}

/// Character columns of the starts and ends of the words of a row, and of the
/// usage title if there is one.
fn boundaries(text: &str, words: &[Word]) -> (u128, u128, Option<(u16, u16)>) {
    let (mut starts, mut ends, mut usage) = (0u128, 0u128, None);
    let (mut column, mut at) = (0usize, 0usize);
    for word in words {
        let start = word.start as usize;
        column += text.get(at..start).map_or(0, |gap| gap.chars().count());
        let first = column;
        column += word.raw(text).chars().count();
        at = word.end as usize;
        if first < 128 {
            starts |= 1 << first;
        }
        if column < 128 {
            ends |= 1 << column;
        }
        if usage.is_none() && is_usage_title(word.core(text)) {
            usage = Some((first.min(65535) as u16, column.min(65535) as u16));
        }
    }
    (starts, ends, usage)
}

/// Capitalised titles, with the lowercase words that join them (`Mounted on`,
/// `PID/Program name`): at least three capitalised words and half of all.
fn dense_title_words(text: &str, words: &[Word]) -> bool {
    let mut titles = 0;
    for (index, word) in words.iter().enumerate() {
        let core = word.core(text);
        if is_title_word(core) {
            titles += 1;
        } else if index == 0
            || core.len() > 12
            || !core.bytes().all(|b| b.is_ascii_lowercase())
        {
            return false;
        }
    }
    titles >= 3 && titles * 2 >= words.len()
}

/// The severity of a usage percentage such as `95%`: whole percent only.
fn usage_role(word: &str) -> Option<FieldRole> {
    let digits = word.strip_suffix('%')?;
    let whole = digits.split('.').next()?;
    if whole.is_empty() || whole.len() > 3 || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let value: u32 = whole.parse().ok()?;
    if value >= USAGE_ERROR {
        Some(FieldRole::Error)
    } else if value >= USAGE_WARNING {
        Some(FieldRole::Warning)
    } else {
        None
    }
}

/// Fields of a cell that opens with a state word, for every cell of the row.
fn state_fields(
    text: &str,
    words: &[Word],
    toks: &[Tok],
    spans: &[(u16, u16)],
    out: &mut Vec<Field>,
) {
    for &(first, _) in spans {
        let word = &words[first as usize];
        let Some(role) = state_role(word.core(text)) else {
            continue;
        };
        if toks
            .iter()
            .any(|t| t.start == word.core_start && t.plain() && !t.quoted)
        {
            push_field(out, word.core_start, word.core_end, role);
        }
    }
}

/// A row under dense titles: the fields it adds (state words, a usage
/// percentage by its severity), or `None` when it does not line up.
fn dense_row(
    text: &str,
    words: &[Word],
    toks: &[Tok],
    dense: &Dense,
    out: &mut Vec<Field>,
) -> Option<()> {
    if words.len() < 2 {
        return None;
    }
    let (starts, ends, _) = boundaries(text, words);
    if (starts & dense.starts).count_ones() + (ends & dense.ends).count_ones()
        < DENSE_ALIGNED
    {
        return None;
    }
    let mut spans = [(0u16, 0u16); MAX_CELLS];
    if let Some(count) = cells(text, words, &mut spans) {
        state_fields(text, words, toks, &spans[..count], out);
    }
    if let Some((from, to)) = dense.usage {
        for tok in toks {
            if tok.role != Some(FieldRole::Percent) {
                continue;
            }
            let Some(role) = text
                .get(tok.start as usize..tok.end as usize)
                .and_then(usage_role)
            else {
                continue;
            };
            // Under the title: the percentage's columns meet the title's.
            let before = text
                .get(..tok.start as usize)
                .map_or(0, |t| t.chars().count());
            let width = text
                .get(tok.start as usize..tok.end as usize)
                .map_or(0, |t| t.chars().count());
            if before < usize::from(to) && before + width > usize::from(from) {
                push_field(out, tok.start, tok.end, role);
            }
        }
    }
    // State words and percentages were found in two passes.
    out.sort_by_key(|field| field.start);
    Some(())
}

/// Titles that a following row may line up under by their ends.
fn dense_header(
    text: &str,
    words: &[Word],
    toks: &[Tok],
    out: &mut Vec<Field>,
) -> Option<Dense> {
    if !(4..=MAX_DENSE_WORDS).contains(&words.len())
        || !toks.iter().all(Tok::plain)
        || !dense_title_words(text, words)
    {
        return None;
    }
    let (starts, ends, usage) = boundaries(text, words);
    // One heading per run of words that a gap of two spaces does not split.
    let mut first = 0;
    for index in 0..words.len() {
        let last = index + 1 == words.len();
        if last || is_wide_gap(text, &words[index], &words[index + 1]) {
            push_field(
                out,
                words[first].start,
                words[index].end,
                FieldRole::Heading,
            );
            first = index + 1;
        }
    }
    Some(Dense {
        starts,
        ends,
        usage,
    })
}

/// What a row could be in a table. Fields for the header cells or for state
/// words are appended to `out`; the caller records their range.
pub(super) fn scan(
    text: &str,
    words: &[Word],
    toks: &[Tok],
    out: &mut Vec<Field>,
    dense: &mut Option<Dense>,
) -> Option<Scan> {
    // A row under dense titles lines up with them by its ends.
    if let Some(titles) = *dense {
        if dense_row(text, words, toks, &titles, out).is_some() {
            return Some(Scan {
                class: Class::DenseData,
                cols: 0,
            });
        }
        *dense = None;
        out.clear();
    }
    if words.len() < 2 {
        return None;
    }
    let mut spans = [(0u16, 0u16); MAX_CELLS];
    let cell_count = cells(text, words, &mut spans);
    let spans = &spans[..cell_count.unwrap_or(0)];
    let count = spans.len();
    let header = count >= 3
        && toks.iter().all(Tok::plain)
        && spans.iter().all(|&(first, last)| {
            ((last - first) as usize) < MAX_TITLE_WORDS
                && words[first as usize..=last as usize]
                    .iter()
                    .all(|w| is_title_word(w.core(text)))
        });
    if header {
        for &(first, last) in spans {
            let (start, end) = (words[first as usize].start, words[last as usize].end);
            push_field(out, start, end, FieldRole::Heading);
        }
        return Some(Scan {
            class: Class::Header,
            cols: column_mask(text, words, spans),
        });
    }
    if let Some(titles) = dense_header(text, words, toks, out) {
        *dense = Some(titles);
        return Some(Scan {
            class: Class::DenseHeader,
            cols: 0,
        });
    }
    if count < 2 {
        return None;
    }
    state_fields(text, words, toks, spans, out);
    Some(Scan {
        class: Class::Data,
        cols: column_mask(text, words, spans),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_words_have_outcomes_in_any_case() {
        assert_eq!(state_role("Running"), Some(FieldRole::Success));
        assert_eq!(state_role("running"), Some(FieldRole::Success));
        assert_eq!(state_role("Pending"), Some(FieldRole::Warning));
        assert_eq!(state_role("CrashLoopBackOff"), Some(FieldRole::Error));
        assert_eq!(state_role("Init:Error"), Some(FieldRole::Error));
        assert_eq!(
            state_role("CreateContainerConfigError"),
            Some(FieldRole::Error)
        );
        assert_eq!(state_role("<none>"), Some(FieldRole::Muted));
        assert_eq!(state_role("web"), None);
        assert_eq!(state_role("Errors"), None);
        assert_eq!(state_role(""), None);
    }

    #[test]
    fn title_words_are_capitalised_names() {
        assert!(is_title_word("NAME"));
        assert!(is_title_word("Reason"));
        assert!(is_title_word("%CPU"));
        assert!(!is_title_word("name"));
        assert!(!is_title_word("123"));
        assert!(!is_title_word("3d"));
    }
}
