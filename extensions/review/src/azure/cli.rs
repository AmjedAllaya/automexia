//! Running the Azure CLI, whose `rest` command signs each request with the
//! sign-in it keeps: no token is read or stored here.
//!
//! Requests are typed arguments with no shell. Each has a deadline and a limit
//! on what is kept, and the CLI is told never to prompt, install anything or
//! report use. It runs from the root folder, so that nothing on the way up to
//! the current one is picked up.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use automexia_git_screen::text::printable;
use serde::Deserialize;

use super::{encode, parse, Api, AzureDevOps, API_VERSION};
use crate::forge::{Error, Kind, Source, Verb};
use crate::run::{self, Ran, DEADLINE, MAX_ANSWER_BYTES};

/// What Azure DevOps is to the sign-in, which every request names.
const RESOURCE: &str = "499b84ac-1321-427f-aa17-267ca6975798";
const PROFILE: &str =
    "https://app.vssps.visualstudio.com/_apis/profile/profiles/me?api-version=7.1";
const ACCOUNTS: &str = "https://app.vssps.visualstudio.com/_apis/accounts";
/// Most organizations listed.
const MAX_ORGANIZATIONS: usize = 10;

/// How the CLI is started: a program, and what comes before its arguments.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    program: PathBuf,
    before: Vec<OsString>,
}

/// The `az` in one of the folders of `path`. Where it is a Windows script,
/// the Python beside it is started as the script would start it, so that no
/// command prompt reads the arguments.
fn locate(path: &OsStr, windows: bool) -> Option<Launch> {
    let folders = std::env::split_paths(path).filter(|folder| folder.is_absolute());
    for folder in folders.take(512) {
        if !windows {
            let program = folder.join("az");
            if is_program(&program) {
                return Some(Launch {
                    program,
                    before: Vec::new(),
                });
            }
            continue;
        }
        if !["az.cmd", "az.bat"]
            .iter()
            .any(|script| folder.join(script).is_file())
        {
            continue;
        }
        // The installer puts Python one folder up; an environment of
        // Python's own puts it beside the script.
        let python = [folder.parent(), Some(folder.as_path())]
            .into_iter()
            .flatten()
            .map(|folder| folder.join("python.exe"))
            .find(|python| python.is_file());
        if let Some(program) = python {
            let before = ["-X", "utf8", "-IBm", "azure.cli"].map(OsString::from);
            return Some(Launch {
                program,
                before: before.to_vec(),
            });
        }
    }
    None
}

fn is_program(candidate: &Path) -> bool {
    // Follows a link, so a package manager's symlink is accepted.
    let Ok(metadata) = candidate.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

/// The `az` on `PATH`.
pub fn find() -> Result<Launch, Error> {
    std::env::var_os("PATH")
        .and_then(|path| locate(&path, cfg!(windows)))
        .ok_or(Error::Missing(Kind::AzureDevOps))
}

/// The arguments of one request. A body is given on standard input, where its
/// size is not limited and other programs do not see it.
fn arguments(verb: &str, url: &str, body: bool) -> Vec<OsString> {
    let input: &[&str] = if body {
        &["--body", "@-", "--headers", "Content-Type=application/json"]
    } else {
        &[]
    };
    [
        "rest",
        "--method",
        verb,
        "--url",
        url,
        "--resource",
        RESOURCE,
    ]
    .iter()
    .chain(input)
    .map(OsString::from)
    .collect()
}

/// A run of the CLI that cannot prompt.
fn command(launch: &Launch, arguments: &[OsString]) -> Command {
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.before)
        .args(arguments)
        .current_dir("/")
        .env("AZURE_CORE_COLLECT_TELEMETRY", "false")
        .env("AZURE_CORE_ONLY_SHOW_ERRORS", "true")
        .env("AZURE_CORE_NO_COLOR", "true")
        .env("AZURE_CORE_DISABLE_CONFIRM_PROMPT", "true")
        .env("AZURE_EXTENSION_USE_DYNAMIC_INSTALL", "no")
        .env("PYTHONIOENCODING", "utf-8")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

/// The message in what the service or the CLI wrote about a failure.
fn reason(errors: &str) -> String {
    let message = errors
        .find('{')
        .zip(errors.rfind('}'))
        .and_then(|(from, to)| errors.get(from..=to))
        .and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
        .and_then(|value| {
            let error = value.get("error").unwrap_or(&value);
            error.get("message")?.as_str().map(str::to_owned)
        });
    let line = message.unwrap_or_else(|| {
        let first = errors.lines().find(|line| !line.trim().is_empty());
        first
            .unwrap_or_default()
            .trim_start_matches("ERROR: ")
            .to_owned()
    });
    printable(line.trim().as_bytes())
}

/// Whether what went wrong is that nobody is signed in, or no longer is.
fn signed_out(errors: &str) -> bool {
    ["az login", "AADSTS", "Unauthorized(", "TF400813"]
        .iter()
        .any(|sign| errors.contains(sign))
}

/// What a run of the CLI came to.
fn finish(ran: Ran, limit: usize) -> Result<Vec<u8>, Error> {
    if ran.status.success() {
        if ran.answer.len() > limit {
            return Err(Error::TooLarge);
        }
        return Ok(ran.answer);
    }
    let errors = String::from_utf8_lossy(&ran.errors);
    if signed_out(&errors) {
        return Err(Error::SignedOut(Kind::AzureDevOps));
    }
    Err(Error::Refused(format!("Azure DevOps: {}", reason(&errors))))
}

fn request(
    launch: &Launch,
    verb: &str,
    url: &str,
    body: Option<&[u8]>,
) -> Result<Vec<u8>, Error> {
    let mut command = command(launch, &arguments(verb, url, body.is_some()));
    if body.is_some() {
        command.stdin(Stdio::piped());
    }
    let body = body.map(<[u8]>::to_vec).unwrap_or_default();
    let ran = run::run(command, body, MAX_ANSWER_BYTES, DEADLINE)?;
    finish(ran, MAX_ANSWER_BYTES)
}

/// The address of `path` in `organization`, with `query` and, unless it names
/// one, the version of the API.
fn address(organization: &str, path: &str, query: &[(&str, &str)]) -> String {
    let mut address = format!("https://dev.azure.com/{}/{path}", encode(organization));
    let versioned = query.iter().any(|(name, _)| *name == "api-version");
    let version = (!versioned).then_some(("api-version", API_VERSION));
    let mut mark = '?';
    for (name, value) in query.iter().copied().chain(version) {
        address.push(mark);
        address.push_str(name);
        address.push('=');
        address.push_str(&encode(value));
        mark = '&';
    }
    address
}

/// The installed `az`, asking one organization.
struct Az {
    launch: Launch,
    organization: String,
}

impl Api for Az {
    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        let url = address(&self.organization, path, query);
        request(&self.launch, "get", &url, None)
    }

    fn send(
        &self,
        verb: Verb,
        path: &str,
        query: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error> {
        let url = address(&self.organization, path, query);
        let verb = verb.name().to_ascii_lowercase();
        request(&self.launch, &verb, &url, body)
    }
}

#[derive(Deserialize)]
struct Profile {
    id: String,
}

#[derive(Deserialize)]
struct Accounts {
    value: Vec<Account>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    account_name: String,
}

/// Whether `name` can be an organization's: letters, digits and hyphens.
pub(crate) fn is_organization(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

/// The organizations of the account that is signed in, by name.
fn organizations(
    ask: impl Fn(&str) -> Result<Vec<u8>, Error>,
) -> Result<Vec<String>, Error> {
    let profile: Profile = parse(&ask(PROFILE)?, "your account")?;
    if !super::is_id(&profile.id) {
        return Err(Error::Unreadable("your account"));
    }
    let url = format!("{ACCOUNTS}?memberId={}&api-version=5.0", profile.id);
    let accounts: Accounts = parse(&ask(&url)?, "your organizations")?;
    let mut names: Vec<String> = accounts
        .value
        .into_iter()
        .map(|account| account.account_name)
        .filter(|name| is_organization(name))
        .collect();
    names.sort_by_key(|name| name.to_ascii_lowercase());
    names.truncate(MAX_ORGANIZATIONS);
    Ok(names)
}

/// One source for each organization of the account the CLI is signed in to,
/// and none when it is signed in to nothing that has one.
pub fn sources(launch: &Launch, open: fn(&str) -> io::Result<()>) -> Vec<Source> {
    let names =
        organizations(|url| request(launch, "get", url, None)).unwrap_or_default();
    let several = names.len() > 1;
    names
        .into_iter()
        .map(|organization| Source {
            label: if several {
                organization.clone()
            } else {
                String::new()
            },
            host: format!("dev.azure.com/{organization}"),
            forge: Box::new(AzureDevOps::new(
                Box::new(Az {
                    launch: launch.clone(),
                    organization: organization.clone(),
                }),
                organization,
                open,
            )),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_is_an_address_and_reads_nothing_from_files() {
        let url = address(
            "acme",
            "Web%20Shop/_apis/git/pullrequests",
            &[("searchCriteria.status", "active"), ("$top", "51")],
        );
        assert_eq!(
            url,
            "https://dev.azure.com/acme/Web%20Shop/_apis/git/pullrequests\
             ?searchCriteria.status=active&$top=51&api-version=7.1"
        );
        let url = address("acme", "p", &[("path", "/a b&c=@d"), ("api-version", "x")]);
        assert_eq!(
            url,
            "https://dev.azure.com/acme/p?path=%2Fa%20b%26c%3D%40d&api-version=x"
        );
        assert_eq!(
            arguments("patch", "https://x", true),
            [
                "rest",
                "--method",
                "patch",
                "--url",
                "https://x",
                "--resource",
                RESOURCE,
                "--body",
                "@-",
                "--headers",
                "Content-Type=application/json"
            ]
        );
        let launch = Launch {
            program: "az".into(),
            before: Vec::new(),
        };
        let command = command(&launch, &[]);
        assert_eq!(command.get_current_dir(), Some(Path::new("/")));
    }

    #[test]
    fn a_failure_says_why_or_that_nobody_is_signed_in() {
        assert!(signed_out("ERROR: Please run 'az login' to setup account."));
        assert!(signed_out(
            "ERROR: AADSTS700082: The refresh token has expired"
        ));
        let errors = "ERROR: Not Found({\"$id\":\"1\",\"message\":\"TF401180: The \
                      requested pull request was not found.\"})";
        assert!(!signed_out(errors));
        assert_eq!(
            reason(errors),
            "TF401180: The requested pull request was not found."
        );
        assert_eq!(
            reason("\nERROR: Connection refused\n"),
            "Connection refused"
        );
    }

    #[test]
    fn organizations_are_those_of_the_account_signed_in() {
        let names = organizations(|url| {
            Ok(if url == PROFILE {
                br#"{"id":"0000000a-0000-0000-0000-000000000001"}"#.to_vec()
            } else {
                assert!(url.contains("memberId=0000000a-"), "{url}");
                br#"{"value":[{"accountName":"zeta"},{"accountName":"Acme"},
                    {"accountName":"../x"}]}"#
                    .to_vec()
            })
        })
        .expect("listed");
        assert_eq!(names, ["Acme", "zeta"]);
        let turned_away = organizations(|_| Ok(b"<!DOCTYPE html>".to_vec()));
        assert!(matches!(
            turned_away,
            Err(Error::SignedOut(Kind::AzureDevOps))
        ));
    }

    #[cfg(unix)]
    #[test]
    fn the_cli_is_found_as_each_system_installs_it() {
        use std::os::unix::fs::PermissionsExt;

        let folder = std::env::temp_dir().join(format!("az-{}", std::process::id()));
        let scripts = folder.join("wbin");
        std::fs::create_dir_all(&scripts).expect("folders");
        let write = |path: PathBuf, mode: u32| {
            std::fs::write(&path, "").expect("written");
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
                .expect("mode");
        };
        write(scripts.join("az.cmd"), 0o644);
        write(folder.join("python.exe"), 0o644);
        let path = std::env::join_paths([&scripts]).expect("a path");
        // Without the script's extension there is nothing to run directly.
        assert_eq!(locate(&path, false), None);
        let windows = locate(&path, true).expect("found");
        assert_eq!(windows.program, folder.join("python.exe"));
        assert_eq!(windows.before, ["-X", "utf8", "-IBm", "azure.cli"]);
        write(scripts.join("az"), 0o755);
        assert_eq!(
            locate(&path, false).map(|launch| launch.program),
            Some(scripts.join("az"))
        );
        let _ = std::fs::remove_dir_all(folder);
    }
}
