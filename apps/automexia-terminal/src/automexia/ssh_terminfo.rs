//! Opt-in installation of Automexia's terminal definition on a remote host.
//!
//! A remote program can only use what its terminfo database describes.
//! Automexia's own terminal type, `xterm-automexia`, is unknown to almost every
//! host, so [`super::ssh_terminal`] replaces it with `xterm-256color`. When the
//! user opts in (`--terminfo` or `AUTOMEXIA_SSH_TERMINFO=1`), this module makes
//! the replacement unnecessary: it compiles the definition shipped in this
//! binary into the remote account's own `~/.terminfo` over one separate,
//! hardened SSH connection, and records the result so later connections skip it.
//!
//! The install never blocks a connection. Anything that goes wrong (the host has
//! no `tic`, `sh` is missing, authentication fails, the deadline passes) leaves
//! the portable terminal type in place and the interactive session starts as it
//! would have without this module. The connection that installs is the same
//! staging connection helper upload uses: no terminal, no forwarding, no agent
//! forwarding, no local command, no persistent multiplexing master. It may ask
//! for authentication a second time before the interactive session does, unless
//! the user's own configuration already multiplexes connections.
use super::{
    cli_process,
    local_tools::ToolSession,
    ssh_terminfo_cache::{Cache, State, Store},
};
use automexia_ssh_integration::{self as integration, Invocation};
use std::{
    ffi::{OsStr, OsString},
    io::{self, Seek, Write},
    time::{Duration, SystemTime},
};

/// The definition that ships with the product and installs on the host.
pub(crate) const SOURCE: &str =
    include_str!("../../../../packaging/linux/automexia.terminfo");

/// Environment switch that turns the install on without a command-line flag.
pub(crate) const ENVIRONMENT: &str = "AUTOMEXIA_SSH_TERMINFO";

/// The work the host runs, under `sh` whatever the account's login shell is.
///
/// The login shell may be bash, zsh, fish, csh or nushell, so the text has no
/// single quote, newline or exclamation mark inside the outer quotes and uses no
/// shell-specific syntax outside them. The entry is skipped when the host
/// already knows the terminal. The definition arrives on standard input.
/// Exit codes: 0 ready, 3 no `tic`, 4 no temporary file, 5 `tic` did not take.
const REMOTE_SCRIPT: &str = concat!(
    "sh -c '",
    "infocmp xterm-automexia >/dev/null 2>&1 && exit 0; ",
    "command -v tic >/dev/null 2>&1 || exit 3; ",
    "mkdir -p \"$HOME/.terminfo\" 2>/dev/null; ",
    "t=$(mktemp \"${TMPDIR:-/tmp}/amx-terminfo.XXXXXX\" 2>/dev/null) || exit 4; ",
    "cat >\"$t\" && tic -x -o \"$HOME/.terminfo\" \"$t\" >/dev/null 2>&1; r=$?; rm -f \"$t\"; ",
    "[ $r -eq 0 ] && infocmp xterm-automexia >/dev/null 2>&1 && exit 0; exit 5",
    "'"
);

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether the install was asked for. The command line wins over the
/// environment; the environment accepts `1`, `true`, `yes` and `on`.
pub(crate) fn requested(flag: Option<bool>, environment: Option<&OsStr>) -> bool {
    flag.unwrap_or_else(|| {
        environment.and_then(OsStr::to_str).is_some_and(|value| {
            ["1", "true", "yes", "on"]
                .iter()
                .any(|accepted| value.eq_ignore_ascii_case(accepted))
        })
    })
}

/// The parts of the effective OpenSSH configuration the install needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Configuration {
    /// `user@host`, with `:port` when the port is not 22 and brackets around an
    /// IPv6 address that carries a port. The hostname is lower case.
    pub destination: String,
    /// A `RemoteCommand` is configured; the install connection must clear it.
    pub remote_command: bool,
    /// OpenSSH may open a remote terminal for the interactive session.
    pub terminal: bool,
}

fn plain(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|ch| !ch.is_control() && !ch.is_whitespace())
}

/// Reads `ssh -G` output. The first value of each key wins, like OpenSSH.
pub(crate) fn parse_configuration(output: &[u8]) -> Option<Configuration> {
    let text = std::str::from_utf8(output).ok()?;
    let (mut user, mut host, mut port) = (None, None, None);
    let (mut request_tty, mut session_type, mut remote_command) = (None, None, None);
    for line in text.lines() {
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        let slot = match key {
            "user" => &mut user,
            "hostname" => &mut host,
            "port" => &mut port,
            "requesttty" => &mut request_tty,
            "sessiontype" => &mut session_type,
            "remotecommand" => &mut remote_command,
            _ => continue,
        };
        slot.get_or_insert(value.trim());
    }
    let (user, host) = (user?, host?.to_ascii_lowercase());
    if !plain(user) || !plain(&host) {
        return None;
    }
    let port = match port.unwrap_or("22") {
        "" => "22",
        digits
            if digits.bytes().all(|byte| byte.is_ascii_digit())
                && digits.parse::<u16>().is_ok_and(|port| port > 0) =>
        {
            digits
        }
        _ => return None,
    };
    let destination = if port == "22" {
        format!("{user}@{host}")
    } else if host.contains(':') {
        format!("{user}@[{host}]:{port}")
    } else {
        format!("{user}@{host}:{port}")
    };
    Some(Configuration {
        destination,
        remote_command: remote_command
            .is_some_and(|value| !value.is_empty() && value != "none"),
        // `ssh -G` prints `false` for `RequestTTY no` and `-T`; `no` is kept for
        // hand-written evidence.
        terminal: !matches!(request_tty, Some("no" | "false"))
            && session_type != Some("none"),
    })
}

/// The hardened staging connection: the helper-upload arguments with the
/// terminal definition script as the remote command.
pub(crate) fn stage_arguments(
    invocation: &Invocation,
    configuration: &Configuration,
) -> io::Result<Vec<OsString>> {
    let mut arguments = invocation
        .upload_stage_arguments()
        .map_err(io::Error::other)?;
    if configuration.remote_command {
        // OpenSSH refuses a configured RemoteCommand together with a command on
        // the command line. The first value of an option wins, so this one goes
        // in front of every option the user gave.
        arguments.splice(0..0, ["-o", "RemoteCommand=none"].map(OsString::from));
    }
    arguments.push(OsString::from(REMOTE_SCRIPT));
    Invocation::new(arguments)
        .map(|stage| stage.arguments().to_vec())
        .map_err(io::Error::other)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// The host knows the terminal now (or already did).
    Installed,
    /// The host answered that it cannot take the definition. Retried tomorrow.
    Unsupported,
    /// No answer: connection, authentication, timeout or cancellation.
    Failed,
}

/// OpenSSH reports its own failures as 255 and otherwise forwards the remote
/// command's exit status.
fn classify(status: std::process::ExitStatus) -> Outcome {
    match status.code() {
        Some(0) => Outcome::Installed,
        Some(255) | None => Outcome::Failed,
        Some(_) => Outcome::Unsupported,
    }
}

fn note(message: &str) {
    let _ = writeln!(io::stderr().lock(), "Automexia: {message}");
}

fn interrupted() -> io::Error {
    io::Error::new(
        io::ErrorKind::Interrupted,
        "terminal definition install cancelled",
    )
}

/// Reads the destination and terminal facts with `ssh -G`. This explicit user
/// command alone evaluates the configuration, like the integrated wrapper does.
fn probe(
    session: &ToolSession,
    invocation: &Invocation,
    cancellation: &cli_process::Cancellation,
) -> io::Result<Option<Configuration>> {
    let mut arguments = Vec::with_capacity(invocation.arguments().len() + 1);
    arguments.push(OsString::from("-G"));
    arguments.extend(invocation.arguments().iter().cloned());
    let observed = cli_process::capture(
        session.interactive_command("ssh", &arguments)?,
        cli_process::Limits {
            timeout: PROBE_TIMEOUT,
            stdout: integration::MAX_EFFECTIVE_CONFIG_BYTES,
            stderr: 4096,
        },
        || cancellation.cancelled(),
    );
    if let Err(error) = &observed {
        if cli_process::retirement_incomplete(error)
            && cli_process::retry_retirement(error).is_err()
        {
            // Keep the cleanup owner exactly as the integrated wrapper does.
            return observed.map(|_| None);
        }
    }
    if cancellation.cancelled() {
        return Err(interrupted());
    }
    Ok(match observed {
        Ok(output) if output.status.success() => parse_configuration(&output.stdout),
        _ => None,
    })
}

fn stage(
    session: &ToolSession,
    invocation: &Invocation,
    configuration: &Configuration,
    cancellation: &cli_process::Cancellation,
) -> io::Result<Outcome> {
    let arguments = stage_arguments(invocation, configuration)?;
    let mut definition = tempfile::tempfile()?;
    definition.write_all(SOURCE.as_bytes())?;
    definition.rewind()?;
    let command = session.interactive_command("ssh", &arguments)?;
    let staged =
        cli_process::capture_upload(command, definition, || cancellation.cancelled());
    if let Err(error) = &staged {
        if cli_process::retirement_incomplete(error)
            && cli_process::retry_retirement(error).is_err()
        {
            return staged.map(|_| Outcome::Failed);
        }
    }
    if cancellation.cancelled() {
        return Err(interrupted());
    }
    Ok(staged.map_or(Outcome::Failed, |captured| classify(captured.status)))
}

/// Makes the destination know Automexia's terminal, when it can, and reports
/// whether the private terminal type may be sent as is. `Ok(false)` means keep
/// the portable fallback. Only a cancellation or an unrecoverable cleanup
/// failure is an error.
pub(crate) fn ensure(
    session: &ToolSession,
    invocation: &Invocation,
    cancellation: &cli_process::Cancellation,
) -> io::Result<bool> {
    let Some(configuration) = probe(session, invocation, cancellation)? else {
        note("terminal definition install skipped because the SSH configuration could not be read; using xterm-256color.");
        return Ok(false);
    };
    if !configuration.terminal {
        // No remote terminal will open, so the terminal type is irrelevant.
        return Ok(false);
    }
    let store = Store::default_location();
    let mut cache = store.as_ref().map_or_else(Cache::default, Store::load);
    let destination = configuration.destination.as_str();
    match cache.status(destination, SystemTime::now()) {
        Some(State::Installed) => return Ok(true),
        Some(State::Unsupported) => return Ok(false),
        None => {}
    }
    note(&format!(
        "installing the Automexia terminal definition on {destination} (--terminfo=false skips this)."
    ));
    let outcome = stage(session, invocation, &configuration, cancellation)?;
    let remembered = match outcome {
        Outcome::Installed => Some(State::Installed),
        Outcome::Unsupported => Some(State::Unsupported),
        Outcome::Failed => None,
    };
    if let (Some(state), Some(store)) = (remembered, store.as_ref()) {
        cache.record(destination, state, SystemTime::now());
        // A record that cannot be written only means the check repeats.
        let _ = store.save(&cache);
    }
    match outcome {
        Outcome::Installed => note(&format!("terminal definition ready on {destination}.")),
        Outcome::Unsupported => note(&format!(
            "{destination} cannot take the terminal definition (it needs sh and tic); using xterm-256color there."
        )),
        Outcome::Failed => note(&format!(
            "could not install the terminal definition on {destination}; using xterm-256color for this session."
        )),
    }
    Ok(outcome == Outcome::Installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "host fixture\nuser alice\nhostname Example.INVALID\nport 22\nrequesttty auto\nsessiontype default\n";

    #[test]
    fn the_install_is_requested_by_flag_or_environment_and_the_flag_wins() {
        for on in ["1", "true", "TRUE", "Yes", "on"] {
            assert!(requested(None, Some(OsStr::new(on))), "{on}");
        }
        for off in ["", "0", "false", "off", "no", "2", "enabled"] {
            assert!(!requested(None, Some(OsStr::new(off))), "{off}");
        }
        assert!(!requested(None, None));
        assert!(requested(Some(true), None));
        assert!(!requested(Some(false), Some(OsStr::new("1"))));
    }

    #[test]
    fn the_destination_is_normalized_for_the_cache() {
        let parse = |text: &str| parse_configuration(text.as_bytes()).unwrap();
        assert_eq!(parse(CONFIG).destination, "alice@example.invalid");
        assert_eq!(
            parse("user a\nhostname h.invalid\nport 2222\n").destination,
            "a@h.invalid:2222"
        );
        assert_eq!(
            parse("user a\nhostname 2001:db8::1\nport 2222\n").destination,
            "a@[2001:db8::1]:2222"
        );
        assert_eq!(
            parse("user a\nhostname 2001:db8::1\nport 22\n").destination,
            "a@2001:db8::1"
        );
        // The first value of a key wins, as in OpenSSH.
        assert_eq!(
            parse("user a\nuser b\nhostname h.invalid\nhostname other.invalid\n")
                .destination,
            "a@h.invalid"
        );
        assert_eq!(
            parse("user a\nhostname h.invalid\n").destination,
            "a@h.invalid"
        );
    }

    #[test]
    fn unusable_configuration_is_rejected_instead_of_guessed() {
        for bad in [
            "",
            "user a\n",
            "hostname h.invalid\n",
            "user a\nhostname h.invalid\nport 0\n",
            "user a\nhostname h.invalid\nport 65536\n",
            "user a\nhostname h.invalid\nport 22x\n",
            "user a b\nhostname h.invalid\n",
            "user a\nhostname h\u{7}.invalid\n",
        ] {
            assert_eq!(parse_configuration(bad.as_bytes()), None, "{bad:?}");
        }
        assert_eq!(parse_configuration(&[0xff, 0xfe]), None);
    }

    #[test]
    fn terminal_and_remote_command_facts_come_from_the_configuration() {
        let parse = |extra: &str| {
            parse_configuration(format!("user a\nhostname h.invalid\n{extra}").as_bytes())
                .unwrap()
        };
        assert!(parse("").terminal);
        assert!(parse("requesttty force\n").terminal);
        assert!(!parse("requesttty no\n").terminal);
        // What a real client prints for `-T` and `RequestTTY no`.
        assert!(!parse("requesttty false\n").terminal);
        assert!(parse("requesttty true\n").terminal);
        assert!(!parse("sessiontype none\n").terminal);
        assert!(!parse("").remote_command);
        assert!(!parse("remotecommand none\n").remote_command);
        assert!(parse("remotecommand tmux attach\n").remote_command);
    }

    #[test]
    fn the_remote_script_is_one_shell_neutral_line() {
        assert!(REMOTE_SCRIPT.starts_with("sh -c '"));
        assert!(REMOTE_SCRIPT.ends_with('\''));
        let inner = &REMOTE_SCRIPT["sh -c '".len()..REMOTE_SCRIPT.len() - 1];
        for forbidden in ['\'', '\n', '\r', '!', '`', '\\'] {
            assert!(!inner.contains(forbidden), "{forbidden:?}");
        }
        // The definition arrives on standard input and only ever lands in the
        // account's own terminfo directory.
        assert!(inner.contains("tic -x -o \"$HOME/.terminfo\""));
        assert!(inner.starts_with("infocmp xterm-automexia"));
        assert!(
            !inner.contains("sudo") && !inner.contains("/etc") && !inner.contains("/usr")
        );
    }

    #[test]
    fn the_staging_connection_is_the_hardened_upload_connection() {
        let invocation = Invocation::new(
            [
                "-t",
                "-A",
                "-L",
                "8080:x:80",
                "-p",
                "2222",
                "-o",
                "RemoteCommand=x",
                "fixture",
            ]
            .map(OsString::from)
            .to_vec(),
        )
        .unwrap();
        let configuration = Configuration {
            destination: "a@fixture.invalid:2222".into(),
            remote_command: true,
            terminal: true,
        };
        let arguments = stage_arguments(&invocation, &configuration).unwrap();
        let text: Vec<String> = arguments
            .iter()
            .map(|argument| argument.to_string_lossy().into_owned())
            .collect();
        assert_eq!(&text[..2], ["-o", "RemoteCommand=none"]);
        assert_eq!(text.last().unwrap(), REMOTE_SCRIPT);
        assert_eq!(text[text.len() - 2], "fixture");
        for required in [
            "-T",
            "-a",
            "-x",
            "ClearAllForwardings=yes",
            "ControlMaster=no",
            "RequestTTY=no",
        ] {
            assert!(
                text.iter().any(|argument| argument == required),
                "{required}"
            );
        }
        // Forwardings and the user's terminal request never reach the stage.
        for forbidden in ["-t", "-A", "-L", "8080:x:80"] {
            assert!(
                !text.iter().any(|argument| argument == forbidden),
                "{forbidden}"
            );
        }
        assert!(text.windows(2).any(|pair| pair == ["-p", "2222"]));

        let plain = Configuration {
            remote_command: false,
            ..configuration
        };
        let arguments = stage_arguments(&invocation, &plain).unwrap();
        assert_eq!(arguments[0], OsString::from("-T"));
        assert!(!arguments
            .iter()
            .any(|argument| argument == OsStr::new("RemoteCommand=none")));
    }

    #[cfg(unix)]
    #[test]
    fn only_the_remote_refusal_is_remembered() {
        use std::os::unix::process::ExitStatusExt;
        let exited = |code: i32| std::process::ExitStatus::from_raw(code << 8);
        assert_eq!(classify(exited(0)), Outcome::Installed);
        for code in [1, 3, 4, 5, 126, 127] {
            assert_eq!(classify(exited(code)), Outcome::Unsupported, "{code}");
        }
        assert_eq!(classify(exited(255)), Outcome::Failed);
        // Killed by a signal: no answer.
        assert_eq!(
            classify(std::process::ExitStatus::from_raw(9)),
            Outcome::Failed
        );
    }

    #[test]
    fn the_shipped_definition_names_the_terminal_the_script_checks_for() {
        assert!(SOURCE.contains("xterm-automexia|"));
        assert!(SOURCE.contains("use=xterm-256color"));
        assert!(SOURCE.len() < 4096);
    }
}
