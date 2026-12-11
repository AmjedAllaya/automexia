//! Data printed as text: JSON, YAML, TOML and INI.
//!
//! A quoted key before a colon is a label (`"name": "widget"`), the literals
//! `true`, `false` and `null` after a key or inside a list are values with
//! their own look, and `key = value` is a pair. The rules read only the shape
//! of the words, never the file type.

use super::{lexer::Word, lines::Tok, FieldRole};

/// Longest quoted key that is still a key.
const MAX_KEY_BYTES: usize = 64;

/// `"name": value` and `{'name': value}`: a quoted word at the start of the
/// row or right after `{`, `[` or a comma, with the colon behind it and a value
/// after that. `cat: '/etc/x': Permission denied` and `Username for 'host':`
/// are sentences, not keys.
pub(super) fn is_key(text: &str, words: &[Word], index: usize, inner: &str) -> bool {
    let word = &words[index];
    if !word.quoted
        || inner.is_empty()
        || inner.len() > MAX_KEY_BYTES
        || text.as_bytes().get(word.end as usize) != Some(&b':')
        || text
            .get(word.end as usize + 1..)
            .is_none_or(|rest| rest.trim().is_empty())
    {
        return false;
    }
    index
        .checked_sub(1)
        .and_then(|previous| words.get(previous))
        .is_none_or(|previous| previous.raw(text).ends_with([',', '{', '[']))
}

fn literal_role(core: &str) -> Option<FieldRole> {
    match core {
        "true" | "false" => Some(FieldRole::Info),
        "null" => Some(FieldRole::Muted),
        _ => None,
    }
}

/// `true`, `false` and `null` as a value: after a key (`enabled: true`,
/// `"ok": true`, `flag = false`), opening or closing a list or object
/// (`[true`, `false]`), or continuing a list of literals. Elsewhere they are
/// ordinary words.
pub(super) fn literal(
    text: &str,
    word: &Word,
    core: &str,
    toks: &[Tok],
) -> Option<FieldRole> {
    let role = literal_role(core)?;
    let raw = word.raw(text);
    let wrapped = raw.starts_with(['[', '{']) || raw.ends_with([']', '}']);
    let after_key = toks.last().is_some_and(|prev| {
        let prev_text = text
            .get(prev.start as usize..prev.end as usize)
            .unwrap_or("");
        prev.colon
            || prev.role == Some(FieldRole::Label)
            || matches!(prev_text, ":" | "=")
            || prev_text.ends_with('=')
            || (prev.role == Some(FieldRole::Info) || prev.role == Some(FieldRole::Muted))
                && literal_role(prev_text).is_some()
    });
    (wrapped || after_key).then_some(role)
}

/// `host = "0.0.0.0"`, `retries = 3`: a key, a lone `=`, then a value. Returns
/// whether the row was read as one.
pub(super) fn assignment(text: &str, words: &[Word], toks: &mut [Tok]) -> bool {
    if words.len() < 3 || words[1].raw(text) != "=" {
        return false;
    }
    let key = words[0].raw(text);
    let bytes = key.as_bytes();
    if bytes.is_empty()
        || bytes.len() > 40
        || !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        || !bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'-'))
    {
        return false;
    }
    let find = |toks: &[Tok], start: u32| toks.iter().position(|t| t.start == start);
    let (Some(a), Some(b)) = (
        find(toks, words[0].core_start),
        find(toks, words[1].core_start),
    ) else {
        return false;
    };
    // Only a bare key: an already-styled word (a path, a number) is not one.
    if !toks[a].plain() || !toks[b].plain() {
        return false;
    }
    toks[a].role = Some(FieldRole::Label);
    toks[b].role = Some(FieldRole::Muted);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_true_false_and_null_are_literals() {
        assert_eq!(literal_role("true"), Some(FieldRole::Info));
        assert_eq!(literal_role("false"), Some(FieldRole::Info));
        assert_eq!(literal_role("null"), Some(FieldRole::Muted));
        assert_eq!(literal_role("True"), None);
        assert_eq!(literal_role("None"), None);
        assert_eq!(literal_role("nullable"), None);
    }
}
