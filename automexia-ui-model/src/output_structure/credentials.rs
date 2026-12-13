//! Credential prompts: `[sudo] password for alice:`, `Enter passphrase for key
//! '…':`, `Verification code:`, `Username for 'https://…':`.
//!
//! The rule reads only the *label a program printed*, the words up to and
//! including the colon that asks for an answer. Everything after that colon is
//! where the user's answer appears whenever a program echoes it (a username, a
//! mistyped password, a pasted token), so it is never lexed, styled, counted or
//! reported: no field ever starts at or after the label's end. Programs that
//! hide the answer print nothing there at all, and the rule does not depend on
//! which of the two happens.
//!
//! Nothing here knows a command. The label is recognised by a credential word
//! (`password`, `passphrase`, `PIN`, `token`, a verification code, `username`)
//! in a short, prompt-shaped phrase, and refused when the phrase reads as a
//! report (`password changed:`, `password policy:`, `using password:`).

use super::{
    lexer::Word,
    lines::{build_toks, merge, Tok},
    CredentialKind, CredentialPrompt, FieldRole,
};

/// A prompt label is a short phrase; anything longer is prose.
const MAX_LABEL_WORDS: usize = 16;

/// Words that turn a phrase into a report or an error rather than a request.
const REPORT_WORDS: [&str; 44] = [
    "failed",
    "failure",
    "incorrect",
    "invalid",
    "wrong",
    "denied",
    "error",
    "errors",
    "expired",
    "changed",
    "updated",
    "mismatch",
    "match",
    "matches",
    "not",
    "cannot",
    "unable",
    "required",
    "must",
    "should",
    "using",
    "from",
    "set",
    "unset",
    "reset",
    "policy",
    "hash",
    "hashed",
    "file",
    "files",
    "store",
    "manager",
    "length",
    "strength",
    "rules",
    "authenticated",
    "accepted",
    "rejected",
    "valid",
    "success",
    "successful",
    "saved",
    "stored",
    "generated",
];

/// Words that qualify a code (`verification code`, `MFA code`).
const CODE_QUALIFIERS: [&str; 13] = [
    "verification",
    "authentication",
    "security",
    "confirmation",
    "authenticator",
    "mfa",
    "otp",
    "2fa",
    "totp",
    "sms",
    "backup",
    "recovery",
    "one-time",
];

/// Words that open a request (`Enter password`, `New password`).
const REQUEST_OPENERS: [&str; 15] = [
    "enter", "please", "new", "retype", "re-enter", "reenter", "confirm", "current",
    "your", "input", "type", "provide", "supply", "verify", "repeat",
];

#[derive(Clone, Copy)]
struct Keyword {
    first: usize,
    last: usize,
    kind: CredentialKind,
}

fn is(word: &str, wanted: &str) -> bool {
    word.eq_ignore_ascii_case(wanted)
}

fn any_is(word: &str, list: &[&str]) -> bool {
    list.iter().any(|wanted| is(word, wanted))
}

/// The credential word of a label, scanning left to right.
fn keyword(text: &str, label: &[Word]) -> Option<Keyword> {
    for (index, word) in label.iter().enumerate() {
        if word.quoted {
            continue;
        }
        let core = word.core(text);
        let next = label
            .get(index + 1)
            .filter(|next| !next.quoted)
            .map(|next| next.core(text));
        let found = |last, kind| Keyword {
            first: index,
            last,
            kind,
        };
        if is(core, "pass") && next.is_some_and(|next| is(next, "phrase")) {
            return Some(found(index + 1, CredentialKind::Secret));
        }
        if any_is(core, &CODE_QUALIFIERS) {
            if let Some(next) = next {
                if any_is(next, &["code", "token", "password", "passcode", "pin"]) {
                    return Some(found(index + 1, CredentialKind::Code));
                }
            }
            if any_is(core, &["mfa", "otp", "2fa", "totp"]) {
                return Some(found(index, CredentialKind::Code));
            }
            continue;
        }
        if any_is(core, &["password", "passphrase", "passcode"]) {
            return Some(found(index, CredentialKind::Secret));
        }
        if is(core, "api") && next.is_some_and(|next| is(next, "key")) {
            return Some(found(index + 1, CredentialKind::Secret));
        }
        // `passwd` is also the name of the command that prints `passwd: …`.
        if any_is(core, &["passwd", "pin", "token", "secret"]) {
            return Some(found(index, CredentialKind::Secret));
        }
        if is(core, "user") && next.is_some_and(|next| is(next, "name")) {
            return Some(found(index + 1, CredentialKind::Identity));
        }
        if any_is(core, &["username", "login", "userid"]) {
            return Some(found(index, CredentialKind::Identity));
        }
    }
    None
}

/// A phrase that reports or refuses rather than asks.
fn reads_as_report(text: &str, label: &[Word]) -> bool {
    label.iter().any(|word| {
        let raw = word.raw(text);
        let core = word.core(text);
        // Flags, placeholders and variables are help text, not a prompt.
        raw.starts_with(['-', '<', '$', '%', '{'])
            || core.contains('=')
            || (!word.quoted && any_is(core, &REPORT_WORDS))
    })
}

/// The phrase is worded as a request: `Enter …`, `… for alice`, `alice's …`,
/// `[sudo] …`, `(current) …`.
fn worded_as_request(text: &str, label: &[Word]) -> bool {
    let Some(first) = label.first() else {
        return false;
    };
    first.raw(text).starts_with(['[', '('])
        || any_is(first.core(text), &REQUEST_OPENERS)
        || label.iter().any(|word| {
            !word.quoted
                && (is(word.core(text), "for") || word.core(text).ends_with("'s"))
        })
}

/// `[sudo]`, `[sudo: authenticate]`, `(current)`: the bracketed tag a program
/// puts in front of its request. Returns its byte range and the index of the
/// word that closes it.
fn leading_tag(text: &str, words: &[Word]) -> Option<(u32, u32, usize)> {
    let first = words.first()?;
    if !first.raw(text).starts_with(['[', '(']) {
        return None;
    }
    for (index, word) in words.iter().enumerate().take(4) {
        let raw = word.raw(text).trim_end_matches(':');
        if raw.ends_with([']', ')']) {
            return Some((first.start, word.start + raw.len() as u32, index));
        }
    }
    None
}

pub(super) struct Matched {
    pub prompt: CredentialPrompt,
}

/// Recognise a credential prompt among the words of a row and leave its label
/// fields in `toks`. `toks` holds nothing past the label's colon.
pub(super) fn credential_prompt(
    text: &str,
    words: &[Word],
    toks: &mut Vec<Tok>,
) -> Option<Matched> {
    let limit = words.len().min(MAX_LABEL_WORDS);
    let tag = leading_tag(text, &words[..limit]);
    // The label ends at the first colon that closes a word after the program's
    // own tag. A later colon is part of an answer or of prose, never the label.
    let after_tag = tag.map_or(0, |(_, _, last)| last + 1);
    let end = words[after_tag..limit]
        .iter()
        .position(|word| word.colon)
        .map(|offset| after_tag + offset)?;
    let label = &words[..=end];
    let key = keyword(text, label)?;
    if reads_as_report(text, label) {
        return None;
    }
    let tail_empty = end + 1 == words.len();
    let request = worded_as_request(text, label);
    // The label is accepted when a prompt is waiting (nothing after it),
    // when it is worded as a request, or when it is a capitalised
    // `Password:` / `Token for …:` whose answer a program echoed. A
    // lowercase `password: …` is a tool's message, not a prompt.
    let capitalised = label[0]
        .core(text)
        .chars()
        .next()
        .is_some_and(char::is_uppercase);
    let tidy = label.get(key.last + 1).is_none_or(|word| {
        word.raw(text).starts_with('(')
            || any_is(word.core(text), &["for", "again", "to"])
    });
    if !(tail_empty || request || (capitalised && tidy)) {
        return None;
    }

    build_toks(text, label, toks);
    let role = match key.kind {
        CredentialKind::Identity => FieldRole::Identity,
        CredentialKind::Secret | CredentialKind::Code => FieldRole::Credential,
    };
    let key_start = label[key.first].core_start;
    let key_end = label[key.last].core_end;
    let first = toks.iter().position(|tok| tok.start >= key_start)?;
    let last = toks.iter().rposition(|tok| tok.end <= key_end)?;
    if first > last {
        return None;
    }
    merge(toks, first, last, role, key_end);

    // `alice@host's password:` names the account it asks for.
    if key.first > 0 {
        let owner = label[key.first - 1];
        if !owner.quoted && owner.core(text).ends_with("'s") {
            if let Some(tok) = toks.iter_mut().find(|tok| tok.start == owner.core_start) {
                tok.end = owner.core_end.saturating_sub(2).max(tok.start);
                tok.role = (tok.end > tok.start).then_some(FieldRole::Subject);
            }
        }
    }
    // `password for alice:` names the account it asks for.
    let after = key.last + 1;
    if label
        .get(after)
        .is_some_and(|word| !word.quoted && is(word.core(text), "for"))
    {
        let mut who = after + 1;
        if label.get(who).is_some_and(|word| {
            !word.quoted && any_is(word.core(text), &["user", "account", "host", "key"])
        }) {
            who += 1;
        }
        if let Some(word) = label.get(who) {
            if let Some(tok) = toks
                .iter_mut()
                .find(|tok| tok.start == word.core_start && tok.end == word.core_end)
            {
                if tok.role.is_none() && !tok.quoted {
                    tok.role = Some(FieldRole::Subject);
                }
            }
        }
    }
    // `[sudo]`, `(current)`: the program's own tag, quietly.
    if let Some((start, tag_end, _)) = tag {
        let inside = |tok: &Tok| tok.start >= start && tok.end <= tag_end;
        if let (Some(first), Some(last)) =
            (toks.iter().position(inside), toks.iter().rposition(inside))
        {
            merge(toks, first, last, FieldRole::Muted, tag_end);
            toks[first].start = start;
        } else {
            toks.push(Tok {
                start,
                end: tag_end,
                role: Some(FieldRole::Muted),
                colon: false,
                comma: false,
                quoted: false,
            });
            toks.sort_by_key(|tok| tok.start);
        }
    }
    // The answer follows the label. Make that a hard guarantee.
    let label_end = label[end].end;
    toks.retain(|tok| tok.end <= label_end);

    Some(Matched {
        prompt: CredentialPrompt {
            kind: key.kind,
            icon: tail_empty || request,
        },
    })
}
