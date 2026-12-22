//! Compact port-forward notation for the saved-connection editor.
//!
//! One text field holds every forward of a saved connection, written the way
//! `ssh -L`, `-R` and `-D` take them, with a leading letter for the kind:
//!
//! * `L8080:db.internal:5432` listens on this computer and reaches the host
//!   from the server (`ssh -L`).
//! * `R9000:localhost:3000` listens on the server and reaches a host from this
//!   computer (`ssh -R`).
//! * `D1080` starts a SOCKS proxy on this computer (`ssh -D`).
//!
//! Entries are separated by spaces or commas. A leading `-` and a space after
//! the letter are accepted, so a pasted `-L 8080:db.internal:5432` works.
//! Every listener binds to loopback; the editor never offers a wider bind. This
//! module is pure: it parses text into typed definitions and formats them
//! back, and owns no I/O, process, or listener authority.
use automexia_connectivity::connections::{
    TunnelDefinitionV1, TunnelKind, MAX_DIRECT_OPENSSH_TUNNEL_HOST_BYTES,
    MAX_TUNNELS_PER_PROFILE,
};
use std::{
    collections::BTreeSet,
    net::{IpAddr, Ipv6Addr},
};

/// Longest accepted notation. Thirty-two entries of the longest shape fit.
pub const MAX_FORWARDS_TEXT_BYTES: usize = 1536;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ForwardError {
    TooMany,
    UnknownKind,
    MissingSpec,
    BadShape,
    BadPort,
    BadHost,
    Duplicate,
}

impl ForwardError {
    /// One short, fixed sentence that says what to change.
    pub const fn diagnostic(self) -> &'static str {
        match self {
            Self::TooMany => "Too many port forwards. A connection holds at most 32.",
            Self::UnknownKind => {
                "Start each forward with L (local), R (remote) or D (SOCKS), for example L8080:db.internal:5432."
            }
            Self::MissingSpec => {
                "A port forward is missing its ports. Write L8080:host:5432, R9000:host:3000 or D1080."
            }
            Self::BadShape => {
                "Write L and R forwards as PORT:HOST:PORT and D forwards as just a PORT."
            }
            Self::BadPort => {
                "Forward ports are numbers from 1 to 65535. Listeners always bind to loopback, so there is no bind address."
            }
            Self::BadHost => {
                "A forward host is a name or IP address. Write IPv6 addresses in [brackets]."
            }
            Self::Duplicate => "Two forwards listen on the same port. Use each port once.",
        }
    }
}

/// The listener binds here whatever the text says; matches the loopback the
/// model's own constructors use.
const LOOPBACK: &str = "127.0.0.1";

fn kind_letter(kind: TunnelKind) -> char {
    match kind {
        TunnelKind::Local => 'L',
        TunnelKind::Remote => 'R',
        TunnelKind::Dynamic => 'D',
    }
}

fn parse_port(value: &str) -> Result<u16, ForwardError> {
    // `u16::from_str` also takes a leading `+`; the notation does not.
    if value.is_empty()
        || value.len() > 5
        || !value.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(ForwardError::BadPort);
    }
    value
        .parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or(ForwardError::BadPort)
}

/// Mirror of the model's destination rule, so a refusal names the field here
/// instead of surfacing as a generic save error. The model validates again on
/// save; this only has to be no looser than it.
fn canonical_host(value: &str) -> Result<String, ForwardError> {
    let host = match value.strip_prefix('[') {
        Some(inner) => {
            let inner = inner.strip_suffix(']').ok_or(ForwardError::BadHost)?;
            return inner
                .parse::<Ipv6Addr>()
                .map(|address| address.to_string())
                .map_err(|_| ForwardError::BadHost);
        }
        None => value,
    };
    if host.is_empty()
        || host.len() > MAX_DIRECT_OPENSSH_TUNNEL_HOST_BYTES
        || host.starts_with('-')
        || host.contains("..")
        || host.contains(':')
    {
        return Err(ForwardError::BadHost);
    }
    if let Ok(address) = host.parse::<IpAddr>() {
        return Ok(address.to_string());
    }
    if !host
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
    {
        return Err(ForwardError::BadHost);
    }
    Ok(host.to_ascii_lowercase())
}

fn parse_entry(
    kind: TunnelKind,
    spec: &str,
    index: usize,
) -> Result<TunnelDefinitionV1, ForwardError> {
    let id = format!("forward-{}", index + 1);
    if kind == TunnelKind::Dynamic {
        if spec.contains(':') {
            return Err(ForwardError::BadShape);
        }
        return Ok(TunnelDefinitionV1::dynamic_loopback(id, parse_port(spec)?));
    }
    let (listen, rest) = spec.split_once(':').ok_or(ForwardError::BadShape)?;
    let (host, destination_port) = rest.rsplit_once(':').ok_or(ForwardError::BadShape)?;
    let listen_port = parse_port(listen)?;
    let destination_port = parse_port(destination_port)?;
    let host = canonical_host(host)?;
    Ok(match kind {
        TunnelKind::Remote => {
            TunnelDefinitionV1::remote_loopback(id, listen_port, host, destination_port)
        }
        _ => TunnelDefinitionV1::local_loopback(id, listen_port, host, destination_port),
    })
}

/// Parse the notation into typed definitions with stable `forward-N` ids.
/// Empty text is no forwards.
pub fn parse_forwards(text: &str) -> Result<Vec<TunnelDefinitionV1>, ForwardError> {
    let mut tokens = text
        .split(|character: char| character.is_whitespace() || character == ',')
        .filter(|token| !token.is_empty());
    let mut tunnels = Vec::new();
    while let Some(token) = tokens.next() {
        let token = token.strip_prefix('-').unwrap_or(token);
        let mut characters = token.chars();
        let kind = match characters.next() {
            Some('L' | 'l') => TunnelKind::Local,
            Some('R' | 'r') => TunnelKind::Remote,
            Some('D' | 'd') => TunnelKind::Dynamic,
            _ => return Err(ForwardError::UnknownKind),
        };
        let inline = characters.as_str();
        let spec = if inline.is_empty() {
            tokens.next().ok_or(ForwardError::MissingSpec)?
        } else {
            inline
        };
        if tunnels.len() >= MAX_TUNNELS_PER_PROFILE {
            return Err(ForwardError::TooMany);
        }
        tunnels.push(parse_entry(kind, spec, tunnels.len())?);
    }
    let mut listeners = BTreeSet::new();
    for tunnel in &tunnels {
        // A remote listener lives on the server, so it never collides with a
        // local one on the same number.
        if !listeners.insert((tunnel.kind == TunnelKind::Remote, tunnel.listen_port)) {
            return Err(ForwardError::Duplicate);
        }
    }
    Ok(tunnels)
}

/// Write definitions in the notation, or `None` when any of them says more than
/// the notation can, such as a wider bind address; those stay out of the
/// editor so saving never rewrites them.
pub fn format_forwards(tunnels: &[TunnelDefinitionV1]) -> Option<String> {
    let mut text = String::new();
    for tunnel in tunnels {
        if !text.is_empty() {
            text.push(' ');
        }
        text.push(kind_letter(tunnel.kind));
        text.push_str(&tunnel.listen_port.to_string());
        if tunnel.kind != TunnelKind::Dynamic {
            let host = tunnel.destination_host.as_deref()?;
            let port = tunnel.destination_port?;
            if host.parse::<Ipv6Addr>().is_ok() {
                text.push_str(&format!(":[{host}]:{port}"));
            } else {
                text.push_str(&format!(":{host}:{port}"));
            }
        }
    }
    // Round trip is the proof: anything the notation would change on the way
    // back (bind address, lifetime, schema, host spelling) is not editable.
    let parsed = parse_forwards(&text).ok()?;
    let same = parsed.len() == tunnels.len()
        && parsed.iter().zip(tunnels).all(|(parsed, original)| {
            TunnelDefinitionV1 {
                id: original.id.clone(),
                ..parsed.clone()
            } == *original
        })
        && tunnels.iter().all(|tunnel| tunnel.bind_address == LOOPBACK);
    same.then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_connectivity::connections::TunnelLifetime;

    fn one(text: &str) -> TunnelDefinitionV1 {
        let mut tunnels = parse_forwards(text).unwrap();
        assert_eq!(tunnels.len(), 1, "{text:?}");
        tunnels.remove(0)
    }

    #[test]
    fn each_kind_parses_to_a_loopback_definition() {
        let local = one("L8080:db.internal:5432");
        assert_eq!(local.kind, TunnelKind::Local);
        assert_eq!(local.bind_address, LOOPBACK);
        assert_eq!(local.listen_port, 8080);
        assert_eq!(local.destination_host.as_deref(), Some("db.internal"));
        assert_eq!(local.destination_port, Some(5432));
        assert_eq!(local.lifetime, TunnelLifetime::Session);
        assert_eq!(local.id, "forward-1");

        let remote = one("R9000:localhost:3000");
        assert_eq!(remote.kind, TunnelKind::Remote);
        assert_eq!(remote.destination_host.as_deref(), Some("localhost"));

        let socks = one("D1080");
        assert_eq!(socks.kind, TunnelKind::Dynamic);
        assert_eq!(socks.listen_port, 1080);
        assert_eq!(socks.destination_host, None);
        assert_eq!(socks.destination_port, None);
    }

    #[test]
    fn pasted_ssh_spellings_and_separators_are_accepted() {
        let expected = parse_forwards("L8080:db:5432 D1080").unwrap();
        for text in [
            "l8080:db:5432 d1080",
            "-L8080:db:5432 -D1080",
            "-L 8080:db:5432 -D 1080",
            "L 8080:db:5432, D 1080",
            "  L8080:db:5432,,D1080  ",
            "L8080:DB:5432\tD1080",
        ] {
            assert_eq!(parse_forwards(text).unwrap(), expected, "{text:?}");
        }
        assert_eq!(expected[0].id, "forward-1");
        assert_eq!(expected[1].id, "forward-2");
        assert!(parse_forwards("").unwrap().is_empty());
        assert!(parse_forwards(" , ").unwrap().is_empty());
    }

    #[test]
    fn hosts_are_canonical_and_ipv6_needs_brackets() {
        assert_eq!(
            one("L8080:[2001:DB8::1]:80").destination_host.as_deref(),
            Some("2001:db8::1")
        );
        assert_eq!(
            one("L8080:192.0.2.10:80").destination_host.as_deref(),
            Some("192.0.2.10")
        );
        assert_eq!(
            parse_forwards("L8080:2001:db8::1:80"),
            Err(ForwardError::BadHost)
        );
    }

    #[test]
    fn refusals_name_what_to_change() {
        for (text, error) in [
            ("X8080:db:5432", ForwardError::UnknownKind),
            ("8080:db:5432", ForwardError::UnknownKind),
            ("--L8080:db:5432", ForwardError::UnknownKind),
            ("L", ForwardError::MissingSpec),
            ("D", ForwardError::MissingSpec),
            ("L8080", ForwardError::BadShape),
            ("L8080:5432", ForwardError::BadShape),
            ("D1080:db:5432", ForwardError::BadShape),
            ("D127.0.0.1:1080", ForwardError::BadShape),
            ("L0:db:5432", ForwardError::BadPort),
            ("L8080:db:0", ForwardError::BadPort),
            ("L65536:db:5432", ForwardError::BadPort),
            ("L+80:db:5432", ForwardError::BadPort),
            ("L-80:db:5432", ForwardError::BadPort),
            ("L8080:db:http", ForwardError::BadPort),
            ("D0", ForwardError::BadPort),
            // A bind address is not part of the notation.
            ("L127.0.0.1:8080:db:5432", ForwardError::BadPort),
            ("L8080::5432", ForwardError::BadHost),
            ("L8080:-oProxyCommand=x:22", ForwardError::BadHost),
            ("L8080:a..b:22", ForwardError::BadHost),
            ("L8080:db name:22", ForwardError::BadShape),
            ("L8080:dé:22", ForwardError::BadHost),
            ("L8080:[::1:22", ForwardError::BadHost),
            ("L8080:[db]:22", ForwardError::BadHost),
            ("L8080:db:22 L8080:other:23", ForwardError::Duplicate),
            ("D1080 D1080", ForwardError::Duplicate),
        ] {
            assert_eq!(parse_forwards(text), Err(error), "{text:?}");
            assert!(!error.diagnostic().is_empty());
        }
        // The same number on different sides is two different listeners.
        assert_eq!(parse_forwards("L8080:db:22 R8080:db:22").unwrap().len(), 2);
    }

    #[test]
    fn host_length_and_count_are_bounded() {
        let long = "a".repeat(MAX_DIRECT_OPENSSH_TUNNEL_HOST_BYTES + 1);
        assert_eq!(
            parse_forwards(&format!("L8080:{long}:22")),
            Err(ForwardError::BadHost)
        );
        let at_limit = (0..MAX_TUNNELS_PER_PROFILE)
            .map(|n| format!("D{}", 2000 + n))
            .collect::<Vec<_>>()
            .join(" ");
        assert_eq!(
            parse_forwards(&at_limit).unwrap().len(),
            MAX_TUNNELS_PER_PROFILE
        );
        assert_eq!(
            parse_forwards(&format!("{at_limit} D3000")),
            Err(ForwardError::TooMany)
        );
        assert!(at_limit.len() <= MAX_FORWARDS_TEXT_BYTES);
    }

    #[test]
    fn formatting_round_trips_and_is_stable() {
        let text =
            "L8080:db.internal:5432 R9000:localhost:3000 D1080 L8081:[2001:db8::1]:80";
        let tunnels = parse_forwards(text).unwrap();
        assert_eq!(format_forwards(&tunnels).as_deref(), Some(text));
        assert_eq!(format_forwards(&[]).as_deref(), Some(""));
        // Parsing the formatted text again changes nothing.
        let again = parse_forwards(&format_forwards(&tunnels).unwrap()).unwrap();
        assert_eq!(again, tunnels);
    }

    #[test]
    fn a_definition_the_notation_cannot_say_is_not_editable() {
        let mut wide = parse_forwards("L8080:db:22").unwrap();
        wide[0].bind_address = "0.0.0.0".into();
        assert_eq!(format_forwards(&wide), None);
        let mut other_loopback = parse_forwards("D1080").unwrap();
        other_loopback[0].bind_address = "::1".into();
        assert_eq!(format_forwards(&other_loopback), None);
        let mut missing = parse_forwards("L8080:db:22").unwrap();
        missing[0].destination_port = None;
        assert_eq!(format_forwards(&missing), None);
        let mut spelling = parse_forwards("L8080:db:22").unwrap();
        spelling[0].destination_host = Some("DB".into());
        assert_eq!(format_forwards(&spelling), None);
    }
}
