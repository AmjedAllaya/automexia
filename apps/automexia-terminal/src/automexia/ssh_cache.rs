//! `automexia +ssh-cache`: inspect and maintain the record of destinations whose
//! remote terminal definition was checked (see `automexia +ssh --terminfo`).
//!
//! The command reads and rewrites only that private record. It never connects to
//! a host and never touches a remote account: forgetting a destination makes the
//! next opted-in connection check it again, nothing more.
use super::ssh_terminfo_cache::{Entry, Store};
use clap::{ArgGroup, Args};
use std::{
    io::{self, Write},
    time::SystemTime,
};

#[derive(Args, Debug)]
#[command(
    group(ArgGroup::new("action").args(["clear", "remove", "prune"]).multiple(false)),
    after_help = "Examples:\n  automexia +ssh-cache                          # list every remembered destination\n  automexia +ssh-cache user@example.com         # show that destination (port 22)\n  automexia +ssh-cache example.com              # show every user and port on that host\n  automexia +ssh-cache example.com:2222         # show every user on that port\n  automexia +ssh-cache --remove user@example.com:2222\n  automexia +ssh-cache --prune                  # forget expired records\n  automexia +ssh-cache --clear                  # forget everything\n\nA record says that a destination already has Automexia's terminal definition (kept 30 days) or cannot take it (kept one day), so `automexia +ssh --terminfo` does not check again on every connection. A destination is user@host, with :port when the port is not 22. A query that matches nothing exits 1."
)]
pub struct Command {
    /// Show the matching records: user@host[:port] exactly, a bare host for every user and port, or host:port for every user on that port.
    #[arg(conflicts_with = "action")]
    pub destination: Option<String>,
    /// Forget every record.
    #[arg(long, group = "action")]
    pub clear: bool,
    /// Forget this exact destination (user@host or user@host:port).
    #[arg(long, value_name = "DESTINATION", group = "action")]
    pub remove: Option<String>,
    /// Forget the records that have expired.
    #[arg(long, group = "action")]
    pub prune: bool,
}

/// A destination as typed or as recorded.
#[derive(Debug, PartialEq, Eq)]
struct Target {
    user: Option<String>,
    host: String,
    port: Option<u16>,
}

fn parse_port(text: &str) -> Option<u16> {
    (!text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
        .filter(|port| *port > 0)
}

fn plain(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(|ch| ch.is_control() || ch.is_whitespace())
}

/// Accepts `[user@]host`, `[user@]host:port`, `[user@][v6]:port` and a bare
/// IPv6 address. The host is lower case; a missing port stays `None`.
fn parse_target(text: &str) -> Option<Target> {
    let (user, rest) = match text.rsplit_once('@') {
        Some((user, rest)) if plain(user) => (Some(user.to_owned()), rest),
        Some(_) => return None,
        None => (None, text),
    };
    let (host, port) = if let Some(inner) = rest.strip_prefix('[') {
        let (host, tail) = inner.split_once(']')?;
        match tail {
            "" => (host, None),
            tail => (host, Some(parse_port(tail.strip_prefix(':')?)?)),
        }
    } else if rest.matches(':').count() == 1 {
        let (host, port) = rest.split_once(':')?;
        (host, Some(parse_port(port)?))
    } else {
        (rest, None)
    };
    plain(host).then(|| Target {
        user,
        host: host.to_ascii_lowercase(),
        port,
    })
}

impl Target {
    /// The port a recorded destination stands for.
    fn effective_port(&self) -> u16 {
        self.port.unwrap_or(22)
    }

    fn matches(&self, recorded: &Target) -> bool {
        if self.host != recorded.host {
            return false;
        }
        match (&self.user, self.port) {
            // user@host[:port]: that exact destination.
            (Some(user), _) => {
                recorded.user.as_ref() == Some(user)
                    && self.effective_port() == recorded.effective_port()
            }
            // host:port: every user on that port.
            (None, Some(port)) => port == recorded.effective_port(),
            // host: every user and port.
            (None, None) => true,
        }
    }
}

pub(crate) fn age(seconds: u64, now: u64) -> String {
    let elapsed = now.saturating_sub(seconds);
    match elapsed {
        0..=59 => format!("{elapsed}s"),
        60..=3599 => format!("{}m", elapsed / 60),
        3600..=86_399 => format!("{}h", elapsed / 3600),
        _ => format!("{}d", elapsed / 86_400),
    }
}

fn line(entry: &Entry, now: SystemTime) -> String {
    format!(
        "{}  {}  {}{}",
        entry.destination,
        entry.state.name(),
        age(entry.seconds, super::ssh_terminfo_cache::seconds(now)),
        if entry.current(now) { "" } else { "  expired" }
    )
}

/// Runs the command against `store`. Output and diagnostics go to the given
/// writers so the behavior is testable; the exit code is 0, or 1 when a query
/// or removal matches nothing.
pub(crate) fn run(
    command: &Command,
    store: &Store,
    now: SystemTime,
    out: &mut impl Write,
    err: &mut impl Write,
) -> io::Result<u8> {
    let mut cache = store.load();
    if command.clear {
        let removed = cache.clear();
        if removed > 0 && !store.save(&cache) {
            return Err(unwritable());
        }
        writeln!(out, "Forgot {removed} remembered destination(s).")?;
        return Ok(0);
    }
    if command.prune {
        let removed = cache.prune(now);
        if removed > 0 && !store.save(&cache) {
            return Err(unwritable());
        }
        writeln!(out, "Forgot {removed} expired destination(s).")?;
        return Ok(0);
    }
    if let Some(destination) = &command.remove {
        let Some(target) =
            parse_target(destination).filter(|target| target.user.is_some())
        else {
            writeln!(
                err,
                "Automexia: remove needs a destination like user@host or user@host:port."
            )?;
            return Ok(2);
        };
        let recorded: Vec<String> = cache
            .entries()
            .iter()
            .filter(|entry| {
                parse_target(&entry.destination)
                    .is_some_and(|known| target.matches(&known))
            })
            .map(|entry| entry.destination.clone())
            .collect();
        if recorded.is_empty() {
            writeln!(
                err,
                "Automexia: no remembered destination matches {destination}."
            )?;
            return Ok(1);
        }
        for destination in &recorded {
            cache.remove(destination);
        }
        if !store.save(&cache) {
            return Err(unwritable());
        }
        writeln!(out, "Forgot {}.", recorded.join(", "))?;
        return Ok(0);
    }
    let query = match &command.destination {
        Some(text) => {
            match parse_target(text) {
                Some(target) => Some(target),
                None => {
                    writeln!(err, "Automexia: {text} is not a destination like user@host or host:port.")?;
                    return Ok(2);
                }
            }
        }
        None => None,
    };
    let mut entries: Vec<&Entry> = cache
        .entries()
        .iter()
        .filter(|entry| {
            query.as_ref().is_none_or(|query| {
                parse_target(&entry.destination)
                    .is_some_and(|known| query.matches(&known))
            })
        })
        .collect();
    entries.sort_by(|left, right| left.destination.cmp(&right.destination));
    if entries.is_empty() {
        if query.is_some() {
            writeln!(err, "Automexia: no remembered destination matches.")?;
            return Ok(1);
        }
        writeln!(out, "No remembered destinations.")?;
        return Ok(0);
    }
    for entry in entries {
        writeln!(out, "{}", line(entry, now))?;
    }
    Ok(0)
}

fn unwritable() -> io::Error {
    io::Error::other(
        "the SSH terminal definition record could not be updated; check the product state directory",
    )
}

/// Entry point for the CLI. Returns the process exit code.
pub fn execute(command: &Command) -> io::Result<u8> {
    let store = Store::default_location().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::NotFound,
            "no Automexia configuration directory is available",
        )
    })?;
    run(
        command,
        &store,
        SystemTime::now(),
        &mut io::stdout().lock(),
        &mut io::stderr().lock(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automexia::ssh_terminfo_cache::{Cache, State};
    use std::time::{Duration, UNIX_EPOCH};

    const NOW: u64 = 1_800_000_000;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    fn command(destination: Option<&str>) -> Command {
        Command {
            destination: destination.map(str::to_owned),
            clear: false,
            remove: None,
            prune: false,
        }
    }

    fn fixture() -> (tempfile::TempDir, Store) {
        let root = tempfile::tempdir().unwrap();
        let store = Store::at(root.path());
        let mut cache = Cache::default();
        cache.record("alice@one.invalid", State::Installed, at(NOW - 3 * 86_400));
        cache.record("bob@one.invalid", State::Installed, at(NOW - 7_200));
        cache.record("alice@one.invalid:2222", State::Unsupported, at(NOW - 90));
        cache.record("alice@two.invalid", State::Installed, at(NOW - 40 * 86_400));
        cache.record("carol@[2001:db8::1]:2222", State::Installed, at(NOW - 5));
        assert!(store.save(&cache));
        (root, store)
    }

    fn run_with(command: &Command, store: &Store) -> (u8, String, String) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(command, store, at(NOW), &mut out, &mut err).unwrap();
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    #[test]
    fn targets_parse_the_forms_the_cache_and_the_user_write() {
        let target = |text| parse_target(text).unwrap();
        assert_eq!(
            target("Alice@Host.INVALID:2222"),
            Target {
                user: Some("Alice".into()),
                host: "host.invalid".into(),
                port: Some(2222)
            }
        );
        assert_eq!(target("host.invalid").user, None);
        assert_eq!(target("host.invalid:2222").port, Some(2222));
        assert_eq!(target("a@[2001:db8::1]:2222").host, "2001:db8::1");
        assert_eq!(target("a@[2001:db8::1]").port, None);
        assert_eq!(target("2001:db8::1").host, "2001:db8::1");
        for bad in [
            "",
            "@host",
            "a@",
            "host:0",
            "host:70000",
            "host:x",
            "a@[::1",
            "a@[::1]x",
            "a b@host",
        ] {
            assert_eq!(parse_target(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn listing_and_queries_follow_the_documented_matching() {
        let (_root, store) = fixture();
        let (code, out, _) = run_with(&command(None), &store);
        assert_eq!(code, 0);
        assert_eq!(
            out.lines().collect::<Vec<_>>(),
            [
                "alice@one.invalid  installed  3d",
                "alice@one.invalid:2222  unsupported  1m",
                "alice@two.invalid  installed  40d  expired",
                "bob@one.invalid  installed  2h",
                "carol@[2001:db8::1]:2222  installed  5s",
            ]
        );
        let names = |query: &str| {
            let (code, out, _) = run_with(&command(Some(query)), &store);
            (
                code,
                out.lines()
                    .map(|line| line.split("  ").next().unwrap().to_owned())
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(
            names("alice@one.invalid"),
            (0, vec!["alice@one.invalid".to_owned()])
        );
        assert_eq!(
            names("alice@one.invalid:2222"),
            (0, vec!["alice@one.invalid:2222".to_owned()])
        );
        assert_eq!(names("ONE.invalid").1.len(), 3);
        assert_eq!(names("one.invalid:2222").1, ["alice@one.invalid:2222"]);
        assert_eq!(
            names("one.invalid:22").1,
            ["alice@one.invalid", "bob@one.invalid"]
        );
        assert_eq!(names("2001:db8::1").1, ["carol@[2001:db8::1]:2222"]);
        assert_eq!(names("missing.invalid"), (1, vec![]));
        let (code, _, err) = run_with(&command(Some("a b")), &store);
        assert_eq!(code, 2);
        assert!(err.contains("not a destination"));
    }

    #[test]
    fn remove_clear_and_prune_change_only_the_record() {
        let (_root, store) = fixture();
        let remove = |destination: &str| Command {
            remove: Some(destination.to_owned()),
            ..command(None)
        };
        let (code, out, _) = run_with(&remove("alice@one.invalid"), &store);
        assert_eq!((code, out.as_str()), (0, "Forgot alice@one.invalid.\n"));
        assert_eq!(store.load().entries().len(), 4);
        // The port is part of the destination.
        assert_eq!(run_with(&remove("alice@one.invalid"), &store).0, 1);
        assert_eq!(run_with(&remove("alice@one.invalid:2222"), &store).0, 0);
        // A bare host is not an exact destination.
        let (code, _, err) = run_with(&remove("two.invalid"), &store);
        assert_eq!(code, 2);
        assert!(err.contains("user@host"));
        assert_eq!(store.load().entries().len(), 3);

        let prune = Command {
            prune: true,
            ..command(None)
        };
        let (_, out, _) = run_with(&prune, &store);
        assert_eq!(out, "Forgot 1 expired destination(s).\n");
        assert_eq!(store.load().entries().len(), 2);

        let clear = Command {
            clear: true,
            ..command(None)
        };
        let (_, out, _) = run_with(&clear, &store);
        assert_eq!(out, "Forgot 2 remembered destination(s).\n");
        let (code, out, _) = run_with(&self::command(None), &store);
        assert_eq!((code, out.as_str()), (0, "No remembered destinations.\n"));
    }

    #[test]
    fn actions_exclude_each_other_and_a_destination() {
        use clap::Parser;
        #[derive(Parser)]
        struct Wrapper {
            #[command(flatten)]
            command: Command,
        }
        let parse = |arguments: &[&str]| {
            Wrapper::try_parse_from(
                std::iter::once("automexia").chain(arguments.iter().copied()),
            )
        };
        assert!(parse(&[]).is_ok());
        assert!(parse(&["--clear"]).is_ok());
        assert!(parse(&["--remove=a@b"]).is_ok());
        assert!(parse(&["--prune"]).is_ok());
        assert!(parse(&["a@b"]).is_ok());
        assert!(parse(&["--clear", "--prune"]).is_err());
        assert!(parse(&["--clear", "--remove=a@b"]).is_err());
        assert!(parse(&["--clear", "a@b"]).is_err());
        assert!(parse(&["--remove=a@b", "a@b"]).is_err());
    }
}
