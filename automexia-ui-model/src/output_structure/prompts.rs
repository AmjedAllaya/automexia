//! Interactive prompts that are not credentials: requests (`Enter a value:`),
//! key presses (`Press any key to continue`), confirmation questions (`Do you
//! want to continue?`), `? question (hint)` lines, checkboxes and selection
//! menus.
//!
//! Like every rule in this engine these read the *shape* of one printed row,
//! never a command name. They only claim a row when its wording is a request:
//! a short, capitalised phrase that opens with a request verb and ends in a
//! colon or a question mark. A row that merely contains such words (a log line,
//! a sentence of documentation) stays plain, because a missed prompt costs a
//! little color and a wrong one costs a misleading line.
//!
//! A prompt's answer is never read. A row's fields end where the program's
//! wording ends, so text a user types after it is left alone.

use super::{lexer::Word, lines::push_field, Field, FieldRole};

/// Longer rows are prose, not prompts.
const MAX_PROMPT_WORDS: usize = 18;
/// A hint group (`(default: 8080)`) longer than this is prose.
const MAX_GROUP_WORDS: usize = 8;

const REQUEST_VERBS: [&str; 11] = [
    "Enter", "Select", "Choose", "Type", "Input", "Provide", "Specify", "Pick", "Paste",
    "Confirm", "Answer",
];

/// Verbs that open a question about whether to go on: `Continue anyway?`.
const QUESTION_VERBS: [&str; 20] = [
    "Continue",
    "Proceed",
    "Overwrite",
    "Replace",
    "Retry",
    "Abort",
    "Delete",
    "Remove",
    "Skip",
    "Quit",
    "Exit",
    "Install",
    "Upgrade",
    "Update",
    "Apply",
    "Discard",
    "Save",
    "Accept",
    "Confirm",
    "Trust",
];

/// `Do you` + one of these is a question to the user, not a sentence about
/// something else.
const DO_YOU: [&str; 10] = [
    "want", "wish", "accept", "agree", "really", "trust", "approve", "confirm", "allow",
    "like",
];
const WOULD_YOU: [&str; 4] = ["like", "want", "prefer", "care"];
const ARE_YOU: [&str; 4] = ["sure", "certain", "ready", "happy"];
const IS_THIS: [&str; 5] = ["ok", "okay", "correct", "right", "fine"];

/// Words that name a key on a keyboard.
const KEY_WORDS: [&str; 36] = [
    "key",
    "keys",
    "enter",
    "return",
    "esc",
    "escape",
    "space",
    "spacebar",
    "tab",
    "backspace",
    "delete",
    "del",
    "ctrl",
    "control",
    "alt",
    "shift",
    "cmd",
    "command",
    "meta",
    "option",
    "fn",
    "up",
    "down",
    "left",
    "right",
    "pgup",
    "pgdn",
    "home",
    "end",
    "f1",
    "f2",
    "f3",
    "f4",
    "f5",
    "f10",
    "f12",
];

/// Glyphs that mark the highlighted entry of a menu.
const SELECT_GLYPHS: [&str; 6] = [
    "\u{276f}", "\u{25b8}", "\u{25b6}", "\u{279c}", "\u{27a4}", "\u{00bb}",
];

pub(super) fn trim_prompt_tail(raw: &str) -> &str {
    raw.trim_end_matches(['?', ':', '.'])
}

/// `[Y/n]`, `(y/N)`, `[yes/no/all]`, `[y,n,q,a,d,e,?]`, `(yes/no/[fingerprint])`:
/// a bracketed group of short answers that offers both a yes and a no.
pub(super) fn is_choice_group(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() < 5 || bytes.len() > 30 || !raw.is_ascii() {
        return false;
    }
    let close = match bytes[0] {
        b'[' => b']',
        b'(' => b')',
        _ => return false,
    };
    if bytes[bytes.len() - 1] != close {
        return false;
    }
    let inner = &raw[1..raw.len() - 1];
    // OpenSSH writes its host-key question as `(yes/no/[fingerprint])`.
    let inner = inner.strip_suffix("/[fingerprint]").unwrap_or(inner);
    // A list of keys may include `/` itself (`[y,n,q,/,?]`); otherwise `/`
    // separates words.
    let separator = if inner.contains(',') { ',' } else { '/' };
    let (mut yes, mut no, mut parts) = (false, false, 0);
    for part in inner.split(separator) {
        parts += 1;
        let key = part.len() == 1 && matches!(part, "?" | "/");
        if part.is_empty()
            || part.len() > 10
            || !(key || part.bytes().all(|b| b.is_ascii_alphabetic()))
        {
            return false;
        }
        yes |= part.eq_ignore_ascii_case("y") || part.eq_ignore_ascii_case("yes");
        no |= part.eq_ignore_ascii_case("n") || part.eq_ignore_ascii_case("no");
    }
    parts >= 2 && yes && no
}

/// `[1-4]`, `(1-5)`, `[0,1,2]`: a numeric range of answers.
fn is_range_group(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() < 3 || bytes.len() > 16 || !raw.is_ascii() {
        return false;
    }
    let closes = matches!(
        (bytes[0], bytes[bytes.len() - 1]),
        (b'[', b']') | (b'(', b')')
    );
    let inner = &raw[1..raw.len() - 1];
    closes
        && inner.bytes().any(|b| b.is_ascii_digit())
        && inner
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'-' | b',' | b'.' | b'/' | b' '))
}

fn starts_upper(raw: &str) -> bool {
    raw.as_bytes().first().is_some_and(u8::is_ascii_uppercase)
}

fn is_word_in(raw: &str, list: &[&str]) -> bool {
    list.iter().any(|word| raw.eq_ignore_ascii_case(word))
}

fn bare(raw: &str) -> &str {
    raw.trim_matches(|c: char| !c.is_alphanumeric() && c != '^' && c != '+' && c != '-')
}

fn word_after<'a>(text: &'a str, words: &[Word], index: usize) -> &'a str {
    words.get(index).map_or("", |word| bare(word.raw(text)))
}

/// A colon that ends a word outside any bracket group.
fn has_mid_colon(text: &str, words: &[Word]) -> bool {
    let mut depth = 0i32;
    for (index, word) in words.iter().enumerate() {
        let raw = word.raw(text);
        for ch in raw.chars() {
            match ch {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ => {}
            }
        }
        if depth <= 0 && index + 1 < words.len() && raw.ends_with(':') {
            return true;
        }
    }
    false
}

/// Style each bracket group of a prompt: answers in the prompt role, a hint
/// (`(default: 8080)`, `(Use arrow keys)`) muted. Returns nothing for groups
/// that do not close within a few words.
fn push_groups(text: &str, words: &[Word], from: usize, out: &mut Vec<Field>) {
    let mut index = from;
    while index < words.len() {
        let raw = words[index].raw(text);
        let open = raw.as_bytes().first().copied();
        let close = match open {
            Some(b'(') => b')',
            Some(b'[') => b']',
            _ => {
                index += 1;
                continue;
            }
        };
        let limit = words.len().min(index + MAX_GROUP_WORDS);
        let mut end_word = None;
        for (at, word) in words.iter().enumerate().take(limit).skip(index) {
            if trim_prompt_tail(word.raw(text))
                .trim_end_matches(',')
                .as_bytes()
                .last()
                == Some(&close)
            {
                end_word = Some(at);
                break;
            }
        }
        let Some(end_word) = end_word else {
            index += 1;
            continue;
        };
        let last = words[end_word].raw(text);
        let tail = last.len() - trim_prompt_tail(last).trim_end_matches(',').len();
        let (start, end) = (words[index].start, words[end_word].end - tail as u32);
        let group = text.get(start as usize..end as usize).unwrap_or("");
        let role =
            if end_word == index && (is_choice_group(group) || is_range_group(group)) {
                FieldRole::Prompt
            } else {
                FieldRole::Muted
            };
        push_field(out, start, end, role);
        index = end_word + 1;
    }
}

/// Every rule of this module that claims a whole row.
pub(super) fn prompt_row(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    out.clear();
    if words.is_empty() || words.len() > MAX_PROMPT_WORDS {
        return false;
    }
    // Every rule needs one of these, so most rows end here after two byte
    // compares: a row that asks something ends in `?` or `:`, and the other
    // two shapes open with a fixed word.
    let first = words[0].raw(text);
    let asks = matches!(
        words[words.len() - 1].raw(text).as_bytes().last(),
        Some(b'?' | b':')
    );
    if !(asks || first == "Press" || first == "Hit" || first == "?") {
        return false;
    }
    let claimed = press_key(text, words, out)
        || inquirer(text, words, out)
        || question(text, words, out)
        || request(text, words, out);
    if !claimed {
        out.clear();
    }
    claimed
}

/// `Enter a value (default: 8080):`, `Select an option [1-4]:`, `Type 'yes' to
/// confirm:`, `Please enter a name:`.
fn request(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    let first = words[0].raw(text);
    let (verb_end, next, verb) = if first == "Please" {
        let Some(second) = words.get(1) else {
            return false;
        };
        let raw = second.raw(text);
        if !is_word_in(raw, &REQUEST_VERBS) {
            return false;
        }
        (second.end, 2, raw)
    } else if REQUEST_VERBS.contains(&first) {
        (words[0].end, 1, first)
    } else {
        return false;
    };
    let last = words[words.len() - 1].raw(text);
    if words.len() < next + 1 || !(last.ends_with(':') || last.ends_with('?')) {
        return false;
    }
    if has_mid_colon(text, words) {
        return false;
    }
    push_field(out, words[0].start, verb_end, FieldRole::Phase);
    // `Type 'yes' to confirm:` names the answer to type.
    let mut from = next;
    if is_word_in(verb, &["type", "enter", "answer"]) {
        if let Some(word) = words.get(next).filter(|word| word.quoted) {
            let inner = word.raw(text).trim_matches(['\'', '"', '`']);
            if (1..=16).contains(&inner.len())
                && inner
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            {
                push_field(out, word.start, word.end, FieldRole::Prompt);
                from = next + 1;
            }
        }
    }
    push_groups(text, words, from, out);
    true
}

/// `Press any key to continue...`, `Press Enter to continue or Ctrl-C to abort.`
fn press_key(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    if !matches!(words[0].raw(text), "Press" | "Hit") || words.len() < 3 {
        return false;
    }
    let mut keys = [(0u32, 0u32); 3];
    let mut count = 0;
    let mut index = 1;
    while count < keys.len() {
        let run_start = index;
        while index < words.len() && index - run_start < 4 {
            let raw = words[index].raw(text);
            let ok = if index == run_start {
                is_key_word(raw) || matches!(bare(raw), "any" | "the" | "a")
            } else {
                is_key_word(raw)
                    || (matches!(bare(raw), "or" | "and" | "+")
                        && words
                            .get(index + 1)
                            .is_some_and(|next| is_key_word(next.raw(text))))
            };
            if !ok {
                break;
            }
            index += 1;
        }
        let dangling = index > run_start
            && matches!(bare(words[index - 1].raw(text)), "any" | "the" | "a");
        let followed =
            index < words.len() && matches!(bare(words[index].raw(text)), "to" | "for");
        if index == run_start || dangling || !followed {
            break;
        }
        keys[count] = (words[run_start].start, words[index - 1].end);
        count += 1;
        // Skip the action, then look for `or <key> to <action>`.
        let mut next = index + 1;
        while next < words.len() && !matches!(bare(words[next].raw(text)), "or" | "and") {
            next += 1;
        }
        if next >= words.len() {
            break;
        }
        index = next + 1;
    }
    if count == 0 {
        return false;
    }
    push_field(out, words[0].start, words[0].end, FieldRole::Phase);
    for &(start, end) in &keys[..count] {
        push_field(out, start, end, FieldRole::Prompt);
    }
    true
}

fn is_key_word(raw: &str) -> bool {
    let word = bare(raw);
    if word.is_empty() {
        return false;
    }
    if word.len() == 1 && word.as_bytes()[0].is_ascii_alphabetic() {
        return true;
    }
    if let Some(rest) = word.strip_prefix('^') {
        return rest.len() == 1 && rest.as_bytes()[0].is_ascii_alphabetic();
    }
    if is_word_in(word, &KEY_WORDS) {
        return true;
    }
    // `Ctrl-C`, `Ctrl+Alt+Del`.
    word.contains(['-', '+'])
        && word.split(['-', '+']).all(|part| {
            !part.is_empty() && (part.len() == 1 || is_word_in(part, &KEY_WORDS))
        })
}

/// `? What is your project name? (my-app)`: the `?` marker of an interactive
/// question list, its question, and a trailing hint.
fn inquirer(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    if words.len() < 3 || words[0].raw(text) != "?" {
        return false;
    }
    let ends = |raw: &str| raw.ends_with('?') || raw.ends_with(':');
    let limit = words.len().min(15);
    let Some(last) = (2..limit).find(|&at| ends(words[at].raw(text))) else {
        return false;
    };
    if !words[1]
        .raw(text)
        .chars()
        .next()
        .is_some_and(char::is_alphabetic)
    {
        return false;
    }
    push_field(out, words[0].start, words[0].end, FieldRole::Prompt);
    push_field(out, words[1].start, words[last].end, FieldRole::Phase);
    if let Some(hint) = words.get(last + 1) {
        let tail = words[words.len() - 1].raw(text);
        if hint.raw(text).starts_with('(') && tail.ends_with(')') {
            push_field(
                out,
                hint.start,
                words[words.len() - 1].end,
                FieldRole::Muted,
            );
        }
    }
    true
}

/// `Continue?`, `Do you want to continue?`, `Are you sure?`: a question that
/// asks whether to go on.
fn question(text: &str, words: &[Word], out: &mut Vec<Field>) -> bool {
    let last = words[words.len() - 1].raw(text);
    if !last.ends_with('?') || last.contains(['[', '(']) || has_mid_colon(text, words) {
        return false;
    }
    let first = bare(words[0].raw(text));
    let second = word_after(text, words, 1);
    let third = word_after(text, words, 2);
    let confirms = if words.len() == 1 {
        starts_upper(first) && is_word_in(first, &QUESTION_VERBS)
    } else if first.eq_ignore_ascii_case("do") && second.eq_ignore_ascii_case("you") {
        is_word_in(third, &DO_YOU)
    } else if first.eq_ignore_ascii_case("would") && second.eq_ignore_ascii_case("you") {
        is_word_in(third, &WOULD_YOU)
    } else if first.eq_ignore_ascii_case("are") && second.eq_ignore_ascii_case("you") {
        is_word_in(third, &ARE_YOU)
    } else if first.eq_ignore_ascii_case("is") && second.eq_ignore_ascii_case("this") {
        is_word_in(third, &IS_THIS)
    } else if is_word_in(first, &["should", "shall"]) {
        second.eq_ignore_ascii_case("i") || second.eq_ignore_ascii_case("we")
    } else if matches!(first, "OK" | "Ok" | "Okay") {
        second.eq_ignore_ascii_case("to")
    } else {
        // `Continue anyway?`, `Overwrite file.txt?`: a short question that
        // opens with the action being asked about.
        starts_upper(first) && is_word_in(first, &QUESTION_VERBS) && words.len() <= 8
    };
    if !confirms {
        return false;
    }
    push_field(
        out,
        words[0].start,
        words[words.len() - 1].end,
        FieldRole::Phase,
    );
    true
}

/// Whether a checkbox or radio marker is ticked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    On,
    Off,
}

/// A checkbox or radio marker starting at word `at`: `[x]`, `[ ]`, `(*)`,
/// `( )`, `◉`, `◯`. Returns its state and the index of its last word. A marker
/// needs a label after it.
pub(super) fn checkbox(text: &str, words: &[Word], at: usize) -> Option<(Mark, usize)> {
    let word = words.get(at)?;
    let raw = word.raw(text);
    // Every marker opens with a bracket or is a symbol, never a letter.
    let lead = *raw.as_bytes().first()?;
    if !(matches!(lead, b'[' | b'(') || lead >= 0x80) {
        return None;
    }
    let found = match raw {
        "[x]" | "[X]" | "[*]" | "[\u{2713}]" | "[\u{2714}]" | "(*)" | "(x)" | "(X)"
        | "(\u{2022})" | "(\u{25cf})" | "\u{25c9}" | "\u{25fc}" | "\u{2611}" => {
            Some((Mark::On, at))
        }
        "\u{25ef}" | "\u{25cb}" | "\u{2610}" | "\u{25fb}" | "\u{25a1}" => {
            Some((Mark::Off, at))
        }
        "[" | "(" => {
            let close = words.get(at + 1)?;
            let adjacent = text
                .get(word.end as usize..close.start as usize)
                .is_some_and(|gap| gap.chars().all(|c| c == ' '));
            let closes = close.raw(text) == if raw == "[" { "]" } else { ")" };
            (adjacent && closes && close.start - word.end <= 1)
                .then_some((Mark::Off, at + 1))
        }
        _ => None,
    }?;
    (words.len() > found.1 + 1).then_some(found)
}

/// How many neighbouring options a highlighted-entry marker needs before a
/// row is read as a menu.
pub(super) fn selection_marker(raw: &str) -> Option<usize> {
    let lead = *raw.as_bytes().first()?;
    if lead != b'>' && lead < 0x80 {
        None
    } else if SELECT_GLYPHS.contains(&raw) {
        Some(1)
    } else if matches!(raw, ">" | "\u{203a}") {
        // These also quote text and prefix shell prompts, so ask for more.
        Some(2)
    } else {
        None
    }
}
