//! Changes set aside with `git stash`: listing them, setting more aside,
//! bringing them back and dropping them, so each step can be undone.

use std::ffi::OsString;

use crate::actions::Failure;
use crate::diff::{self, Diff, MAX_DIFF_BYTES, PATCH_OPTIONS};
use crate::git::{Git, MAX_ANSWER_BYTES};
use crate::status::RepoPath;
use crate::text::printable;
use crate::undo::{Journal, Record};

/// Most entries listed; older ones stay where they are.
const MAX_LISTED: &str = "--max-count=200";
/// Most bytes of the list.
const MAX_LIST_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stash {
    pub commit: String,
    /// The message as Git keeps it, such as `On main: before the review`.
    pub message: String,
    /// Seconds since 1970.
    pub at: u64,
}

impl Stash {
    pub fn shown(&self) -> String {
        printable(self.message.as_bytes())
    }
}

fn parse(output: &[u8]) -> Vec<Stash> {
    output
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let mut fields = line.splitn(3, |byte| *byte == 0);
            let commit = std::str::from_utf8(fields.next()?).ok()?;
            let at = std::str::from_utf8(fields.next()?).ok()?;
            let message = String::from_utf8_lossy(fields.next()?);
            Some(Stash {
                commit: commit.to_owned(),
                at: at.parse().ok()?,
                message: message.into_owned(),
            })
        })
        .collect()
}

/// What is set aside, newest first.
pub fn list(git: &Git) -> Result<Vec<Stash>, Failure> {
    let listed = git.read(
        ["stash", "list", MAX_LISTED, "--format=%H%x00%ct%x00%gs"],
        MAX_LIST_BYTES,
    )?;
    Ok(parse(&listed.stdout))
}

/// The files of one entry and their changes, untracked ones too.
pub fn about(git: &Git, stash: &Stash) -> Result<Diff, Failure> {
    let mut arguments = vec!["stash", "show", "--patch", "--include-untracked"];
    arguments.extend(PATCH_OPTIONS);
    arguments.extend(["--end-of-options", &stash.commit]);
    let shown = git.read(arguments, MAX_DIFF_BYTES)?;
    Ok(diff::parse_files(&shown.stdout, shown.truncated))
}

fn newest(git: &Git) -> Result<Option<String>, Failure> {
    Ok(git.answer(["rev-parse", "--verify", "--quiet", "refs/stash"])?)
}

/// Set aside every change, new files included, or only `file`.
pub fn set_aside(
    git: &Git,
    journal: &mut Journal,
    file: Option<&RepoPath>,
) -> Result<String, Failure> {
    let before = newest(git)?;
    let mut arguments: Vec<OsString> = ["stash", "push", "--include-untracked"]
        .into_iter()
        .map(OsString::from)
        .collect();
    let what = match file {
        Some(path) => {
            arguments.push("--".into());
            arguments.push(path.pathspec());
            path.shown()
        }
        None => "your changes".to_owned(),
    };
    git.change(arguments, &[])?;
    let Some(commit) = newest(git)?.filter(|now| before.as_ref() != Some(now)) else {
        return Err(Failure("There is nothing to set aside.".to_owned()));
    };
    journal.push(Record::Stashed { commit })?;
    Ok(format!("Set aside {what}. 4 lists it; z brings it back."))
}

/// The name `git stash` knows `commit` by now, as positions move.
pub fn position(git: &Git, commit: &str) -> Result<String, Failure> {
    let listed = git.read(["stash", "list", "--format=%H %gd"], MAX_LIST_BYTES)?;
    let listed = String::from_utf8_lossy(&listed.stdout);
    listed
        .lines()
        .find_map(|line| line.strip_prefix(commit)?.strip_prefix(' '))
        .map(str::to_owned)
        .ok_or_else(|| Failure("That entry is not set aside any more.".to_owned()))
}

/// Bring `stash` back into the files. With `drop` it leaves the list, unless
/// it clashed.
pub fn restore(
    git: &Git,
    journal: &mut Journal,
    stash: &Stash,
    drop: bool,
) -> Result<String, Failure> {
    let entry = position(git, &stash.commit)?;
    if let Err(error) = git.change(["stash", "apply", "--quiet", &entry], &[]) {
        let clashed = git.answer(["ls-files", "--unmerged"])?.is_some();
        return Err(if clashed {
            Failure(
                "It clashes with your files. Solve it under Conflicts; the stash is kept."
                    .to_owned(),
            )
        } else {
            error.into()
        });
    }
    if !drop {
        return Ok("Brought back. It stays in the list.".to_owned());
    }
    forget(git, journal, stash)?;
    Ok("Brought back and taken off the list.".to_owned())
}

/// Take `stash` off the list, remembering it so that it can be put back.
pub fn forget(git: &Git, journal: &mut Journal, stash: &Stash) -> Result<(), Failure> {
    let entry = position(git, &stash.commit)?;
    journal.push(Record::Dropped {
        commit: stash.commit.clone(),
        message: stash.message.clone(),
    })?;
    git.change(["stash", "drop", "--quiet", &entry], &[])?;
    Ok(())
}

/// Put a dropped entry back on the list.
pub fn keep_again(git: &Git, commit: &str, message: &str) -> Result<(), Failure> {
    let known = git.read(["cat-file", "-e", "--end-of-options", commit], 1);
    if known.is_err() {
        return Err(Failure(
            "Git has removed it since; dropped entries last about two weeks.".to_owned(),
        ));
    }
    let listed = git.read(["stash", "list", "--format=%H"], MAX_ANSWER_BYTES * 16)?;
    let listed = String::from_utf8_lossy(&listed.stdout);
    if !listed.lines().any(|line| line == commit) {
        git.change(["stash", "store", "--message", message, commit], &[])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_are_read_with_their_age_and_message() {
        let output = b"aaa\x00100\x00On main: fix\nbbb\x0050\x00WIP on x: 1 2\nbroken\n";
        let all = parse(output);
        assert_eq!(all.len(), 2);
        assert_eq!((all[0].at, all[0].message.as_str()), (100, "On main: fix"));
        assert_eq!(all[1].commit, "bbb");
    }
}
