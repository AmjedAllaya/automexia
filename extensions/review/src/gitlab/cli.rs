//! Running the GitLab CLI.
//!
//! Requests are typed arguments with no shell. Each has a deadline and a limit
//! on what is kept, and the CLI is told never to prompt, check for updates or
//! report use. It keeps the sign-in: no token is read or stored here.
//!
//! It runs from the root folder, so that a repository on the way up cannot
//! give it settings of its own.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use automexia_git_screen::git::find_program;
use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{Api, GitLab};
use crate::forge::{Error, Kind, Source, Verb};
use crate::inbox::is_project;
use crate::run::{self, Ran, DEADLINE, MAX_ANSWER_BYTES};

/// The `glab` on `PATH`.
pub fn find() -> Result<PathBuf, Error> {
    std::env::var_os("PATH")
        .and_then(|path| find_program("glab", &path))
        .ok_or(Error::Missing(Kind::GitLab))
}

#[derive(Deserialize)]
struct Status {
    hosts: Vec<Host>,
}

#[derive(Deserialize)]
struct Host {
    #[serde(default)]
    host: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    user: String,
}

/// The servers signed in to, with who, in what `glab auth status` printed. A
/// name that could be read as an option is left out.
fn signed_in(answer: &[u8]) -> Vec<(String, String)> {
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
    status
        .hosts
        .into_iter()
        .filter(|one| one.state == "success" && plain(&one.host) && plain(&one.user))
        .map(|one| (one.host, one.user))
        .collect()
}

/// A run of the CLI that cannot prompt.
fn command(program: &Path, arguments: &[OsString]) -> Command {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .current_dir("/")
        .env("GLAB_NO_PROMPT", "1")
        .env("NO_PROMPT", "1")
        .env("GLAB_CHECK_UPDATE", "false")
        .env("GLAB_SEND_TELEMETRY", "false")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// One source for each GitLab the CLI is signed in to.
pub fn sources(program: &Path) -> Vec<Source> {
    let listed = ["auth", "status", "--all", "--output", "json"].map(OsString::from);
    // It fails when any one of them is not signed in, and still lists all.
    let answer = run::run(
        command(program, &listed),
        Vec::new(),
        MAX_ANSWER_BYTES,
        DEADLINE,
    )
    .map(|ran| ran.answer)
    .unwrap_or_default();
    let accounts = signed_in(&answer);
    let several = accounts.len() > 1;
    accounts
        .into_iter()
        .map(|(host, user)| Source {
            label: if several {
                format!("{user}@{host}")
            } else {
                String::new()
            },
            host: host.clone(),
            forge: Box::new(GitLab {
                api: Box::new(Glab {
                    program: program.to_owned(),
                    host,
                }),
                user,
            }),
        })
        .collect()
}

/// The installed `glab`, asking one GitLab.
#[derive(Clone, Debug)]
pub struct Glab {
    program: PathBuf,
    host: String,
}

/// `glab api` for reading `path`: always `GET`, with `fields` in the query.
fn read_arguments(host: &str, path: &str, fields: &[(&str, &str)]) -> Vec<OsString> {
    let mut arguments: Vec<OsString> =
        ["api", "--hostname", host, "--method", "GET", path]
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

/// `glab api` for changing what is at `path`, with a body on standard input,
/// where its size is not limited and other programs do not see it.
fn write_arguments(host: &str, verb: Verb, path: &str, body: bool) -> Vec<OsString> {
    let input: &[&str] = if body {
        &["--input", "-", "--header", "Content-Type: application/json"]
    } else {
        &[]
    };
    ["api", "--hostname", host, "--method", verb.name(), path]
        .iter()
        .chain(input)
        .map(OsString::from)
        .collect()
}

/// What GitLab's answer says went wrong: its `message` or `error`, which may
/// be words, a list or one list for each field.
fn reason(answer: &[u8]) -> Option<String> {
    fn words(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) => found.push(text.clone()),
            serde_json::Value::Array(list) => {
                list.iter().for_each(|one| words(one, found));
            }
            serde_json::Value::Object(map) => {
                map.values().for_each(|one| words(one, found));
            }
            _ => {}
        }
    }
    let answer: serde_json::Value = serde_json::from_slice(answer).ok()?;
    let mut found = Vec::new();
    words(
        answer.get("message").or_else(|| answer.get("error"))?,
        &mut found,
    );
    (!found.is_empty()).then(|| printable(found.join("; ").as_bytes()))
}

/// What a run of the CLI came to.
fn finish(ran: Ran, limit: usize) -> Result<Vec<u8>, Error> {
    if ran.status.success() {
        if ran.answer.len() > limit {
            return Err(Error::TooLarge);
        }
        return Ok(ran.answer);
    }
    // The last line is the one that says most, such as when to try again.
    let line = ran
        .errors
        .split(|byte| *byte == b'\n')
        .rfind(|line| !line.iter().all(u8::is_ascii_whitespace))
        .map(printable)
        .unwrap_or_default();
    let line = line.trim().trim_start_matches("glab: ");
    if line.contains("HTTP 401") || line.starts_with("401") {
        return Err(Error::SignedOut(Kind::GitLab));
    }
    let why = reason(&ran.answer).unwrap_or_else(|| line.to_owned());
    Err(Error::Refused(format!("GitLab: {why}")))
}

impl Glab {
    /// `glab mr view --web`, or the same for an issue.
    fn view_on_the_web(
        &self,
        what: &str,
        repository: &str,
        number: u64,
    ) -> Result<(), Error> {
        if !is_project(repository) {
            return Err(Error::Unreadable("the project"));
        }
        let number = number.to_string();
        let address = format!("https://{}/{repository}", self.host);
        let arguments =
            [what, "view", &number, "--repo", &address, "--web"].map(OsString::from);
        let ran = run::run(
            command(&self.program, &arguments),
            Vec::new(),
            MAX_ANSWER_BYTES,
            DEADLINE,
        )?;
        finish(ran, MAX_ANSWER_BYTES).map(|_| ())
    }
}

impl Api for Glab {
    fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        let arguments = read_arguments(&self.host, path, fields);
        let ran = run::run(
            command(&self.program, &arguments),
            Vec::new(),
            MAX_ANSWER_BYTES,
            DEADLINE,
        )?;
        finish(ran, MAX_ANSWER_BYTES)
    }

    fn send(
        &self,
        verb: Verb,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error> {
        let arguments = write_arguments(&self.host, verb, path, body.is_some());
        let mut command = command(&self.program, &arguments);
        if body.is_some() {
            command.stdin(Stdio::piped());
        }
        let body = body.map(<[u8]>::to_vec).unwrap_or_default();
        let ran = run::run(command, body, MAX_ANSWER_BYTES, DEADLINE)?;
        finish(ran, MAX_ANSWER_BYTES)
    }

    fn browse(&self, repository: &str, number: u64) -> Result<(), Error> {
        self.view_on_the_web("mr", repository, number)
    }

    fn browse_issue(&self, repository: &str, number: u64) -> Result<(), Error> {
        self.view_on_the_web("issue", repository, number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_servers_signed_in_to_are_listed() {
        let status = br#"{"hosts":[
            {"host":"gitlab.com","state":"success","user":"dana"},
            {"host":"git.corp.test","state":"error","error":"401"},
            {"host":"--hostname=x","state":"success","user":"dana"},
            {"host":"a.test","state":"success","user":""}]}"#;
        assert_eq!(
            signed_in(status),
            [("gitlab.com".to_owned(), "dana".to_owned())]
        );
        assert!(signed_in(b"unknown flag: --output").is_empty());
    }

    #[test]
    fn requests_name_their_server_and_read_nothing_from_files() {
        assert_eq!(
            read_arguments("gitlab.com", "merge_requests", &[("search", "@secret")]),
            [
                "api",
                "--hostname",
                "gitlab.com",
                "--method",
                "GET",
                "merge_requests",
                "--raw-field",
                "search=@secret"
            ]
        );
        assert_eq!(
            write_arguments("h", Verb::Put, "p", true),
            [
                "api",
                "--hostname",
                "h",
                "--method",
                "PUT",
                "p",
                "--input",
                "-",
                "--header",
                "Content-Type: application/json"
            ]
        );
        let command = command(Path::new("glab"), &[]);
        assert_eq!(command.get_current_dir(), Some(Path::new("/")));
    }

    #[test]
    fn a_reason_is_read_whatever_its_shape() {
        for (answer, expected) in [
            (
                r#"{"message":"404 Project Not Found"}"#,
                "404 Project Not Found",
            ),
            (r#"{"error":"sha is missing"}"#, "sha is missing"),
            (
                r#"{"message":{"note":["can't be blank"],"line":["x\u001b"]}}"#,
                "x\u{b7}; can't be blank",
            ),
        ] {
            assert_eq!(reason(answer.as_bytes()).as_deref(), Some(expected));
        }
        assert_eq!(reason(b"Rate limit exceeded"), None);
    }
}
