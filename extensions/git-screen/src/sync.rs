//! Bringing a branch up to date: fetching, rebasing, updating from the main
//! branch, and replacing a remote branch after history was rewritten.
//!
//! A remote branch is only replaced when everything on it was once part of the
//! local one, which Git checks itself, and never when it is a main branch.

use std::fs;
use std::io::Read;
use std::process::Command;

use crate::actions::Failure;
use crate::branches::{self, MAIN_NAMES};
use crate::git::{Git, MAX_ANSWER_BYTES};
use crate::text::printable;

/// Commits named before a remote branch is replaced.
pub const NAMED_COMMITS: usize = 5;
/// Most bytes of one file of an interrupted rebase.
const MAX_STATE_BYTES: u64 = 4096;

/// The remote branch a forced push would replace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replacement {
    pub remote: String,
    /// The same name here and there.
    pub branch: String,
}

impl Replacement {
    pub fn shown(&self) -> String {
        printable(format!("{}/{}", self.remote, self.branch).as_bytes())
    }
}

/// A branch whose commits are brought into the current one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Base {
    /// `origin/main`, or `main` without a remote.
    pub name: String,
    pub reference: String,
}

/// The branch checked out, by its exact name.
pub fn current(git: &Git) -> Result<String, Failure> {
    git.answer(["symbolic-ref", "--quiet", "--short", "HEAD"])?
        .ok_or_else(|| Failure("Switch to a branch first.".to_owned()))
}

fn remotes(git: &Git) -> Result<Vec<String>, Failure> {
    let listed = git.read(["remote"], MAX_ANSWER_BYTES)?;
    Ok(String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

fn setting(git: &Git, key: &str) -> Result<Option<String>, Failure> {
    Ok(git.answer(["config", "--get", key])?)
}

/// The remote the branch follows one on; `None` for a local branch.
pub fn followed_remote(git: &Git, branch: &str) -> Result<Option<String>, Failure> {
    let remote = setting(git, &format!("branch.{branch}.remote"))?;
    Ok(remote.filter(|remote| remote != "."))
}

/// The branch the current one follows.
pub fn upstream(git: &Git) -> Result<Base, Failure> {
    let gone = || Failure("The branch this one follows is not there.".to_owned());
    let ask = |how: &str| git.answer(["rev-parse", how, "--verify", "@{upstream}"]);
    Ok(Base {
        name: ask("--abbrev-ref")?.ok_or_else(gone)?,
        reference: ask("--symbolic-full-name")?.ok_or_else(gone)?,
    })
}

/// Read what every remote has; branches deleted there are marked gone.
pub fn fetch_command(git: &Git) -> Result<Command, Failure> {
    if remotes(git)?.is_empty() {
        return Err(Failure("There is no remote to fetch from.".to_owned()));
    }
    Ok(git.command(["fetch", "--all", "--prune"]))
}

pub fn fetch_one_command(git: &Git, remote: &str) -> Command {
    git.command(["fetch", "--prune", "--", remote])
}

/// Replay the current branch on `onto`, setting unsaved changes aside while
/// Git does so.
pub fn rebase_command(git: &Git, onto: &str) -> Command {
    git.command(["rebase", "--autostash", "--end-of-options", onto])
}

/// The remote that the main branch `base` comes from, when there is one: the
/// one it follows, else the one the current branch follows, else `origin`.
pub fn source(git: &Git, base: &str) -> Result<Option<String>, Failure> {
    let remotes = remotes(git)?;
    for branch in [Some(base.to_owned()), current(git).ok()]
        .into_iter()
        .flatten()
    {
        if let Some(remote) = setting(git, &format!("branch.{branch}.remote"))? {
            if remotes.contains(&remote) {
                return Ok(Some(remote));
            }
        }
    }
    let origin = remotes.iter().find(|remote| *remote == "origin");
    Ok(origin.or_else(|| remotes.first()).cloned())
}

/// The newest form of the main branch `name`: the remote's, else the local one.
pub fn base(git: &Git, remote: Option<&str>, name: &str) -> Result<Base, Failure> {
    let remote = remote.map(|remote| Base {
        name: format!("{remote}/{name}"),
        reference: format!("refs/remotes/{remote}/{name}"),
    });
    let local = Base {
        name: name.to_owned(),
        reference: format!("refs/heads/{name}"),
    };
    for base in remote.into_iter().chain([local]) {
        let found = git.answer([
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &base.reference,
        ])?;
        if found.is_some() {
            return Ok(base);
        }
    }
    Err(Failure(format!(
        "There is no {} branch to update from.",
        printable(name.as_bytes())
    )))
}

/// Where a forced push may go: the followed branch, when it has the same name
/// and is not a main branch.
pub fn replacement(git: &Git) -> Result<Replacement, Failure> {
    let branch = current(git)?;
    let by_hand = |why: &str| {
        Failure(format!(
            "Both sides have new commits and {why}. Use git push --force-with-lease."
        ))
    };
    let remote = setting(git, &format!("branch.{branch}.remote"))?
        .filter(|remote| remote != ".")
        .ok_or_else(|| by_hand("no remote is followed"))?;
    let pushed_to = match setting(git, &format!("branch.{branch}.pushRemote"))? {
        Some(other) => Some(other),
        None => setting(git, "remote.pushDefault")?,
    };
    if pushed_to.is_some_and(|other| other != remote) {
        return Err(by_hand("this branch pushes to another remote"));
    }
    let followed = setting(git, &format!("branch.{branch}.merge"))?;
    if followed.as_deref() != Some(&format!("refs/heads/{branch}")) {
        return Err(by_hand("the branch it follows has another name"));
    }
    if is_main(git, &remote, &branch)? {
        return Err(Failure(format!(
            "Both sides have new commits. Automexia does not force-push {}: \
             update it first, or move your commits to a new branch with n.",
            printable(branch.as_bytes())
        )));
    }
    Ok(Replacement { remote, branch })
}

/// Whether `branch` is the remote's default branch or has a usual main name.
pub fn is_main(git: &Git, remote: &str, branch: &str) -> Result<bool, Failure> {
    let head = format!("refs/remotes/{remote}/HEAD");
    let main = git.answer(["symbolic-ref", "--quiet", &head])?;
    Ok(
        main.as_deref() == Some(&format!("refs/remotes/{remote}/{branch}"))
            || MAIN_NAMES.contains(&branch),
    )
}

/// The newest commits the remote branch has and this one does not.
pub fn missing(git: &Git) -> Result<Vec<String>, Failure> {
    let listed = git.read(
        [
            "log",
            "--no-color",
            "--no-show-signature",
            &format!("--max-count={NAMED_COMMITS}"),
            "--pretty=format:%h %s",
            "HEAD..@{upstream}",
            "--",
        ],
        MAX_ANSWER_BYTES,
    )?;
    Ok(listed
        .stdout
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
        .map(printable)
        .collect())
}

/// Replace the remote branch, but only if nothing on it would be lost that
/// this branch never had.
pub fn replace_command(git: &Git, to: &Replacement) -> Command {
    let both = format!("refs/heads/{0}:refs/heads/{0}", to.branch);
    git.command([
        "push",
        "--force-with-lease",
        "--force-if-includes",
        "--",
        &to.remote,
        &both,
    ])
}

/// The branch a stopped rebase is replaying and where it was before.
pub fn interrupted_rebase(git: &Git) -> Option<(String, String)> {
    let read = |name: &str| {
        ["rebase-merge", "rebase-apply"].iter().find_map(|folder| {
            let file = git.git_dir().join(folder).join(name);
            let mut text = String::new();
            fs::File::open(file)
                .ok()?
                .take(MAX_STATE_BYTES)
                .read_to_string(&mut text)
                .ok()?;
            Some(text.trim().to_owned())
        })
    };
    let branch = read("head-name")?;
    let branch = branch.strip_prefix("refs/heads/")?.to_owned();
    Some((branch, read("orig-head")?))
}

/// The main branch among `listed`: the remote's default one, else a usual name.
pub fn main_branch(listed: &[branches::Branch]) -> Option<String> {
    let short = |branch: &branches::Branch| {
        if branch.remote {
            branches::short_of(&branch.name).to_owned()
        } else {
            branch.name.clone()
        }
    };
    let default = listed.iter().find(|branch| branch.default).map(short);
    default.or_else(|| {
        MAIN_NAMES
            .iter()
            .find(|name| listed.iter().any(|branch| short(branch) == **name))
            .map(|name| (*name).to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::branches::Branch;

    fn listed(names: &[(&str, bool, bool)]) -> Vec<Branch> {
        names
            .iter()
            .map(|(name, remote, default)| Branch {
                name: (*name).to_owned(),
                remote: *remote,
                default: *default,
                ..Branch::default()
            })
            .collect()
    }

    #[test]
    fn the_main_branch_is_the_default_one_or_a_usual_name() {
        let chosen = |names: &[(&str, bool, bool)]| main_branch(&listed(names));
        assert_eq!(
            chosen(&[("main", false, false), ("develop", false, true)]),
            Some("develop".to_owned())
        );
        assert_eq!(
            chosen(&[("fix", false, false), ("origin/master", true, false)]),
            Some("master".to_owned())
        );
        assert_eq!(chosen(&[("fix", false, false)]), None);
    }
}
