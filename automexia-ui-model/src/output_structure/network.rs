//! HTTP and network output: status lines, request lines, access-log statuses,
//! ping statistics and packet loss.
//!
//! The shapes are the ones every HTTP client, server log and ping prints, read
//! from the words alone. A status code is colored by its class: informational
//! and redirect blue, success green, client error amber, server error red.

use super::{
    lexer::Word,
    lines::{merge, Tok},
    FieldRole,
};

/// `HTTP/1.1`, `HTTP/2`, `HTTP/2.0`, `HTTP/3`: the protocol version of a
/// request or status line. Not a path, whatever its slash suggests.
pub(super) fn http_version(core: &str) -> bool {
    let Some(rest) = core.strip_prefix("HTTP/") else {
        return false;
    };
    let bytes = rest.as_bytes();
    match bytes {
        [d] => d.is_ascii_digit(),
        [d, b'.', e] => d.is_ascii_digit() && e.is_ascii_digit(),
        _ => false,
    }
}

/// What a three-digit status code says: `1xx` and `3xx` inform, `2xx` is good,
/// `4xx` is the caller's mistake, `5xx` is the server's.
fn status_role(code: &str) -> Option<FieldRole> {
    let bytes = code.as_bytes();
    if bytes.len() != 3 || !bytes.iter().all(u8::is_ascii_digit) {
        return None;
    }
    match bytes[0] {
        b'1' | b'3' => Some(FieldRole::Info),
        b'2' => Some(FieldRole::Success),
        b'4' => Some(FieldRole::Warning),
        b'5' => Some(FieldRole::Error),
        _ => None,
    }
}

fn is_method(word: &str) -> bool {
    matches!(
        word,
        "GET"
            | "POST"
            | "PUT"
            | "PATCH"
            | "DELETE"
            | "HEAD"
            | "OPTIONS"
            | "CONNECT"
            | "TRACE"
    )
}

fn tok_at(toks: &[Tok], start: u32) -> Option<usize> {
    toks.iter().position(|t| t.start == start)
}

/// Set the role of the token that is exactly this word.
fn paint(toks: &mut [Tok], word: &Word, role: FieldRole) {
    if let Some(at) = tok_at(toks, word.core_start) {
        toks[at].role = Some(role);
    }
}

/// `HTTP/1.1 404 Not Found`, `< HTTP/2 200`: the code and its reason take the
/// color of the code's class.
fn status_line(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    let k = usize::from(matches!(words[0].raw(text), "<" | ">"));
    let (Some(version), Some(code)) = (words.get(k), words.get(k + 1)) else {
        return;
    };
    if !http_version(version.core(text)) {
        return;
    }
    let Some(role) = status_role(code.core(text)) else {
        return;
    };
    let last = words.len().min(k + 2 + 6) - 1;
    let (Some(first), Some(end)) = (
        tok_at(toks, code.core_start),
        tok_at(toks, words[last].core_start),
    ) else {
        return;
    };
    // The reason is plain words; anything with its own styling ends it.
    let mut end = end;
    while end > first && !toks[first + 1..=end].iter().all(Tok::plain) {
        end -= 1;
    }
    let end_at = toks[end].end;
    merge(toks, first, end, role, end_at);
}

/// `GET /index.html HTTP/1.1`, `> POST /api HTTP/2`: the method is the verb.
/// (The `>` of a verbose client has no token of its own.)
fn request_line(text: &str, words: &[Word], toks: &mut [Tok]) {
    let k = usize::from(matches!(words[0].raw(text), "<" | ">"));
    let (Some(method), Some(version)) = (words.get(k), words.get(k + 2)) else {
        return;
    };
    if words.len() != k + 3 || !is_method(method.core(text)) {
        return;
    }
    if !http_version(version.core(text)) {
        return;
    }
    paint(toks, method, FieldRole::Phase);
}

/// An access-log row: `"GET /x HTTP/1.1" 200 1234`. The status after the
/// quoted request takes its class's color.
fn access_log(text: &str, words: &[Word], toks: &mut [Tok]) {
    for pair in words.windows(2) {
        let [request, status] = pair else {
            continue;
        };
        if !request.quoted {
            continue;
        }
        let inner = request
            .core(text)
            .get(1..request.core(text).len().saturating_sub(1))
            .unwrap_or("");
        let mut parts = inner.split(' ');
        let (Some(method), Some(_target), Some(version), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        if !is_method(method) || !http_version(version) {
            continue;
        }
        if let Some(role) = status_role(status.core(text)) {
            paint(toks, status, role);
        }
        return;
    }
}

/// `rtt min/avg/max/mdev = 12.1/12.4/12.8/0.3 ms`: the names are quiet and the
/// numbers are one duration, not paths.
fn ping_statistics(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    if !matches!(words[0].raw(text), "rtt" | "round-trip") {
        return;
    }
    let Some(equals) = words.iter().position(|w| w.raw(text) == "=") else {
        return;
    };
    let (Some(names), Some(values)) =
        (words.get(equals.wrapping_sub(1)), words.get(equals + 1))
    else {
        return;
    };
    let numeric = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'/'))
    };
    if !names.core(text).starts_with("min/avg/max") || !numeric(values.core(text)) {
        return;
    }
    paint(toks, names, FieldRole::Muted);
    let unit = words.get(equals + 2).filter(|w| w.core(text) == "ms");
    let Some(first) = tok_at(toks, values.core_start) else {
        return;
    };
    match unit.and_then(|w| tok_at(toks, w.core_start)) {
        Some(last) if last > first => {
            let end = toks[last].end;
            merge(toks, first, last, FieldRole::Duration, end);
        }
        _ => toks[first].role = Some(FieldRole::Duration),
    }
}

/// `0% packet loss`: nothing lost is good, everything lost is bad.
fn packet_loss(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    for i in 1..words.len().saturating_sub(1) {
        if words[i].core(text) != "packet" || words[i + 1].core(text) != "loss" {
            continue;
        }
        let percent = words[i - 1].core(text);
        let Some(number) = percent.strip_suffix('%') else {
            return;
        };
        if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
            return;
        }
        let role = if number.bytes().all(|b| matches!(b, b'0' | b'.')) {
            FieldRole::Success
        } else if number.parse::<f32>().is_ok_and(|n| n >= 100.0) {
            FieldRole::Error
        } else {
            FieldRole::Warning
        };
        let (Some(first), Some(last)) = (
            tok_at(toks, words[i - 1].core_start),
            tok_at(toks, words[i + 1].core_start),
        ) else {
            return;
        };
        if last > first && toks[first + 1..=last].iter().all(Tok::plain) {
            let end = toks[last].end;
            merge(toks, first, last, role, end);
        }
        return;
    }
}

/// All the row-level network rules.
#[inline(never)]
pub(super) fn row(text: &str, words: &[Word], toks: &mut Vec<Tok>) {
    status_line(text, words, toks);
    request_line(text, words, toks);
    access_log(text, words, toks);
    ping_statistics(text, words, toks);
    packet_loss(text, words, toks);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protocol_versions_are_not_paths() {
        for word in ["HTTP/1.0", "HTTP/1.1", "HTTP/2", "HTTP/2.0", "HTTP/3"] {
            assert!(http_version(word), "{word}");
        }
        for word in [
            "HTTP/",
            "HTTP/x",
            "HTTPS/1.1",
            "http/1.1",
            "HTTP/1.1.1",
            "HTTP/12",
        ] {
            assert!(!http_version(word), "{word}");
        }
    }

    #[test]
    fn status_codes_are_colored_by_class() {
        assert_eq!(status_role("101"), Some(FieldRole::Info));
        assert_eq!(status_role("200"), Some(FieldRole::Success));
        assert_eq!(status_role("301"), Some(FieldRole::Info));
        assert_eq!(status_role("404"), Some(FieldRole::Warning));
        assert_eq!(status_role("503"), Some(FieldRole::Error));
        assert_eq!(status_role("600"), None);
        assert_eq!(status_role("20"), None);
        assert_eq!(status_role("2000"), None);
    }
}
