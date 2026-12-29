//! Worktrees: more folders of one repository, each on its own branch, so work
//! on one does not disturb another.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::actions::Failure;
use crate::branches::{short_of, Branch};
use crate::git::{path_from_bytes, Git, MAX_ANSWER_BYTES};
use crate::status::RepoPath;
use crate::text::printable;
use crate::undo::{Journal, Record};

/// Longest part of a folder name taken from a branch name.
const MAX_SLUG: usize = 60;

/// The folder of the first worktree, which the others are made beside.
fn main_folder(git: &Git) -> Result<PathBuf, Failure> {
    let listed = git.read(["worktree", "list", "--porcelain"], MAX_ANSWER_BYTES * 16)?;
    listed
        .stdout
        .split(|byte| *byte == b'\n')
        .find_map(|line| line.strip_prefix(b"worktree "))
        .map(path_from_bytes)
        .ok_or_else(|| Failure("Git lists no working folder.".to_owned()))
}

/// A folder name from a branch name: letters, digits, `.`, `_` and `-`.
fn slug(branch: &str) -> String {
    branch
        .chars()
        .map(|character| match character {
            '.' | '_' | '-' => character,
            other if other.is_alphanumeric() => other,
            _ => '-',
        })
        .take(MAX_SLUG)
        .collect()
}

/// Where a worktree for `branch` goes: beside the main one, named after both.
pub fn beside(git: &Git, branch: &str) -> Result<PathBuf, Failure> {
    let main = main_folder(git)?;
    let (Some(parent), Some(name)) = (main.parent(), main.file_name()) else {
        return Err(Failure("There is no folder beside this one.".to_owned()));
    };
    let mut folder: OsString = name.to_owned();
    folder.push(format!("-{}", slug(branch)));
    Ok(parent.join(folder))
}

/// The name of the last folder of `path`, for showing.
pub fn folder_name(path: &RepoPath) -> String {
    let full = path.to_path();
    let name = full.file_name().unwrap_or(full.as_os_str());
    printable(name.to_string_lossy().as_bytes())
}

fn stored(path: &Path) -> Result<RepoPath, Failure> {
    path.to_str()
        .map(RepoPath::new)
        .ok_or_else(|| Failure("That folder's name cannot be kept.".to_owned()))
}

/// Check out `branch` in a new folder beside the main one. A remote branch
/// gets a local one that follows it.
pub fn add(git: &Git, journal: &mut Journal, branch: &Branch) -> Result<String, Failure> {
    let name = if branch.remote {
        short_of(&branch.name)
    } else {
        &branch.name
    };
    let folder = beside(git, name)?;
    let shown = stored(&folder)?;
    if folder.exists() {
        return Err(Failure(format!("{} exists already.", folder_name(&shown))));
    }
    let mut arguments: Vec<OsString> =
        ["worktree", "add", "--quiet"].map(OsString::from).to_vec();
    if branch.remote {
        arguments.extend(["--track", "-b", name].map(OsString::from));
        arguments.push(folder.clone().into_os_string());
        arguments.push((&branch.reference).into());
    } else {
        arguments.push(folder.clone().into_os_string());
        arguments.push(name.into());
    }
    git.change(arguments, &[])?;
    journal.push(Record::Worktree {
        path: shown.clone(),
        branch: name.to_owned(),
    })?;
    Ok(format!(
        "Made {}. Space on {} opens it.",
        folder_name(&shown),
        printable(name.as_bytes())
    ))
}

/// Remove the folder of a worktree; its branch stays. Git refuses when it has
/// changes that would be lost.
pub fn remove(git: &Git, path: &RepoPath) -> Result<(), Failure> {
    let mut arguments: Vec<OsString> =
        ["worktree", "remove"].map(OsString::from).to_vec();
    arguments.push(path.to_path().into_os_string());
    git.change(arguments, &[])?;
    Ok(())
}

/// Make the folder of a removed worktree again.
pub fn restore(git: &Git, path: &RepoPath, branch: &str) -> Result<(), Failure> {
    let mut arguments: Vec<OsString> =
        ["worktree", "add", "--quiet"].map(OsString::from).to_vec();
    arguments.push(path.to_path().into_os_string());
    arguments.push(branch.into());
    git.change(arguments, &[])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_names_hold_no_separators() {
        assert_eq!(slug("feature/fix login:2"), "feature-fix-login-2");
        assert_eq!(slug("../x"), "..-x");
        assert_eq!(slug(&"a".repeat(80)).len(), MAX_SLUG);
        assert_eq!(folder_name(&RepoPath::new("/w/shop-fix")), "shop-fix");
    }
}
