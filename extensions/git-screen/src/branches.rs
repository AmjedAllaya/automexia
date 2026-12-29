//! Branches: the list, and switching, creating, merging and deleting them.
//!
//! Each change is recorded in the journal, with what is needed to take it back:
//! the commit a deleted branch pointed at, the place that was left and the
//! changes set aside on the way.

use std::collections::BTreeSet;
use std::process::Command;

use crate::actions::{self, Failure};
use crate::diff::{Diff, DiffLine, LineKind};
use crate::git::{Git, GitError, MAX_ANSWER_BYTES};
use crate::status::RepoPath;
use crate::text::printable;
use crate::undo::{Gone, Journal, Place, Record};

/// Most bytes of the branch list.
const MAX_LIST_BYTES: usize = 4 * 1024 * 1024;
/// Commits listed beside a branch.
const SHOWN_COMMITS: &str = "--max-count=40";
/// Usual names of main branches, which are never deleted in bulk or
/// force-pushed.
pub const MAIN_NAMES: [&str; 5] = ["main", "master", "trunk", "develop", "development"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branch {
    /// The name to show: `main`, or `origin/main` for a remote one.
    pub name: String,
    /// `refs/heads/…` or `refs/remotes/…`.
    pub reference: String,
    pub remote: bool,
    pub current: bool,
    pub upstream: Option<String>,
    pub ahead: usize,
    pub behind: usize,
    /// The remote branch it followed was deleted.
    pub gone: bool,
    /// Every commit of it is already in the current branch.
    pub merged: bool,
    /// Seconds since 1970 of its last commit.
    pub at: u64,
    pub commit: String,
    /// The default branch of a remote points at a branch of this name.
    pub default: bool,
    /// The folder of another worktree that has it checked out.
    pub worktree: Option<RepoPath>,
}

/// `ahead 1, behind 2`, as Git writes it without brackets.
fn distance(track: &str) -> (usize, usize) {
    let mut found = (0, 0);
    for part in track.split(',') {
        match part.trim().split_once(' ') {
            Some(("ahead", count)) => found.0 = count.parse().unwrap_or(0),
            Some(("behind", count)) => found.1 = count.parse().unwrap_or(0),
            _ => {}
        }
    }
    found
}

const FIELDS: &str = "--format=%(HEAD)%00%(refname)%00%(upstream:short)%00\
                      %(upstream:track,nobracket)%00%(committerdate:unix)%00%(objectname)%00\
                      %(worktreepath)%00%(symref)";

fn parse(output: &[u8]) -> Vec<Branch> {
    // `refs/remotes/origin/HEAD` names the remote's default branch.
    let defaults: BTreeSet<String> = output
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let target = line.rsplit(|byte| *byte == 0).next()?;
            let target = String::from_utf8_lossy(target);
            let target = target.strip_prefix("refs/remotes/")?;
            Some(short_of(target).to_owned())
        })
        .collect();
    output
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let mut fields = line.split(|byte| *byte == 0).map(String::from_utf8_lossy);
            let current = fields.next()? == "*";
            let reference = fields.next()?.into_owned();
            let (remote, name) = match reference.strip_prefix("refs/heads/") {
                Some(name) => (false, name),
                None => (true, reference.strip_prefix("refs/remotes/")?),
            };
            // The remote's own pointer to its default branch is not a branch.
            if remote && name.ends_with("/HEAD") {
                return None;
            }
            let upstream = fields.next()?.into_owned();
            let track = fields.next()?;
            let (ahead, behind) = distance(&track);
            Some(Branch {
                default: defaults.contains(if remote { short_of(name) } else { name }),
                name: name.to_owned(),
                remote,
                current,
                upstream: (!upstream.is_empty()).then_some(upstream),
                ahead,
                behind,
                gone: track == "gone",
                merged: false,
                at: fields.next()?.parse().unwrap_or(0),
                commit: fields.next()?.into_owned(),
                // The one of this folder is the current branch, not another.
                worktree: fields
                    .next()
                    .filter(|folder| !current && !folder.is_empty())
                    .map(|folder| RepoPath::new(&folder)),
                reference,
            })
        })
        .collect()
}

/// Local branches, the current one first and the rest by their last commit,
/// then the remote branches that have no local one.
pub fn read(git: &Git) -> Result<Vec<Branch>, Failure> {
    let listed = git.read(
        [
            "for-each-ref",
            "--sort=-committerdate",
            FIELDS,
            "refs/heads",
            "refs/remotes",
        ],
        MAX_LIST_BYTES,
    )?;
    let mut all = parse(&listed.stdout);
    let merged: BTreeSet<String> = match git.read(
        [
            "for-each-ref",
            "--merged=HEAD",
            "--format=%(refname)",
            "refs/heads",
        ],
        MAX_LIST_BYTES,
    ) {
        Ok(captured) => String::from_utf8_lossy(&captured.stdout)
            .lines()
            .map(str::to_owned)
            .collect(),
        // Before the first commit nothing is merged into anything.
        Err(GitError::Refused(_)) => BTreeSet::new(),
        Err(error) => return Err(error.into()),
    };
    for branch in &mut all {
        branch.merged = merged.contains(&branch.reference);
    }
    let local: BTreeSet<String> = all
        .iter()
        .filter(|branch| !branch.remote)
        .map(|branch| branch.name.clone())
        .collect();
    all.retain(|branch| !branch.remote || !local.contains(short_of(&branch.name)));
    all.sort_by_key(|branch| (branch.remote, !branch.current));
    Ok(all)
}

/// The name without the remote's: `origin/a/b` is `a/b`.
pub fn short_of(name: &str) -> &str {
    name.split_once('/').map_or(name, |(_, short)| short)
}

/// What the screen says beside a branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    pub lines: Diff,
    /// Commits that no other branch holds, which deleting it would orphan.
    pub only_here: usize,
}

fn count(git: &Git, arguments: &[&str]) -> Result<usize, Failure> {
    let mut all = vec!["rev-list", "--count"];
    all.extend(arguments);
    all.push("--");
    Ok(git
        .answer(all)?
        .and_then(|text| text.parse().ok())
        .unwrap_or(0))
}

/// The branch's last commits, and how it stands against the current one.
pub fn about(git: &Git, branch: &Branch) -> Result<About, Failure> {
    let only_here = if branch.remote {
        0
    } else {
        let others = format!("--exclude={}", branch.name);
        count(
            git,
            &[
                &branch.reference,
                "--not",
                &others,
                "--branches",
                "--remotes",
            ],
        )?
    };
    let mut lines = Diff::default();
    let mut say = |kind, text: String| lines.lines.push(DiffLine { kind, text });
    say(LineKind::File, printable(branch.name.as_bytes()));
    if let Some(upstream) = &branch.upstream {
        let state = if branch.gone { " (deleted there)" } else { "" };
        say(
            LineKind::Note,
            format!("follows {}{state}", printable(upstream.as_bytes())),
        );
    }
    if !branch.current {
        let range = format!("HEAD...{}", branch.reference);
        let both = git.answer(["rev-list", "--left-right", "--count", &range, "--"])?;
        let mut both = both.as_deref().unwrap_or_default().split_whitespace();
        let mut next = || {
            both.next()
                .and_then(|n| n.parse::<usize>().ok())
                .unwrap_or(0)
        };
        let (missing, extra) = (next(), next());
        say(
            LineKind::Note,
            format!("{extra} ahead of your branch, {missing} behind it"),
        );
    }
    say(LineKind::Context, String::new());
    let log = git.read(
        [
            "log",
            "--no-color",
            "--no-show-signature",
            SHOWN_COMMITS,
            "--pretty=format:%h %s",
            &branch.reference,
            "--",
        ],
        MAX_LIST_BYTES,
    )?;
    for line in log.stdout.split(|byte| *byte == b'\n') {
        say(LineKind::Context, printable(line));
    }
    Ok(About { lines, only_here })
}

/// Where the repository is now.
pub fn place(git: &Git) -> Result<Place, Failure> {
    if let Some(name) = git.answer(["symbolic-ref", "--quiet", "--short", "HEAD"])? {
        return Ok(Place::Branch(name));
    }
    actions::head(git)?
        .map(Place::Commit)
        .ok_or_else(|| Failure("There is no commit yet.".to_owned()))
}

/// Check out `place`, carrying changes along where Git can.
pub fn go(git: &Git, place: &Place) -> Result<(), Failure> {
    match place {
        Place::Branch(name) => git.change(["checkout", "--quiet", name, "--"], &[])?,
        Place::Commit(commit) => {
            git.change(["checkout", "--quiet", "--detach", commit, "--"], &[])?
        }
    };
    Ok(())
}

/// The newest entry that `git stash` holds.
fn newest_stash(git: &Git) -> Result<Option<String>, Failure> {
    Ok(git.answer(["rev-parse", "--verify", "--quiet", "refs/stash"])?)
}

/// Switch to `branch`; a remote one gets a local branch that follows it.
/// `set_aside` stashes the unsaved changes first instead of carrying them.
pub fn switch(
    git: &Git,
    journal: &mut Journal,
    branch: &Branch,
    set_aside: bool,
) -> Result<String, Failure> {
    finish_first(git)?;
    let from = place(git)?;
    let name = if branch.remote {
        short_of(&branch.name).to_owned()
    } else {
        branch.name.clone()
    };
    let mut stash = None;
    if set_aside {
        let before = newest_stash(git)?;
        let message = format!("set aside before switching to {name}");
        git.change(
            [
                "stash",
                "push",
                "--include-untracked",
                "--message",
                &message,
            ],
            &[],
        )?;
        stash = newest_stash(git)?.filter(|now| before.as_ref() != Some(now));
    }
    let switched = if branch.remote {
        git.change(
            [
                "checkout",
                "--quiet",
                "-b",
                &name,
                "--track",
                &branch.reference,
            ],
            &[],
        )
        .map(|_| ())
        .map_err(Failure::from)
    } else {
        go(git, &Place::Branch(name.clone()))
    };
    if let Err(failure) = switched {
        // Put back what was set aside; the switch did not happen.
        if stash.is_some() {
            git.change(["stash", "pop", "--quiet", "--index"], &[])?;
        }
        return Err(failure);
    }
    let shown = printable(name.as_bytes());
    let aside = if stash.is_some() {
        " Your changes are set aside; z brings them back."
    } else {
        ""
    };
    journal.push(if branch.remote {
        Record::Branch {
            commit: branch.commit.clone(),
            name,
            from,
            stash,
        }
    } else {
        Record::Switch {
            from,
            to: name,
            stash,
        }
    })?;
    Ok(format!("On {shown} now.{aside}"))
}

/// Make a branch at `start`, or where the work is now, and switch to it.
pub fn create(
    git: &Git,
    journal: &mut Journal,
    name: &str,
    start: Option<&str>,
) -> Result<String, Failure> {
    let name = name.trim();
    let reference = format!("refs/heads/{name}");
    let allowed = git.read(["check-ref-format", &reference], 1).is_ok();
    if !allowed || name.starts_with('-') || name == "HEAD" {
        return Err(Failure(format!(
            "{} cannot name a branch.",
            printable(name.as_bytes())
        )));
    }
    if start.is_some() {
        finish_first(git)?;
    }
    let from = place(git)?;
    let start = match start {
        Some(commit) => commit.to_owned(),
        None => actions::head(git)?.unwrap_or_default(),
    };
    git.change(["checkout", "--quiet", "-b", name, &start, "--"], &[])?;
    journal.push(Record::Branch {
        name: name.to_owned(),
        commit: start,
        from,
        stash: None,
    })?;
    Ok(format!("On the new branch {}.", printable(name.as_bytes())))
}

/// The local branches that are safe to tidy away.
pub fn finished(branches: &[Branch]) -> Vec<Branch> {
    branches
        .iter()
        .filter(|branch| {
            branch.merged
                && !branch.remote
                && !branch.current
                && !branch.default
                && branch.worktree.is_none()
                && !MAIN_NAMES.contains(&branch.name.as_str())
        })
        .cloned()
        .collect()
}

/// Delete local branches, remembering where each pointed.
pub fn delete(
    git: &Git,
    journal: &mut Journal,
    branches: &[Branch],
) -> Result<String, Failure> {
    let mut gone = Vec::new();
    let mut refused = None;
    for branch in branches {
        match git.change(["branch", "--quiet", "-D", "--", &branch.name], &[]) {
            Ok(_) => gone.push(Gone {
                name: branch.name.clone(),
                commit: branch.commit.clone(),
                upstream: branch.upstream.clone(),
            }),
            Err(error) => refused = Some(Failure::from(error)),
        }
    }
    let said = match gone.as_slice() {
        [one] => format!("Deleted {}.", printable(one.name.as_bytes())),
        many => format!("Deleted {} branches.", many.len()),
    };
    if !gone.is_empty() {
        journal.push(Record::Delete { branches: gone })?;
    }
    match refused {
        Some(failure) => Err(failure),
        None => Ok(format!("{said} Press z to bring it back.")),
    }
}

/// Moving elsewhere in the middle of a merge or rebase would lose its state.
pub fn finish_first(git: &Git) -> Result<(), Failure> {
    if crate::checks::unfinished_operation(git.git_dir()).is_some() {
        return Err(Failure(
            "Finish the merge or rebase that is open first.".to_owned(),
        ));
    }
    Ok(())
}

/// The merge of `branch` into the current one, to run with the terminal.
pub fn merge_command(git: &Git, name: &str, reference: &str) -> Result<Command, Failure> {
    finish_first(git)?;
    Ok(git.command(["merge", "--no-edit", &named(git, name, reference)?]))
}

/// How to name a branch to Git. By its short name, Git writes its usual
/// message; a tag of the same name would be taken instead, so then the full
/// name is used.
pub fn named(git: &Git, name: &str, reference: &str) -> Result<String, Failure> {
    if name.starts_with('-') {
        return Ok(reference.to_owned());
    }
    let full = git.answer(["rev-parse", "--symbolic-full-name", name])?;
    Ok(if full.as_deref() == Some(reference) {
        name.to_owned()
    } else {
        reference.to_owned()
    })
}

/// Record a merge that moved the branch.
pub fn record_merge(
    git: &Git,
    journal: &mut Journal,
    previous: Option<String>,
    name: &str,
) -> Result<String, Failure> {
    let shown = printable(name.as_bytes());
    match (previous, actions::head(git)?) {
        (Some(previous), Some(now)) if previous != now => {
            journal.push(Record::Merge {
                previous,
                now,
                name: name.to_owned(),
            })?;
            Ok(format!("Merged {shown}."))
        }
        _ => Ok(format!("Nothing to merge: {shown} is already in.")),
    }
}

/// Whether the name of a branch is read by Git as one.
pub fn exists(git: &Git, name: &str) -> Result<bool, Failure> {
    let reference = format!("refs/heads/{name}");
    Ok(git
        .answer([
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &reference,
        ])?
        .is_some())
}

/// Most bytes of the stash list.
const MAX_STASH_BYTES: usize = MAX_ANSWER_BYTES * 16;

/// Bring back what [`switch`] set aside, if it is still set aside.
pub fn take_back(git: &Git, stash: &str) -> Result<bool, Failure> {
    let listed = git.read(["stash", "list", "--format=%H %gd"], MAX_STASH_BYTES)?;
    let listed = String::from_utf8_lossy(&listed.stdout);
    let Some(entry) = listed
        .lines()
        .find_map(|line| line.strip_prefix(stash)?.strip_prefix(' '))
    else {
        return Ok(false);
    };
    git.change(["stash", "pop", "--quiet", "--index", entry], &[])?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_read_with_distances_and_without_remote_heads() {
        let output =
            b"*\0refs/heads/fix\0origin/fix\0ahead 3, behind 2\x00100\x00aaa\x00/w/a\x00\n\
            \x20\0refs/heads/old\0origin/old\0gone\x0050\x00bbb\x00/w/b\x00\n\
            \x20\0refs/remotes/origin/HEAD\0\0\x00100\x00aaa\x00\x00refs/remotes/origin/old\n\
            \x20\0refs/remotes/origin/feature/x\0\0\x0090\x00ccc\x00\x00\n\
            broken line\n";
        let all = parse(output);
        let names: Vec<&str> = all.iter().map(|branch| branch.name.as_str()).collect();
        assert_eq!(names, ["fix", "old", "origin/feature/x"]);
        assert_eq!((all[0].current, all[0].ahead, all[0].behind), (true, 3, 2));
        assert!(all[1].gone && !all[1].current);
        assert!(all[1].default && !all[0].default);
        assert!(all[2].remote);
        // The current folder is not another worktree.
        assert_eq!(all[0].worktree, None);
        assert_eq!(all[1].worktree, Some(RepoPath::new("/w/b")));
        assert_eq!(short_of(&all[2].name), "feature/x");
    }
}
