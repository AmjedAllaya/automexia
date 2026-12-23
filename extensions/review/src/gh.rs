//! Running the GitHub CLI.
//!
//! Requests are typed arguments with no shell. Each has a deadline and a limit
//! on what is kept, and the CLI is told never to prompt.
//!
//! Each account the CLI is signed in to is asked as itself. Nothing in the
//! CLI's settings is changed for that: the account's token is read from it
//! when first needed, kept in memory, and handed to that one program run in
//! its environment.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fmt;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::OnceLock;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use automexia_git_screen::git::find_program;
use automexia_git_screen::text::printable;
use serde::Deserialize;

/// The GitHub most accounts are on.
const PUBLIC_HOST: &str = "github.com";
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
    /// Commits arrived after what was read, so nothing was sent.
    Moved,
    /// Commits arrived after what was read, so it is not offered for merging.
    Changed,
    /// Something was sent and no answer came.
    Unconfirmed,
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
            // Both fit one line of a narrow screen.
            Self::Unconfirmed => formatter.write_str(
                "No answer, so it may be sent. Check the web (o) before resending.",
            ),
            Self::Changed => formatter
                .write_str("New commits arrived since you read it. R reads them first."),
            Self::Moved => formatter.write_str(
                "Not sent: new commits arrived. R reads them; your words are kept.",
            ),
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

/// How something is changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Post,
    Put,
    Delete,
}

impl Verb {
    pub fn name(self) -> &'static str {
        match self {
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        }
    }
}

/// Where the screen's questions go, so that tests can answer them.
pub trait Host: Sync {
    /// The JSON at `path`, with `fields` as query parameters.
    fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>, Error>;
    /// Change something on GitHub at `path`, with `body` as JSON when there
    /// is one.
    fn send(&self, verb: Verb, path: &str, body: Option<&[u8]>)
        -> Result<Vec<u8>, Error>;
    /// Ask GitHub's GraphQL API, with `text` variables taken as written and
    /// `typed` ones as numbers.
    fn graphql(
        &self,
        query: &str,
        text: &[(&str, &str)],
        typed: &[(&str, &str)],
    ) -> Result<Vec<u8>, Error>;
    /// Have GitHub merge a pull request once its checks and rules allow, by
    /// `method`, the CLI's flag for it, if its newest commit is `commit`.
    fn merge_when_ready(
        &self,
        repository: &str,
        number: u64,
        method: &str,
        commit: &str,
    ) -> Result<(), Error>;
    /// Show a pull request in the web browser.
    fn browse(&self, repository: &str, number: u64) -> Result<(), Error>;
}

/// GitHub as one signed-in account sees it.
pub struct Source {
    /// What tells this account from the others, empty when there is only one.
    pub label: String,
    /// The GitHub it is on, such as `github.com`.
    pub host: String,
    pub github: Box<dyn Host>,
}

/// An access token, which is never shown.
#[derive(Clone)]
struct Token(String);

impl fmt::Debug for Token {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Token(hidden)")
    }
}

/// The installed `gh`, as it is set up or as one of its accounts.
#[derive(Clone, Debug)]
pub struct Cli {
    program: PathBuf,
    /// The GitHub asked, when the CLI is not left to choose.
    host: Option<String>,
    /// The login of an account other than the one in use on that GitHub.
    other: Option<String>,
    /// That account's token, asked for when first needed.
    token: OnceLock<Option<Token>>,
}

#[derive(Deserialize)]
struct Status {
    hosts: BTreeMap<String, Vec<SignedIn>>,
}

#[derive(Deserialize)]
struct SignedIn {
    #[serde(default)]
    login: String,
    #[serde(default)]
    active: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Account {
    host: String,
    login: String,
    active: bool,
}

/// The accounts in what `gh auth status --json hosts` printed, those in use
/// first. A name that could be read as an option is left out.
fn accounts(answer: &[u8]) -> Vec<Account> {
    let plain = |name: &str| {
        !name.is_empty()
            && !name.starts_with('-')
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
    };
    let Ok(status) = serde_json::from_slice::<Status>(answer) else {
        return Vec::new();
    };
    let mut seen = BTreeSet::new();
    let mut accounts: Vec<Account> = status
        .hosts
        .into_iter()
        .flat_map(|(host, signed)| {
            signed.into_iter().map(move |one| Account {
                host: host.clone(),
                login: one.login,
                active: one.active,
            })
        })
        .filter(|account| plain(&account.host) && plain(&account.login))
        .collect();
    // The one in use comes first, also when it is listed twice.
    accounts.sort_by_key(|account| (!account.active, account.host != PUBLIC_HOST));
    accounts.retain(|account| seen.insert((account.host.clone(), account.login.clone())));
    accounts
}

/// The variable the CLI reads a token for `host` from.
fn token_variable(host: &str) -> &'static str {
    if host == PUBLIC_HOST || host.ends_with(".ghe.com") {
        "GH_TOKEN"
    } else {
        "GH_ENTERPRISE_TOKEN"
    }
}

impl Cli {
    /// The `gh` on `PATH`.
    pub fn find() -> Result<Self, Error> {
        std::env::var_os("PATH")
            .and_then(|path| find_program("gh", &path))
            .map(Self::new)
            .ok_or(Error::Missing)
    }

    fn new(program: PathBuf) -> Self {
        Self {
            program,
            host: None,
            other: None,
            token: OnceLock::new(),
        }
    }

    /// One GitHub for each account signed in, those in use first. When the
    /// CLI cannot list them, as older ones cannot, it is the one the CLI
    /// would use itself.
    pub fn sources(&self) -> Vec<Source> {
        let listed = ["auth", "status", "--json", "hosts"].map(OsString::from);
        let accounts = capture(self.program(&listed), MAX_ANSWER_BYTES, DEADLINE)
            .map(|answer| accounts(&answer))
            .unwrap_or_default();
        if accounts.is_empty() {
            return vec![Source {
                label: String::new(),
                host: std::env::var("GH_HOST").unwrap_or_else(|_| PUBLIC_HOST.to_owned()),
                github: Box::new(self.clone()),
            }];
        }
        let several = accounts.len() > 1;
        accounts
            .into_iter()
            .map(|account| {
                let label = match (several, account.host == PUBLIC_HOST) {
                    (false, _) => String::new(),
                    (true, true) => account.login.clone(),
                    (true, false) => format!("{}@{}", account.login, account.host),
                };
                let mut github = Self::new(self.program.clone());
                github.host = Some(account.host.clone());
                github.other = (!account.active).then_some(account.login);
                Source {
                    label,
                    host: account.host,
                    github: Box::new(github),
                }
            })
            .collect()
    }

    /// A run of the CLI that cannot prompt, with its own sign-in.
    fn program(&self, arguments: &[OsString]) -> Command {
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

    /// `repository` as the CLI's `--repo` takes it.
    fn repository_argument(&self, repository: &str) -> String {
        match self.host.as_deref() {
            Some(host) if host != PUBLIC_HOST => format!("{host}/{repository}"),
            _ => repository.to_owned(),
        }
    }

    /// A run of the CLI as this account.
    fn command(&self, arguments: &[OsString]) -> Result<Command, Error> {
        let mut command = self.program(arguments);
        if let (Some(host), Some(login)) = (&self.host, &self.other) {
            let token = self.token.get_or_init(|| self.ask_token(host, login));
            let Token(token) = token.as_ref().ok_or_else(|| {
                Error::Refused(format!(
                    "no token for {login}. Run `gh auth login` again."
                ))
            })?;
            command.env(token_variable(host), token);
        }
        Ok(command)
    }

    fn ask_token(&self, host: &str, login: &str) -> Option<Token> {
        let arguments = [
            "auth".to_owned(),
            "token".to_owned(),
            format!("--hostname={host}"),
            format!("--user={login}"),
        ]
        .map(OsString::from);
        let answer = capture(self.program(&arguments), MAX_ERROR_BYTES, DEADLINE).ok()?;
        let token = String::from_utf8(answer).ok()?.trim().to_owned();
        (!token.is_empty()).then_some(Token(token))
    }
}

/// `gh api graphql`. Only variables that are numbers are given with `--field`,
/// which would read a value that starts with `@` as a file.
fn graphql_arguments(
    host: Option<&str>,
    query: &str,
    text: &[(&str, &str)],
    typed: &[(&str, &str)],
) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = vec!["api".into(), "graphql".into()];
    let text = [("query", query)].into_iter().chain(text.iter().copied());
    for (name, value) in text {
        arguments.push("--raw-field".into());
        arguments.push(format!("{name}={value}").into());
    }
    for (name, value) in typed {
        if value.bytes().all(|byte| byte.is_ascii_digit()) {
            arguments.push("--field".into());
            arguments.push(format!("{name}={value}").into());
        }
    }
    if let Some(host) = host {
        arguments.push(format!("--hostname={host}").into());
    }
    arguments
}

/// `gh api` for changing what is at `path`, with a body on standard input,
/// where its size is not limited and other programs do not see it.
fn write_arguments(
    host: Option<&str>,
    verb: Verb,
    path: &str,
    body: bool,
) -> Vec<OsString> {
    let input: &[&str] = if body { &["--input", "-"] } else { &[] };
    let mut arguments: Vec<OsString> = ["api", "--method", verb.name(), path]
        .iter()
        .chain(input)
        .map(OsString::from)
        .collect();
    if let Some(host) = host {
        arguments.push(format!("--hostname={host}").into());
    }
    arguments
}

/// `gh api` for reading `path`: always `GET`, with `fields` in the query.
fn read_arguments(
    host: Option<&str>,
    path: &str,
    fields: &[(&str, &str)],
) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = ["api", "--method", "GET", path]
        .iter()
        .map(OsString::from)
        .collect();
    for (name, value) in fields {
        // `--raw-field` never reads a file or changes a value's type.
        arguments.push("--raw-field".into());
        arguments.push(format!("{name}={value}").into());
    }
    if let Some(host) = host {
        arguments.push(format!("--hostname={host}").into());
    }
    arguments
}

impl Host for Cli {
    fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        let arguments = read_arguments(self.host.as_deref(), path, fields);
        capture(self.command(&arguments)?, MAX_ANSWER_BYTES, DEADLINE)
    }

    fn send(
        &self,
        verb: Verb,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error> {
        let arguments = write_arguments(self.host.as_deref(), verb, path, body.is_some());
        let mut command = self.command(&arguments)?;
        if body.is_some() {
            command.stdin(Stdio::piped());
        }
        let body = body.map(<[u8]>::to_vec).unwrap_or_default();
        exchange(command, body, MAX_ANSWER_BYTES, DEADLINE)
    }

    fn graphql(
        &self,
        query: &str,
        text: &[(&str, &str)],
        typed: &[(&str, &str)],
    ) -> Result<Vec<u8>, Error> {
        let arguments = graphql_arguments(self.host.as_deref(), query, text, typed);
        capture(self.command(&arguments)?, MAX_ANSWER_BYTES, DEADLINE)
    }

    fn merge_when_ready(
        &self,
        repository: &str,
        number: u64,
        method: &str,
        commit: &str,
    ) -> Result<(), Error> {
        let number = number.to_string();
        let repository = self.repository_argument(repository);
        let arguments = [
            "pr",
            "merge",
            &number,
            "--repo",
            &repository,
            "--auto",
            method,
            "--match-head-commit",
            commit,
        ]
        .map(OsString::from);
        capture(self.command(&arguments)?, MAX_ANSWER_BYTES, DEADLINE).map(|_| ())
    }

    fn browse(&self, repository: &str, number: u64) -> Result<(), Error> {
        let number = number.to_string();
        let repository = self.repository_argument(repository);
        let arguments =
            ["pr", "view", &number, "--repo", &repository, "--web"].map(OsString::from);
        capture(self.command(&arguments)?, MAX_ANSWER_BYTES, DEADLINE).map(|_| ())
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
fn capture(command: Command, limit: usize, deadline: Duration) -> Result<Vec<u8>, Error> {
    exchange(command, Vec::new(), limit, deadline)
}

/// As [`capture`], with `input` written to the program when its input is piped.
fn exchange(
    mut command: Command,
    input: Vec<u8>,
    limit: usize,
    deadline: Duration,
) -> Result<Vec<u8>, Error> {
    let mut child = command.spawn()?;
    if let Some(mut pipe) = child.stdin.take() {
        // Written apart, so that a program that never reads cannot stall the
        // deadline. A closed pipe is reported by how it exits.
        thread::spawn(move || {
            let _ = pipe.write_all(&input);
        });
    }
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
        let reasons = reasons(&answer);
        return Err(reasons.unwrap_or_else(|| refusal(status.code(), errors)));
    }
    if answer.len() > limit {
        return Err(Error::TooLarge);
    }
    Ok(answer)
}

/// Why GitHub refused, from the body it answered with, which says more than
/// the CLI's one line.
fn reasons(answer: &[u8]) -> Option<Error> {
    #[derive(Deserialize)]
    struct Refusal {
        #[serde(default)]
        errors: Vec<serde_json::Value>,
    }
    let refusal: Refusal = serde_json::from_slice(answer).ok()?;
    let reasons: Vec<String> = refusal
        .errors
        .iter()
        .filter_map(|error| error.as_str().or_else(|| error.get("message")?.as_str()))
        .map(|reason| printable(reason.as_bytes()))
        .collect();
    (!reasons.is_empty()).then(|| Error::Refused(reasons.join("; ")))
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
        let arguments = read_arguments(None, "search/issues", &[("q", "@me is:pr")]);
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
    fn each_account_is_listed_once_with_the_one_in_use_first() {
        let status = br#"{"hosts":{
            "git.corp.test":[{"login":"dana_c","active":true}],
            "github.com":[
                {"login":"dana","active":false,"state":"success"},
                {"login":"work","active":true},
                {"login":"work","active":false},
                {"login":"","active":false},
                {"login":"--user=x","active":false}]}}"#;
        let listed: Vec<_> = accounts(status)
            .into_iter()
            .map(|one| (one.login, one.host, one.active))
            .collect();
        let expected = [
            ("work", "github.com", true),
            ("dana_c", "git.corp.test", true),
            ("dana", "github.com", false),
        ]
        .map(|(login, host, active)| (login.to_owned(), host.to_owned(), active));
        assert_eq!(listed, expected);
        assert!(accounts(b"unknown flag: --json").is_empty());
    }

    #[test]
    fn a_token_goes_where_the_cli_looks_for_it_and_is_never_shown() {
        assert_eq!(token_variable("github.com"), "GH_TOKEN");
        assert_eq!(token_variable("acme.ghe.com"), "GH_TOKEN");
        assert_eq!(token_variable("git.corp.test"), "GH_ENTERPRISE_TOKEN");
        let mut account = Cli::new(PathBuf::from("gh"));
        account.host = Some("github.com".to_owned());
        account.other = Some("work".to_owned());
        assert!(account
            .token
            .set(Some(Token("secret123".to_owned())))
            .is_ok());
        assert!(!format!("{account:?}").contains("secret123"));
        let command = account.command(&[]).expect("a command");
        let set = command.get_envs().any(|(name, value)| {
            name == "GH_TOKEN" && value.is_some_and(|value| value == "secret123")
        });
        assert!(set);
        let arguments = read_arguments(Some("git.corp.test"), "x", &[]);
        assert_eq!(arguments.last(), Some(&"--hostname=git.corp.test".into()));
    }

    #[test]
    fn a_review_is_posted_with_its_body_on_standard_input() {
        let arguments =
            write_arguments(None, Verb::Post, "repos/a/b/pulls/1/reviews", true);
        assert_eq!(
            arguments,
            [
                "api",
                "--method",
                "POST",
                "repos/a/b/pulls/1/reviews",
                "--input",
                "-"
            ]
        );
        assert_eq!(
            write_arguments(Some("h"), Verb::Delete, "x", false),
            ["api", "--method", "DELETE", "x", "--hostname=h"]
        );
        let refused = br#"{"message":"Unprocessable Entity",
            "errors":["Can not approve your own pull request",{"message":"x\u001by"}]}"#;
        assert_eq!(
            reasons(refused).map(|error| error.to_string()),
            Some("GitHub: Can not approve your own pull request; x\u{b7}y".to_owned())
        );
        assert!(reasons(b"not json").is_none());
    }

    #[test]
    fn graphql_variables_are_never_read_as_files() {
        let arguments = graphql_arguments(
            None,
            "q",
            &[("name", "@secrets")],
            &[("number", "4"), ("bad", "@x")],
        );
        assert_eq!(
            arguments,
            [
                "api",
                "graphql",
                "--raw-field",
                "query=q",
                "--raw-field",
                "name=@secrets",
                "--field",
                "number=4"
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
