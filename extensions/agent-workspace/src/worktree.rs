//! One Git worktree per agent task.
//!
//! Two agents in one checkout overwrite each other. A worktree gives each task
//! its own folder and branch while sharing the repository's history, so
//! parallel agents stay apart and each result is a branch a person can review.
//!
//! The library talks to Git through the [`Git`] port. [`SystemGit`] is the
//! adapter that starts the `git` program; the planning, parsing and checks are
//! pure and tested without it. A machine without Git gets a plain message
//! ([`WorktreeError::GitMissing`]) and everything else in Automexia keeps
//! working.
//!
//! Safety rules this module keeps:
//!
//! * Names are conservative (letters, digits, `.`, `_`, `-`), so a name is
//!   safe as a folder on every platform and can never be read as an option.
//! * No text from a person or an agent is ever passed to Git in a position
//!   where it could be read as an option.
//! * Removing a worktree never discards uncommitted work unless asked, and the
//!   main checkout can never be removed.
//! * Every Git call has a time limit and a bound on the output it keeps.

use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// Branch names get this prefix unless the caller says otherwise.
pub const DEFAULT_BRANCH_PREFIX: &str = "automexia/";
/// Longest worktree name.
pub const MAX_NAME_BYTES: usize = 48;
const MAX_GIT_OUTPUT_BYTES: u64 = 1024 * 1024;
const MAX_BASE_BYTES: usize = 200;
const MAX_PREFIX_BYTES: usize = 32;
const GIT_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_DIRTY_CHECKS: usize = 64;

/// Names a Windows folder cannot have, whatever their extension.
const RESERVED: [&str; 22] = [
    "con", "prn", "aux", "nul", "com1", "com2", "com3", "com4", "com5", "com6", "com7",
    "com8", "com9", "lpt1", "lpt2", "lpt3", "lpt4", "lpt5", "lpt6", "lpt7", "lpt8",
    "lpt9",
];

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

/// Something about worktrees went wrong, in words a person can act on.
#[derive(Debug, Eq, PartialEq)]
pub enum WorktreeError {
    /// `git` is not installed or not on the search path.
    GitMissing,
    NotARepository(PathBuf),
    InvalidName(String),
    InvalidBase(String),
    InvalidPrefix(String),
    BranchExists(String),
    PathExists(PathBuf),
    NotFound(String),
    /// The main checkout is a worktree too, and is never removed here.
    MainWorktree,
    Timeout(String),
    /// Git refused. `message` is the start of what it said.
    Git {
        command: String,
        message: String,
    },
    Io(String),
}

impl fmt::Display for WorktreeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WorktreeError::GitMissing => formatter.write_str(
                "git was not found on this machine, so agent worktrees are unavailable. Install Git to use them; the rest of Automexia works without it.",
            ),
            WorktreeError::NotARepository(path) => write!(
                formatter,
                "{} is not inside a Git repository. Run this from a repository or pass --repo.",
                path.display()
            ),
            WorktreeError::InvalidName(why) => write!(formatter, "invalid worktree name: {why}"),
            WorktreeError::InvalidBase(why) => write!(formatter, "invalid base: {why}"),
            WorktreeError::InvalidPrefix(why) => {
                write!(formatter, "invalid branch prefix: {why}")
            }
            WorktreeError::BranchExists(branch) => write!(
                formatter,
                "the branch `{branch}` already exists. Choose another name, or pass --reuse-branch to check it out in a new worktree."
            ),
            WorktreeError::PathExists(path) => write!(
                formatter,
                "{} already exists and is not empty. Choose another name or pass --path.",
                path.display()
            ),
            WorktreeError::NotFound(name) => write!(
                formatter,
                "no Automexia worktree named `{name}`. See `automexia agent worktree list`."
            ),
            WorktreeError::MainWorktree => {
                formatter.write_str("the main checkout cannot be removed this way")
            }
            WorktreeError::Timeout(command) => {
                write!(formatter, "`git {command}` took longer than a minute and was stopped")
            }
            WorktreeError::Git { command, message } => {
                write!(formatter, "`git {command}` failed: {message}")
            }
            WorktreeError::Io(message) => formatter.write_str(message),
        }
    }
}

impl std::error::Error for WorktreeError {}

// ---------------------------------------------------------------------------
// The Git port and its adapter
// ---------------------------------------------------------------------------

/// What one Git command produced.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GitOutput {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Why a Git command did not run to the end.
#[derive(Debug, Eq, PartialEq)]
pub enum GitFailure {
    NotInstalled,
    Timeout,
    Io(String),
}

/// A way to run Git in a directory. Arguments are passed as they are; nothing
/// goes through a shell.
pub trait Git {
    fn run(&self, directory: &Path, args: &[&str]) -> Result<GitOutput, GitFailure>;
}

/// Runs the `git` program.
#[derive(Clone, Debug)]
pub struct SystemGit {
    program: OsString,
    leading: Vec<OsString>,
    timeout: Duration,
    environment: Vec<(OsString, OsString)>,
    cleared: Vec<OsString>,
}

impl Default for SystemGit {
    fn default() -> Self {
        Self {
            program: OsString::from("git"),
            leading: Vec::new(),
            timeout: GIT_TIMEOUT,
            environment: Vec::new(),
            cleared: Vec::new(),
        }
    }
}

impl SystemGit {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use another program, for a Git that is not on the search path.
    pub fn with_program(mut self, program: impl Into<OsString>) -> Self {
        self.program = program.into();
        self
    }

    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Set an environment variable for every command, for example to isolate
    /// Git from the person's own configuration in a test.
    pub fn with_env(
        mut self,
        name: impl Into<OsString>,
        value: impl Into<OsString>,
    ) -> Self {
        self.environment.push((name.into(), value.into()));
        self
    }

    /// Do not pass an inherited environment variable on to Git.
    pub fn without_env(mut self, name: impl Into<OsString>) -> Self {
        self.cleared.push(name.into());
        self
    }

    /// Give the program these arguments before Git's own, for a program that
    /// starts Git somewhere else.
    pub fn with_leading_args<I>(mut self, arguments: I) -> Self
    where
        I: IntoIterator,
        I::Item: Into<OsString>,
    {
        self.leading = arguments.into_iter().map(Into::into).collect();
        self
    }
}

/// Keep at most [`MAX_GIT_OUTPUT_BYTES`] of a stream, and drain the rest so
/// the child never blocks on a full pipe.
fn collect(mut stream: impl Read) -> Vec<u8> {
    let mut kept = Vec::new();
    let _ = io::copy(&mut stream.by_ref().take(MAX_GIT_OUTPUT_BYTES), &mut kept);
    let _ = io::copy(&mut stream, &mut io::sink());
    kept
}

impl Git for SystemGit {
    fn run(&self, directory: &Path, args: &[&str]) -> Result<GitOutput, GitFailure> {
        let mut command = Command::new(&self.program);
        command
            .args(&self.leading)
            .arg("-C")
            .arg(directory)
            .args(["-c", "core.quotepath=off"])
            .args(args)
            // Never wait for a password or an editor, and keep the text
            // predictable.
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in &self.cleared {
            command.env_remove(name);
        }
        for (name, value) in &self.environment {
            command.env(name, value);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // No console window flashes up when a desktop app starts Git.
            command.creation_flags(0x0800_0000);
        }
        let mut child = command.spawn().map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => GitFailure::NotInstalled,
            _ => GitFailure::Io(error.to_string()),
        })?;
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take())
        else {
            let _ = child.kill();
            return Err(GitFailure::Io("could not capture Git's output".into()));
        };
        let (out_tx, out_rx) = mpsc::channel();
        let (err_tx, err_rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = out_tx.send(collect(stdout));
        });
        thread::spawn(move || {
            let _ = err_tx.send(collect(stderr));
        });
        let deadline = Instant::now() + self.timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    // The readers may be held open by a hook Git started;
                    // they are left to finish on their own.
                    return Err(GitFailure::Timeout);
                }
                Ok(None) => thread::sleep(Duration::from_millis(5)),
                Err(error) => return Err(GitFailure::Io(error.to_string())),
            }
        };
        let grace = Duration::from_secs(5);
        let stdout = out_rx.recv_timeout(grace).unwrap_or_default();
        let stderr = err_rx.recv_timeout(grace).unwrap_or_default();
        Ok(GitOutput {
            success: status.success(),
            stdout: String::from_utf8_lossy(&stdout).into_owned(),
            stderr: String::from_utf8_lossy(&stderr).into_owned(),
        })
    }
}

// ---------------------------------------------------------------------------
// Names
// ---------------------------------------------------------------------------

/// A worktree name that is safe as a folder and as part of a branch name.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Name(String);

impl Name {
    pub fn new(text: &str) -> Result<Self, WorktreeError> {
        let bad = |why: &str| Err(WorktreeError::InvalidName(why.to_owned()));
        if text.is_empty() || text.len() > MAX_NAME_BYTES {
            return bad(&format!("use 1 to {MAX_NAME_BYTES} characters"));
        }
        if !text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            return bad("use only letters, digits, '.', '_' and '-'");
        }
        if !text.as_bytes()[0].is_ascii_alphanumeric() {
            return bad("start with a letter or digit");
        }
        if text.contains("..") || text.ends_with('.') || text.ends_with(".lock") {
            return bad("do not use '..', a trailing '.' or a '.lock' ending");
        }
        let stem = text.split('.').next().unwrap_or(text).to_ascii_lowercase();
        if RESERVED.contains(&stem.as_str()) {
            return bad("that name is reserved on Windows");
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Name {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// Check a branch prefix such as `automexia/`.
pub fn check_prefix(prefix: &str) -> Result<(), WorktreeError> {
    let bad = |why: &str| Err(WorktreeError::InvalidPrefix(why.to_owned()));
    if prefix.len() > MAX_PREFIX_BYTES {
        return bad("it is too long");
    }
    if prefix.is_empty() {
        return Ok(());
    }
    if !prefix
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
        || prefix.starts_with(['-', '/', '.'])
        || prefix.contains("//")
        || prefix.contains("..")
        || !prefix.ends_with('/')
    {
        return bad(
            "use letters, digits, '.', '_' and '-', ending in '/', such as `automexia/`",
        );
    }
    Ok(())
}

/// A revision to start from, checked so it cannot be read as an option.
pub fn check_base(base: &str) -> Result<(), WorktreeError> {
    let bad = |why: &str| Err(WorktreeError::InvalidBase(why.to_owned()));
    if base.is_empty() || base.len() > MAX_BASE_BYTES {
        return bad("use a branch, tag or commit");
    }
    if base.starts_with('-') {
        return bad("it must not start with '-'");
    }
    if base.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return bad("it must not contain spaces or control characters");
    }
    Ok(())
}

/// The folder a worktree gets unless the caller picks one: a sibling of the
/// repository named `<repository>.worktrees`, so the repository's own tree
/// stays free of other checkouts.
pub fn default_path(repo_root: &Path, name: &Name) -> Result<PathBuf, WorktreeError> {
    let folder = repo_root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| WorktreeError::Io("the repository has no folder name".into()))?;
    let parent = repo_root
        .parent()
        .ok_or_else(|| WorktreeError::Io("the repository has no parent folder".into()))?;
    Ok(parent
        .join(format!("{folder}.worktrees"))
        .join(name.as_str()))
}

// ---------------------------------------------------------------------------
// Running Git
// ---------------------------------------------------------------------------

fn short(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("no message");
    let cleaned: String = line.chars().filter(|c| !c.is_control()).take(300).collect();
    cleaned
}

fn run(
    git: &impl Git,
    directory: &Path,
    args: &[&str],
) -> Result<GitOutput, WorktreeError> {
    let label = args
        .iter()
        .take_while(|arg| !arg.starts_with('-'))
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    git.run(directory, args).map_err(|failure| match failure {
        GitFailure::NotInstalled => WorktreeError::GitMissing,
        GitFailure::Timeout => WorktreeError::Timeout(label),
        GitFailure::Io(message) => WorktreeError::Io(message),
    })
}

fn run_ok(
    git: &impl Git,
    directory: &Path,
    args: &[&str],
) -> Result<String, WorktreeError> {
    let output = run(git, directory, args)?;
    if output.success {
        Ok(output.stdout)
    } else {
        let command = args
            .iter()
            .take_while(|arg| !arg.starts_with('-'))
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        Err(WorktreeError::Git {
            command,
            message: short(if output.stderr.trim().is_empty() {
                &output.stdout
            } else {
                &output.stderr
            }),
        })
    }
}

/// The top folder of the repository that contains `directory`.
pub fn repository_root(
    git: &impl Git,
    directory: &Path,
) -> Result<PathBuf, WorktreeError> {
    let output = run(git, directory, &["rev-parse", "--show-toplevel"])?;
    let root = output.stdout.trim();
    if !output.success || root.is_empty() {
        return Err(WorktreeError::NotARepository(directory.to_owned()));
    }
    Ok(PathBuf::from(root))
}

// ---------------------------------------------------------------------------
// Listing
// ---------------------------------------------------------------------------

/// One entry of `git worktree list`.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub head: Option<String>,
    /// The branch, without `refs/heads/`.
    pub branch: Option<String>,
    pub detached: bool,
    pub bare: bool,
    pub locked: bool,
    pub prunable: bool,
    /// Whether the folder holds uncommitted changes, when it was checked.
    pub dirty: Option<bool>,
}

/// Read the output of `git worktree list --porcelain`. Lines Git adds in the
/// future are ignored.
pub fn parse_porcelain(text: &str) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut current: Option<Entry> = None;
    for line in text.lines() {
        if line.is_empty() {
            entries.extend(current.take());
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        match key {
            "worktree" => {
                entries.extend(current.take());
                current = Some(Entry {
                    path: PathBuf::from(value),
                    ..Entry::default()
                });
            }
            _ => {
                let Some(entry) = current.as_mut() else {
                    continue;
                };
                match key {
                    "HEAD" => entry.head = Some(value.chars().take(40).collect()),
                    "branch" => {
                        entry.branch = Some(
                            value
                                .strip_prefix("refs/heads/")
                                .unwrap_or(value)
                                .to_owned(),
                        );
                    }
                    "detached" => entry.detached = true,
                    "bare" => entry.bare = true,
                    "locked" => entry.locked = true,
                    "prunable" => entry.prunable = true,
                    _ => {}
                }
            }
        }
    }
    entries.extend(current.take());
    entries
}

/// A worktree Automexia made: its branch carries the prefix.
pub fn is_managed(entry: &Entry, prefix: &str) -> bool {
    entry
        .branch
        .as_deref()
        .is_some_and(|branch| branch.len() > prefix.len() && branch.starts_with(prefix))
}

/// What to list.
#[derive(Clone, Debug)]
pub struct ListRequest {
    pub repo: PathBuf,
    pub branch_prefix: String,
    /// Include worktrees that Automexia did not make, and the main checkout.
    pub all: bool,
    /// Also check each folder for uncommitted changes.
    pub check_dirty: bool,
}

pub fn list(git: &impl Git, request: &ListRequest) -> Result<Vec<Entry>, WorktreeError> {
    check_prefix(&request.branch_prefix)?;
    let root = repository_root(git, &request.repo)?;
    let output = run_ok(git, &root, &["worktree", "list", "--porcelain"])?;
    let mut entries: Vec<Entry> = parse_porcelain(&output)
        .into_iter()
        .filter(|entry| request.all || is_managed(entry, &request.branch_prefix))
        .collect();
    if request.check_dirty {
        for entry in entries.iter_mut().take(MAX_DIRTY_CHECKS) {
            if entry.bare || entry.prunable || !entry.path.is_dir() {
                continue;
            }
            entry.dirty = run(git, &entry.path, &["status", "--porcelain"])
                .ok()
                .filter(|output| output.success)
                .map(|output| !output.stdout.trim().is_empty());
        }
    }
    Ok(entries)
}

// ---------------------------------------------------------------------------
// Adding
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct AddRequest {
    pub repo: PathBuf,
    pub name: Name,
    /// Branch, tag or commit to start from; the current commit when `None`.
    pub base: Option<String>,
    /// Where to put the folder, as an absolute path; see [`default_path`]
    /// when `None`. A relative path is refused, because Git would read it
    /// against the repository, not against where the person is.
    pub path: Option<PathBuf>,
    pub branch_prefix: String,
    /// Check out the branch if it exists instead of refusing.
    pub reuse_branch: bool,
}

/// A worktree that now exists.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Created {
    pub name: String,
    pub branch: String,
    pub path: PathBuf,
    pub head: Option<String>,
    pub reused_branch: bool,
}

fn folder_is_free(path: &Path) -> Result<(), WorktreeError> {
    match fs::read_dir(path) {
        Ok(mut entries) => {
            if entries.next().is_some() {
                Err(WorktreeError::PathExists(path.to_owned()))
            } else {
                Ok(())
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        // A file, or a folder that cannot be read: not free either way.
        Err(_) => Err(WorktreeError::PathExists(path.to_owned())),
    }
}

pub fn add(git: &impl Git, request: &AddRequest) -> Result<Created, WorktreeError> {
    check_prefix(&request.branch_prefix)?;
    if let Some(base) = &request.base {
        check_base(base)?;
    }
    let root = repository_root(git, &request.repo)?;
    let path = match &request.path {
        Some(path) if path.is_relative() => {
            return Err(WorktreeError::Io(
                "the worktree folder must be an absolute path".into(),
            ))
        }
        Some(path) => path.clone(),
        None => default_path(&root, &request.name)?,
    };
    folder_is_free(&path)?;
    let branch = format!("{}{}", request.branch_prefix, request.name);
    // Git is the judge of what a branch name may be.
    run_ok(git, &root, &["check-ref-format", "--branch", &branch]).map_err(|_| {
        WorktreeError::InvalidName(format!("`{branch}` is not a valid branch name"))
    })?;
    let exists = run(
        git,
        &root,
        &[
            "show-ref",
            "--verify",
            "--quiet",
            &format!("refs/heads/{branch}"),
        ],
    )?
    .success;
    if exists && !request.reuse_branch {
        return Err(WorktreeError::BranchExists(branch));
    }
    if let Some(base) = &request.base {
        let commit = format!("{base}^{{commit}}");
        let found = run(git, &root, &["rev-parse", "--verify", "--quiet", &commit])?;
        if !found.success {
            return Err(WorktreeError::InvalidBase(format!(
                "`{base}` is not a branch, tag or commit in this repository"
            )));
        }
    }
    let path_text = path.to_string_lossy().into_owned();
    let mut args: Vec<&str> = vec!["worktree", "add"];
    if exists {
        args.extend([path_text.as_str(), branch.as_str()]);
    } else {
        args.extend(["-b", branch.as_str(), path_text.as_str()]);
        if let Some(base) = &request.base {
            args.push(base);
        }
    }
    run_ok(git, &root, &args)?;
    let head = run(git, &path, &["rev-parse", "--short", "HEAD"])
        .ok()
        .filter(|output| output.success)
        .map(|output| output.stdout.trim().to_owned())
        .filter(|head| !head.is_empty());
    Ok(Created {
        name: request.name.to_string(),
        branch,
        path,
        head,
        reused_branch: exists,
    })
}

// ---------------------------------------------------------------------------
// Removing
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct RemoveRequest {
    pub repo: PathBuf,
    pub name: Name,
    pub branch_prefix: String,
    /// Discard uncommitted changes and unmerged commits.
    pub force: bool,
    /// Also delete the branch.
    pub delete_branch: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Removed {
    pub path: PathBuf,
    pub branch: String,
    pub branch_deleted: bool,
}

pub fn remove(git: &impl Git, request: &RemoveRequest) -> Result<Removed, WorktreeError> {
    check_prefix(&request.branch_prefix)?;
    let root = repository_root(git, &request.repo)?;
    let output = run_ok(git, &root, &["worktree", "list", "--porcelain"])?;
    let entries = parse_porcelain(&output);
    let branch = format!("{}{}", request.branch_prefix, request.name);
    let position = entries
        .iter()
        .position(|entry| entry.branch.as_deref() == Some(branch.as_str()))
        .ok_or_else(|| WorktreeError::NotFound(request.name.to_string()))?;
    if position == 0 {
        return Err(WorktreeError::MainWorktree);
    }
    let path = entries[position].path.clone();
    let path_text = path.to_string_lossy().into_owned();
    let mut args = vec!["worktree", "remove"];
    if request.force {
        // Twice also removes a locked worktree.
        args.extend(["--force", "--force"]);
    }
    args.push(&path_text);
    run_ok(git, &root, &args).map_err(|error| match error {
        WorktreeError::Git { command, message } if !request.force => WorktreeError::Git {
            command,
            message: format!("{message} (pass --force to discard changes)"),
        },
        other => other,
    })?;
    let mut branch_deleted = false;
    if request.delete_branch {
        let flag = if request.force { "-D" } else { "-d" };
        run_ok(git, &root, &["branch", flag, &branch]).map_err(|error| match error {
            WorktreeError::Git { command, message } if !request.force => {
                WorktreeError::Git {
                    command,
                    message: format!(
                        "{message}. The worktree was removed; pass --force to delete an unmerged branch"
                    ),
                }
            }
            other => other,
        })?;
        branch_deleted = true;
    }
    Ok(Removed {
        path,
        branch,
        branch_deleted,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use proptest::prelude::*;

    use super::*;

    // -- pure pieces --------------------------------------------------------

    #[test]
    fn good_names_pass_and_bad_names_fail() {
        for good in [
            "fix-login",
            "a",
            "task_1",
            "v1.2",
            "A9",
            "x".repeat(48).as_str(),
        ] {
            assert!(Name::new(good).is_ok(), "{good}");
        }
        let too_long = "x".repeat(49);
        for bad in [
            "",
            "-flag",
            ".hidden",
            "_x",
            "a b",
            "a/b",
            "a\\b",
            "a..b",
            "end.",
            "x.lock",
            "con",
            "NUL",
            "com1.txt",
            "lpt9",
            "né",
            "a\nb",
            "a:b",
            "a~b",
            "a^b",
            "a?b",
            "a*b",
            "a[b",
            "@",
            "--force",
            too_long.as_str(),
        ] {
            assert!(Name::new(bad).is_err(), "{bad:?} should be refused");
        }
    }

    #[test]
    fn prefixes_and_bases_are_checked() {
        assert!(check_prefix("").is_ok());
        assert!(check_prefix("automexia/").is_ok());
        assert!(check_prefix("team/agents/").is_ok());
        for bad in [
            "automexia",
            "/a/",
            "-a/",
            ".a/",
            "a//b/",
            "a..b/",
            "a b/",
            &"a".repeat(40),
        ] {
            assert!(check_prefix(bad).is_err(), "{bad:?}");
        }
        assert!(check_base("main").is_ok());
        assert!(check_base("origin/feature-x").is_ok());
        assert!(check_base("v1.2.3").is_ok());
        assert!(check_base("a1b2c3d").is_ok());
        for bad in [
            "",
            "-x",
            "--output=/tmp/x",
            "a b",
            "a\tb",
            "a\nb",
            &"x".repeat(201),
        ] {
            assert!(check_base(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_default_folder_is_a_sibling_of_the_repository() {
        let name = Name::new("task-1").unwrap();
        assert_eq!(
            default_path(Path::new("/work/shop"), &name).unwrap(),
            PathBuf::from("/work/shop.worktrees/task-1")
        );
        assert!(default_path(Path::new("/"), &name).is_err());
    }

    const PORCELAIN: &str = "worktree /work/shop\nHEAD 1111111111111111111111111111111111111111\nbranch refs/heads/main\n\nworktree /work/shop.worktrees/task-1\nHEAD 2222222222222222222222222222222222222222\nbranch refs/heads/automexia/task-1\n\nworktree /work/shop.worktrees/old\nHEAD 3333333333333333333333333333333333333333\ndetached\nlocked in use\nprunable gitdir file points to non-existent location\n\nworktree /work/shop.bare\nbare\n\nfuture-key something\n";

    #[test]
    fn porcelain_output_is_parsed() {
        let entries = parse_porcelain(PORCELAIN);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].branch.as_deref(), Some("main"));
        assert_eq!(entries[1].branch.as_deref(), Some("automexia/task-1"));
        assert!(entries[2].detached && entries[2].locked && entries[2].prunable);
        assert!(entries[3].bare);
        assert!(is_managed(&entries[1], DEFAULT_BRANCH_PREFIX));
        assert!(!is_managed(&entries[0], DEFAULT_BRANCH_PREFIX));
        assert!(!is_managed(&entries[2], DEFAULT_BRANCH_PREFIX));
        // A branch that is only the prefix is not a worktree of ours.
        let bare_prefix = Entry {
            branch: Some("automexia/".into()),
            ..Entry::default()
        };
        assert!(!is_managed(&bare_prefix, DEFAULT_BRANCH_PREFIX));
    }

    #[test]
    fn porcelain_parsing_tolerates_garbage() {
        assert!(parse_porcelain("").is_empty());
        assert!(parse_porcelain("\n\n\n").is_empty());
        assert!(parse_porcelain("HEAD abc\nbranch x\n").is_empty());
        let entries = parse_porcelain("worktree /a\nworktree /b\n");
        assert_eq!(entries.len(), 2);
    }

    proptest! {
        #[test]
        fn parsing_never_panics(text in "\\PC{0,400}") {
            let _ = parse_porcelain(&text);
        }

        #[test]
        fn valid_names_are_safe_everywhere(text in "[A-Za-z0-9._-]{0,60}") {
            if let Ok(name) = Name::new(&text) {
                let s = name.as_str();
                prop_assert!(!s.starts_with(['-', '.', '_']));
                prop_assert!(!s.contains(".."));
                prop_assert!(s.len() <= MAX_NAME_BYTES);
            }
        }

        #[test]
        fn bases_that_pass_are_never_options(text in "\\PC{0,60}") {
            if check_base(&text).is_ok() {
                prop_assert!(!text.starts_with('-'));
                prop_assert!(!text.chars().any(|c| c.is_whitespace() || c.is_control()));
            }
        }
    }

    // -- planning with a scripted Git ----------------------------------------

    /// Answers each call from a queue and records what was asked.
    struct Script {
        calls: RefCell<Vec<Vec<String>>>,
        answers: RefCell<VecDeque<Result<GitOutput, GitFailure>>>,
    }

    fn ok(stdout: &str) -> Result<GitOutput, GitFailure> {
        Ok(GitOutput {
            success: true,
            stdout: stdout.into(),
            stderr: String::new(),
        })
    }

    fn fail(stderr: &str) -> Result<GitOutput, GitFailure> {
        Ok(GitOutput {
            success: false,
            stdout: String::new(),
            stderr: stderr.into(),
        })
    }

    impl Script {
        fn new(answers: Vec<Result<GitOutput, GitFailure>>) -> Self {
            Self {
                calls: RefCell::new(Vec::new()),
                answers: RefCell::new(answers.into()),
            }
        }

        fn calls(&self) -> Vec<Vec<String>> {
            self.calls.borrow().clone()
        }
    }

    impl Git for Script {
        fn run(&self, _directory: &Path, args: &[&str]) -> Result<GitOutput, GitFailure> {
            self.calls
                .borrow_mut()
                .push(args.iter().map(|a| (*a).to_owned()).collect());
            self.answers
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| fail("unexpected call"))
        }
    }

    fn add_request(dir: &Path, base: Option<&str>) -> AddRequest {
        AddRequest {
            repo: dir.to_owned(),
            name: Name::new("task-1").unwrap(),
            base: base.map(str::to_owned),
            path: Some(dir.join("wt")),
            branch_prefix: DEFAULT_BRANCH_PREFIX.into(),
            reuse_branch: false,
        }
    }

    #[test]
    fn a_missing_git_is_a_plain_message() {
        let git = Script::new(vec![Err(GitFailure::NotInstalled)]);
        let error = repository_root(&git, Path::new(".")).unwrap_err();
        assert_eq!(error, WorktreeError::GitMissing);
        assert!(error.to_string().contains("rest of Automexia works"));
    }

    #[test]
    fn a_folder_outside_a_repository_is_reported() {
        let git = Script::new(vec![fail("fatal: not a git repository")]);
        let error = repository_root(&git, Path::new("/tmp/x")).unwrap_err();
        assert!(matches!(error, WorktreeError::NotARepository(_)));
    }

    #[test]
    fn adding_runs_the_expected_commands_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let git = Script::new(vec![
            ok(&format!("{root}\n")), // rev-parse --show-toplevel
            ok("automexia/task-1\n"), // check-ref-format
            fail(""),                 // show-ref: branch absent
            ok("abc\n"),              // rev-parse --verify base
            ok(""),                   // worktree add
            ok("abc1234\n"),          // rev-parse --short HEAD
        ]);
        let created = add(&git, &add_request(dir.path(), Some("main"))).unwrap();
        assert_eq!(created.branch, "automexia/task-1");
        assert_eq!(created.head.as_deref(), Some("abc1234"));
        assert!(!created.reused_branch);
        let calls = git.calls();
        assert_eq!(
            calls[1],
            ["check-ref-format", "--branch", "automexia/task-1"]
        );
        assert_eq!(
            calls[3],
            ["rev-parse", "--verify", "--quiet", "main^{commit}"]
        );
        let wt = dir.path().join("wt").to_string_lossy().into_owned();
        assert_eq!(
            calls[4],
            [
                "worktree",
                "add",
                "-b",
                "automexia/task-1",
                wt.as_str(),
                "main"
            ]
        );
    }

    #[test]
    fn an_existing_branch_is_refused_unless_reuse_is_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let git = Script::new(vec![ok(&root), ok("b"), ok("")]);
        let error = add(&git, &add_request(dir.path(), None)).unwrap_err();
        assert_eq!(
            error,
            WorktreeError::BranchExists("automexia/task-1".into())
        );

        let git = Script::new(vec![ok(&root), ok("b"), ok(""), ok(""), ok("abc\n")]);
        let mut request = add_request(dir.path(), None);
        request.reuse_branch = true;
        let created = add(&git, &request).unwrap();
        assert!(created.reused_branch);
        let wt = dir.path().join("wt").to_string_lossy().into_owned();
        assert_eq!(
            git.calls()[3],
            ["worktree", "add", wt.as_str(), "automexia/task-1"]
        );
    }

    #[test]
    fn a_bad_base_never_reaches_git() {
        let dir = tempfile::tempdir().unwrap();
        let git = Script::new(vec![]);
        let error =
            add(&git, &add_request(dir.path(), Some("--output=/etc/x"))).unwrap_err();
        assert!(matches!(error, WorktreeError::InvalidBase(_)));
        assert!(git.calls().is_empty());
    }

    #[test]
    fn an_unknown_base_is_reported_by_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let git = Script::new(vec![ok(&root), ok("b"), fail(""), fail("")]);
        let error = add(&git, &add_request(dir.path(), Some("nope"))).unwrap_err();
        assert!(error.to_string().contains("`nope`"));
    }

    #[test]
    fn a_relative_folder_is_refused_because_git_would_misread_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let git = Script::new(vec![ok(&root)]);
        let mut request = add_request(dir.path(), None);
        request.path = Some(PathBuf::from("-looks-like-an-option"));
        let error = add(&git, &request).unwrap_err();
        assert!(error.to_string().contains("absolute"));
        assert_eq!(git.calls().len(), 1, "only the repository was looked up");
    }

    #[test]
    fn a_busy_folder_is_refused_before_git_changes_anything() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        fs::create_dir(dir.path().join("wt")).unwrap();
        fs::write(dir.path().join("wt").join("file"), "x").unwrap();
        let git = Script::new(vec![ok(&root)]);
        let error = add(&git, &add_request(dir.path(), None)).unwrap_err();
        assert!(matches!(error, WorktreeError::PathExists(_)));
        assert_eq!(git.calls().len(), 1);
        // An empty folder is fine.
        fs::remove_file(dir.path().join("wt").join("file")).unwrap();
        assert!(folder_is_free(&dir.path().join("wt")).is_ok());
        // A file in the way is not.
        fs::write(dir.path().join("plain"), "x").unwrap();
        assert!(folder_is_free(&dir.path().join("plain")).is_err());
    }

    #[test]
    fn git_failures_are_shortened_and_cleaned() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let long = format!("fatal: {}\u{1b}[31mred\nsecond line", "x".repeat(500));
        // No base was given, so the verify step is skipped and the add call fails.
        let git = Script::new(vec![ok(&root), ok("b"), fail(""), fail(&long)]);
        let error = add(&git, &add_request(dir.path(), None)).unwrap_err();
        match error {
            WorktreeError::Git { message, command } => {
                assert_eq!(command, "worktree add");
                assert!(message.chars().count() <= 300);
                assert!(!message.contains('\u{1b}'));
                assert!(!message.contains("second line"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_timeout_names_the_command() {
        let git = Script::new(vec![Err(GitFailure::Timeout)]);
        let error = repository_root(&git, Path::new(".")).unwrap_err();
        assert!(error.to_string().contains("rev-parse"));
        assert!(error.to_string().contains("stopped"));
    }

    #[test]
    fn listing_filters_to_automexia_worktrees_unless_asked_for_all() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let request = |all| ListRequest {
            repo: dir.path().to_owned(),
            branch_prefix: DEFAULT_BRANCH_PREFIX.into(),
            all,
            check_dirty: false,
        };
        let git = Script::new(vec![ok(&root), ok(PORCELAIN)]);
        let entries = list(&git, &request(false)).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].branch.as_deref(), Some("automexia/task-1"));
        let git = Script::new(vec![ok(&root), ok(PORCELAIN)]);
        assert_eq!(list(&git, &request(true)).unwrap().len(), 4);
    }

    #[test]
    fn removing_the_main_checkout_or_an_unknown_name_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let request = |name: &str, prefix: &str| RemoveRequest {
            repo: dir.path().to_owned(),
            name: Name::new(name).unwrap(),
            branch_prefix: prefix.into(),
            force: false,
            delete_branch: false,
        };
        let git = Script::new(vec![ok(&root), ok(PORCELAIN)]);
        let error = remove(&git, &request("nothing", DEFAULT_BRANCH_PREFIX)).unwrap_err();
        assert_eq!(error, WorktreeError::NotFound("nothing".into()));
        // The main checkout is on `main`; with an empty prefix the name matches it.
        let git = Script::new(vec![ok(&root), ok(PORCELAIN)]);
        let error = remove(&git, &request("main", "")).unwrap_err();
        assert_eq!(error, WorktreeError::MainWorktree);
        assert_eq!(git.calls().len(), 2);
    }

    #[test]
    fn removal_passes_force_and_branch_flags_as_asked() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let request = |force, delete_branch| RemoveRequest {
            repo: dir.path().to_owned(),
            name: Name::new("task-1").unwrap(),
            branch_prefix: DEFAULT_BRANCH_PREFIX.into(),
            force,
            delete_branch,
        };
        let git = Script::new(vec![ok(&root), ok(PORCELAIN), ok(""), ok("")]);
        let removed = remove(&git, &request(false, true)).unwrap();
        assert!(removed.branch_deleted);
        let calls = git.calls();
        assert_eq!(
            calls[2],
            ["worktree", "remove", "/work/shop.worktrees/task-1"]
        );
        assert_eq!(calls[3], ["branch", "-d", "automexia/task-1"]);

        let git = Script::new(vec![ok(&root), ok(PORCELAIN), ok(""), ok("")]);
        remove(&git, &request(true, true)).unwrap();
        let calls = git.calls();
        assert_eq!(
            calls[2],
            [
                "worktree",
                "remove",
                "--force",
                "--force",
                "/work/shop.worktrees/task-1"
            ]
        );
        assert_eq!(calls[3], ["branch", "-D", "automexia/task-1"]);
    }

    #[test]
    fn a_refused_removal_says_how_to_force_it() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().into_owned();
        let git = Script::new(vec![
            ok(&root),
            ok(PORCELAIN),
            fail("fatal: contains modified or untracked files, use --force to delete it"),
        ]);
        let error = remove(
            &git,
            &RemoveRequest {
                repo: dir.path().to_owned(),
                name: Name::new("task-1").unwrap(),
                branch_prefix: DEFAULT_BRANCH_PREFIX.into(),
                force: false,
                delete_branch: false,
            },
        )
        .unwrap_err();
        assert!(error.to_string().contains("pass --force"));
    }

    // -- the real thing ------------------------------------------------------

    fn git_installed() -> bool {
        Command::new("git")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
    }

    /// Git isolated from the machine's own configuration.
    fn isolated_git(home: &Path) -> SystemGit {
        let config = home.join("gitconfig");
        fs::write(&config, "").unwrap();
        SystemGit::new()
            .with_env("GIT_CONFIG_GLOBAL", &config)
            .with_env("GIT_CONFIG_NOSYSTEM", "1")
            .with_env("GIT_AUTHOR_NAME", "Test")
            .with_env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .with_env("GIT_COMMITTER_NAME", "Test")
            .with_env("GIT_COMMITTER_EMAIL", "test@example.invalid")
    }

    /// A repository with one commit on `main`. Returns its folder.
    fn repository(base: &Path, git: &SystemGit) -> PathBuf {
        let repo = base.join("shop");
        fs::create_dir_all(&repo).unwrap();
        for args in [
            &["init", "--quiet"][..],
            &["symbolic-ref", "HEAD", "refs/heads/main"][..],
        ] {
            assert!(git.run(&repo, args).unwrap().success);
        }
        fs::write(repo.join("readme.txt"), "hello\n").unwrap();
        for args in [
            &["add", "readme.txt"][..],
            &["commit", "--quiet", "-m", "first"][..],
        ] {
            let output = git.run(&repo, args).unwrap();
            assert!(output.success, "{args:?}: {}", output.stderr);
        }
        fs::canonicalize(&repo).unwrap()
    }

    fn lifecycle_request(repo: &Path, name: &str) -> (AddRequest, RemoveRequest) {
        let name = Name::new(name).unwrap();
        (
            AddRequest {
                repo: repo.to_owned(),
                name: name.clone(),
                base: None,
                path: None,
                branch_prefix: DEFAULT_BRANCH_PREFIX.into(),
                reuse_branch: false,
            },
            RemoveRequest {
                repo: repo.to_owned(),
                name,
                branch_prefix: DEFAULT_BRANCH_PREFIX.into(),
                force: false,
                delete_branch: false,
            },
        )
    }

    #[test]
    fn a_worktree_lives_through_add_list_and_remove_with_real_git() {
        if !git_installed() {
            eprintln!("git is not installed; skipping");
            return;
        }
        let base = tempfile::tempdir().unwrap();
        let git = isolated_git(base.path());
        let repo = repository(base.path(), &git);

        let (add_request, remove_request) = lifecycle_request(&repo, "task-1");
        let created = add(&git, &add_request).unwrap();
        assert_eq!(created.branch, "automexia/task-1");
        assert!(created.path.join("readme.txt").is_file());
        // Git reports the repository in its own form, which differs from the
        // canonical one on Windows.
        assert_eq!(
            fs::canonicalize(&created.path).unwrap(),
            fs::canonicalize(base.path())
                .unwrap()
                .join("shop.worktrees")
                .join("task-1")
        );
        assert!(created.head.is_some());

        let listed = list(
            &git,
            &ListRequest {
                repo: repo.clone(),
                branch_prefix: DEFAULT_BRANCH_PREFIX.into(),
                all: false,
                check_dirty: true,
            },
        )
        .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].dirty, Some(false));

        fs::write(created.path.join("new.txt"), "work in progress").unwrap();
        let listed = list(
            &git,
            &ListRequest {
                repo: repo.clone(),
                branch_prefix: DEFAULT_BRANCH_PREFIX.into(),
                all: true,
                check_dirty: true,
            },
        )
        .unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed.iter().any(|e| e.dirty == Some(true)));

        // Uncommitted work is protected unless the person insists.
        let refused = remove(&git, &remove_request).unwrap_err();
        assert!(refused.to_string().contains("--force"), "{refused}");
        assert!(created.path.exists());

        let mut forced = remove_request.clone();
        forced.force = true;
        forced.delete_branch = true;
        let removed = remove(&git, &forced).unwrap();
        assert!(removed.branch_deleted);
        assert!(!created.path.exists());
        let after = list(
            &git,
            &ListRequest {
                repo: repo.clone(),
                branch_prefix: DEFAULT_BRANCH_PREFIX.into(),
                all: false,
                check_dirty: false,
            },
        )
        .unwrap();
        assert!(after.is_empty());
    }

    #[test]
    fn real_git_refuses_duplicates_bad_bases_and_the_main_checkout() {
        if !git_installed() {
            eprintln!("git is not installed; skipping");
            return;
        }
        let base = tempfile::tempdir().unwrap();
        let git = isolated_git(base.path());
        let repo = repository(base.path(), &git);

        let (add_request, _) = lifecycle_request(&repo, "dup");
        add(&git, &add_request).unwrap();
        let again = add(&git, &add_request).unwrap_err();
        assert!(matches!(
            again,
            WorktreeError::PathExists(_) | WorktreeError::BranchExists(_)
        ));

        let (mut other, _) = lifecycle_request(&repo, "other");
        other.base = Some("no-such-branch".into());
        assert!(matches!(
            add(&git, &other).unwrap_err(),
            WorktreeError::InvalidBase(_)
        ));
        other.base = Some("main".into());
        assert!(add(&git, &other).is_ok());

        // The branch of a removed worktree can be reused.
        let (_, mut remove_dup) = lifecycle_request(&repo, "dup");
        remove_dup.force = true;
        remove(&git, &remove_dup).unwrap();
        let (mut reuse, _) = lifecycle_request(&repo, "dup");
        assert!(matches!(
            add(&git, &reuse).unwrap_err(),
            WorktreeError::BranchExists(_)
        ));
        reuse.reuse_branch = true;
        assert!(add(&git, &reuse).unwrap().reused_branch);

        // The main checkout is never removable, even with an empty prefix.
        let main = RemoveRequest {
            repo: repo.clone(),
            name: Name::new("main").unwrap(),
            branch_prefix: String::new(),
            force: true,
            delete_branch: true,
        };
        assert_eq!(
            remove(&git, &main).unwrap_err(),
            WorktreeError::MainWorktree
        );
        assert!(repo.join("readme.txt").exists());
    }

    #[test]
    fn real_git_outside_a_repository_and_without_git() {
        let base = tempfile::tempdir().unwrap();
        let missing = SystemGit::new().with_program("automexia-no-such-git-program");
        assert_eq!(
            repository_root(&missing, base.path()).unwrap_err(),
            WorktreeError::GitMissing
        );
        if !git_installed() {
            return;
        }
        let git =
            isolated_git(base.path()).with_env("GIT_CEILING_DIRECTORIES", base.path());
        let outside = base.path().join("plain");
        fs::create_dir(&outside).unwrap();
        assert!(matches!(
            repository_root(&git, &outside).unwrap_err(),
            WorktreeError::NotARepository(_)
        ));
    }

    #[cfg(unix)]
    #[test]
    fn a_hanging_git_is_stopped() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let script = base.path().join("slow-git");
        fs::write(&script, "#!/bin/sh\nsleep 30\n").unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let git = SystemGit::new()
            .with_program(&script)
            .with_timeout(Duration::from_millis(200));
        let started = Instant::now();
        let error = repository_root(&git, base.path()).unwrap_err();
        assert!(matches!(error, WorktreeError::Timeout(_)));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[cfg(unix)]
    #[test]
    fn enormous_output_is_bounded() {
        use std::os::unix::fs::PermissionsExt;
        let base = tempfile::tempdir().unwrap();
        let script = base.path().join("chatty-git");
        // Prints about 3 MiB of text, then succeeds.
        fs::write(
            &script,
            "#!/bin/sh\nyes 0123456789abcdef | head -c 3145728\nexit 0\n",
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        let git = SystemGit::new().with_program(&script);
        let output = git.run(base.path(), &["anything"]).unwrap();
        assert!(output.success);
        assert_eq!(output.stdout.len() as u64, MAX_GIT_OUTPUT_BYTES);
    }
}
