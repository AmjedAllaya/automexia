//! Every repository under a folder, and what in each is only here: changes not
//! committed, commits no remote has, work set aside and steps left half done.
//!
//! Looking is all it does. It reaches no network, writes nothing and does not
//! open a repository whose own settings name a program that reading it would
//! run, because nobody chose that repository by name.

use std::fs;
use std::path::{Path, PathBuf};

use crate::checks::unfinished_operation;
use crate::git::{Git, GitError, MAX_ANSWER_BYTES};
use crate::status;

/// How far below the folder repositories are looked for.
pub const MAX_DEPTH: usize = 4;
/// Most repositories listed, and most folders opened while looking.
pub const MAX_REPOSITORIES: usize = 200;
const MAX_FOLDERS: usize = 20_000;
/// Most bytes of one repository's list of changes kept.
const MAX_STATUS_BYTES: usize = 1024 * 1024;
/// Most repositories read at once.
const MAX_READERS: usize = 8;
/// A folder of installed packages, which is large and holds no work.
const PACKAGES: &str = "node_modules";

/// Submodules are looked at only for the commit they are at, so that their own
/// settings are never read.
const STATUS: [&str; 7] = [
    "status",
    "--porcelain=v2",
    "--branch",
    "--ahead-behind",
    "--untracked-files=normal",
    "--ignore-submodules=dirty",
    "-z",
];

/// The folders of the repositories found, in the order of their names.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub folders: Vec<PathBuf>,
    /// There is more below than was looked at.
    pub more: bool,
}

/// What is in one repository.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// The branch, or `None` when a single commit is checked out.
    pub branch: Option<String>,
    /// Files changed, staged, new or in conflict.
    pub changed: usize,
    /// Commits of any local branch that no remote has.
    pub unpushed: u64,
    /// Commits of the followed branch not yet here, as last fetched.
    pub behind: u32,
    pub stashes: u64,
    pub unfinished: Option<&'static str>,
    pub remote: bool,
}

impl Summary {
    /// Something here exists nowhere else, or was left half done.
    pub fn needs_a_look(&self) -> bool {
        self.changed > 0
            || self.unpushed > 0
            || self.stashes > 0
            || self.unfinished.is_some()
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Read(Summary),
    /// Its settings name a program that reading it would run.
    NotRead,
    /// Git could not say, and why.
    Failed(String),
}

#[derive(Debug, PartialEq, Eq)]
pub struct Repository {
    pub folder: PathBuf,
    pub state: State,
}

/// Look for repositories in `root` and the folders below it. A repository's own
/// folders are not looked into, hidden folders and installed packages are
/// passed over and links are not followed.
pub fn find(root: &Path) -> Found {
    let mut found = Found::default();
    let mut level = vec![root.to_owned()];
    let mut opened = 0;
    for depth in 0..=MAX_DEPTH {
        let mut below = Vec::new();
        for folder in level {
            if found.folders.len() >= MAX_REPOSITORIES || opened >= MAX_FOLDERS {
                found.more = true;
                break;
            }
            opened += 1;
            // A folder for a repository, a file for a worktree or submodule.
            if folder.join(".git").exists() {
                found.folders.push(folder);
                continue;
            }
            let Ok(entries) = fs::read_dir(&folder) else {
                continue;
            };
            for entry in entries.flatten() {
                let name = entry.file_name();
                let hidden = name.to_string_lossy().starts_with('.');
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if is_folder && !hidden && name != PACKAGES {
                    if depth == MAX_DEPTH {
                        found.more = true;
                    } else {
                        below.push(entry.path());
                    }
                }
            }
        }
        level = below;
    }
    found.folders.sort();
    found
}

/// Whether the repository's own settings name a program that `git status`
/// would run on its files.
fn names_programs(git: &Git) -> Result<bool, GitError> {
    for scope in ["--local", "--worktree"] {
        let arguments = [
            "config",
            scope,
            "--includes",
            "--name-only",
            "--get-regexp",
            r"^filter\..*\.(clean|process)$",
        ];
        match git.read(arguments, MAX_ANSWER_BYTES) {
            Ok(named) if !named.stdout.is_empty() => return Ok(true),
            // Git says "no" by refusing with nothing to add.
            Ok(_) | Err(GitError::Refused(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

fn number(git: &Git, arguments: &[&str]) -> Result<u64, GitError> {
    let answer = git.answer(arguments)?;
    Ok(answer.and_then(|line| line.parse().ok()).unwrap_or(0))
}

fn summary(git: &Git) -> Result<State, GitError> {
    if names_programs(git)? {
        return Ok(State::NotRead);
    }
    let listed = git.read(STATUS, MAX_STATUS_BYTES)?;
    let status = status::parse(&listed.stdout);
    let remote = git.answer(["remote"])?.is_some();
    let unpushed = if remote {
        let arguments = ["rev-list", "--count", "--branches", "--not", "--remotes"];
        number(git, &arguments)?
    } else {
        0
    };
    let stashes = number(
        git,
        &["rev-list", "--walk-reflogs", "--count", "refs/stash"],
    )?;
    Ok(State::Read(Summary {
        branch: status.branch,
        changed: status.entries.len(),
        unpushed,
        behind: status.behind,
        stashes,
        unfinished: unfinished_operation(git.git_dir()),
        remote,
    }))
}

/// Read one repository with the Git at `program`.
pub fn read(program: &Path, folder: &Path) -> Repository {
    let state = Git::open_apart(program.to_owned(), folder, Vec::new())
        .and_then(|git| summary(&git))
        .unwrap_or_else(|error| State::Failed(error.to_string()));
    Repository {
        folder: folder.to_owned(),
        state,
    }
}

/// Read every repository, several at a time, keeping their order.
pub fn read_all(program: &Path, folders: &[PathBuf]) -> Vec<Repository> {
    let readers = std::thread::available_parallelism()
        .map_or(1, std::num::NonZeroUsize::get)
        .min(MAX_READERS);
    let share = folders.len().div_ceil(readers).max(1);
    std::thread::scope(|scope| {
        let reading: Vec<_> = folders
            .chunks(share)
            .map(|chunk| {
                scope.spawn(move || {
                    let each = chunk.iter().map(|folder| read(program, folder));
                    each.collect::<Vec<_>>()
                })
            })
            .collect();
        reading
            .into_iter()
            .flat_map(|reader| reader.join().unwrap_or_default())
            .collect()
    })
}
