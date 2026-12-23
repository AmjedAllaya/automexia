//! The journal of what the screen did, and how each step is taken back.
//!
//! The journal lives in the repository's private folder, so it survives closing
//! the screen and is never committed or pushed. A step is only undone when the
//! repository still looks the way that step left it, or after the person has
//! been told what will be replaced.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::actions::{self, Failure};
use crate::branches;
use crate::git::Git;
use crate::stash;
use crate::status::RepoPath;
use crate::submodule::{self, Moved};
use crate::text::printable;
use crate::worktree;

/// Most steps remembered, and most bytes of a journal read.
pub const MAX_STEPS: usize = 100;
const MAX_JOURNAL_BYTES: u64 = 8 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum StoredPath {
    Text(String),
    Bytes(Vec<u8>),
}

impl Serialize for RepoPath {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        match std::str::from_utf8(&self.0) {
            Ok(text) => StoredPath::Text(text.to_owned()),
            Err(_) => StoredPath::Bytes(self.0.clone()),
        }
        .serialize(to)
    }
}

impl<'de> Deserialize<'de> for RepoPath {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        Ok(match StoredPath::deserialize(from)? {
            StoredPath::Text(text) => Self(text.into_bytes()),
            StoredPath::Bytes(bytes) => Self(bytes),
        })
    }
}

/// What a path on disk was, with its content named in the object store.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FileState {
    Absent,
    File { blob: String, executable: bool },
    Link { blob: String },
}

/// What the index held for a path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexEntry {
    pub mode: String,
    pub blob: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathIndex {
    pub path: RepoPath,
    pub before: Option<IndexEntry>,
    pub after: Option<IndexEntry>,
}

/// One step that can be taken back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Record {
    Discard {
        path: RepoPath,
        before: FileState,
        after: FileState,
    },
    /// A side of a conflict was taken in a file.
    Take {
        path: RepoPath,
        before: FileState,
        after: FileState,
        side: String,
    },
    Index {
        paths: Vec<PathIndex>,
        what: String,
    },
    Commit {
        previous: Option<String>,
        created: String,
        amend: bool,
        summary: String,
    },
    Pull {
        previous: String,
        now: String,
    },
    /// Another branch was checked out. `stash` holds changes set aside first.
    Switch {
        from: Place,
        to: String,
        stash: Option<String>,
    },
    /// A branch was made at `commit` and checked out.
    Branch {
        name: String,
        commit: String,
        from: Place,
        stash: Option<String>,
    },
    Delete {
        branches: Vec<Gone>,
    },
    Merge {
        previous: String,
        now: String,
        name: String,
    },
    /// The commits of `branch` were replayed elsewhere.
    Rebase {
        branch: String,
        previous: String,
        now: String,
    },
    /// A commit was copied onto `branch`.
    Picked {
        branch: String,
        previous: String,
        now: String,
        title: String,
    },
    /// Changes were set aside.
    Stashed {
        commit: String,
    },
    /// An entry left the list of changes set aside.
    Dropped {
        commit: String,
        message: String,
    },
    /// A worktree was made for `branch`.
    Worktree {
        path: RepoPath,
        branch: String,
    },
    /// The worktree of `branch` was removed.
    Unworktree {
        path: RepoPath,
        branch: String,
    },
    /// A file was named in a list, such as `.gitignore`, and its index entry
    /// changed with it.
    Listed {
        list: RepoPath,
        before: FileState,
        after: FileState,
        index: Vec<PathIndex>,
        what: String,
    },
    /// Submodules were downloaded or put at the recorded commit.
    Submodules {
        moved: Vec<Moved>,
    },
}

impl Record {
    /// The step in a few words, for the list of what can be undone.
    pub fn title(&self) -> String {
        let text = match self {
            Self::Discard { path, .. } => format!("discarded {}", path.shown()),
            Self::Take { path, side, .. } => format!("took {side} in {}", path.shown()),
            Self::Index { what, .. } => what.clone(),
            Self::Commit { amend, summary, .. } => {
                let verb = if *amend { "changed commit" } else { "commit" };
                format!("{verb} {summary}")
            }
            Self::Pull { .. } => "pull".to_owned(),
            Self::Switch { to, .. } => format!("switched to {to}"),
            Self::Branch { name, .. } => format!("new branch {name}"),
            Self::Delete { branches } => match branches.as_slice() {
                [one] => format!("deleted branch {}", one.name),
                many => format!("deleted {} branches", many.len()),
            },
            Self::Merge { name, .. } => format!("merged {name}"),
            Self::Rebase { branch, .. } => format!("rebased {branch}"),
            Self::Picked { title, .. } => format!("copied {title}"),
            Self::Stashed { .. } => "set changes aside".to_owned(),
            Self::Dropped { message, .. } => format!("took off the list: {message}"),
            Self::Worktree { branch, .. } => format!("made a worktree for {branch}"),
            Self::Unworktree { branch, .. } => {
                format!("removed the worktree of {branch}")
            }
            Self::Listed { what, .. } => what.clone(),
            Self::Submodules { moved } => match moved.as_slice() {
                [one] => format!("updated submodule {}", one.path.shown()),
                many => format!("updated {} submodules", many.len()),
            },
        };
        crate::text::printable(text.as_bytes())
    }
}

/// What was checked out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Place {
    Branch(String),
    /// A commit without a branch.
    Commit(String),
}

/// A deleted branch, with what is needed to make it again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gone {
    pub name: String,
    pub commit: String,
    pub upstream: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// Seconds since 1970.
    pub at: u64,
    pub record: Record,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    version: u32,
    steps: Vec<Step>,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// The remembered steps, oldest first.
#[derive(Debug)]
pub struct Journal {
    file: PathBuf,
    steps: Vec<Step>,
}

impl Journal {
    /// Read the repository's journal. A journal that cannot be understood is
    /// set aside under another name, never overwritten, and the second value
    /// says so.
    pub fn open(git: &Git) -> (Self, Option<String>) {
        let file = actions::private_folder(git).join("undo.json");
        let mut journal = Self {
            file,
            steps: Vec::new(),
        };
        match read(&journal.file) {
            Ok(steps) => {
                journal.steps = steps.unwrap_or_default();
                (journal, None)
            }
            Err(()) => {
                let aside = journal.file.with_extension("unreadable");
                let _ = fs::rename(&journal.file, &aside);
                let notice = format!(
                    "The undo journal could not be read and was kept as {}.",
                    aside.display()
                );
                (journal, Some(notice))
            }
        }
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Take in what another screen on the same repository recorded.
    pub fn reload(&mut self) {
        if let Ok(Some(steps)) = read(&self.file) {
            self.steps = steps;
        }
    }

    fn save(&self) -> Result<(), Failure> {
        let folder = self.file.parent().unwrap_or(&self.file);
        fs::create_dir_all(folder)?;
        let stored = Stored {
            version: 1,
            steps: self.steps.clone(),
        };
        let bytes =
            serde_json::to_vec(&stored).map_err(|error| Failure(error.to_string()))?;
        let temporary = self.file.with_extension("new");
        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, &self.file)?;
        Ok(())
    }

    pub fn push(&mut self, record: Record) -> Result<(), Failure> {
        self.reload();
        self.steps.push(Step { at: now(), record });
        let excess = self.steps.len().saturating_sub(MAX_STEPS);
        self.steps.drain(..excess);
        self.save()
    }

    /// Delete the journal, and any set aside because it could not be read.
    /// The saved copies are unreferenced objects, which Git removes itself.
    pub fn clear(&mut self) -> Result<(), Failure> {
        for extension in ["json", "unreadable", "new"] {
            actions::remove_if_there(&self.file.with_extension(extension))?;
        }
        self.steps.clear();
        Ok(())
    }

    /// Drop a step that was undone.
    pub fn forget(&mut self, step: &Step) -> Result<(), Failure> {
        self.reload();
        if let Some(index) = self.steps.iter().rposition(|other| other == step) {
            self.steps.remove(index);
        }
        self.save()
    }
}

/// The stored steps: `Ok(None)` without a journal, `Err` when there is one that
/// cannot be understood.
fn read(file: &Path) -> Result<Option<Vec<Step>>, ()> {
    match fs::metadata(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Ok(data) if data.len() <= MAX_JOURNAL_BYTES => fs::read(file)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Stored>(&bytes).ok())
            .filter(|stored| stored.version == 1)
            .map(|stored| Some(stored.steps))
            .ok_or(()),
        _ => Err(()),
    }
}

/// How one step would be undone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Way {
    /// Put saved files or index entries back.
    Restore,
    /// Move the branch back to where it was before a commit that exists only
    /// here, keeping its changes staged.
    Uncommit,
    /// Add a commit that reverses one that is already pushed.
    Revert,
    /// Move the branch back to before a pull.
    Unpull,
}

/// What undoing a step will change, to be agreed to first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub way: Way,
    pub question: String,
    pub detail: Vec<String>,
}

fn index_matches(git: &Git, paths: &[PathIndex]) -> Result<bool, Failure> {
    let names: Vec<RepoPath> = paths.iter().map(|path| path.path.clone()).collect();
    let current = actions::index_entries(git, &names)?;
    Ok(paths
        .iter()
        .all(|path| current.get(&path.path) == path.after.as_ref()))
}

/// Refuse to undo a switch once something else is checked out.
fn still_on(git: &Git, name: &str) -> Result<(), Failure> {
    match branches::place(git)? {
        Place::Branch(current) if current == name => Ok(()),
        _ => Err(Failure(format!(
            "You are no longer on {}, so that step is left alone.",
            printable(name.as_bytes())
        ))),
    }
}

fn leaving(from: &Place, set_aside: bool) -> Vec<String> {
    let back = match from {
        Place::Branch(name) => printable(name.as_bytes()),
        Place::Commit(commit) => commit.get(..7).unwrap_or(commit).to_owned(),
    };
    let mut detail = vec![format!("You go back to {back}.")];
    if set_aside {
        detail.push("The changes set aside come back.".to_owned());
    }
    detail
}

fn return_to(git: &Git, from: &Place, stash: Option<&str>) -> Result<(), Failure> {
    branches::go(git, from)?;
    if let Some(stash) = stash {
        branches::take_back(git, stash)?;
    }
    Ok(())
}

/// How a merge or a rebase is taken back: the branch moves to where it was.
fn going_back(
    git: &Git,
    what: &str,
    previous: &str,
    now: &str,
) -> Result<(Way, Vec<String>), Failure> {
    if actions::head(git)?.as_deref() != Some(now) {
        return Err(Failure(format!(
            "The branch moved since that {what}, so it is left alone."
        )));
    }
    // Only this branch having been pushed makes going back a rewrite.
    if git
        .read(["merge-base", "--is-ancestor", now, "@{upstream}"], 1)
        .is_ok()
    {
        return Err(Failure(format!(
            "That {what} is already pushed, so it is left as it is."
        )));
    }
    let short = previous.get(..7).unwrap_or(previous);
    Ok((
        Way::Unpull,
        vec![format!(
            "The branch goes back to {short}. Unsaved changes are kept."
        )],
    ))
}

/// [`preview`] for a named file and for submodules.
fn preview_files(git: &Git, record: &Record) -> Result<(Way, Vec<String>), Failure> {
    let detail = match record {
        Record::Listed {
            list, after, index, ..
        } => {
            let mut detail = vec![format!(
                "{} and what is staged go back. Your files stay.",
                list.shown()
            )];
            if actions::file_state(git, list)? != *after || !index_matches(git, index)? {
                detail.push(
                    "It changed since then. What is there now will be replaced."
                        .to_owned(),
                );
            }
            detail
        }
        Record::Submodules { moved } => submodule::going_back(git, moved)?,
        _ => Vec::new(),
    };
    Ok((Way::Restore, detail))
}

/// [`apply`] for a named file and for submodules. Returns what was replaced
/// when it is not what the step left.
fn apply_files(git: &Git, record: &Record) -> Result<Option<Record>, Failure> {
    match record {
        Record::Listed {
            list,
            before,
            after,
            index,
            ..
        } => {
            let current = actions::file_state(git, list)?;
            actions::restore_state(git, list, before)?;
            let wanted: Vec<_> = index
                .iter()
                .map(|one| (one.path.clone(), one.before.clone()))
                .collect();
            actions::set_index(git, &wanted)?;
            Ok((current != *after).then(|| Record::Discard {
                path: list.clone(),
                before: current,
                after: before.clone(),
            }))
        }
        Record::Submodules { moved } => {
            submodule::take_back(git, moved)?;
            Ok(None)
        }
        _ => Ok(None),
    }
}

/// [`preview`] for the steps that changed branches.
fn preview_branches(git: &Git, record: &Record) -> Result<(Way, Vec<String>), Failure> {
    Ok(match record {
        Record::Switch { from, to, stash } => {
            still_on(git, to)?;
            (Way::Restore, leaving(from, stash.is_some()))
        }
        Record::Branch {
            name,
            commit,
            from,
            stash,
        } => {
            still_on(git, name)?;
            if actions::head(git)?.as_ref() != Some(commit) {
                return Err(Failure(
                    "The new branch has commits now, so it is kept.".to_owned(),
                ));
            }
            let mut detail = leaving(from, stash.is_some());
            detail.push("The new branch is deleted.".to_owned());
            (Way::Restore, detail)
        }
        Record::Delete { branches } => {
            let detail = branches
                .iter()
                .take(5)
                .map(|gone| format!("{} comes back.", printable(gone.name.as_bytes())))
                .collect();
            (Way::Restore, detail)
        }
        Record::Merge { previous, now, .. } => going_back(git, "merge", previous, now)?,
        Record::Rebase {
            branch,
            previous,
            now,
        } => {
            still_on(git, branch)?;
            going_back(git, "rebase", previous, now)?
        }
        Record::Picked {
            branch,
            previous,
            now,
            ..
        } => {
            still_on(git, branch)?;
            going_back(git, "copy", previous, now)?
        }
        Record::Stashed { commit } => {
            stash::position(git, commit)?;
            (
                Way::Restore,
                vec!["The changes set aside come back.".to_owned()],
            )
        }
        Record::Dropped { .. } => (
            Way::Restore,
            vec!["It goes back on the list; your files stay as they are.".to_owned()],
        ),
        Record::Worktree { path, .. } => (
            Way::Restore,
            vec![format!(
                "The folder {} is removed; its branch stays.",
                worktree::folder_name(path)
            )],
        ),
        Record::Unworktree { path, .. } => (
            Way::Restore,
            vec![format!(
                "The folder {} is made again.",
                worktree::folder_name(path)
            )],
        ),
        _ => return Err(Failure("That step is not about a branch.".to_owned())),
    })
}

/// Explain how `step` would be undone, or why it cannot be.
pub fn preview(git: &Git, step: &Step) -> Result<Preview, Failure> {
    let question = format!("Undo: {}?", step.record.title());
    let changed_since = "It changed since then. What is there now will be replaced, \
                         and saved so this can be undone too.";
    let (way, detail) = match &step.record {
        Record::Discard {
            path,
            after,
            before,
        }
        | Record::Take {
            path,
            after,
            before,
            ..
        } => {
            let mut detail = vec![match before {
                FileState::Absent => format!("{} will be removed.", path.shown()),
                _ => format!("{} comes back as it was.", path.shown()),
            }];
            if actions::file_state(git, path)? != *after {
                detail.push(changed_since.to_owned());
            }
            (Way::Restore, detail)
        }
        Record::Index { paths, .. } => {
            let mut detail = vec![format!(
                "What is staged for {} file(s) goes back. Files on disk stay.",
                paths.len()
            )];
            if !index_matches(git, paths)? {
                detail.push(changed_since.to_owned());
            }
            (Way::Restore, detail)
        }
        Record::Commit { created, .. } => {
            if actions::head(git)?.as_ref() != Some(created) {
                return Err(Failure(
                    "The branch moved since that commit, so it is left alone.".to_owned(),
                ));
            }
            if actions::is_published(git, created)? {
                (
                    Way::Revert,
                    vec![
                        "This commit is already pushed, so history is kept.".to_owned(),
                        "A new commit will reverse it. Push it with P.".to_owned(),
                    ],
                )
            } else {
                (
                    Way::Uncommit,
                    vec!["The commit is removed and its changes stay staged.".to_owned()],
                )
            }
        }
        Record::Pull { now, previous } => {
            if actions::head(git)?.as_ref() != Some(now) {
                return Err(Failure(
                    "The branch moved since that pull, so it is left alone.".to_owned(),
                ));
            }
            let short = previous.get(..7).unwrap_or(previous);
            (
                Way::Unpull,
                vec![format!(
                    "The branch goes back to {short}. Unsaved changes are kept."
                )],
            )
        }
        Record::Switch { .. }
        | Record::Branch { .. }
        | Record::Delete { .. }
        | Record::Merge { .. }
        | Record::Rebase { .. }
        | Record::Picked { .. }
        | Record::Stashed { .. }
        | Record::Dropped { .. }
        | Record::Worktree { .. }
        | Record::Unworktree { .. } => preview_branches(git, &step.record)?,
        Record::Listed { .. } | Record::Submodules { .. } => {
            preview_files(git, &step.record)?
        }
    };
    Ok(Preview {
        way,
        question,
        detail,
    })
}

/// Undo `step` the way [`preview`] described. A [`Way::Revert`] runs a commit,
/// so the caller runs [`revert_command`] itself and then forgets the step.
pub fn apply(git: &Git, journal: &mut Journal, step: &Step) -> Result<String, Failure> {
    let way = preview(git, step)?.way;
    // What is about to be replaced, when it is not what the step left.
    let mut replaced = None;
    match &step.record {
        Record::Discard {
            path,
            before,
            after,
        }
        | Record::Take {
            path,
            before,
            after,
            ..
        } => {
            let current = actions::file_state(git, path)?;
            actions::restore_state(git, path, before)?;
            if current != *after {
                replaced = Some(Record::Discard {
                    path: path.clone(),
                    before: current,
                    after: before.clone(),
                });
            }
        }
        Record::Index { paths, what } => {
            let names: Vec<RepoPath> =
                paths.iter().map(|path| path.path.clone()).collect();
            let current = actions::index_entries(git, &names)?;
            let differs = !index_matches(git, paths)?;
            let wanted: Vec<_> = paths
                .iter()
                .map(|path| (path.path.clone(), path.before.clone()))
                .collect();
            actions::set_index(git, &wanted)?;
            if differs {
                replaced = Some(Record::Index {
                    paths: paths
                        .iter()
                        .map(|path| PathIndex {
                            path: path.path.clone(),
                            before: current.get(&path.path).cloned(),
                            after: path.before.clone(),
                        })
                        .collect(),
                    what: format!("undo of {what}"),
                });
            }
        }
        Record::Commit { previous, .. } => match way {
            Way::Revert => {
                return Err(Failure("This commit is already pushed.".to_owned()))
            }
            _ => match previous {
                Some(previous) => {
                    git.change(["reset", "--quiet", "--soft", previous], &[])?;
                }
                None => {
                    git.change(["update-ref", "-d", "HEAD"], &[])?;
                }
            },
        },
        Record::Pull { previous, .. }
        | Record::Merge { previous, .. }
        | Record::Rebase { previous, .. }
        | Record::Picked { previous, .. } => {
            // `--keep` refuses rather than losing a change on disk.
            git.change(["reset", "--quiet", "--keep", previous], &[])?;
        }
        Record::Switch { from, stash, .. } => return_to(git, from, stash.as_deref())?,
        Record::Branch {
            name, from, stash, ..
        } => {
            return_to(git, from, stash.as_deref())?;
            git.change(["branch", "--quiet", "-D", "--", name], &[])?;
        }
        Record::Delete { branches } => bring_back(git, branches)?,
        Record::Stashed { commit } => {
            branches::take_back(git, commit)?;
        }
        Record::Dropped { commit, message } => stash::keep_again(git, commit, message)?,
        Record::Worktree { path, .. } => worktree::remove(git, path)?,
        Record::Unworktree { path, branch } => worktree::restore(git, path, branch)?,
        Record::Listed { .. } | Record::Submodules { .. } => {
            replaced = apply_files(git, &step.record)?;
        }
    }
    journal.forget(step)?;
    if let Some(record) = replaced {
        journal.push(record)?;
    }
    Ok(format!("Undone: {}.", step.record.title()))
}

fn bring_back(git: &Git, branches: &[Gone]) -> Result<(), Failure> {
    for gone in branches {
        if branches::exists(git, &gone.name)? {
            continue;
        }
        git.change(["branch", "--quiet", &gone.name, &gone.commit], &[])?;
        if let Some(upstream) = &gone.upstream {
            // The remote branch may be gone too; the branch still is back.
            let follow = format!("--set-upstream-to={upstream}");
            let _ = git.change(["branch", "--quiet", &follow, &gone.name], &[]);
        }
    }
    Ok(())
}

/// The command that reverses the pushed commit of `step`.
pub fn revert_command(git: &Git, step: &Step) -> Result<std::process::Command, Failure> {
    match &step.record {
        Record::Commit { created, .. } => {
            Ok(git.command(["revert", "--no-edit", created]))
        }
        _ => Err(Failure("That step is not a commit.".to_owned())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_are_not_utf8_survive_the_journal() {
        for path in [RepoPath::new("src/é.rs"), RepoPath(vec![b'a', 0xff])] {
            let text = serde_json::to_string(&path).expect("json");
            assert_eq!(serde_json::from_str::<RepoPath>(&text).expect("path"), path);
        }
    }

    #[test]
    fn titles_are_safe_to_show() {
        let record = Record::Commit {
            previous: None,
            created: "a".to_owned(),
            amend: false,
            summary: "bad \u{1b}[31m title".to_owned(),
        };
        assert_eq!(record.title(), "commit bad ·[31m title");
    }
}
