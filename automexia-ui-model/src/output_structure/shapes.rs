//! Token shape rules: what a single word (or a few adjacent words) looks like,
//! decided only from its characters. No rule knows a command, tool, or
//! vocabulary beyond universal units, months and platform names.
//!
//! Every function is a pure, allocation-free scan over ASCII bytes, so the
//! cost is linear in the word length and unaffected by the row around it.

use super::FieldRole;

#[inline]
fn digits(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit)
}

/// `123`, `1,234,567`, `-4`, `3.14`, `1e-3`, `0x1f`.
pub(super) fn is_number(text: &str) -> bool {
    let mut bytes = text.as_bytes();
    if let [b'+' | b'-', rest @ ..] = bytes {
        bytes = rest;
    }
    if let Some(hex) = bytes
        .strip_prefix(b"0x")
        .or_else(|| bytes.strip_prefix(b"0X"))
    {
        return !hex.is_empty() && hex.iter().all(u8::is_ascii_hexdigit);
    }
    // Optional exponent.
    let (mantissa, exponent) = match bytes.iter().position(|b| matches!(b, b'e' | b'E')) {
        Some(at) => (&bytes[..at], Some(&bytes[at + 1..])),
        None => (bytes, None),
    };
    if let Some(exponent) = exponent {
        let exponent = match exponent {
            [b'+' | b'-', rest @ ..] => rest,
            other => other,
        };
        if !digits(exponent) {
            return false;
        }
    }
    let (whole, fraction) = match mantissa.iter().position(|b| *b == b'.') {
        Some(at) => (&mantissa[..at], Some(&mantissa[at + 1..])),
        None => (mantissa, None),
    };
    if let Some(fraction) = fraction {
        if !digits(fraction) {
            return false;
        }
    }
    if whole.contains(&b',') {
        // Thousands groups of exactly three digits after a 1-3 digit head.
        let mut groups = whole.split(|b| *b == b',');
        let Some(head) = groups.next() else {
            return false;
        };
        if !digits(head) || head.len() > 3 {
            return false;
        }
        groups.all(|group| group.len() == 3 && digits(group))
    } else {
        digits(whole)
    }
}

/// Is the (already number-shaped) text exactly zero?
pub(super) fn is_zero(text: &str) -> bool {
    let t = text.trim_start_matches(['+', '-']);
    !t.is_empty()
        && t.bytes().all(|b| b == b'0' || b == b'.' || b == b',')
        && t.bytes().any(|b| b == b'0')
}

const SIZE_UNITS: &[&str] = &[
    "B", "kB", "KB", "KiB", "MB", "MiB", "GB", "GiB", "TB", "TiB", "PB", "PiB", "byte",
    "bytes",
];

const DURATION_WORDS: &[&str] = &[
    "ns", "us", "ms", "s", "sec", "secs", "second", "seconds", "min", "mins", "minute",
    "minutes", "h", "hr", "hrs", "hour", "hours", "d", "day", "days", "week", "weeks",
];

/// A separate unit word that follows a number (`1007 kB`, `14.2 s`).
pub(super) fn size_unit_word(word: &str) -> bool {
    let unit = word.strip_suffix("/s").unwrap_or(word);
    SIZE_UNITS.contains(&unit)
}

pub(super) fn duration_unit_word(word: &str) -> bool {
    DURATION_WORDS.contains(&word)
}

/// A rate unit that follows a number: `req/s`, `it/s`, `files/min`.
pub(super) fn rate_unit_word(word: &str) -> bool {
    word.split_once('/')
        .is_some_and(|(unit, per)| rate_unit(unit, per))
}

fn rate_unit(unit: &str, per: &str) -> bool {
    (1..=8).contains(&unit.len())
        && unit.bytes().all(|b| b.is_ascii_alphabetic())
        && matches!(per, "s" | "sec" | "min" | "m" | "h")
}

/// `3.2MB/s` and `38.2it/s` (a number, a unit and a period), and `12.3MB/45.6MB`
/// (progress of one size against another).
fn rate_or_ratio(text: &str) -> Option<FieldRole> {
    let (left, right) = text.split_once('/')?;
    if is_attached_size(left) && !left.ends_with("/s") && is_attached_size(right) {
        return Some(FieldRole::Size);
    }
    let split = left
        .bytes()
        .position(|b| !(b.is_ascii_digit() || b == b'.'))?;
    let (number, unit) = left.split_at(split);
    if !is_number(number) || !rate_unit(unit, right) {
        return None;
    }
    Some(if size_unit_word(unit) || is_attached_size(left) {
        FieldRole::Size
    } else {
        FieldRole::Number
    })
}

/// `00:12<00:14`, `01:02:03<?`.
fn is_timer_pair(text: &str) -> bool {
    text.split_once('<')
        .is_some_and(|(done, left)| is_clock(done) && (left == "?" || is_clock(left)))
}

/// `512B`, `1.5GB`, `968G`, `256Mi`, `3MB/s`.
fn is_attached_size(text: &str) -> bool {
    let text = text.strip_suffix("/s").unwrap_or(text);
    let split = text
        .bytes()
        .position(|b| !(b.is_ascii_digit() || b == b'.'))
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    if number.is_empty() || !is_number(number) {
        return false;
    }
    SIZE_UNITS.contains(&unit)
        || matches!(
            unit,
            "K" | "M" | "G" | "T" | "P" | "Ki" | "Mi" | "Gi" | "Ti"
        )
}

/// `350ms`, `14.2s`, `1m04s`, `2h3m10s`, `3d`.
fn is_attached_duration(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    let mut parts = 0;
    while index < bytes.len() {
        let start = index;
        while index < bytes.len()
            && (bytes[index].is_ascii_digit() || bytes[index] == b'.')
        {
            index += 1;
        }
        if index == start || !is_number(&text[start..index]) {
            return false;
        }
        let unit_start = index;
        while index < bytes.len() && bytes[index].is_ascii_alphabetic() {
            index += 1;
        }
        let unit = &text[unit_start..index];
        if !matches!(unit, "ns" | "us" | "ms" | "s" | "m" | "h" | "d" | "w") {
            return false;
        }
        parts += 1;
    }
    parts >= 1
}

fn is_percent(text: &str) -> bool {
    text.strip_suffix('%').is_some_and(is_number)
}

/// `3/12`, `(1/5)` after trimming, `#42`.
fn is_counter(text: &str) -> bool {
    if let Some(rest) = text.strip_prefix('#') {
        return digits(rest.as_bytes());
    }
    match text.split_once('/') {
        Some((a, b)) => digits(a.as_bytes()) && digits(b.as_bytes()),
        None => false,
    }
}

fn is_url(text: &str) -> bool {
    if let Some(at) = text.find("://") {
        let scheme = &text[..at];
        return (2..=16).contains(&scheme.len())
            && scheme.as_bytes()[0].is_ascii_alphabetic()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
            && text.len() > at + 3;
    }
    if let Some(rest) = text.strip_prefix("www.") {
        return rest.contains('.') && rest.len() > 3;
    }
    text.strip_prefix("mailto:")
        .is_some_and(|rest| rest.contains('@'))
}

fn is_path_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'.' | b'_' | b'-' | b'~' | b'@' | b'%' | b'+' | b'=' | b',' | b'#'
        )
        || b >= 0x80
}

/// The byte length of the path part of `text`, excluding a trailing
/// `:line[:column]`. `None` when `text` is not path-shaped.
pub(super) fn path_len(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    if bytes.first() == Some(&b'/') && text.contains(':') && path_list(text) {
        return Some(bytes.len());
    }
    let (body, with_line) = split_line_suffix(text);
    let b = body.as_bytes();
    let path = if body.len() >= 2 && b[0] == b'/' && b[1] != b'/' {
        // Rooted: every byte must be a path byte or a separator.
        b.iter().all(|c| *c == b'/' || is_path_byte(*c))
    } else if body.starts_with("./") || body.starts_with("../") || body.starts_with("~/")
    {
        body.len() > 2 && b.iter().all(|c| *c == b'/' || is_path_byte(*c))
    } else if (b.len() >= 3
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && matches!(b[2], b'\\' | b'/'))
        || (body.starts_with("\\\\") && body.len() > 3)
    {
        // `C:\dir` and `C:/dir`, or a `\\server\share` UNC path.
        true
    } else {
        (relative_path_shape(body) && !assignment(body))
            || (with_line && source_file_name(body))
    };
    if !path {
        return None;
    }
    // A bare `12:5` suffix on a non-path must not make a path.
    let len = if with_line { body.len() } else { bytes.len() };
    Some(len)
}

/// File extensions of source and configuration files that compilers, linters
/// and test runners name with a line: `main.c:12:5`, `Widget.java:30`.
const SOURCE_EXTENSIONS: [&str; 62] = [
    "asm", "bash", "c", "cc", "cfg", "cjs", "clj", "cmake", "conf", "cpp", "cs", "css",
    "cxx", "dart", "erl", "ex", "exs", "fs", "gradle", "go", "h", "hcl", "hh", "hpp",
    "hs", "html", "hxx", "java", "jl", "js", "json", "jsx", "kt", "kts", "less", "lua",
    "m", "md", "mjs", "mk", "mm", "nim", "php", "proto", "ps1", "py", "pyi", "rb", "rs",
    "scala", "scss", "sh", "sol", "sql", "svelte", "swift", "tf", "toml", "ts", "tsx",
    "vue", "zig",
];

/// A bare source file name such as `main.c`, `app.ts` or `Widget.java`: only
/// meaningful where a `:line` or `(line,col)` suffix says it is a location.
pub(super) fn source_file_name(text: &str) -> bool {
    let Some((stem, ext)) = text.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty()
        && stem.len() <= 96
        && stem.bytes().all(is_path_byte)
        && stem.bytes().any(|b| b.is_ascii_alphanumeric())
        && SOURCE_EXTENSIONS
            .iter()
            .any(|known| known.eq_ignore_ascii_case(ext))
}

/// `/usr/local/bin:/usr/bin:/bin`, `/host/data:/data`: two or more rooted paths
/// joined by colons (`PATH`, volume mappings).
fn path_list(text: &str) -> bool {
    let mut count = 0;
    for part in text.split(':') {
        let bytes = part.as_bytes();
        if bytes.len() < 2
            || bytes[0] != b'/'
            || bytes[1] == b'/'
            || !bytes.iter().all(|c| *c == b'/' || is_path_byte(*c))
        {
            return false;
        }
        count += 1;
    }
    count >= 2
}

/// `HOME=/home/user`, `year=2024/month=01`: a name, `=`, and a value that has
/// slashes. The value is a path, the word is not.
fn assignment(text: &str) -> bool {
    let Some(eq) = text.find('=') else {
        return false;
    };
    eq > 0
        && !text[..eq].contains(['/', '\\'])
        && text[eq + 1..].bytes().next().is_some_and(|b| b != b'=')
}

/// `src/main.rs`, `resolute-updates/main`, `a/b/c`, but not `and/or`, `3/12`,
/// `kB/s`, `y/N`, dates or other letter-only slash pairs.
fn relative_path_shape(text: &str) -> bool {
    let bytes = text.as_bytes();
    if !text.contains('/') && !text.contains('\\') {
        return false;
    }
    let separator = if text.contains('/') { b'/' } else { b'\\' };
    if bytes.first() == Some(&separator) || bytes.last() == Some(&separator) {
        return false;
    }
    if !bytes.iter().all(|c| *c == separator || is_path_byte(*c)) {
        return false;
    }
    let segments: Vec<&[u8]> = bytes.split(|c| *c == separator).collect();
    if segments.len() < 2 || segments.iter().any(|s| s.is_empty()) {
        return false;
    }
    if segments.iter().all(|s| digits(s)) {
        return false;
    }
    let last = segments[segments.len() - 1];
    let has_extension = last.iter().rposition(|c| *c == b'.').is_some_and(|at| {
        at > 0
            && at + 1 < last.len()
            && last[at + 1..].iter().all(u8::is_ascii_alphanumeric)
    });
    let has_joiner = bytes.iter().any(|c| matches!(c, b'-' | b'_' | b'.'));
    has_extension || has_joiner || segments.len() >= 3
}

/// Split a trailing `:12` or `:12:5` off a path-like text.
fn split_line_suffix(text: &str) -> (&str, bool) {
    let mut end = text.len();
    let mut parts = 0;
    while parts < 2 {
        let head = &text[..end];
        let Some(colon) = head.rfind(':') else { break };
        if digits(&head.as_bytes()[colon + 1..]) && colon > 0 {
            end = colon;
            parts += 1;
        } else {
            break;
        }
    }
    (&text[..end], parts > 0)
}

/// `Some((line_start, column_start))` byte offsets of the digit runs of a
/// `path:line[:column]` suffix within `text`.
pub(super) fn line_columns(text: &str, path_end: usize) -> [Option<(usize, usize)>; 2] {
    let mut out = [None, None];
    let mut at = path_end;
    for slot in &mut out {
        let Some(rest) = text.get(at..) else { break };
        let Some(rest) = rest.strip_prefix(':') else {
            break;
        };
        let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if digits_len == 0 {
            break;
        }
        *slot = Some((at + 1, at + 1 + digits_len));
        at += 1 + digits_len;
    }
    out
}

/// `-rw-r--r--`, `drwxr-xr-x`: ten permission characters, not a flag.
fn is_permission_string(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() == 10
        && matches!(bytes[0], b'-' | b'd' | b'l' | b'c' | b'b' | b'p' | b's')
        && bytes[1..]
            .iter()
            .all(|b| matches!(b, b'r' | b'w' | b'x' | b's' | b'S' | b't' | b'T' | b'-'))
}

fn is_flag(text: &str) -> bool {
    if is_permission_string(text) {
        return false;
    }
    let rest = if let Some(rest) = text.strip_prefix("--") {
        rest
    } else if let Some(rest) = text.strip_prefix('-') {
        rest
    } else {
        return false;
    };
    let name = rest.split('=').next().unwrap_or("");
    let bytes = name.as_bytes();
    !bytes.is_empty()
        && bytes[0].is_ascii_alphabetic()
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn is_ipv4(text: &str) -> bool {
    let (address, rest) = match text.split_once('/') {
        Some((a, r)) => (a, Some(r)),
        None => (text, None),
    };
    let (address, port) = match address.split_once(':') {
        Some((a, p)) => (a, Some(p)),
        None => (address, None),
    };
    let octets: Vec<&str> = address.split('.').collect();
    octets.len() == 4
        && octets.iter().all(|o| {
            (1..=3).contains(&o.len())
                && digits(o.as_bytes())
                && o.parse::<u16>().is_ok_and(|v| v <= 255)
        })
        && port.is_none_or(|p| (1..=5).contains(&p.len()) && digits(p.as_bytes()))
        && rest.is_none_or(|r| (1..=2).contains(&r.len()) && digits(r.as_bytes()))
}

fn is_ipv6(text: &str) -> bool {
    let colons = text.bytes().filter(|b| *b == b':').count();
    if colons < 2 {
        return false;
    }
    let core = text.split('/').next().unwrap_or(text);
    core.bytes()
        .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.')
        && (core.contains("::") || colons == 7)
        && core.bytes().any(|b| b.is_ascii_hexdigit())
}

fn is_mac(text: &str) -> bool {
    let separator = if text.contains(':') { b':' } else { b'-' };
    let groups: Vec<&[u8]> = text.as_bytes().split(|b| *b == separator).collect();
    groups.len() == 6
        && groups
            .iter()
            .all(|g| g.len() == 2 && g.iter().all(u8::is_ascii_hexdigit))
        && groups.iter().any(|g| g.iter().any(u8::is_ascii_alphabetic))
}

/// `localhost:3000`, `api.example.com:8443`.
fn is_host_port(text: &str) -> bool {
    let Some((host, port)) = text.rsplit_once(':') else {
        return false;
    };
    if !(1..=5).contains(&port.len()) || !digits(port.as_bytes()) {
        return false;
    }
    host == "localhost"
        || (host.contains('.')
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
            && host.bytes().any(|b| b.is_ascii_alphabetic())
            && host.rsplit('.').next().is_some_and(|tld| {
                tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic())
            }))
}

fn is_uuid(text: &str) -> bool {
    let groups: Vec<&str> = text.split('-').collect();
    groups.len() == 5
        && [8, 4, 4, 4, 12]
            .iter()
            .zip(&groups)
            .all(|(len, g)| g.len() == *len && g.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn is_hash_id(text: &str) -> bool {
    let hex = text
        .strip_prefix("sha256:")
        .or_else(|| text.strip_prefix("sha1:"))
        .or_else(|| text.strip_prefix("sha512:"))
        .or_else(|| text.strip_prefix("md5:"));
    let (hex, prefixed) = match hex {
        Some(h) => (h, true),
        None => (text, false),
    };
    if !(7..=128).contains(&hex.len()) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return false;
    }
    let lower = |b: &u8| matches!(*b, b'a'..=b'f');
    let upper = |b: &u8| matches!(*b, b'A'..=b'F');
    let has_digit = hex.bytes().any(|b| b.is_ascii_digit());
    let has_letter = hex.bytes().any(|b| lower(&b) || upper(&b));
    // Mixed case hex is a word that happens to use a-f; require one case.
    let single_case = !(hex.bytes().any(|b| lower(&b)) && hex.bytes().any(|b| upper(&b)));
    prefixed || (has_digit && has_letter && single_case && hex.len() <= 64)
}

fn is_pointer(text: &str) -> bool {
    text.strip_prefix("0x")
        .is_some_and(|hex| hex.len() >= 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Result of classifying a version-shaped word.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VersionShape {
    No,
    Version,
}

/// `1.2.3`, `v2`, `2:24.1.10-1ubuntu0.1`, `1.35+dfsg-4ubuntu0.5`, `0.4.0-rc.1`.
pub(super) fn version_shape(text: &str) -> VersionShape {
    let bytes = text.as_bytes();
    let (had_v, rest) = match bytes {
        [b'v' | b'V', d, ..] if d.is_ascii_digit() => (true, &bytes[1..]),
        _ => (false, bytes),
    };
    let mut index = 0;
    // Optional epoch `N:`.
    let epoch_len = rest.iter().take_while(|b| b.is_ascii_digit()).count();
    let mut has_epoch = false;
    if epoch_len > 0
        && rest.get(epoch_len) == Some(&b':')
        && rest.get(epoch_len + 1).is_some_and(u8::is_ascii_digit)
    {
        has_epoch = true;
        index = epoch_len + 1;
    }
    let digits_start = index;
    while index < rest.len() && rest[index].is_ascii_digit() {
        index += 1;
    }
    if index == digits_start {
        return VersionShape::No;
    }
    let mut dots = 0;
    while rest.get(index) == Some(&b'.')
        && rest.get(index + 1).is_some_and(u8::is_ascii_digit)
    {
        dots += 1;
        index += 1;
        while index < rest.len() && rest[index].is_ascii_digit() {
            index += 1;
        }
    }
    let suffix = &rest[index..];
    let suffix_ok = suffix.is_empty()
        || (matches!(suffix[0], b'-' | b'+' | b'~' | b'_' | b'.' | b':')
            && suffix.len() > 1
            && suffix[1..].iter().all(|b| {
                b.is_ascii_alphanumeric()
                    || matches!(b, b'.' | b'+' | b'~' | b':' | b'_' | b'-')
            }));
    if !suffix_ok {
        return VersionShape::No;
    }
    let has_suffix = !suffix.is_empty();
    let yes = dots >= 2
        || (dots >= 1 && (had_v || has_suffix || has_epoch))
        || (dots == 0 && had_v && !has_suffix && !has_epoch);
    if yes {
        VersionShape::Version
    } else {
        VersionShape::No
    }
}

/// Platform names that read as passive metadata next to a package or version.
pub(super) fn is_architecture(text: &str) -> bool {
    matches!(
        text,
        "amd64"
            | "arm64"
            | "x86_64"
            | "x86-64"
            | "i386"
            | "i686"
            | "aarch64"
            | "armhf"
            | "armv7"
            | "armv7l"
            | "ppc64le"
            | "s390x"
            | "riscv64"
            | "noarch"
    )
}

pub(super) fn level_word(text: &str) -> Option<FieldRole> {
    let upper = text.bytes().all(|b| !b.is_ascii_lowercase());
    match text {
        "ERROR" | "FATAL" | "CRITICAL" | "PANIC" | "FAILED" | "FAIL" | "ERR"
        | "SEVERE" => Some(FieldRole::Error),
        "FAILURE" | "CONFLICT" => Some(FieldRole::Error),
        "WARN" | "WARNING" | "WRN" | "SKIP" | "SKIPPED" | "XFAIL" | "XPASS" => {
            Some(FieldRole::Warning)
        }
        "OK" | "PASS" | "PASSED" | "SUCCESS" | "SUCCESSFUL" | "SUCCEEDED" | "DONE" => {
            Some(FieldRole::Success)
        }
        "INFO" | "NOTICE" | "INF" => Some(FieldRole::Info),
        "DEBUG" | "TRACE" | "DBG" | "TRC" if upper => Some(FieldRole::Debug),
        _ => None,
    }
}

/// Lower or mixed-case level labels are accepted only where the caller has
/// already established a label position (bracketed or before a colon).
pub(super) fn label_level(text: &str) -> Option<FieldRole> {
    let mut buffer = [0u8; 16];
    if text.len() > buffer.len() || !text.is_ascii() {
        return None;
    }
    for (slot, byte) in buffer.iter_mut().zip(text.bytes()) {
        *slot = byte.to_ascii_lowercase();
    }
    match &buffer[..text.len()] {
        b"error" | b"err" | b"fatal" | b"critical" | b"crit" | b"panic" | b"fail"
        | b"failed" | b"e" => Some(FieldRole::Error),
        b"warn" | b"warning" | b"wrn" | b"w" => Some(FieldRole::Warning),
        b"ok" | b"pass" | b"passed" | b"success" | b"done" => Some(FieldRole::Success),
        b"info" | b"notice" | b"note" | b"inf" | b"hint" | b"help" => {
            Some(FieldRole::Info)
        }
        b"debug" | b"trace" | b"dbg" | b"trc" => Some(FieldRole::Debug),
        _ => None,
    }
}

/// `ValueError`, `java.io.IOException`, `System.NullReferenceException`,
/// `DeprecationWarning`: the type name that opens an error report.
pub(super) fn exception_label(core: &str) -> Option<FieldRole> {
    if !(6..=120).contains(&core.len())
        || !core
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'$'))
    {
        return None;
    }
    let name = core.rsplit('.').next()?;
    if !name.as_bytes().first()?.is_ascii_uppercase() {
        return None;
    }
    [
        ("Error", FieldRole::Error),
        ("Exception", FieldRole::Error),
        ("Failure", FieldRole::Error),
        ("Fault", FieldRole::Error),
        ("Warning", FieldRole::Warning),
    ]
    .into_iter()
    .find(|(suffix, _)| name.len() > suffix.len() && name.ends_with(suffix))
    .map(|(_, role)| role)
}

pub(super) fn status_glyph(ch: char) -> Option<FieldRole> {
    match ch {
        '\u{2713}' | '\u{2714}' | '\u{2705}' | '\u{2611}' => Some(FieldRole::Success),
        '\u{2717}' | '\u{2718}' | '\u{2715}' | '\u{2716}' | '\u{274c}' => {
            Some(FieldRole::Error)
        }
        '\u{26a0}' => Some(FieldRole::Warning),
        '\u{2139}' => Some(FieldRole::Info),
        ch if super::progress::is_spinner(ch) => Some(FieldRole::Info),
        _ => None,
    }
}

/// Arrows and other glue that separates fields without carrying a value.
pub(super) fn is_glue(text: &str) -> bool {
    matches!(
        text,
        "->" | "=>"
            | "-->"
            | "==>"
            | "\u{2192}"
            | "\u{279c}"
            | "\u{2794}"
            | "\u{25b6}"
            | "\u{25ba}"
            | "\u{25b8}"
            | "\u{00bb}"
            | "\u{203a}"
            | "\u{27f6}"
            | "..."
            | "\u{2026}"
            | "::"
            | "|"
            | "\u{2502}"
            | "\u{2022}"
            | "\u{00b7}"
    )
}

/// Month abbreviations used by syslog, `date` and common-log formats.
pub(super) fn is_month(text: &str) -> bool {
    matches!(
        text,
        "Jan"
            | "Feb"
            | "Mar"
            | "Apr"
            | "May"
            | "Jun"
            | "Jul"
            | "Aug"
            | "Sep"
            | "Oct"
            | "Nov"
            | "Dec"
    )
}

pub(super) fn is_weekday(text: &str) -> bool {
    matches!(text, "Mon" | "Tue" | "Wed" | "Thu" | "Fri" | "Sat" | "Sun")
}

fn is_clock(text: &str) -> bool {
    // HH:MM[:SS[.fraction]]
    let mut parts = text.split(':');
    let (Some(h), Some(m)) = (parts.next(), parts.next()) else {
        return false;
    };
    let s = parts.next();
    if parts.next().is_some() {
        return false;
    }
    (1..=2).contains(&h.len())
        && digits(h.as_bytes())
        && m.len() == 2
        && digits(m.as_bytes())
        && s.is_none_or(|s| {
            let (whole, fraction) =
                s.split_once('.').map_or((s, None), |(w, f)| (w, Some(f)));
            whole.len() == 2
                && digits(whole.as_bytes())
                && fraction.is_none_or(|f| digits(f.as_bytes()))
        })
}

fn is_iso_date(text: &str) -> bool {
    let b = text.as_bytes();
    b.len() == 10
        && digits(&b[0..4])
        && b[4] == b'-'
        && digits(&b[5..7])
        && b[7] == b'-'
        && digits(&b[8..10])
}

/// Single-word timestamps: `2026-12-10`, `2026-12-10T09:36:35.123Z`, `09:36:35`,
/// `10/Dec/2026:09:36:35`.
fn is_timestamp_word(text: &str) -> bool {
    if is_iso_date(text) {
        return true;
    }
    if let Some((date, time)) = text.split_once('T') {
        if is_iso_date(date) {
            let time = time.trim_end_matches('Z');
            let time = time
                .rsplit_once(['+', '-'])
                .filter(|(_, zone)| {
                    zone.len() >= 2
                        && zone.bytes().all(|b| b.is_ascii_digit() || b == b':')
                })
                .map_or(time, |(clock, _)| clock);
            return is_clock(time);
        }
    }
    if is_clock(text) {
        return true;
    }
    // 10/Dec/2026:09:36:35
    if let Some((date, clock)) = text.split_once(':') {
        let mut parts = date.split('/');
        if let (Some(d), Some(m), Some(y), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        {
            return (1..=2).contains(&d.len())
                && digits(d.as_bytes())
                && is_month(m)
                && y.len() == 4
                && digits(y.as_bytes())
                && is_clock(clock);
        }
    }
    false
}

fn is_zone_word(text: &str) -> bool {
    matches!(text, "UTC" | "GMT" | "Z")
        || (text.len() == 5
            && matches!(text.as_bytes()[0], b'+' | b'-')
            && digits(&text.as_bytes()[1..]))
}

/// Match a timestamp that starts at the first word `at(0)`. Returns how many
/// words it spans. Handles ISO date + time (+ zone), syslog `Mon DD HH:MM:SS`,
/// `date` output `Wed Dec 10 09:36:35 2026`, and single-word forms.
pub(super) fn match_timestamp<'a>(
    at: impl Fn(usize) -> Option<&'a str>,
) -> Option<usize> {
    let first = at(0)?;
    let year = |text: &str| text.len() == 4 && digits(text.as_bytes());
    let day = |text: &str| (1..=2).contains(&text.len()) && digits(text.as_bytes());
    if is_weekday(first) && at(1).is_some_and(is_month) {
        // Wed Dec 10 09:36:35 [TZ] [2026]
        if !at(2).is_some_and(day) {
            return None;
        }
        let mut count = 3;
        if at(3).is_some_and(is_clock) {
            count = 4;
            if at(count).is_some_and(is_zone_word) {
                count += 1;
            }
            if at(count).is_some_and(year) {
                count += 1;
                // git: `Wed Dec 9 14:03:11 2026 +0000`
                if at(count).is_some_and(is_zone_word) {
                    count += 1;
                }
            }
        } else if at(3).is_some_and(year) {
            count = 4;
        }
        return Some(count);
    }
    if is_month(first) {
        if !at(1).is_some_and(day) {
            return None;
        }
        let next = at(2)?;
        return (is_clock(next) || year(next)).then_some(3);
    }
    if is_timestamp_word(first) {
        let mut count = 1;
        if is_iso_date(first) && at(1).is_some_and(is_clock) {
            count = 2;
        }
        if (count > 1 || first.contains(':')) && at(count).is_some_and(is_zone_word) {
            count += 1;
        }
        return Some(count);
    }
    None
}

/// Classify one word's core. Returns the role and, for path-like words, the
/// byte length of the path part (a `:line:col` suffix is split by the caller).
pub(super) fn classify_word(core: &str) -> Option<FieldRole> {
    if core.is_empty() {
        return None;
    }
    if is_url(core) {
        return Some(FieldRole::Url);
    }
    // Before paths: `192.168.1.0/24` is a network, not `a/b`.
    if is_ipv4(core) {
        return Some(FieldRole::Network);
    }
    // Before paths: `3.2MB/s`, `38.2it/s` and `12.3MB/45.6MB` are not `a/b`.
    if core.contains('/') {
        if let Some(role) = rate_or_ratio(core) {
            return Some(role);
        }
    }
    // `00:12<00:14`: elapsed and remaining time of a progress meter.
    if core.contains('<') && is_timer_pair(core) {
        return Some(FieldRole::Duration);
    }
    // Before paths: `HTTP/1.1` is a protocol version, not `a/b`.
    if super::network::http_version(core) {
        return Some(FieldRole::Version);
    }
    if path_len(core).is_some() {
        return Some(FieldRole::Path);
    }
    if is_flag(core) {
        return Some(FieldRole::Flag);
    }
    if is_ipv4(core) || is_mac(core) || is_ipv6(core) || is_host_port(core) {
        return Some(FieldRole::Network);
    }
    if is_timestamp_word(core) {
        return Some(FieldRole::Timestamp);
    }
    if is_attached_size(core) {
        return Some(FieldRole::Size);
    }
    if is_attached_duration(core) {
        return Some(FieldRole::Duration);
    }
    if is_percent(core) {
        return Some(FieldRole::Percent);
    }
    if is_counter(core) {
        return Some(FieldRole::Counter);
    }
    if is_uuid(core)
        || is_pointer(core)
        || is_hash_id(core)
        || super::vcs::is_commit_range(core)
    {
        return Some(FieldRole::Identifier);
    }
    if is_number(core) {
        return Some(if is_zero(core) {
            FieldRole::Zero
        } else {
            FieldRole::Number
        });
    }
    if version_shape(core) == VersionShape::Version {
        return Some(FieldRole::Version);
    }
    if is_architecture(core) {
        return Some(FieldRole::Muted);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use FieldRole::*;

    fn role(text: &str) -> Option<FieldRole> {
        classify_word(text)
    }

    #[test]
    fn numbers_and_zero() {
        for text in ["12", "-4", "3.14", "1,365", "0x1f", "1e-3"] {
            assert!(is_number(text), "{text}");
        }
        for text in ["", "1,36", "1.2.3", "12a", "--"] {
            assert!(!is_number(text), "{text}");
        }
        assert_eq!(role("0"), Some(Zero));
        assert_eq!(role("12"), Some(Number));
        assert_eq!(role("21.5"), Some(Number));
    }

    #[test]
    fn versions_versus_floats() {
        for text in [
            "1.2.3",
            "v2",
            "v1.2",
            "2:24.1.10-1ubuntu0.1",
            "1.35+dfsg-4ubuntu0.5",
            "0.4.0-rc.1",
            "2.4.16-1ubuntu1.5",
        ] {
            assert_eq!(role(text), Some(Version), "{text}");
        }
        for text in ["1.5", "21.5", "10", "1.", "1.x"] {
            assert_ne!(role(text), Some(Version), "{text}");
        }
    }

    #[test]
    fn sizes_durations_percentages_and_counters() {
        assert_eq!(role("512B"), Some(Size));
        assert_eq!(role("1.5GB"), Some(Size));
        assert_eq!(role("968G"), Some(Size));
        assert_eq!(role("3MB/s"), Some(Size));
        assert_eq!(role("350ms"), Some(Duration));
        assert_eq!(role("14.2s"), Some(Duration));
        assert_eq!(role("1m04s"), Some(Duration));
        assert_eq!(role("2h3m10s"), Some(Duration));
        assert_eq!(role("45%"), Some(Percent));
        assert_eq!(role("3/12"), Some(Counter));
        assert_eq!(role("#42"), Some(Counter));
        assert_ne!(role("12x"), Some(Size));
    }

    #[test]
    fn paths_and_locators_exclude_prose_slashes() {
        for text in [
            "/usr/bin",
            "./run.sh",
            "../up/x",
            "~/notes.txt",
            "src/main.rs",
            "resolute-updates/main",
            "C:\\Users\\x",
            "a/b/c",
            "src/main.rs:12:5",
        ] {
            assert_eq!(role(text), Some(Path), "{text}");
        }
        for text in [
            "and/or",
            "y/N",
            "kB/s",
            "3/12",
            "12/10/2026",
            "TCP/IP",
            "/",
            "//x",
        ] {
            assert_ne!(role(text), Some(Path), "{text}");
        }
        assert_eq!(path_len("src/main.rs:12:5"), Some(11));
        assert_eq!(path_len("/usr/bin"), Some(8));
    }

    #[test]
    fn urls_flags_and_network_values() {
        assert_eq!(role("https://ubuntu.com/pro"), Some(Url));
        assert_eq!(role("http://x"), Some(Url));
        assert_eq!(role("www.example.org"), Some(Url));
        assert_eq!(role("--no-color"), Some(Flag));
        assert_eq!(role("-v"), Some(Flag));
        assert_eq!(role("--name=value"), Some(Flag));
        assert_ne!(role("-5"), Some(Flag));
        assert_eq!(role("10.0.0.5"), Some(Network));
        assert_eq!(role("10.0.0.5:5432"), Some(Network));
        assert_eq!(role("192.168.1.0/24"), Some(Network));
        assert_eq!(role("fe80::1"), Some(Network));
        assert_eq!(role("aa:bb:cc:dd:ee:ff"), Some(Network));
        assert_eq!(role("localhost:3000"), Some(Network));
        assert_eq!(role("api.example.com:8443"), Some(Network));
    }

    #[test]
    fn identifiers_timestamps_and_architectures() {
        assert_eq!(role("3af0e3249391"), Some(Identifier));
        assert_eq!(
            role("550e8400-e29b-41d4-a716-446655440000"),
            Some(Identifier)
        );
        assert_eq!(role("sha256:abcdef0123456789"), Some(Identifier));
        assert_ne!(role("deadbeef"), Some(Identifier));
        assert_ne!(role("1234567"), Some(Identifier));
        assert_eq!(role("2026-12-10"), Some(Timestamp));
        assert_eq!(role("2026-12-10T09:36:35.123Z"), Some(Timestamp));
        assert_eq!(role("09:36:35"), Some(Timestamp));
        assert_eq!(role("amd64"), Some(Muted));
    }

    #[test]
    fn multi_word_timestamps() {
        let matched = |s: &'static str| {
            let words: Vec<&str> = s.split_whitespace().collect();
            match_timestamp(|i| words.get(i).copied())
        };
        assert_eq!(matched("2026-12-10 09:36:35 UTC rest"), Some(3));
        assert_eq!(matched("Dec 10 09:36:35 host"), Some(3));
        assert_eq!(matched("Wed Dec 10 09:36:35 2026 x"), Some(5));
        // git log: a trailing UTC offset belongs to the timestamp.
        assert_eq!(matched("Wed Dec 9 14:03:11 2026 +0000"), Some(6));
        assert_eq!(matched("Wed Dec 9 14:03:11 2026 +00 x"), Some(5));
        assert_eq!(matched("2026-12-10"), Some(1));
        assert_eq!(matched("hello world"), None);
        assert_eq!(matched("May 5 times"), None);
    }

    #[test]
    fn level_words_need_the_right_case_or_a_label_position() {
        assert_eq!(level_word("ERROR"), Some(Error));
        assert_eq!(level_word("error"), None);
        assert_eq!(label_level("error"), Some(Error));
        assert_eq!(label_level("Warning"), Some(Warning));
        assert_eq!(label_level("note"), Some(Info));
        assert_eq!(label_level("banana"), None);
    }
}
