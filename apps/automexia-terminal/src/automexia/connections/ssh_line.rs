//! Reads the `ssh` command line a person already has.
//!
//! A server usually arrives as text: `ssh -p 2222 deploy@web.example.com` from a
//! runbook, a cloud console or a colleague. This module turns that line into the
//! typed fields a saved connection holds, so nothing has to be taken apart by
//! hand. It is pure: it never runs, resolves or stores anything, and every field
//! passes the same validator as when it is typed into the Connection Hub.
//!
//! Jump hosts and a key file are kept. Other options that would change *where*
//! the connection goes (a proxy command, a private configuration file) are
//! refused, because a saved copy without them would reach another machine.
//! Options that only change *how* the session behaves are left out and reported.
use super::direct_openssh::{
    parse_literal_direct_openssh_port, split_literal_destination,
    validate_literal_direct_openssh_destination, validate_literal_direct_openssh_user,
    LiteralPreparationError,
};
use super::forward_spec::{parse_forwards, ForwardError, MAX_FORWARDS_TEXT_BYTES};
use super::server_access::{check_key_file, parse_jumps, plain_key_file};
use automexia_connectivity::connections::TunnelDefinitionV1;

/// The longest line that is read at all.
pub const MAX_SSH_LINE_BYTES: usize = 4096;
/// More words than any hand-written `ssh` line needs.
const MAX_SSH_LINE_WORDS: usize = 128;

/// `ssh` options that take no value, and those that take one.
const PLAIN_OPTIONS: &str = "46AaCfGgKkMNnqsTtVvXxYy";
const VALUE_OPTIONS: &str = "BbcDEeFIiJLlmOoPpQRSWw";

/// One server read from a line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshLine {
    pub host: String,
    pub user: Option<String>,
    pub port: Option<u16>,
    /// The servers it goes through, first one first.
    pub jumps: Vec<String>,
    /// The key file as the line names it, which may depend on its folder.
    pub key_file: Option<String>,
    pub forwards: Vec<TunnelDefinitionV1>,
    /// Options that a saved connection does not keep, by name only.
    pub left_out: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshLineError {
    TooLong,
    BadText,
    UnclosedQuote,
    MissingDestination,
    Destination(LiteralPreparationError),
    Forward(ForwardError),
    ProxyCommand,
    PrivateConfiguration,
    RemoteCommand,
    MissingValue,
    UnknownOption,
}

impl SshLineError {
    /// One short, fixed sentence that says what to change. It never repeats the
    /// pasted text.
    pub const fn diagnostic(self) -> &'static str {
        match self {
            Self::TooLong => "That line is too long. Paste one ssh command.",
            Self::BadText => {
                "That line has characters an ssh command cannot hold. Copy it again as plain text."
            }
            Self::UnclosedQuote => "A quote in that line is never closed.",
            Self::MissingDestination => {
                "There is no server in that line. Write a host such as web.example.com, or paste a whole ssh command."
            }
            Self::Destination(error) => error.diagnostic(),
            Self::Forward(error) => error.diagnostic(),
            Self::ProxyCommand => {
                "That line goes through a proxy command, which a saved server cannot hold. Use a jump host with -J, or give it a Host block in your OpenSSH configuration and open it by that name."
            }
            Self::PrivateConfiguration => {
                "That line uses its own configuration file, which a saved server cannot hold. Use the address it stands for."
            }
            Self::RemoteCommand => {
                "That line also runs a command on the server. Save only the server, and give the command when you open it."
            }
            Self::MissingValue => "An option at the end of that line is missing its value.",
            Self::UnknownOption => "That line has an option ssh does not know.",
        }
    }
}

/// Split a line into words the way a POSIX shell does for plain text: quotes
/// group words and a backslash escapes a blank, a quote or itself. Nothing is
/// expanded. Any other backslash is kept, so a Windows path survives.
pub fn split_words(line: &str) -> Result<Vec<String>, SshLineError> {
    if line.len() > MAX_SSH_LINE_BYTES {
        return Err(SshLineError::TooLong);
    }
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut quote: Option<char> = None;
    let mut characters = line.chars().peekable();
    while let Some(character) = characters.next() {
        if character.is_control() && !character.is_ascii_whitespace() {
            return Err(SshLineError::BadText);
        }
        match (quote, character) {
            (Some(open), _) if character == open => quote = None,
            (None, '\'' | '"') => {
                quote = Some(character);
                started = true;
            }
            (Some('\''), _) => word.push(character),
            (_, '\\') => match characters.peek().copied() {
                // A line continued with a backslash is one line.
                Some('\n' | '\r') if quote.is_none() => {}
                Some(next)
                    if matches!(next, '\\' | '"')
                        || quote.is_none() && matches!(next, ' ' | '\t' | '\'') =>
                {
                    word.push(next);
                    started = true;
                    characters.next();
                }
                _ => {
                    word.push('\\');
                    started = true;
                }
            },
            (None, _) if character.is_whitespace() => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            _ => {
                word.push(character);
                started = true;
            }
        }
        if words.len() > MAX_SSH_LINE_WORDS {
            return Err(SshLineError::TooLong);
        }
    }
    if quote.is_some() {
        return Err(SshLineError::UnclosedQuote);
    }
    if started {
        words.push(word);
    }
    Ok(words)
}

/// Whether a word starts an `ssh` command: `ssh`, `ssh.exe` or a path to either.
pub fn names_ssh(word: &str) -> bool {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    name.eq_ignore_ascii_case("ssh") || name.eq_ignore_ascii_case("ssh.exe")
}

/// The words without a copied prompt sign and without `ssh` itself.
pub fn without_program(words: &[String]) -> &[String] {
    let words = match words {
        [sign, program, ..]
            if matches!(sign.as_str(), "$" | "%" | "#" | ">") && names_ssh(program) =>
        {
            &words[1..]
        }
        _ => words,
    };
    match words {
        [program, rest @ ..] if names_ssh(program) => rest,
        _ => words,
    }
}

#[derive(Default)]
struct Reading {
    destination: Option<String>,
    user: Option<String>,
    port: Option<String>,
    jumps: Option<String>,
    key_file: Option<String>,
    forwards: String,
    left_out: Vec<String>,
}

impl Reading {
    fn leave_out(&mut self, option: String) {
        if !self.left_out.contains(&option) {
            self.left_out.push(option);
        }
    }

    /// `ssh` keeps the first value it sees for an option.
    fn user(&mut self, value: &str) {
        self.user.get_or_insert_with(|| value.to_owned());
    }

    fn port(&mut self, value: &str) {
        self.port.get_or_insert_with(|| value.to_owned());
    }

    fn jumps(&mut self, value: &str) {
        self.jumps.get_or_insert_with(|| value.to_owned());
    }

    /// `ssh` tries every key file it is given; a saved connection holds one.
    fn key_file(&mut self, value: &str, option: &str) {
        if self.key_file.is_some() {
            self.leave_out(format!("another {option}"));
        } else {
            self.key_file = Some(plain_key_file(value));
        }
    }

    fn forward(&mut self, kind: char, spec: &str) -> Result<(), SshLineError> {
        // A saved forward always binds to loopback, so a loopback bind address
        // adds nothing. Any other one is refused by the forward parser.
        let fields = spec.matches(':').count();
        let spec = ["localhost:", "127.0.0.1:"]
            .iter()
            .find_map(|bind| spec.strip_prefix(bind))
            .filter(|_| fields == if kind == 'D' { 1 } else { 3 })
            .unwrap_or(spec);
        if self.forwards.len() + spec.len() + 2 > MAX_FORWARDS_TEXT_BYTES {
            return Err(SshLineError::Forward(ForwardError::TooMany));
        }
        if spec.contains(|c: char| c.is_whitespace() || c == ',') {
            return Err(SshLineError::Forward(ForwardError::BadShape));
        }
        self.forwards.push(kind);
        self.forwards.push_str(spec);
        self.forwards.push(' ');
        Ok(())
    }

    /// `-o Name=value` or `-o "Name value"`.
    fn named(&mut self, text: &str) -> Result<(), SshLineError> {
        let (name, value) = text
            .split_once(|c: char| c == '=' || c.is_whitespace())
            .ok_or(SshLineError::MissingValue)?;
        let value = value.trim_start_matches(|c: char| c == '=' || c.is_whitespace());
        if name.is_empty()
            || name.len() > 64
            || !name.bytes().all(|byte| byte.is_ascii_alphanumeric())
        {
            return Err(SshLineError::UnknownOption);
        }
        if name.eq_ignore_ascii_case("port") {
            self.port(value);
        } else if name.eq_ignore_ascii_case("user") {
            self.user(value);
        } else if name.eq_ignore_ascii_case("proxyjump") {
            self.jumps(value);
        } else if ["proxycommand", "proxyusefdpass"]
            .iter()
            .any(|route| name.eq_ignore_ascii_case(route))
        {
            if !value.eq_ignore_ascii_case("none") {
                return Err(SshLineError::ProxyCommand);
            }
        } else if name.eq_ignore_ascii_case("hostname") {
            // The name after it would be an alias for another address.
            return Err(SshLineError::PrivateConfiguration);
        } else if name.eq_ignore_ascii_case("remotecommand") {
            return Err(SshLineError::RemoteCommand);
        } else if name.eq_ignore_ascii_case("identityfile") {
            self.key_file(value, "-o IdentityFile");
        } else {
            self.leave_out(format!("-o {name}"));
        }
        Ok(())
    }

    fn value(&mut self, option: char, value: &str) -> Result<(), SshLineError> {
        match option {
            'p' => self.port(value),
            'l' => self.user(value),
            'L' | 'R' | 'D' => self.forward(option, value)?,
            'o' => self.named(value)?,
            'J' => self.jumps(value),
            'i' => self.key_file(value, "-i"),
            'W' => return Err(SshLineError::ProxyCommand),
            'F' => return Err(SshLineError::PrivateConfiguration),
            _ => self.leave_out(format!("-{option}")),
        }
        Ok(())
    }

    /// One word of options, such as `-v`, `-tt`, `-p2222` or `-vp`. Returns the
    /// option that still waits for its value in the next word.
    fn options(&mut self, word: &str) -> Result<Option<char>, SshLineError> {
        let mut letters = word.chars();
        letters.next();
        while let Some(option) = letters.next() {
            if PLAIN_OPTIONS.contains(option) {
                self.leave_out(format!("-{option}"));
            } else if VALUE_OPTIONS.contains(option) {
                let attached = letters.as_str();
                if attached.is_empty() {
                    return Ok(Some(option));
                }
                self.value(option, attached)?;
                return Ok(None);
            } else {
                return Err(SshLineError::UnknownOption);
            }
        }
        Ok(None)
    }

    fn finish(self) -> Result<SshLine, SshLineError> {
        let destination = self.destination.ok_or(SshLineError::MissingDestination)?;
        let plain = destination
            .strip_prefix("ssh://")
            .map(|rest| rest.strip_suffix('/').unwrap_or(rest))
            .unwrap_or(&destination);
        let (host, user, port) = match split_literal_destination(plain) {
            Some(parts) => (parts.host, parts.user, parts.port),
            None => {
                // A user that does not pass is a clearer refusal than a host
                // with an `@` in it.
                if let Some((user, _)) = plain.split_once('@') {
                    validate_literal_direct_openssh_user(user)
                        .map_err(SshLineError::Destination)?;
                }
                (plain.to_owned(), None, None)
            }
        };
        validate_literal_direct_openssh_destination(&host)
            .map_err(SshLineError::Destination)?;
        // The user in the address wins over `-l`, as it does for ssh; for the
        // port the option wins.
        let user = user.or(self.user).filter(|user| !user.is_empty());
        if let Some(user) = &user {
            validate_literal_direct_openssh_user(user)
                .map_err(SshLineError::Destination)?;
        }
        let port = match self.port.or(port) {
            Some(port) => parse_literal_direct_openssh_port(&port)
                .and_then(|port| port.ok_or(LiteralPreparationError::InvalidPort))
                .map(Some)
                .map_err(SshLineError::Destination)?,
            None => None,
        };
        let jumps = match self.jumps.as_deref() {
            None => Vec::new(),
            Some(jumps) if jumps.eq_ignore_ascii_case("none") => Vec::new(),
            Some(jumps) => parse_jumps(jumps).map_err(SshLineError::Destination)?,
        };
        let mut left_out = self.left_out;
        if let Some(path) = &self.key_file {
            check_key_file(path).map_err(SshLineError::Destination)?;
            // A connection with a key file always offers only that one.
            left_out.retain(|option| !option.eq_ignore_ascii_case("-o IdentitiesOnly"));
        }
        Ok(SshLine {
            host,
            user,
            port,
            jumps,
            key_file: self.key_file,
            forwards: parse_forwards(&self.forwards).map_err(SshLineError::Forward)?,
            left_out,
        })
    }
}

/// Read one server from the words of an `ssh` command, or from an address alone.
pub fn parse_words(words: &[String]) -> Result<SshLine, SshLineError> {
    if words.len() > MAX_SSH_LINE_WORDS
        || words.iter().map(String::len).sum::<usize>() > MAX_SSH_LINE_BYTES
    {
        return Err(SshLineError::TooLong);
    }
    let mut reading = Reading::default();
    let mut words = without_program(words).iter();
    let mut options = true;
    while let Some(word) = words.next() {
        if options && word == "--" {
            options = false;
        } else if options && word.len() > 1 && word.starts_with('-') {
            if let Some(option) = reading.options(word)? {
                let value = words.next().ok_or(SshLineError::MissingValue)?;
                reading.value(option, value)?;
            }
        } else if reading.destination.is_none() {
            // ssh reads more options after the destination.
            reading.destination = Some(word.clone());
            options = true;
        } else {
            return Err(SshLineError::RemoteCommand);
        }
    }
    reading.finish()
}

#[cfg(test)]
mod tests;
