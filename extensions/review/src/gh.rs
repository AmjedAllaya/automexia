//! Running the GitHub CLI.
//!
//! Requests are typed arguments with no shell. Each has a deadline and a limit
//! on what is kept, and the CLI is told never to prompt.

use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use automexia_git_screen::git::find_program;
use automexia_git_screen::text::printable;

const DEADLINE: Duration = Duration::from_secs(30);
const MAX_ANSWER_BYTES: usize = 8 * 1024 * 1024;
const MAX_ERROR_BYTES: usize = 8 * 1024;
/// How the GitHub CLI exits when nobody is signed in.
const SIGNED_OUT_EXIT: i32 = 4;

/// Why GitHub could not be asked.
#[derive(Debug)]
pub enum Error {
    /// No `gh` program is on `PATH`.
    Missing,
    SignedOut,
    /// GitHub or the CLI refused; the text is its own first line.
    Refused(String),
    TooLarge,
    TooSlow,
    /// An answer that is not what was asked for.
    Unreadable(&'static str),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => formatter.write_str(
                "The GitHub CLI was not found on PATH. Install it from \
                 https://cli.github.com, run `gh auth login`, then try again.",
            ),
            Self::SignedOut => formatter.write_str(
                "The GitHub CLI is not signed in. Run `gh auth login`, then try again.",
            ),
            Self::Refused(message) => write!(formatter, "GitHub: {message}"),
            Self::TooLarge => {
                formatter.write_str("GitHub's answer is too large to show.")
            }
            Self::TooSlow => {
                formatter.write_str("GitHub did not answer within 30 seconds.")
            }
            Self::Unreadable(what) => {
                write!(formatter, "GitHub's answer about {what} could not be read.")
            }
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Where the screen's questions go, so that tests can answer them.
pub trait Host: Sync {
    /// The JSON at `path`, with `fields` as query parameters.
    fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>, Error>;
    /// Show a pull request in the web browser.
    fn browse(&self, repository: &str, number: u64) -> Result<(), Error>;
}

/// The installed `gh`.
#[derive(Clone, Debug)]
pub struct Cli {
    program: PathBuf,
}

impl Cli {
    /// The `gh` on `PATH`.
    pub fn find() -> Result<Self, Error> {
        std::env::var_os("PATH")
            .and_then(|path| find_program("gh", &path))
            .map(|program| Self { program })
            .ok_or(Error::Missing)
    }

    fn command(&self, arguments: &[OsString]) -> Command {
        let mut command = Command::new(&self.program);
        command
            .args(arguments)
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("GH_SPINNER_DISABLED", "1")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

/// `gh api` for reading `path`: always `GET`, with `fields` in the query.
fn read_arguments(path: &str, fields: &[(&str, &str)]) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = ["api", "--method", "GET", path]
        .iter()
        .map(OsString::from)
        .collect();
    for (name, value) in fields {
        // `--raw-field` never reads a file or changes a value's type.
        arguments.push("--raw-field".into());
        arguments.push(format!("{name}={value}").into());
    }
    arguments
}

impl Host for Cli {
    fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        let command = self.command(&read_arguments(path, fields));
        capture(command, MAX_ANSWER_BYTES, DEADLINE)
    }

    fn browse(&self, repository: &str, number: u64) -> Result<(), Error> {
        let number = number.to_string();
        let arguments: Vec<OsString> =
            ["pr", "view", &number, "--repo", repository, "--web"]
                .iter()
                .map(OsString::from)
                .collect();
        capture(self.command(&arguments), MAX_ANSWER_BYTES, DEADLINE).map(|_| ())
    }
}

/// Keep the first `limit` bytes of a pipe and drain the rest, so that the
/// program writing it never waits.
fn keep(pipe: Option<impl Read + Send + 'static>, limit: usize) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut kept = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = (&mut pipe).take(limit as u64).read_to_end(&mut kept);
            let _ = io::copy(&mut pipe, &mut io::sink());
        }
        kept
    })
}

/// Run `command` and return what it printed, ending it after `deadline`.
fn capture(
    mut command: Command,
    limit: usize,
    deadline: Duration,
) -> Result<Vec<u8>, Error> {
    let mut child = command.spawn()?;
    let answer = keep(child.stdout.take(), limit + 1);
    let errors = keep(child.stderr.take(), MAX_ERROR_BYTES);
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            // A program it started may hold the pipes open, so they are left.
            return Err(Error::TooSlow);
        }
        thread::sleep(Duration::from_millis(5));
    };
    let answer = answer.join().unwrap_or_default();
    let errors = errors.join().unwrap_or_default();
    finish(status, answer, &errors, limit)
}

fn finish(
    status: ExitStatus,
    answer: Vec<u8>,
    errors: &[u8],
    limit: usize,
) -> Result<Vec<u8>, Error> {
    if !status.success() {
        return Err(refusal(status.code(), errors));
    }
    if answer.len() > limit {
        return Err(Error::TooLarge);
    }
    Ok(answer)
}

/// What a failed run of the CLI means.
fn refusal(code: Option<i32>, errors: &[u8]) -> Error {
    if code == Some(SIGNED_OUT_EXIT) {
        return Error::SignedOut;
    }
    let line = errors
        .split(|byte| *byte == b'\n')
        .find(|line| !line.iter().all(u8::is_ascii_whitespace))
        .unwrap_or_default();
    let line = printable(line);
    let line = line.strip_prefix("gh: ").unwrap_or(&line);
    Error::Refused(line.trim_end().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_read_is_a_get_with_raw_fields() {
        let arguments = read_arguments("search/issues", &[("q", "@me is:pr")]);
        assert_eq!(
            arguments,
            [
                "api",
                "--method",
                "GET",
                "search/issues",
                "--raw-field",
                "q=@me is:pr"
            ]
        );
    }

    #[test]
    fn failures_say_what_to_do() {
        assert!(matches!(refusal(Some(4), b""), Error::SignedOut));
        let refused = refusal(Some(1), b"\ngh: Not Found (HTTP 404)\nmore");
        assert_eq!(refused.to_string(), "GitHub: Not Found (HTTP 404)");
        assert_eq!(
            refusal(Some(1), b"bad \x1b[31m").to_string(),
            "GitHub: bad \u{b7}[31m"
        );
    }

    /// Run as the slow program of the deadline test.
    #[test]
    #[ignore = "a helper, not a check"]
    fn sleeps() {
        thread::sleep(Duration::from_secs(20));
    }

    #[test]
    fn a_program_that_does_not_answer_is_ended_and_an_answer_is_bounded() {
        let myself = std::env::current_exe().expect("the test program");
        let run = |arguments: &[&str]| {
            let mut command = Command::new(&myself);
            command
                .args(arguments)
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());
            command
        };
        let slow = run(&["--ignored", "--exact", "gh::tests::sleeps"]);
        let started = Instant::now();
        let ended = capture(slow, 1024, Duration::from_millis(300));
        assert!(matches!(ended, Err(Error::TooSlow)), "{ended:?}");
        assert!(started.elapsed() < Duration::from_secs(10));

        let listed = capture(run(&["--list"]), 10, Duration::from_secs(20));
        assert!(matches!(listed, Err(Error::TooLarge)), "{listed:?}");
    }
}
