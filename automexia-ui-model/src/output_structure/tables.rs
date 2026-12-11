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

/// What a row could be in a table. Fields for the header cells or for state
/// words are appended to `out`; the caller records their range.
pub(super) fn scan(
    text: &str,
    words: &[Word],
    toks: &[Tok],
    out: &mut Vec<Field>,
) -> Option<Scan> {
    if words.len() < 2 {
        return None;
    }
    let mut spans = [(0u16, 0u16); MAX_CELLS];
    let count = cells(text, words, &mut spans)?;
    let spans = &spans[..count];
    let cols = column_mask(text, words, spans);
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
            cols,
        });
    }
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
    Some(Scan {
        class: Class::Data,
        cols,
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
