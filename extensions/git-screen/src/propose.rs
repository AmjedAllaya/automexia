//! Opening a pull request with the person's own GitHub CLI, `gh`.
//!
//! Automexia holds no token and calls no server itself: `gh` does, with the
//! account it is signed in to, after the person asks.

use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use crate::actions::{self, Failure};
use crate::git::Git;
use crate::sync;
use crate::text::printable;

/// Longest wait for `gh` before it is stopped.
const DEADLINE: Duration = Duration::from_secs(60);
const MAX_OUTPUT_BYTES: u64 = 64 * 1024;
const MAX_TEMPLATE_BYTES: usize = 32 * 1024;
const MAX_LOG_BYTES: usize = 32 * 1024;
const MAX_LISTING_BYTES: usize = 64 * 1024;
/// Commits named in a proposed description.
const MAX_COMMITS: usize = 100;
/// The name GitHub looks for, in any letter case, before its ending.
const TEMPLATE: &str = "pull_request_template";

/// What there is to do for the branch checked out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// It already has an open pull request.
    Open { number: u64, url: String },
    /// One can be opened.
    New(Proposal),
}

/// A pull request before the person has edited it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    pub branch: String,
    /// The branch the changes should go into.
    pub base: String,
    /// Commits the base does not have, or `None` when that is not known here.
    pub commits: Option<usize>,
    /// The title, an empty line, then the description.
    pub text: String,
}

/// What the person asked to open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub base: String,
    pub title: String,
    pub body: String,
    pub draft: bool,
    pub reviewers: Vec<String>,
}

struct Answer {
    ok: bool,
    out: String,
    error: String,
}

impl Answer {
    fn refusal(&self) -> Failure {
        if self.error.contains("known GitHub host") {
            return Failure(
                "No remote here is on GitHub. Other hosts are not supported yet."
                    .to_owned(),
            );
        }
        let said = self.error.lines().find(|line| !line.trim().is_empty());
        Failure(format!(
            "gh: {}",
            printable(said.unwrap_or("it gave no reason").trim().as_bytes())
        ))
    }
}

/// Run `gh` in the repository, without a question it could wait on.
fn ask(git: &Git, gh: &Path, arguments: &[OsString]) -> Result<Answer, Failure> {
    let mut command = Command::new(gh);
    git.place(&mut command);
    command
        .args(arguments)
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let (sender, receiver) = mpsc::channel();
    let pipes: [(bool, Option<Box<dyn Read + Send>>); 2] = [
        (false, child.stdout.take().map(|pipe| Box::new(pipe) as _)),
        (true, child.stderr.take().map(|pipe| Box::new(pipe) as _)),
    ];
    for (is_error, pipe) in pipes {
        let sender = sender.clone();
        // Not joined: a program `gh` started may hold the pipe after it ends.
        thread::spawn(move || {
            let mut kept = Vec::new();
            if let Some(mut pipe) = pipe {
                let _ = (&mut pipe).take(MAX_OUTPUT_BYTES).read_to_end(&mut kept);
                let _ = io::copy(&mut pipe, &mut io::sink());
            }
            let _ = sender.send((is_error, String::from_utf8_lossy(&kept).into_owned()));
        });
    }
    let until = Instant::now() + DEADLINE;
    let (mut out, mut error) = (String::new(), String::new());
    for _ in 0..2 {
        let left = until.saturating_duration_since(Instant::now());
        let Ok((is_error, text)) = receiver.recv_timeout(left) else {
            let _ = child.kill();
            let _ = child.wait();
            return Err(Failure(
                "gh took too long. Look on GitHub before trying again.".to_owned(),
            ));
        };
        if is_error {
            error = text;
        } else {
            out = text;
        }
    }
    let ok = child.wait()?.success();
    Ok(Answer { ok, out, error })
}

fn words<const N: usize>(words: [&str; N]) -> Vec<OsString> {
    words.into_iter().map(OsString::from).collect()
}

/// The open pull request of the branch, or what a new one would hold.
pub fn prepare(git: &Git, gh: &Path) -> Result<Found, Failure> {
    let branch = sync::current(git)?;
    let remote = actions::push_remote(git, &branch)?;
    sent(git, &remote, &branch)?;
    if let Some(found) = existing(git, gh)? {
        return Ok(found);
    }
    let base = base(git, gh, &branch)?;
    let since = since(git, &remote, &base)?;
    let messages = messages(git, since.as_deref())?;
    if messages.is_empty() {
        return Err(Failure(format!(
            "{} already has these commits. For new work, make a branch with n.",
            printable(base.as_bytes())
        )));
    }
    let text = compose(&branch, &messages, template(git)?.as_deref());
    Ok(Found::New(Proposal {
        commits: since.map(|_| messages.len()),
        branch,
        base,
        text,
    }))
}

/// Refuse while the remote does not have exactly what is checked out.
fn sent(git: &Git, remote: &str, branch: &str) -> Result<(), Failure> {
    let here = git.answer(["rev-parse", "--verify", "--quiet", "HEAD"])?;
    let tracking = format!("refs/remotes/{remote}/{branch}");
    match git.answer(["rev-parse", "--verify", "--quiet", &tracking])? {
        None => Err(Failure("Send this branch first with P.".to_owned())),
        there if there != here => Err(Failure(format!(
            "{} has other commits than your branch. Press P first.",
            printable(format!("{remote}/{branch}").as_bytes())
        ))),
        Some(_) => Ok(()),
    }
}

fn existing(git: &Git, gh: &Path) -> Result<Option<Found>, Failure> {
    let answer = ask(
        git,
        gh,
        &words(["pr", "view", "--json", "number,url,state"]),
    )?;
    if !answer.ok {
        return if answer.error.contains("no pull requests found") {
            Ok(None)
        } else {
            Err(answer.refusal())
        };
    }
    let found: serde_json::Value = serde_json::from_str(&answer.out)
        .map_err(|_| Failure("gh gave an answer that cannot be read.".to_owned()))?;
    let open = found["state"].as_str() == Some("OPEN");
    Ok(open.then(|| Found::Open {
        number: found["number"].as_u64().unwrap_or_default(),
        url: printable(found["url"].as_str().unwrap_or_default().as_bytes()),
    }))
}

/// The branch set for this one, else the repository's default branch.
fn base(git: &Git, gh: &Path, branch: &str) -> Result<String, Failure> {
    let chosen = format!("branch.{branch}.gh-merge-base");
    if let Some(base) = git.answer(["config", "--get", &chosen])? {
        return Ok(base);
    }
    let answer = ask(
        git,
        gh,
        &words(["repo", "view", "--json", "defaultBranchRef"]),
    )?;
    if !answer.ok {
        return Err(answer.refusal());
    }
    serde_json::from_str::<serde_json::Value>(&answer.out)
        .ok()
        .and_then(|found| {
            let name = found["defaultBranchRef"]["name"].as_str()?;
            (!name.is_empty()).then(|| name.to_owned())
        })
        .ok_or_else(|| Failure("gh did not name a default branch.".to_owned()))
}

/// The remote-tracking branch to count new commits from, in the order `gh`
/// looks for the repository a pull request goes to.
fn since(git: &Git, remote: &str, base: &str) -> Result<Option<String>, Failure> {
    for name in ["upstream", remote, "origin"] {
        let tracking = format!("refs/remotes/{name}/{base}");
        if git
            .answer(["rev-parse", "--verify", "--quiet", &tracking])?
            .is_some()
        {
            return Ok(Some(tracking));
        }
    }
    Ok(None)
}

/// The messages of the commits to propose, oldest first. Without a branch to
/// count from, only the last one.
fn messages(git: &Git, since: Option<&str>) -> Result<Vec<String>, Failure> {
    let mut arguments = words(["log", "--reverse", "-z", "--format=%B"]);
    match since {
        Some(since) => {
            arguments.push(format!("--max-count={MAX_COMMITS}").into());
            arguments.push(format!("{since}..HEAD").into());
        }
        None => arguments.push("--max-count=1".into()),
    }
    let listed = git.read(&arguments, MAX_LOG_BYTES)?;
    Ok(String::from_utf8_lossy(&listed.stdout)
        .split('\0')
        .map(clean)
        .filter(|message| !message.is_empty())
        .collect())
}

/// Text from the repository, safe to draw and to edit.
fn clean(text: &str) -> String {
    let lines: Vec<String> = text
        .lines()
        .map(|line| printable(line.as_bytes()))
        .collect();
    lines.join("\n").trim().to_owned()
}

/// The title, an empty line and the description. One commit gives its own
/// message; several give the branch's name and a list of their titles. A
/// template replaces the description.
fn compose(branch: &str, messages: &[String], template: Option<&str>) -> String {
    let (title, described) = match messages {
        [only] => {
            let (title, rest) = only.split_once('\n').unwrap_or((only, ""));
            (title.to_owned(), rest.trim().to_owned())
        }
        many => {
            let listed: Vec<String> = many
                .iter()
                .map(|message| {
                    format!("- {}", message.lines().next().unwrap_or_default())
                })
                .collect();
            (named(branch), listed.join("\n"))
        }
    };
    let body = template.map_or(described, str::to_owned);
    format!("{title}\n\n{body}").trim_end().to_owned()
}

/// `feat/faster-search` reads as `Faster search`.
fn named(branch: &str) -> String {
    let last = branch.rsplit('/').next().unwrap_or(branch);
    let spaced = last.replace(['-', '_'], " ");
    let mut letters = spaced.trim().chars();
    match letters.next() {
        Some(first) => first.to_uppercase().chain(letters).collect(),
        None => branch.to_owned(),
    }
}

/// How early GitHub looks in the folder of `path`; `None` when it does not.
fn template_rank(path: &str) -> Option<u8> {
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    let file = file.to_lowercase();
    let (stem, ending) = file.rsplit_once('.')?;
    if stem != TEMPLATE || !matches!(ending, "md" | "txt") {
        return None;
    }
    match folder {
        ".github" => Some(0),
        "" => Some(1),
        "docs" => Some(2),
        _ => None,
    }
}

fn listing(git: &Git, folders: &[&str]) -> Result<Vec<String>, Failure> {
    let mut arguments = words(["ls-tree", "-z", "--name-only", "HEAD", "--"]);
    arguments.extend(folders.iter().map(OsString::from));
    let listed = git.read(&arguments, MAX_LISTING_BYTES)?;
    Ok(String::from_utf8_lossy(&listed.stdout)
        .split('\0')
        .filter(|path| !path.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The committed pull request template, if there is exactly one to use.
///
/// It is read from the commit, not the working folder, so a link in the folder
/// cannot bring another file's content into the description.
fn template(git: &Git) -> Result<Option<String>, Failure> {
    let listed = listing(git, &["./", ".github/", "docs/"])?;
    let mut found = listed
        .iter()
        .filter_map(|path| Some((template_rank(path)?, path.clone())))
        .min();
    if found.is_none() {
        // A folder of templates: used only when it holds a single one.
        let folder = listed.iter().find(|path| {
            let name = path.rsplit('/').next().unwrap_or(path);
            name.eq_ignore_ascii_case(TEMPLATE)
        });
        if let Some(folder) = folder {
            let mut inside = listing(git, &[&format!("{folder}/")])?;
            inside.retain(|path| path.to_lowercase().ends_with(".md"));
            found = match inside.as_slice() {
                [only] => Some((0, only.clone())),
                _ => None,
            };
        }
    }
    let Some((_, path)) = found else {
        return Ok(None);
    };
    let blob = format!("HEAD:{path}");
    let read = git.read(["cat-file", "blob", &blob], MAX_TEMPLATE_BYTES)?;
    Ok(Some(clean(&String::from_utf8_lossy(&read.stdout))))
}

/// Open the pull request and give its address.
pub fn create(git: &Git, gh: &Path, request: &Request) -> Result<String, Failure> {
    // In a file, because a long description does not fit on a command line.
    let folder = actions::private_folder(git);
    fs::create_dir_all(&folder)?;
    let file = folder.join("pull-request-body.md");
    fs::write(&file, &request.body)?;
    let mut arguments = words(["pr", "create"]);
    arguments.push(format!("--base={}", request.base).into());
    arguments.push(format!("--title={}", request.title).into());
    let mut body = OsString::from("--body-file=");
    body.push(&file);
    arguments.push(body);
    if request.draft {
        arguments.push("--draft".into());
    }
    for reviewer in &request.reviewers {
        arguments.push(format!("--reviewer={reviewer}").into());
    }
    let answer = ask(git, gh, &arguments);
    let _ = fs::remove_file(&file);
    let answer = answer?;
    if !answer.ok {
        return Err(answer.refusal());
    }
    let url = answer
        .out
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| line.starts_with("https://"));
    Ok(url.map_or_else(String::new, |url| printable(url.as_bytes())))
}

/// Show the branch's pull request in the browser.
pub fn browse(git: &Git, gh: &Path) -> Result<(), Failure> {
    let answer = ask(git, gh, &words(["pr", "view", "--web"]))?;
    if answer.ok {
        Ok(())
    } else {
        Err(answer.refusal())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(messages: &[&str], template: Option<&str>) -> String {
        let messages: Vec<String> = messages.iter().map(|&m| m.to_owned()).collect();
        compose("feat/faster-search", &messages, template)
    }

    #[test]
    fn one_commit_gives_its_message_and_several_give_a_list() {
        assert_eq!(text(&["Add it"], None), "Add it");
        assert_eq!(text(&["Add it\n\nBecause."], None), "Add it\n\nBecause.");
        assert_eq!(
            text(&["One\n\nwhy", "Two"], None),
            "Faster search\n\n- One\n- Two"
        );
        assert_eq!(
            text(&["Add it\n\nBecause."], Some("## What")),
            "Add it\n\n## What"
        );
    }

    #[test]
    fn a_branch_name_reads_as_a_title() {
        assert_eq!(named("feat/faster-search"), "Faster search");
        assert_eq!(named("fix_the_thing"), "Fix the thing");
        assert_eq!(named("x/"), "x/");
    }

    #[test]
    fn templates_are_found_where_github_looks() {
        assert_eq!(template_rank(".github/PULL_REQUEST_TEMPLATE.md"), Some(0));
        assert_eq!(template_rank("pull_request_template.md"), Some(1));
        assert_eq!(template_rank("docs/pull_request_template.txt"), Some(2));
        assert_eq!(template_rank("src/pull_request_template.md"), None);
        assert_eq!(template_rank("docs/pull_request_template"), None);
        assert_eq!(template_rank(".github/workflows"), None);
    }

    #[test]
    fn text_from_a_repository_cannot_control_the_terminal() {
        let cleaned = clean("Title\u{1b}[2J\r\n\nbody\u{202e}\n\n");
        assert_eq!(cleaned, "Title·[2J\n\nbody·");
    }
}
