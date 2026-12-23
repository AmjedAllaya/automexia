//! The work assigned to the person: issues, or work items on Azure DevOps,
//! and starting a branch for one in the clone they are in.

use std::path::Path;
use std::thread;

use automexia_git_screen::git::Git;
use automexia_git_screen::text::printable;

use crate::forge::{Error, Kind, Source};
use crate::trial;

/// Most issues asked of one account, which is one page.
pub const MAX_ISSUES: usize = 50;
/// Most comments of one issue shown, the oldest first.
pub const MAX_COMMENTS: usize = 100;
/// The longest branch name made from a title.
const MAX_BRANCH: usize = 60;

/// One piece of work assigned to the person.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Issue {
    pub kind: Kind,
    /// `owner/name`, a GitLab project's path, or an Azure DevOps project,
    /// whose work items belong to no one repository.
    pub repository: String,
    pub number: u64,
    pub title: String,
    pub updated: u64,
    pub labels: Vec<String>,
    /// Which of the accounts it was found with, and that account's name.
    pub account: usize,
    pub label: String,
}

impl Issue {
    /// Such as `acme/web#41`.
    pub fn reference(&self) -> String {
        format!("{}#{}", self.repository, self.number)
    }
}

/// What has been written about an issue.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Discussion {
    pub description: Vec<String>,
    /// Who said what, the oldest first.
    pub comments: Vec<(String, Vec<String>)>,
}

/// What all the accounts have for the person, newest changes first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Assigned {
    pub issues: Vec<Issue>,
    /// An account had more than are listed.
    pub more: bool,
    /// What could not be asked, and why.
    pub problems: Vec<String>,
}

/// Ask every account at once. One that fails is named; only when all do is
/// there nothing to show.
pub fn load(sources: &[Source]) -> Result<Assigned, Error> {
    let answers = thread::scope(|scope| {
        let asked: Vec<_> = sources
            .iter()
            .map(|source| scope.spawn(|| source.forge.assigned()))
            .collect();
        asked
            .into_iter()
            .map(|question| {
                question
                    .join()
                    .unwrap_or(Err(Error::Unreadable("your issues")))
            })
            .collect::<Vec<_>>()
    });
    let mut all = Assigned::default();
    let mut first = None;
    let mut answered = false;
    for (account, (source, answer)) in sources.iter().zip(answers).enumerate() {
        match answer {
            Ok((issues, more)) => {
                answered = true;
                all.more |= more;
                all.issues.extend(issues.into_iter().map(|issue| Issue {
                    account,
                    label: source.label.clone(),
                    ..issue
                }));
            }
            Err(error) => {
                let who = if source.label.is_empty() {
                    source.forge.kind().name()
                } else {
                    &source.label
                };
                all.problems.push(format!("{who}: {error}"));
                first.get_or_insert(error);
            }
        }
    }
    match first {
        Some(error) if !answered => Err(error),
        _ => {
            all.issues
                .sort_by_key(|issue| std::cmp::Reverse(issue.updated));
            Ok(all)
        }
    }
}

/// A branch name for an issue: its number and the words of its title.
pub fn branch_name(number: u64, title: &str) -> String {
    let mut name = number.to_string();
    let words = title
        .split(|one: char| !one.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty());
    for word in words {
        if name.len() + 1 + word.len() > MAX_BRANCH {
            break;
        }
        name.push('-');
        name.push_str(&word.to_ascii_lowercase());
    }
    if name.bytes().all(|byte| byte.is_ascii_digit()) {
        name.insert_str(0, "issue-");
    }
    name
}

/// Where a branch for `issue` would start, in the clone at `here`: the default
/// branch of the remote that is its repository, when Git knows it.
pub fn start_point(here: &Path, issue: &Issue) -> Result<(Git, String), String> {
    let git = Git::open(here).map_err(|_| {
        "Open Reviews inside a clone of its repository to start a branch.".to_owned()
    })?;
    let remote = match issue.kind {
        // A work item names its project, and any repository of it will do.
        Kind::AzureDevOps => trial::remote_of_project(&git, &issue.repository),
        _ => trial::remote_of(&git, &issue.repository),
    };
    let remote = remote.map_err(|error| error.to_string())?.ok_or_else(|| {
        format!(
            "This folder is not a clone of {}.",
            printable(issue.repository.as_bytes())
        )
    })?;
    let head = format!("refs/remotes/{remote}/HEAD");
    let default = git
        .answer(["symbolic-ref", "--quiet", "--short", &head])
        .map_err(|error| error.to_string())?;
    Ok((git, default.unwrap_or_else(|| "HEAD".to_owned())))
}

/// Make the branch for `issue` and switch to it. Git refuses when the name is
/// taken or uncommitted changes are in the way, and nothing changes then.
pub fn start_branch(here: &Path, issue: &Issue) -> Result<String, String> {
    let (git, from) = start_point(here, issue)?;
    let name = branch_name(issue.number, &issue.title);
    git.change(["switch", "--no-track", "--create", &name, &from], &[])
        .map_err(|error| error.to_string())?;
    Ok(format!("Now on the new branch {name}, from {from}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_is_named_from_the_number_and_the_words() {
        let name = branch_name(12, "Fix: login \"button\" does nothing!");
        assert_eq!(name, "12-fix-login-button-does-nothing");
        assert_eq!(branch_name(7, "Überprüfung"), "7-berpr-fung");
        assert_eq!(branch_name(7, "登录"), "issue-7");
        assert_eq!(branch_name(7, ""), "issue-7");
        let long = branch_name(3, &"word ".repeat(40));
        assert!(long.len() <= MAX_BRANCH && !long.ends_with('-'), "{long}");
        // Nothing in a title can be read by Git as an option.
        assert_eq!(branch_name(1, "--force ../.."), "1-force");
    }
}
