//! Jump hosts and key files the way a person writes them.
//!
//! Turns `bastion, ops@edge.example.com:2200` and `~/.ssh/id_web` into the
//! checked values a saved connection holds. It opens no file and resolves no
//! name.
use super::direct_openssh::LiteralPreparationError;
use automexia_connectivity::connections::{
    validate_jump_route, validate_key_file, ConnectionModelErrorCode,
    ConnectionProfileV1, TransportDescriptor, MAX_DIRECT_OPENSSH_JUMPS,
    MAX_DIRECT_OPENSSH_ROUTE_BYTES,
};
use std::net::Ipv6Addr;
use std::path::Path;

/// The longest jump host text, in bytes.
pub(super) const MAX_JUMP_TEXT_BYTES: usize = MAX_DIRECT_OPENSSH_ROUTE_BYTES;

/// Read a list of jump hosts, first one first, separated by commas or spaces.
/// Each is `[user@]host[:port]`, an OpenSSH alias or an `ssh://` address.
pub(super) fn parse_jumps(text: &str) -> Result<Vec<String>, LiteralPreparationError> {
    let jumps = text
        .split(|character: char| character == ',' || character.is_whitespace())
        .filter(|jump| !jump.is_empty())
        // One more than the limit is enough to see that it was passed.
        .take(MAX_DIRECT_OPENSSH_JUMPS + 1)
        .map(|jump| {
            let jump = jump
                .strip_prefix("ssh://")
                .map_or(jump, |rest| rest.strip_suffix('/').unwrap_or(rest));
            // `ssh` wants brackets around an IPv6 address here and nowhere else.
            if jump.parse::<Ipv6Addr>().is_ok() {
                format!("[{jump}]")
            } else {
                jump.to_owned()
            }
        })
        .collect::<Vec<_>>();
    check_jumps(&jumps)?;
    Ok(jumps)
}

/// Check jump hosts that were read already.
pub(super) fn check_jumps(jumps: &[String]) -> Result<(), LiteralPreparationError> {
    validate_jump_route(jumps).map_err(|error| match error.code {
        ConnectionModelErrorCode::LimitExceeded => {
            LiteralPreparationError::TooManyJumpHosts
        }
        _ => LiteralPreparationError::UnsafeJumpHost,
    })
}

/// Replace a saved connection's name with its address, and with the servers it
/// goes through itself. `ssh` does not know the names of saved connections.
/// What `saved` does not know stays as it is: an address or an OpenSSH alias.
pub(super) fn through_saved<'a>(
    jumps: Vec<String>,
    saved: impl Fn(&str) -> Option<&'a ConnectionProfileV1>,
) -> Result<Vec<String>, LiteralPreparationError> {
    let mut route = Vec::with_capacity(jumps.len());
    for jump in jumps {
        match saved(&jump).map(|profile| (&profile.transport, &profile.public_target)) {
            Some((TransportDescriptor::OpenSshExplicit { proxy_jump, .. }, address)) => {
                route.extend(proxy_jump.iter().cloned());
                route.push(address.clone());
            }
            _ => route.push(jump),
        }
    }
    check_jumps(&route)?;
    Ok(route)
}

/// Whether paths here are written with backslashes.
const BACKSLASH_PATHS: bool = std::path::MAIN_SEPARATOR == '\\';

/// Where a key file that is not a whole path is looked for.
#[derive(Clone, Copy, Debug)]
pub(super) enum KeyFolder<'a> {
    /// The folder a command was typed in.
    Current(&'a Path),
    /// OpenSSH's own folder, for a bare file name typed where there is no
    /// current folder.
    OpenSsh,
}

/// The key file path to store: from the home folder where it is inside it, so
/// it holds no account name, and otherwise whole.
pub(super) fn settle_key_file(
    text: &str,
    folder: KeyFolder<'_>,
) -> Result<String, LiteralPreparationError> {
    settle(text, folder, dirs::home_dir().as_deref(), BACKSLASH_PATHS)
}

fn settle(
    text: &str,
    folder: KeyFolder<'_>,
    home: Option<&Path>,
    windows: bool,
) -> Result<String, LiteralPreparationError> {
    let path = plain(text, windows);
    let absolute = |path: &str| {
        path.starts_with('/')
            || windows
                && path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && path.get(1..3) == Some(":/")
    };
    let text_of = |folder: &Path| {
        folder
            .to_str()
            .map(|folder| plain(folder, windows))
            .filter(|folder| absolute(folder))
    };
    let whole = if path.starts_with('~') || absolute(&path) {
        path
    } else {
        let relative = path.strip_prefix("./").unwrap_or(&path);
        match folder {
            KeyFolder::Current(folder) => {
                let folder =
                    text_of(folder).ok_or(LiteralPreparationError::UnsafeKeyFile)?;
                format!("{}/{relative}", folder.trim_end_matches('/'))
            }
            KeyFolder::OpenSsh if relative.contains('/') => {
                return Err(LiteralPreparationError::RelativeKeyFile);
            }
            KeyFolder::OpenSsh => format!("~/.ssh/{relative}"),
        }
    };
    let shortened = home.and_then(text_of).and_then(|home| {
        let home = home.trim_end_matches('/');
        let (start, rest) = whole.split_at_checked(home.len())?;
        let inside = !home.is_empty()
            && rest.starts_with('/')
            && (start == home || windows && start.eq_ignore_ascii_case(home));
        inside.then(|| format!("~{rest}"))
    });
    let whole = shortened.unwrap_or(whole);
    check_key_file(&whole)?;
    Ok(whole)
}

pub(super) fn check_key_file(path: &str) -> Result<(), LiteralPreparationError> {
    validate_key_file(path).map_err(|_| LiteralPreparationError::UnsafeKeyFile)
}

/// A path without the quotes around it, with forward slashes, which every
/// OpenSSH client reads, and with `~` for the ways to write the home folder that
/// only one shell or only `ssh_config` would expand.
pub(super) fn plain_key_file(text: &str) -> String {
    plain(text, BACKSLASH_PATHS)
}

fn plain(text: &str, windows: bool) -> String {
    const HOME: [&str; 5] = [
        "%d",
        "$HOME",
        "${HOME}",
        "$env:USERPROFILE",
        "%USERPROFILE%",
    ];
    let text = text.trim();
    let text = ['"', '\'']
        .iter()
        .find_map(|quote| text.strip_prefix(*quote)?.strip_suffix(*quote))
        .unwrap_or(text);
    let path = if windows {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    };
    HOME.iter()
        .find_map(|home| {
            let (start, rest) = path.split_at_checked(home.len())?;
            (start.eq_ignore_ascii_case(home) && rest.starts_with('/'))
                .then(|| format!("~{rest}"))
        })
        .unwrap_or(path)
}

#[cfg(test)]
mod tests;
