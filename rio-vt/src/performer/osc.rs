//! Typed parsing helpers for OSC (Operating System Command) sequences.
//!
//! The Williams parser hands the dispatcher a `&[&[u8]]` of separator-split
//! parameter slices. Each helper here takes those raw slices and returns a
//! typed result for the corresponding OSC command, leaving the dispatcher in
//! `handler.rs` as a thin glue layer.

use std::str::FromStr;

use cursor_icon::CursorIcon;

use crate::ansi::CursorShape;
use crate::config::colors::{ColorRgb, NamedColor};
use crate::crosswords::square::Hyperlink;
use crate::event::{ProgressReport, ProgressState};
use crate::performer::network_path::names_another_machine;
use crate::simd_utf8;

/// Either a concrete color value or a query for the current value.
pub(super) enum ColorSpec {
    Set(ColorRgb),
    Query,
}

pub(super) struct PaletteEntry {
    pub index: u8,
    pub spec: ColorSpec,
}

pub(super) struct DynamicColorEntry {
    pub index: NamedColor,
    pub dynamic_code: u16,
    pub spec: ColorSpec,
}

pub(super) enum ClipboardOp<'a> {
    Load { kind: u8 },
    Store { kind: u8, payload: &'a [u8] },
}

pub(super) enum PaletteReset {
    All,
    Indices(Vec<u8>),
}

/// Parse an OSC 133 semantic prompt sequence into the row mark it
/// should set, if any. `A` and `P` mark the cursor row as a prompt
/// (`P;k=c` / `P;k=s` as a continuation); the remaining subcommands
/// (`B`, `C`, `D`, `I`, `L`, `N`) are accepted and ignored. A numeric
/// `aid=<id>` is retained as a stable identity across resize/reflow; unknown
/// or malformed options remain harmless, matching the spec's leniency.
pub(super) fn parse_semantic_prompt(
    params: &[&[u8]],
) -> Option<(crate::crosswords::grid::row::SemanticPrompt, Option<u64>)> {
    use crate::crosswords::grid::row::SemanticPrompt;

    let subcommand = *params.get(1)?.first()?;
    let prompt_id = params[2..]
        .iter()
        .find_map(|option| parse_unsigned(option.strip_prefix(b"aid=")?));
    match subcommand {
        b'A' => Some((SemanticPrompt::Prompt, prompt_id)),
        b'P' => {
            for option in &params[2..] {
                if let Some(kind) = option.strip_prefix(b"k=") {
                    if kind == b"c" || kind == b"s" {
                        return Some((SemanticPrompt::PromptContinuation, prompt_id));
                    }
                }
            }
            Some((SemanticPrompt::Prompt, prompt_id))
        }
        _ => None,
    }
}

/// Parse an unsigned decimal field made of ASCII digits only. Rust's integer
/// parsers also take a leading `+`, which no OSC numeric field allows, and a
/// terminal that reads `aid=+5` as `5` interprets a sequence other terminals
/// ignore.
fn parse_unsigned<T: std::str::FromStr>(value: &[u8]) -> Option<T> {
    if value.is_empty() || !value.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(value).ok()?.parse().ok()
}

/// Non-row-marking parts of the OSC 133 command lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SemanticCommand {
    Input {
        wsl_capability: bool,
    },
    Start {
        accepted_bare_wsl: bool,
    },
    /// The integration named the accepted line as exactly `wsl --shutdown`.
    StartWslShutdown,
    End {
        exit_code: Option<i32>,
    },
}

/// Parse OSC 133 `B` (editable prompt), `C` (execution) and `D` (completion).
/// Unknown options are deliberately ignored. A missing or malformed exit code
/// stays unknown: OSC 133 explicitly permits a bare `D`, and terminals must not
/// turn an absent status into a false success claim.
pub(super) fn parse_semantic_command(params: &[&[u8]]) -> Option<SemanticCommand> {
    let command = *params.get(1)?;
    let wsl = params.len() == 3 && params[2] == b"amx-wsl=1";
    let wsl_shutdown = params.len() == 3 && params[2] == b"amx-wsl=shutdown";
    match *command.first()? {
        b'B' => Some(SemanticCommand::Input {
            wsl_capability: wsl && command == b"B",
        }),
        b'C' if wsl_shutdown && command == b"C" => {
            Some(SemanticCommand::StartWslShutdown)
        }
        b'C' => Some(SemanticCommand::Start {
            accepted_bare_wsl: wsl && command == b"C",
        }),
        b'D' => {
            let exit_code = params
                .get(2)
                .and_then(|value| std::str::from_utf8(value).ok())
                .and_then(|value| value.parse::<i32>().ok());
            Some(SemanticCommand::End { exit_code })
        }
        _ => None,
    }
}

/// Recognize the exact user-variable command without decoding its payload.
/// A missing command delimiter is a recognized malformed attempt, while
/// similarly named and unrelated commands remain outside this owner.
pub(super) fn is_set_user_var(params: &[&[u8]]) -> bool {
    params.get(1).is_some_and(|command| {
        *command == b"SetUserVar" || command.starts_with(b"SetUserVar=")
    })
}

/// Parse `OSC 1337 ; SetUserVar=name=<base64 value>`. The value is
/// base64 per iTerm2's spec; anything undecodable is dropped.
pub(super) fn parse_set_user_var(params: &[&[u8]]) -> Option<(String, String)> {
    // This command has one key/value pair. Never accept a valid prefix
    // while discarding extra parameters from a malformed metadata attempt.
    if params.len() != 2 {
        return None;
    }
    let payload = params.get(1)?.strip_prefix(b"SetUserVar=")?;
    let mut parts = payload.splitn(2, |byte| *byte == b'=');
    let name = parts.next()?;
    if name.is_empty() || name.len() > super::handler::MAX_USER_VAR_NAME_BYTES {
        return None;
    }
    let name = simd_utf8::from_utf8_fast(name).ok()?;
    let encoded = parts.next()?;
    // Reject before the decoder allocates from an attacker-selected length.
    // Padding can give adjacent decoded lengths the same encoded size, so the
    // decoded byte limit must also be checked before constructing the value.
    const MAX_ENCODED_BYTES: usize =
        super::handler::MAX_USER_VAR_VALUE_BYTES.div_ceil(3) * 4;
    if encoded.len() > MAX_ENCODED_BYTES {
        return None;
    }
    let decoded = crate::simd_base64::decode(encoded)?;
    if decoded.len() > super::handler::MAX_USER_VAR_VALUE_BYTES {
        return None;
    }
    let value = String::from_utf8(decoded).ok()?;
    Some((name.to_string(), value))
}

/// Parse an `xterm`-style color value (`#rgb`, `#rrggbb`, `rgb:r/g/b`).
pub(super) fn xparse_color(color: &[u8]) -> Option<ColorRgb> {
    if !color.is_empty() && color[0] == b'#' {
        parse_legacy_color(&color[1..])
    } else if color.len() >= 4 && &color[..4] == b"rgb:" {
        parse_rgb_color(&color[4..])
    } else {
        None
    }
}

/// Parse one component with the protocol's one-to-four ASCII hex digits.
fn parse_hex_color_component(component: &[u8]) -> Option<u32> {
    if !(1..=4).contains(&component.len()) || !component.iter().all(u8::is_ascii_hexdigit)
    {
        return None;
    }

    u32::from_str_radix(std::str::from_utf8(component).ok()?, 16).ok()
}

/// Parse three slash-separated RGB components, scaling each precision to a byte.
fn parse_rgb_color(color: &[u8]) -> Option<ColorRgb> {
    let mut components = color.split(|byte| *byte == b'/');
    let scale = |component: &[u8]| {
        let value = parse_hex_color_component(component)?;
        // Validation limits the shift to 4..=16 and makes the divisor nonzero.
        let maximum = (1_u32 << (4 * component.len())) - 1;
        Some((255 * value / maximum) as u8)
    };
    let r = scale(components.next()?)?;
    let g = scale(components.next()?)?;
    let b = scale(components.next()?)?;
    if components.next().is_some() {
        return None;
    }

    Some(ColorRgb { r, g, b })
}

/// Parse equal-width legacy RGB components, keeping their high eight bits.
fn parse_legacy_color(color: &[u8]) -> Option<ColorRgb> {
    if !matches!(color.len(), 3 | 6 | 9 | 12) {
        return None;
    }

    let width = color.len() / 3;
    let mut components = color.chunks_exact(width).map(|component| {
        let value = parse_hex_color_component(component)?;
        // Width is 1..=4: pad to 16 bits, then take the high byte.
        Some(((value << (4 * (4 - width))) >> 8) as u8)
    });

    Some(ColorRgb {
        r: components.next()??,
        g: components.next()??,
        b: components.next()??,
    })
}

pub(super) fn parse_number(input: &[u8]) -> Option<u8> {
    if input.is_empty() {
        return None;
    }
    let mut num: u8 = 0;
    for c in input {
        let c = *c as char;
        if let Some(digit) = c.to_digit(10) {
            num = num
                .checked_mul(10)
                .and_then(|v| v.checked_add(digit as u8))?
        } else {
            return None;
        }
    }
    Some(num)
}

/// OSC 0 / OSC 2: window title set as `;`-joined params.
pub(super) fn parse_title(params: &[&[u8]]) -> Option<String> {
    if params.len() < 2 {
        return None;
    }
    Some(
        params[1..]
            .iter()
            .flat_map(|x| simd_utf8::from_utf8_fast(x))
            .collect::<Vec<&str>>()
            .join(";")
            .trim()
            .to_owned(),
    )
}

/// OSC 4: a list of `(index, color | "?")` pairs in `params[1..]`.
pub(super) fn parse_palette_entries(params: &[&[u8]]) -> Option<Vec<PaletteEntry>> {
    if params.len() <= 1 || params.len().is_multiple_of(2) {
        return None;
    }

    let mut out = Vec::with_capacity(params.len() / 2);
    for chunk in params[1..].chunks(2) {
        let index = parse_number(chunk[0])?;
        let spec = if chunk[1] == b"?" {
            ColorSpec::Query
        } else {
            ColorSpec::Set(xparse_color(chunk[1])?)
        };
        out.push(PaletteEntry { index, spec });
    }
    Some(out)
}

/// The only URL scheme rio-vt ever parses.
const FILE_SCHEME: &str = "file://";

/// OSC 7: working directory as a `file://` URL.
///
/// The payload is `file://<host>/<path>`, with a percent-encoded path. Parsed
/// by hand rather than with a URL crate: this is the only URL the terminal core
/// looks at, and a general parser costs an IDNA/Unicode stack just to reach
/// `.path()`.
///
/// Anything on the other end of the PTY can send this, including a shell on the
/// far side of an ssh session, so a directory that belongs to another machine is
/// refused rather than reported as ours. On Windows that includes a network
/// share: the folder is later looked at, which would sign in to its server.
pub(super) fn parse_current_directory(param: &[u8]) -> Option<String> {
    parse_current_directory_on(param, cfg!(windows))
}

/// `windows` selects the path rules of the system that will open the folder.
fn parse_current_directory_on(param: &[u8], windows: bool) -> Option<String> {
    let s = simd_utf8::from_utf8_fast(param).ok()?;

    // Schemes are case-insensitive.
    let after_scheme = s
        .get(..FILE_SCHEME.len())
        .filter(|scheme| scheme.eq_ignore_ascii_case(FILE_SCHEME))
        .map(|_| &s[FILE_SCHEME.len()..])?;

    // The path begins at the host's trailing slash. A payload with no path at
    // all leaves nothing to report.
    let path_start = after_scheme.find('/')?;
    let host = &after_scheme[..path_start];
    let path = &after_scheme[path_start..];

    if !host_is_local(host) {
        tracing::warn!("ignoring OSC 7 for non-local host");
        return None;
    }

    // A query or fragment is not part of the path.
    let path = &path[..path.find(['?', '#']).unwrap_or(path.len())];

    // Native Windows paths arrive as `/C:/...`; drop the leading slash only
    // for that drive-letter shape. WSL shells use ordinary `/home/...` paths
    // even though Automexia itself is a Windows process, and clones need that
    // leading slash for `wsl.exe --cd`.
    let path = if windows
        && path.as_bytes().get(2) == Some(&b':')
        && path.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic)
    {
        &path[1..]
    } else {
        path
    };

    // Checked after decoding, so that no spelling of the separators passes.
    let path = percent_decode(path)?;
    if windows && names_another_machine(&path) {
        tracing::warn!("ignoring OSC 7 for a network folder");
        return None;
    }
    Some(path)
}

/// Whether an OSC 7 host names this machine.
///
/// An empty host is this machine by definition (RFC 8089), which is also the
/// form shells produce from a bare `file://$PWD`.
fn host_is_local(host: &str) -> bool {
    // Tolerate the FQDN root dot.
    let host = host.strip_suffix('.').unwrap_or(host);

    if host.is_empty() || host.eq_ignore_ascii_case("localhost") {
        return true;
    }

    match local_hostname() {
        Some(local) => host.eq_ignore_ascii_case(local),
        // With no hostname to compare against, take the shell at its word
        // rather than dropping the directory outright.
        None => true,
    }
}

/// This machine's hostname, looked up once.
fn local_hostname() -> Option<&'static str> {
    static HOSTNAME: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    HOSTNAME.get_or_init(read_hostname).as_deref()
}

#[cfg(unix)]
fn read_hostname() -> Option<String> {
    // `_POSIX_HOST_NAME_MAX` is 255; the extra byte is for the terminator,
    // which a truncating implementation is not required to write.
    let mut buffer = [0_u8; 256];
    // SAFETY: writing at most `buffer.len()` bytes into a buffer of that size.
    let result = unsafe {
        libc::gethostname(buffer.as_mut_ptr() as *mut libc::c_char, buffer.len())
    };
    if result != 0 {
        return None;
    }

    let end = buffer.iter().position(|byte| *byte == 0)?;
    std::str::from_utf8(&buffer[..end])
        .ok()
        .filter(|hostname| !hostname.is_empty())
        .map(str::to_owned)
}

#[cfg(not(unix))]
fn read_hostname() -> Option<String> {
    // No lookup here, so `host_is_local` falls back to accepting the payload,
    // which is what rio did on every platform before.
    None
}

/// Percent-decode a URL path. Invalid escapes are passed through as written,
/// which is friendlier than dropping the directory over one stray `%`.
fn percent_decode(path: &str) -> Option<String> {
    if !path.contains('%') {
        return Some(path.to_owned());
    }

    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        // Only `%` followed by two hex digits is an escape. `from_str_radix`
        // would accept a leading `+` here, decoding `%+A` to a byte.
        let escape = (bytes[index] == b'%')
            .then(|| {
                let hex = bytes.get(index + 1..index + 3)?;
                let high = (hex[0] as char).to_digit(16)?;
                let low = (hex[1] as char).to_digit(16)?;
                Some((high * 16 + low) as u8)
            })
            .flatten();

        match escape {
            Some(byte) => {
                out.push(byte);
                index += 3;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }

    String::from_utf8(out).ok()
}

/// OSC 8: extract `id=...` from `key=val:key=val` link params.
pub(super) fn parse_hyperlink_id(link_params: &[u8]) -> Option<&str> {
    link_params
        .split(|&b| b == b':')
        .find_map(|kv| kv.strip_prefix(b"id="))
        .and_then(|kv| simd_utf8::from_utf8_fast(kv).ok())
}

/// Construct a [`Hyperlink`] from the link params + URI bytes. Returns
/// `None` for an empty URI (caller should clear the active hyperlink).
pub(super) fn parse_hyperlink(link_params: &[u8], uri_param: &[u8]) -> Option<Hyperlink> {
    let uri = simd_utf8::from_utf8_fast(uri_param).unwrap_or_default();
    if uri.is_empty() {
        return None;
    }
    Some(Hyperlink::new(parse_hyperlink_id(link_params), uri))
}

/// Whether an OSC 9 sub-command (the text before the second `;`) is one of the
/// ConEmu extensions: 1 sleep, 2 message box, 3 tab title, 4 progress, 5-7
/// GuiMacro, 8 environment variable, 9 working directory, 10-12 xterm
/// emulation. Anything else is an iTerm2 notification body.
pub(super) fn is_conemu_subcommand(sub: &[u8]) -> bool {
    matches!(
        sub,
        b"1" | b"2"
            | b"3"
            | b"4"
            | b"5"
            | b"6"
            | b"7"
            | b"8"
            | b"9"
            | b"10"
            | b"11"
            | b"12"
    )
}

/// OSC 9 notification body: everything after `9;`. The parser keeps the
/// payload whole only from the second `;` on (it must see the sub-command to
/// tell 9;4 apart), so a body with a `;` of its own arrives as two params and
/// is joined back here. A part that is not valid UTF-8 reads as empty.
pub(super) fn parse_notification_body(params: &[&[u8]]) -> String {
    params
        .get(1..)
        .unwrap_or_default()
        .iter()
        .map(|part| simd_utf8::from_utf8_fast(part).unwrap_or_default())
        .collect::<Vec<_>>()
        .join(";")
}

/// OSC 9;4 — ConEmu/Windows-Terminal progress reporting.
/// Format: `9;4;<state>;<progress>` (progress optional).
pub(super) fn parse_progress_report(params: &[&[u8]]) -> Option<ProgressReport> {
    if params.len() < 3 || params[1] != b"4" {
        return None;
    }
    let state = match params[2] {
        b"0" => ProgressState::Remove,
        b"1" => ProgressState::Set,
        b"2" => ProgressState::Error,
        b"3" => ProgressState::Indeterminate,
        b"4" => ProgressState::Pause,
        _ => return None,
    };
    let progress = if params.len() >= 4 {
        parse_number(params[3]).map(|p| p.min(100))
    } else {
        None
    };
    Some(ProgressReport { state, progress })
}

/// OSC 10/11/12: dynamic color set/query, applied to consecutive named
/// colors starting at `dynamic_code - 10`.
pub(super) fn parse_dynamic_colors(params: &[&[u8]]) -> Option<Vec<DynamicColorEntry>> {
    if params.len() < 2 {
        return None;
    }
    let base_code = parse_number(params[0])? as u16;
    let mut out = Vec::with_capacity(params.len() - 1);
    for (dynamic_code, param) in (base_code..).zip(params[1..].iter()) {
        // 10 is the first dynamic color (foreground).
        let offset = (dynamic_code as usize).checked_sub(10)?;
        let index_usize = NamedColor::Foreground as usize + offset;
        if index_usize > NamedColor::Cursor as usize {
            return None;
        }
        let index = match offset {
            0 => NamedColor::Foreground,
            1 => NamedColor::Background,
            2 => NamedColor::Cursor,
            _ => return None,
        };
        let spec = if *param == b"?" {
            ColorSpec::Query
        } else if let Some(c) = xparse_color(param) {
            ColorSpec::Set(c)
        } else {
            return None;
        };
        out.push(DynamicColorEntry {
            index,
            dynamic_code,
            spec,
        });
    }
    Some(out)
}

/// OSC 22: mouse cursor icon name.
pub(super) fn parse_mouse_cursor_icon(param: &[u8]) -> Option<CursorIcon> {
    let shape = simd_utf8::from_utf8_lossy_fast(param);
    CursorIcon::from_str(&shape).ok()
}

/// OSC 50: `CursorShape=N` text cursor selector.
pub(super) fn parse_cursor_shape(params: &[&[u8]]) -> Option<CursorShape> {
    if params.len() < 2 || params[1].len() < 13 || params[1][0..12] != *b"CursorShape=" {
        return None;
    }
    match params[1][12] as char {
        '0' => Some(CursorShape::Block),
        '1' => Some(CursorShape::Beam),
        '2' => Some(CursorShape::Underline),
        _ => None,
    }
}

/// OSC 52: clipboard load (`?`) or store (base64 payload).
pub(super) fn parse_clipboard<'a>(params: &[&'a [u8]]) -> Option<ClipboardOp<'a>> {
    if params.len() < 3 {
        return None;
    }
    let kind = *params[1].first().unwrap_or(&b'c');
    Some(if params[2] == b"?" {
        ClipboardOp::Load { kind }
    } else {
        ClipboardOp::Store {
            kind,
            payload: params[2],
        }
    })
}

/// OSC 104: reset palette colors. Empty/omitted parameter list means "all".
pub(super) fn parse_palette_reset(params: &[&[u8]]) -> PaletteReset {
    if params.len() == 1 || params[1].is_empty() {
        return PaletteReset::All;
    }
    let indices = params[1..].iter().filter_map(|p| parse_number(p)).collect();
    PaletteReset::Indices(indices)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc_color_rejects_unsupported_component_widths() {
        for length in 0..=16 {
            if [3, 6, 9, 12].contains(&length) {
                continue;
            }
            let color = format!("#{}", "0".repeat(length));
            assert_eq!(xparse_color(color.as_bytes()), None, "length {length}");
        }
    }

    #[test]
    fn osc_color_rejects_overlong_zero_components() {
        let color = format!("#{}", "0".repeat(51));
        assert_eq!(xparse_color(color.as_bytes()), None);
    }

    #[test]
    fn osc_color_rejects_non_hex_or_incomplete_components() {
        for color in [
            "#+10+20+30",
            "#12 456",
            "#12g456",
            "rgb:+f/f/f",
            "rgb:/f/f",
            "rgb:f//f",
            "rgb:f/f/",
            "rgb:f/f/f/f",
            "rgb:fffff/0/0",
            "rgb:f/f/ f",
            "rgb:ff/ff/é",
            "rgb:ff/ff/0x10",
        ] {
            assert_eq!(xparse_color(color.as_bytes()), None, "{color}");
        }
    }

    #[test]
    fn osc_color_preserves_supported_precision() {
        for (color, expected) in [
            ("#aBc", [0xa0, 0xb0, 0xc0]),
            ("#123456", [0x12, 0x34, 0x56]),
            ("#123456789", [0x12, 0x45, 0x78]),
            ("#123456789aBc", [0x12, 0x56, 0x9a]),
            ("#000000000001", [0, 0, 0]),
            ("rgb:a/B/c", [0xaa, 0xbb, 0xcc]),
            ("rgb:12/34/56", [0x12, 0x34, 0x56]),
            ("rgb:800/fff/000", [127, 255, 0]),
            ("rgb:8000/ffff/0000", [127, 255, 0]),
            ("rgb:f/00/ffff", [255, 0, 255]),
        ] {
            let [r, g, b] = expected;
            assert_eq!(
                xparse_color(color.as_bytes()),
                Some(ColorRgb { r, g, b }),
                "{color}"
            );
        }
    }

    fn cwd(payload: &str) -> Option<String> {
        parse_current_directory(payload.as_bytes())
    }

    #[cfg(not(windows))]
    #[test]
    fn current_directory_from_file_url() {
        // Empty host is the common shape; a named host is informational.
        assert_eq!(cwd("file:///home/user"), Some("/home/user".into()));
        assert_eq!(cwd("file://localhost/home/user"), Some("/home/user".into()));
        assert_eq!(cwd("file:///"), Some("/".into()));

        // Schemes are case-insensitive.
        assert_eq!(cwd("FILE:///home/user"), Some("/home/user".into()));
    }

    #[test]
    fn current_directory_refuses_network_folders_on_windows() {
        let windows =
            |payload: &str| parse_current_directory_on(payload.as_bytes(), true);
        for payload in [
            "file:////server/share",
            "file://localhost//server/share",
            "file:///%5C%5Cserver%5Cshare",
            "file:///%2F%2Fserver%2Fshare",
            "file:///%3F%3F/UNC/server/share",
            "file:////%3F/UNC/server/share",
        ] {
            assert_eq!(windows(payload), None, "{payload}");
        }
        assert_eq!(
            windows("file:////wsl.localhost/Example/home"),
            Some("//wsl.localhost/Example/home".into())
        );
        assert_eq!(windows("file:///C:/work"), Some("C:/work".into()));
        // Elsewhere two slashes are an ordinary local path.
        assert_eq!(
            parse_current_directory_on(b"file:////srv/data", false),
            Some("//srv/data".into())
        );
    }

    #[cfg(windows)]
    #[test]
    fn current_directory_strips_windows_leading_slash() {
        assert_eq!(cwd("file:///C:/Users/user"), Some("C:/Users/user".into()));
        assert_eq!(
            cwd("file:///home/alice/work%20tree"),
            Some("/home/alice/work tree".into())
        );
    }

    #[cfg(unix)]
    #[test]
    fn current_directory_accepts_local_hosts() {
        // Empty host means this machine (RFC 8089), as does localhost.
        assert_eq!(cwd("file:///tmp"), Some("/tmp".into()));
        assert_eq!(cwd("file://localhost/tmp"), Some("/tmp".into()));
        assert_eq!(cwd("file://LOCALHOST/tmp"), Some("/tmp".into()));

        // Our own hostname, as sent by a local shell, in either case and with
        // the FQDN root dot.
        let local = local_hostname().expect("hostname");
        assert_eq!(cwd(&format!("file://{local}/tmp")), Some("/tmp".into()));
        assert_eq!(
            cwd(&format!("file://{}/tmp", local.to_uppercase())),
            Some("/tmp".into())
        );
        assert_eq!(cwd(&format!("file://{local}./tmp")), Some("/tmp".into()));
    }

    #[cfg(unix)]
    #[test]
    fn current_directory_rejects_remote_hosts() {
        // A shell on the far side of an ssh session must not move our cwd.
        assert_eq!(cwd("file://not-this-machine.invalid/tmp"), None);
    }

    #[test]
    fn current_directory_rejects_non_file_payloads() {
        // Another scheme is not a working directory, and a bare path has no
        // scheme to speak of.
        assert_eq!(cwd("http://example.com/home/user"), None);
        assert_eq!(cwd("/home/user"), None);
        assert_eq!(cwd(""), None);

        // No path component at all.
        assert_eq!(cwd("file://localhost"), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn current_directory_percent_decodes() {
        assert_eq!(
            cwd("file:///home/My%20Files"),
            Some("/home/My Files".into())
        );
        // Multi-byte UTF-8 arrives as a run of escapes.
        assert_eq!(
            cwd("file:///home/%E1%BF%AC%CF%8C%CE%B4%CE%BF%CF%82"),
            Some("/home/Ῥόδος".into())
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn current_directory_keeps_malformed_escapes() {
        // A stray or truncated `%` is shown as sent rather than discarded.
        assert_eq!(cwd("file:///home/100%"), Some("/home/100%".into()));
        assert_eq!(cwd("file:///home/a%zz"), Some("/home/a%zz".into()));
        assert_eq!(cwd("file:///home/a%2"), Some("/home/a%2".into()));
    }

    #[cfg(not(windows))]
    #[test]
    fn current_directory_ignores_query_and_fragment() {
        assert_eq!(cwd("file:///home/user?x=1"), Some("/home/user".into()));
        assert_eq!(cwd("file:///home/user#frag"), Some("/home/user".into()));
    }

    #[cfg(not(windows))]
    #[test]
    fn current_directory_rejects_non_hex_escapes() {
        // `from_str_radix` accepts a leading sign, so `%+A` must not decode.
        assert_eq!(cwd("file:///home/a%+A"), Some("/home/a%+A".into()));
        assert_eq!(cwd("file:///home/a% 1"), Some("/home/a% 1".into()));
    }

    #[test]
    fn current_directory_rejects_invalid_utf8_escapes() {
        // Decoding must still yield valid UTF-8.
        assert_eq!(cwd("file:///home/%FF%FE"), None);
    }

    /// The unit tests above call the helper directly; this drives a real
    /// terminal through the parser so the OSC 7 wiring is covered too.
    #[cfg(not(windows))]
    #[test]
    fn osc7_sets_current_directory_end_to_end() {
        use crate::ansi::CursorShape;
        use crate::crosswords::{Crosswords, CrosswordsSize};
        use crate::event::{VoidListener, WindowId};
        use crate::performer::handler::Processor;

        let mut term = Crosswords::new(
            CrosswordsSize::new(20, 5),
            CursorShape::Block,
            VoidListener,
            WindowId::from(0),
            0,
            10,
        );
        let mut processor = Processor::default();

        processor.advance(&mut term, b"\x1b]7;file:///home/My%20Files\x1b\\");
        assert_eq!(
            term.current_directory.as_deref(),
            Some(std::path::Path::new("/home/My Files"))
        );

        // A directory on someone else's machine leaves ours in place.
        processor.advance(
            &mut term,
            b"\x1b]7;file://not-this-machine.invalid/tmp\x1b\\",
        );
        assert_eq!(
            term.current_directory.as_deref(),
            Some(std::path::Path::new("/home/My Files"))
        );
    }
}
