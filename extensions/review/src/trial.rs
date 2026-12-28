//! Trying a change: a fresh copy of its commit, and one program run in it.
//!
//! The program is the one the person typed, started without a shell, and
//! nothing here starts it unasked. What it runs is someone else's code with
//! this person's rights: a copy and a cleared environment narrow what is
//! handed over by accident, and are no sandbox.

use std::collections::{BTreeMap, VecDeque};
use std::ffi::OsString;
use std::fs;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use automexia_git_screen::git::{Git, GitError};
use automexia_git_screen::text::printable;
use process_wrap::std::{ChildWrapper, CommandWrap};

use crate::commits::is_commit;
use crate::forge::Kind;
use crate::pull::PullRequest;
use crate::suggest::Files;

/// Longest command line that can be typed or remembered.
pub const MAX_COMMAND_BYTES: usize = 1024;
/// Repositories whose command is remembered.
const MAX_REMEMBERED: usize = 200;
/// Output kept from one run, and the longest line of it.
pub const MAX_LINES: usize = 5_000;
const MAX_LINE_BYTES: usize = 4 * 1024;
/// How long output is still collected after the program ended, when something
/// it started keeps the pipe open.
const LINGER: Duration = Duration::from_secs(1);
/// Variables that point Git somewhere else than the copy.
const GIT_PLACES: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
];

/// The program and its arguments. Quotes keep words together; every other
/// character, a backslash too, stands for itself.
pub fn split(typed: &str) -> Result<Vec<String>, String> {
    if typed.len() > MAX_COMMAND_BYTES {
        return Err("That command is too long; put it in a script.".to_owned());
    }
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for character in typed.trim().chars() {
        match quote {
            Some(open) if character == open => quote = None,
            Some(_) => word.get_or_insert_default().push(character),
            None if character == '"' || character == '\'' => {
                quote = Some(character);
                word.get_or_insert_default();
            }
            None if character.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(character),
        }
    }
    if quote.is_some() {
        return Err("A quote is not closed.".to_owned());
    }
    words.extend(word);
    let shell = ["&&", "||", "|", ";", ">", ">>", "<", "&"];
    if words.iter().any(|word| shell.contains(&word.as_str())) {
        return Err(
            "One program runs, without a shell. Put several steps in a script and run \
             that."
                .to_owned(),
        );
    }
    if words.first().is_none_or(String::is_empty) {
        return Err("Type the command that tries the change.".to_owned());
    }
    Ok(words)
}

/// Whether a variable's name says it holds something that signs in.
pub fn is_secret(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    [
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "API_KEY",
        "APIKEY",
        "PRIVATE_KEY",
        "ACCESS_KEY",
        "SSH_AUTH_SOCK",
    ]
    .iter()
    .any(|part| name.contains(part))
}

/// The private folder for copies, and the commands typed before.
#[derive(Clone, Debug)]
pub struct Trials {
    folder: PathBuf,
    files: Files,
}

impl Trials {
    pub fn new(folder: PathBuf, files: Files) -> Self {
        Trials { folder, files }
    }

    fn remembered_file(&self) -> PathBuf {
        self.folder.join("commands.json")
    }

    /// The last command typed for each repository.
    pub fn commands(&self) -> BTreeMap<String, String> {
        let limit = (MAX_REMEMBERED * (MAX_COMMAND_BYTES * 2)) as u64;
        (self.files.read)(&self.remembered_file(), limit)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub fn remember(&self, repository: &str, command: &str) -> Result<(), String> {
        let mut commands = self.commands();
        if commands.len() >= MAX_REMEMBERED && !commands.contains_key(repository) {
            commands.pop_first();
        }
        commands.insert(repository.to_owned(), command.to_owned());
        let text = serde_json::to_vec(&commands).map_err(|error| error.to_string())?;
        (self.files.ensure_folder)(&self.folder)?;
        (self.files.write)(&self.remembered_file(), &text)
    }
}

/// The parts of a repository's path in a remote's address, to compare.
fn path_parts(address: &str) -> Vec<String> {
    let parts = written_parts(address);
    parts.iter().map(|part| part.to_lowercase()).collect()
}

/// The same parts, as they are written.
fn written_parts(address: &str) -> Vec<String> {
    let after_host = match address.split_once("://") {
        Some((_, rest)) => rest.split_once('/').map_or("", |(_, path)| path),
        // `host:path`, but not the drive letter of a Windows folder.
        None => match address.split_once(':') {
            Some((host, path)) if host.len() > 1 => path,
            _ => address,
        },
    };
    let mut parts: Vec<String> = after_host
        .split(['/', '\\'])
        .filter(|part| !part.is_empty() && *part != "_git")
        .map(|part| part.replace("%20", " "))
        .collect();
    if let Some(last) = parts.last_mut() {
        if let Some(bare) = last.strip_suffix(".git") {
            *last = bare.to_owned();
        }
    }
    parts
}

/// The server a remote's address names, without who signs in or a port.
fn server(address: &str) -> Option<String> {
    let rest = match address.split_once("://") {
        Some((_, rest)) => rest.split('/').next()?,
        // `host:path`, but not the drive letter of a Windows folder.
        None => address
            .split_once(':')
            .map(|(host, _)| host)
            .filter(|host| host.len() > 1 && !host.contains(['/', '\\']))?,
    };
    let host = rest.rsplit('@').next()?.split(':').next()?;
    Some(host.to_ascii_lowercase())
}

/// The repository that `address` is on the service at `host`: `owner/name`,
/// a GitLab project's path, or for Azure DevOps the project. `host` is as an
/// account names it, such as `github.com` or `dev.azure.com/organization`.
pub(crate) fn on_host(address: &str, kind: Kind, host: &str) -> Option<String> {
    let server = server(address)?;
    let parts = written_parts(address);
    match kind {
        Kind::AzureDevOps => {
            let (_, organization) = host.split_once('/')?;
            let organization = organization.to_ascii_lowercase();
            let named = |part: Option<&String>| {
                part.is_some_and(|part| part.eq_ignore_ascii_case(&organization))
            };
            let ours = match server.as_str() {
                "dev.azure.com" => named(parts.first()),
                "ssh.dev.azure.com" => named(parts.get(1)),
                server => {
                    server.strip_suffix(".visualstudio.com")
                        == Some(organization.as_str())
                }
            };
            ours.then(|| azure_project(address)).flatten()
        }
        _ if !server.eq_ignore_ascii_case(host) => None,
        Kind::GitHub => match parts.as_slice() {
            [owner, name] => Some(format!("{owner}/{name}")),
            _ => None,
        },
        Kind::GitLab => (parts.len() >= 2).then(|| parts.join("/")),
    }
}

/// The addresses this clone fetches from, `origin`'s first.
pub(crate) fn remote_addresses(git: &Git) -> Result<Vec<String>, GitError> {
    let listed = git.read(["remote", "-v"], 64 * 1024)?;
    let listed = String::from_utf8_lossy(&listed.stdout);
    let mut remotes: Vec<(&str, &str)> = listed
        .lines()
        .filter_map(|line| {
            let (name, rest) = line.split_once('\t')?;
            Some((name, rest.strip_suffix(" (fetch)")?))
        })
        .collect();
    remotes.sort_by_key(|(name, _)| *name != "origin");
    let addresses = remotes.into_iter().map(|(_, address)| address.to_owned());
    Ok(addresses.collect())
}

/// The remote of this clone that is `repository`, `origin` first.
pub(crate) fn remote_of(git: &Git, repository: &str) -> Result<Option<String>, GitError> {
    let wanted = path_parts(repository);
    remote_matching(git, |address| path_parts(address).ends_with(&wanted))
}

/// The remote of this clone that is a repository of the Azure DevOps
/// `project`, `origin` first.
pub(crate) fn remote_of_project(
    git: &Git,
    project: &str,
) -> Result<Option<String>, GitError> {
    let wanted = project.to_lowercase();
    remote_matching(git, |address| {
        azure_project(address).is_some_and(|named| named.to_lowercase() == wanted)
    })
}

/// The project a repository's address on Azure DevOps names, which is before
/// the repository. It is left out when the two have the same name.
fn azure_project(address: &str) -> Option<String> {
    let mut parts = written_parts(address);
    let repository = parts.pop()?;
    // `dev.azure.com/organization/_git/name`, with or without a user name.
    let organization_only = parts.len() == 1
        && (address.contains("//dev.azure.com/") || address.contains("@dev.azure.com/"));
    match parts.pop() {
        Some(project) if !organization_only => Some(project),
        _ => Some(repository),
    }
}

fn remote_matching(
    git: &Git,
    matches: impl Fn(&str) -> bool,
) -> Result<Option<String>, GitError> {
    let listed = git.read(["remote", "-v"], 64 * 1024)?;
    let listed = String::from_utf8_lossy(&listed.stdout);
    let mut matching = listed.lines().filter_map(|line| {
        let (name, rest) = line.split_once('\t')?;
        let address = rest.strip_suffix(" (fetch)")?;
        matches(address).then_some(name)
    });
    let first = matching.next();
    Ok(first
        .filter(|name| *name == "origin")
        .or_else(|| matching.find(|name| *name == "origin"))
        .or(first)
        .map(str::to_owned))
}

/// The ref under which a service offers a change's commits.
fn offered(kind: Kind, number: u64) -> String {
    match kind {
        Kind::GitHub => format!("refs/pull/{number}/head"),
        Kind::GitLab => format!("refs/merge-requests/{number}/head"),
        Kind::AzureDevOps => format!("refs/pull/{number}/merge"),
    }
}

fn has_commit(git: &Git, commit: &str) -> Result<bool, GitError> {
    let object = format!("{commit}^{{commit}}");
    Ok(git
        .answer([
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &object,
        ])?
        .is_some())
}

/// Where `name` is. A bare name is looked for on `PATH` only, never in the
/// copy, so the change cannot put its own program in the way.
fn program(name: &str, copy: &Path) -> Result<PathBuf, String> {
    if name.contains(['/', '\\']) {
        return Ok(copy.join(name));
    }
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    std::env::var_os("PATH")
        .into_iter()
        .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
        .filter(|folder| folder.is_absolute())
        .flat_map(|folder| {
            endings
                .iter()
                .map(move |ending| folder.join(format!("{name}{ending}")))
        })
        .find(|candidate| candidate.is_file())
        .ok_or_else(|| format!("{} is not on PATH.", printable(name.as_bytes())))
}

/// The copy of one commit, removed again when dropped.
struct Copy {
    git: Git,
    folder: PathBuf,
}

impl Drop for Copy {
    fn drop(&mut self) {
        let remove = [
            OsString::from("worktree"),
            OsString::from("remove"),
            OsString::from("--force"),
            self.folder.clone().into_os_string(),
        ];
        if self.git.change(remove, &[]).is_err() {
            let _ = fs::remove_dir_all(&self.folder);
            let _ = self.git.change(["worktree", "prune"], &[]);
        }
    }
}

/// Make a copy of the commit being read, from the clone at `here`.
fn copy_of(trials: &Trials, here: &Path, pull: &PullRequest) -> Result<Copy, String> {
    let repository = printable(pull.repository.as_bytes());
    let elsewhere =
        || format!("Start `automexia review` inside a clone of {repository} to try it.");
    let git = Git::open(here).map_err(|_| elsewhere())?;
    let say = |error: GitError| error.to_string();
    let remote = remote_of(&git, &pull.repository)
        .map_err(say)?
        .ok_or_else(elsewhere)?;
    if !is_commit(&pull.commit) {
        return Err("The service did not name the commit being read.".to_owned());
    }
    if !has_commit(&git, &pull.commit).map_err(say)? {
        let fetch = [
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-recurse-submodules",
            "--end-of-options",
            &remote,
            &offered(pull.kind, pull.number),
        ];
        git.change(fetch, &[]).map_err(say)?;
        if !has_commit(&git, &pull.commit).map_err(say)? {
            return Err(
                "The branch has moved. Press R, read it again, then try.".to_owned()
            );
        }
    }
    (trials.files.ensure_folder)(&trials.folder)?;
    let no_hooks = trials.folder.join("no-hooks");
    (trials.files.ensure_folder)(&no_hooks)?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |age| age.as_nanos());
    let folder = trials
        .folder
        .join(format!("copy-{}-{stamp}", std::process::id()));
    // A hook of this clone would run on the files the change wrote, which is
    // more than was agreed to.
    let mut hooks = OsString::from("core.hooksPath=");
    hooks.push(&no_hooks);
    let add = [
        OsString::from("-c"),
        hooks,
        "worktree".into(),
        "add".into(),
        "--quiet".into(),
        "--detach".into(),
        folder.clone().into_os_string(),
        pull.commit.clone().into(),
    ];
    git.change(add, &[]).map_err(say)?;
    Ok(Copy { git, folder })
}

/// The latest lines of a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Output {
    pub lines: VecDeque<String>,
    /// Lines dropped from the front.
    pub dropped: usize,
}

impl Output {
    pub fn push(&mut self, line: String) {
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
            self.dropped += 1;
        }
        self.lines.push_back(line);
    }
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Passed(Duration),
    /// With the exit code, when the program left on its own.
    Failed(Option<i32>, Duration),
    Stopped,
}

/// What a line of output looks like on a screen: what a progress bar left last,
/// without colors or other control sequences.
fn shown(line: &[u8]) -> String {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let line = line.rsplit(|byte| *byte == b'\r').next().unwrap_or(line);
    let mut plain = Vec::with_capacity(line.len());
    let mut bytes = line.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte != 0x1b {
            plain.push(byte);
            continue;
        }
        match bytes.next() {
            // A control sequence ends at its first byte from `@` to `~`.
            Some(b'[') => {
                bytes.by_ref().find(|byte| (0x40..=0x7e).contains(byte));
            }
            // A string sequence ends at a bell, or at `ESC \`.
            Some(b']') => {
                bytes.by_ref().find(|byte| matches!(byte, 0x07 | b'\\'));
            }
            _ => {}
        }
    }
    printable(&plain)
}

/// Send the lines of one pipe on, however long the program makes them.
fn read_lines(pipe: impl Read, lines: &SyncSender<String>) {
    let mut reader = BufReader::new(pipe);
    let mut line = Vec::new();
    while let Ok(buffer) = reader.fill_buf() {
        if buffer.is_empty() {
            break;
        }
        let end = buffer.iter().position(|byte| *byte == b'\n');
        let part = &buffer[..end.unwrap_or(buffer.len())];
        let room = MAX_LINE_BYTES.saturating_sub(line.len());
        line.extend_from_slice(&part[..part.len().min(room)]);
        let used = part.len() + usize::from(end.is_some());
        reader.consume(used);
        if end.is_some() {
            if lines.send(shown(&line)).is_err() {
                return;
            }
            line.clear();
        }
    }
    if !line.is_empty() {
        let _ = lines.send(shown(&line));
    }
}

/// A run in progress.
pub struct Running {
    /// The program, in a process group or job of its own.
    child: Box<dyn ChildWrapper>,
    lines: Receiver<String>,
    started: Instant,
    ended: Option<(ExitStatus, Instant)>,
    finished: bool,
    /// Dropped last, after the program has been ended.
    _copy: Copy,
}

/// Copy the commit of `pull` from the clone at `here` and run `words` in it.
pub fn start(
    trials: &Trials,
    here: &Path,
    pull: &PullRequest,
    words: &[String],
) -> Result<Running, String> {
    let copy = copy_of(trials, here, pull)?;
    let (name, arguments) = words.split_first().ok_or("Type a command.")?;
    let mut command = Command::new(program(name, &copy.folder)?);
    command
        .args(arguments)
        .current_dir(&copy.folder)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (variable, _) in std::env::vars_os() {
        let name = variable.to_string_lossy();
        if is_secret(&name) || GIT_PLACES.contains(&name.as_ref()) {
            command.env_remove(&variable);
        }
    }
    let mut command = CommandWrap::from(command);
    #[cfg(unix)]
    command.wrap(process_wrap::std::ProcessGroup::leader());
    #[cfg(windows)]
    command.wrap(process_wrap::std::JobObject);
    let mut child = command.spawn().map_err(|error: io::Error| {
        format!("{} did not start: {error}", printable(name.as_bytes()))
    })?;
    let (send, lines) = mpsc::sync_channel(1024);
    if let Some(pipe) = child.stdout().take() {
        let send = send.clone();
        thread::spawn(move || read_lines(pipe, &send));
    }
    if let Some(pipe) = child.stderr().take() {
        thread::spawn(move || read_lines(pipe, &send));
    }
    Ok(Running {
        child,
        lines,
        started: Instant::now(),
        ended: None,
        finished: false,
        _copy: copy,
    })
}

impl Running {
    /// Move new output into `output`, and say how it ended once it has. The
    /// second value is whether anything arrived.
    pub fn poll(&mut self, output: &mut Output) -> (Option<Outcome>, bool) {
        let mut arrived = false;
        let mut closed = false;
        // A program that never stops printing must not keep the screen here.
        for _ in 0..MAX_LINES {
            match self.lines.try_recv() {
                Ok(line) => {
                    output.push(line);
                    arrived = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    closed = true;
                    break;
                }
            }
        }
        if self.ended.is_none() {
            if let Ok(Some(status)) = self.child.try_wait() {
                self.ended = Some((status, Instant::now()));
            }
        }
        let Some((status, at)) = self.ended else {
            return (None, arrived);
        };
        if !closed && at.elapsed() < LINGER {
            return (None, arrived);
        }
        // Whatever it started and left behind ends with it. No second wait
        // here: on Windows the job would wait for a notice already taken.
        let _ = self.child.start_kill();
        self.finished = true;
        let took = at.duration_since(self.started);
        let outcome = if status.success() {
            Outcome::Passed(took)
        } else {
            Outcome::Failed(status.code(), took)
        };
        (Some(outcome), arrived)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        if !self.finished {
            if self.ended.is_some() {
                let _ = self.child.start_kill();
            } else {
                let _ = self.child.kill();
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;
