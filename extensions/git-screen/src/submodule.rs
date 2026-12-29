//! Submodules that do not match what the branch records.
//!
//! Git leaves a submodule alone when branches change, so one can be missing or
//! left at an older commit, and the older one is easy to commit by accident.

use std::collections::BTreeMap;
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::actions::{self, Failure};
use crate::git::{Git, GitError, MAX_ANSWER_BYTES};
use crate::status::{Entry, RepoPath, Status};
use crate::text::printable;
use crate::undo::Place;

/// More submodules than this are not looked at.
const MAX_SUBMODULES: usize = 200;
const MAX_LIST_BYTES: usize = 256 * 1024;

/// A submodule the repository names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Module {
    pub path: RepoPath,
    pub url: String,
}

/// How a submodule differs from what the branch records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Never downloaded, so its folder is empty.
    Missing,
    /// It lacks commits the branch records.
    Behind,
    /// It has new commits of its own, which staging records.
    Ahead,
    /// Both of the above.
    Diverged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub path: RepoPath,
    pub state: State,
}

impl Finding {
    /// Staging it now would take back commits the branch records.
    pub fn is_stale(&self) -> bool {
        matches!(self.state, State::Behind | State::Diverged)
    }
}

/// One submodule to download or put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: RepoPath,
    pub url: String,
    /// What was checked out, or `None` when nothing was downloaded.
    pub previous: Option<Place>,
    /// Its commits the branch does not record, which are left out.
    pub own: usize,
}

/// What getting or resetting the submodules would do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    pub items: Vec<Item>,
}

/// A submodule that was moved, for taking it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub path: RepoPath,
    pub previous: Option<Place>,
    pub now: String,
}

/// The submodules named in `.gitmodules`.
fn listed(git: &Git) -> Result<Vec<Module>, GitError> {
    if !git.root().join(".gitmodules").is_file() {
        return Ok(Vec::new());
    }
    let asked = git.read(
        [
            "config",
            "-z",
            "--file",
            ".gitmodules",
            "--get-regexp",
            r"^submodule\..*\.(path|url)$",
        ],
        MAX_LIST_BYTES,
    );
    let captured = match asked {
        Ok(captured) => captured,
        // Git answers this way when the file names none.
        Err(GitError::Refused(_)) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    // Each name's path and address, which come as separate lines.
    let mut paths = BTreeMap::new();
    let mut urls = BTreeMap::new();
    for record in captured.stdout.split(|byte| *byte == 0) {
        let Some(end) = record.iter().position(|byte| *byte == b'\n') else {
            continue;
        };
        let (key, value) = record.split_at(end);
        let value = value.get(1..).unwrap_or_default();
        if let Some(name) = key.strip_suffix(b".path") {
            paths.insert(name, value);
        } else if let Some(name) = key.strip_suffix(b".url") {
            urls.insert(name, value);
        }
    }
    Ok(paths
        .into_iter()
        .map(|(name, path)| Module {
            path: RepoPath(path.to_vec()),
            url: printable(urls.get(name).copied().unwrap_or_default()),
        })
        .take(MAX_SUBMODULES)
        .collect())
}

/// The commit the index records for each of `paths` that is a submodule.
fn recorded(
    git: &Git,
    paths: &[RepoPath],
) -> Result<BTreeMap<RepoPath, String>, Failure> {
    Ok(actions::index_entries(git, paths)?
        .into_iter()
        .filter(|(_, entry)| entry.mode == "160000")
        .map(|(path, entry)| (path, entry.blob))
        .collect())
}

/// Whether the submodule's folder holds its repository.
fn downloaded(git: &Git, path: &RepoPath) -> bool {
    git.root().join(path.to_path()).join(".git").exists()
}

/// Ask Git inside the submodule's folder.
fn within(git: &Git, path: &RepoPath, arguments: &[&str]) -> Option<String> {
    let mut all: Vec<std::ffi::OsString> = vec!["-C".into()];
    all.push(path.to_path().into_os_string());
    all.extend(arguments.iter().map(std::ffi::OsString::from));
    let captured = git.read(all, MAX_ANSWER_BYTES).ok()?;
    let answer = String::from_utf8_lossy(&captured.stdout).trim().to_owned();
    (!answer.is_empty()).then_some(answer)
}

/// The commit a submodule has checked out.
fn head(git: &Git, path: &RepoPath) -> Option<String> {
    within(git, path, &["rev-parse", "--verify", "--quiet", "HEAD"])
}

/// What is checked out in a submodule: its branch, or else its commit.
fn place(git: &Git, path: &RepoPath) -> Option<Place> {
    within(git, path, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map(Place::Branch)
        .or_else(|| head(git, path).map(Place::Commit))
}

/// Commits only the branch records, and commits only the submodule has, or
/// `None` when the submodule has never seen the recorded one.
fn apart(git: &Git, path: &RepoPath, recorded: &str) -> Option<(usize, usize)> {
    let range = format!("{recorded}...HEAD");
    let counts = within(git, path, &["rev-list", "--left-right", "--count", &range])?;
    let mut counts = counts.split_whitespace().map(|count| count.parse().ok());
    Some((counts.next()??, counts.next()??))
}

/// The submodules whose own checked out commit changed.
fn moved(status: &Status) -> impl Iterator<Item = &Entry> {
    status
        .entries
        .iter()
        .filter(|entry| entry.submodule_moved && !entry.conflicted)
}

/// What is not as the branch records it.
pub fn findings(git: &Git, status: &Status) -> Result<Vec<Finding>, Failure> {
    let listed: Vec<RepoPath> = listed(git)?.into_iter().map(|one| one.path).collect();
    if listed.is_empty() {
        return Ok(Vec::new());
    }
    let recorded = recorded(git, &listed)?;
    let mut found: Vec<Finding> = recorded
        .keys()
        .filter(|path| !downloaded(git, path))
        .map(|path| Finding {
            path: path.clone(),
            state: State::Missing,
        })
        .collect();
    for entry in moved(status) {
        let Some(commit) = recorded.get(&entry.path) else {
            continue;
        };
        let state = match apart(git, &entry.path, commit) {
            Some((0, _)) => State::Ahead,
            Some((_, 0)) | None => State::Behind,
            Some(_) => State::Diverged,
        };
        found.push(Finding {
            path: entry.path.clone(),
            state,
        });
    }
    Ok(found)
}

/// What `u` would do, refused when there is nothing to do.
pub fn plan(git: &Git, status: &Status) -> Result<Plan, Failure> {
    let listed = listed(git)?;
    if listed.is_empty() {
        return Err(Failure("This repository has no submodules.".to_owned()));
    }
    let paths: Vec<RepoPath> = listed.iter().map(|one| one.path.clone()).collect();
    let recorded = recorded(git, &paths)?;
    let mut items = Vec::new();
    for module in listed {
        let Some(commit) = recorded.get(&module.path) else {
            continue;
        };
        // Git refuses a path that leaves the working files; so does this.
        actions::inside(git, &module.path)?;
        let (previous, own) = if !downloaded(git, &module.path) {
            (None, 0)
        } else if moved(status).any(|entry| entry.path == module.path) {
            let own = apart(git, &module.path, commit).map_or(0, |(_, own)| own);
            (place(git, &module.path), own)
        } else {
            continue;
        };
        items.push(Item {
            path: module.path,
            url: module.url,
            previous,
            own,
        });
    }
    if items.is_empty() {
        return Err(Failure(
            "The submodules already match what this branch records.".to_owned(),
        ));
    }
    Ok(Plan { items })
}

impl Plan {
    pub fn question(&self) -> String {
        match self.items.as_slice() {
            [one] if one.previous.is_none() => {
                format!("Download the submodule {}?", one.path.shown())
            }
            [one] => format!("Put the submodule {} back?", one.path.shown()),
            many => format!("Update {} submodules?", many.len()),
        }
    }

    /// What happens to each, then the command.
    pub fn detail(&self) -> Vec<String> {
        let mut lines: Vec<String> = self
            .items
            .iter()
            .map(|item| {
                let name = item.path.shown();
                match (&item.previous, item.own) {
                    (None, _) => format!("{name}: downloaded from {}", item.url),
                    (Some(_), 0) => format!("{name}: put at the recorded commit."),
                    (Some(_), own) => format!(
                        "{name}: put at the recorded commit, leaving out {own} \
                         of its own (z goes back)."
                    ),
                }
            })
            .collect();
        lines.push("git submodule update --init --recursive".to_owned());
        lines
    }

    /// The download and checkout, which may ask for a password.
    pub fn command(&self, git: &Git) -> Command {
        // `--checkout` keeps a configured merge, rebase or command from
        // running in its place.
        let update = ["submodule", "update", "--init", "--recursive", "--checkout"];
        let mut arguments: Vec<std::ffi::OsString> =
            update.iter().map(std::ffi::OsString::from).collect();
        arguments.push("--".into());
        arguments.extend(self.items.iter().map(|item| item.path.pathspec()));
        git.command(arguments)
    }

    /// Which of them are somewhere else now, even if the command stopped.
    pub fn done(&self, git: &Git) -> Vec<Moved> {
        self.items
            .iter()
            .filter_map(|item| {
                if !downloaded(git, &item.path) {
                    return None;
                }
                let now = head(git, &item.path)?;
                let unchanged = match &item.previous {
                    Some(Place::Commit(commit)) => *commit == now,
                    Some(Place::Branch(_)) => place(git, &item.path) == item.previous,
                    None => false,
                };
                (!unchanged).then(|| Moved {
                    path: item.path.clone(),
                    previous: item.previous.clone(),
                    now,
                })
            })
            .collect()
    }
}

/// What taking the update back changes, refused once a submodule moved again.
pub fn going_back(git: &Git, moved: &[Moved]) -> Result<Vec<String>, Failure> {
    moved
        .iter()
        .map(|one| {
            let name = one.path.shown();
            if head(git, &one.path).as_ref() != Some(&one.now) {
                return Err(Failure(format!(
                    "{name} moved since then, so it is left alone."
                )));
            }
            Ok(match &one.previous {
                None => format!("{name} is emptied again, as it was."),
                Some(Place::Branch(branch)) => {
                    format!("{name} goes back to {}.", printable(branch.as_bytes()))
                }
                Some(Place::Commit(commit)) => {
                    let short = commit.get(..7).unwrap_or(commit);
                    format!("{name} goes back to {short}.")
                }
            })
        })
        .collect()
}

/// Put the submodules back where they were.
pub fn take_back(git: &Git, moved: &[Moved]) -> Result<(), Failure> {
    for one in moved {
        let path = one.path.to_path().into_os_string();
        let checkout = |end: &[&str]| {
            let mut arguments = vec!["-C".into(), path.clone(), "checkout".into()];
            arguments.push("--quiet".into());
            arguments.extend(end.iter().map(std::ffi::OsString::from));
            git.change(arguments, &[])
        };
        match &one.previous {
            None => {
                let mut arguments: Vec<std::ffi::OsString> =
                    vec!["submodule".into(), "deinit".into(), "--quiet".into()];
                arguments.push("--".into());
                arguments.push(one.path.pathspec());
                // Git refuses when the folder holds changes.
                git.change(arguments, &[])?;
                continue;
            }
            Some(Place::Branch(branch)) => checkout(&[branch, "--"])?,
            Some(Place::Commit(commit)) => checkout(&["--detach", commit, "--"])?,
        };
        // Nested submodules follow the commit they are under.
        let nested = ["submodule", "update", "--recursive", "--quiet"];
        let mut arguments = vec!["-C".into(), path.clone()];
        arguments.extend(nested.iter().map(std::ffi::OsString::from));
        git.change(arguments, &[])?;
    }
    Ok(())
}
