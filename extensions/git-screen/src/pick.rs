//! Staging, unstaging and discarding only the lines a person marked.
//!
//! The marked lines become a smaller patch that `git apply` takes. Marking
//! every changed line is the same as taking the whole file.

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::path::Path;

use crate::actions::{self, Failure};
use crate::diff::{self, MAX_DIFF_BYTES, PATCH_OPTIONS};
use crate::git::Git;
use crate::patch::{Op, Patch};
use crate::status::{Entry, RepoPath};
use crate::undo::{FileState, Journal, Record};

/// Changed lines, each named by its hunk and its place in the hunk.
pub type Chosen = BTreeSet<(usize, usize)>;

/// What to do with the marked lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Stage,
    Unstage,
    Discard,
}

fn refuse<T>(sentence: &str) -> Result<T, Failure> {
    Err(Failure(sentence.to_owned()))
}

fn changes(patch: &Patch) -> impl Iterator<Item = (usize, usize)> + '_ {
    patch.hunks.iter().enumerate().flat_map(|(number, hunk)| {
        hunk.lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.op != Op::Context)
            .map(move |(index, _)| (number, index))
    })
}

/// Do `way` with the `chosen` lines of `entry`, as `shown` on the screen.
pub fn apply(
    git: &Git,
    journal: &mut Journal,
    entry: &Entry,
    shown: &Patch,
    chosen: &Chosen,
    way: Way,
) -> Result<String, Failure> {
    // Line numbers mean nothing once the file has moved on.
    let current = diff::read(git, entry, way == Way::Unstage)?;
    if current.patch.as_ref() != Some(shown) {
        return refuse("This file changed since it was shown. Have another look.");
    }
    let all = changes(shown).count();
    let chosen: Chosen = changes(shown).filter(|at| chosen.contains(at)).collect();
    if chosen.is_empty() {
        return refuse("No changed line is marked.");
    }
    if chosen.len() == all {
        return match way {
            Way::Stage => actions::stage(git, journal, &[entry]),
            Way::Unstage => {
                let unborn = actions::head(git)?.is_none();
                actions::unstage(git, journal, &[entry], unborn)
            }
            Way::Discard => actions::discard(git, journal, entry),
        };
    }
    let renamed = shown
        .header
        .iter()
        .any(|line| line.starts_with(b"rename ") || line.starts_with(b"copy "));
    if renamed || entry.submodule || shown.is_whole_only() {
        return refuse("Only the whole file can be taken here.");
    }
    let count = chosen.len();
    let noun = if count == 1 { "line" } else { "lines" };
    let name = entry.path.shown();
    match way {
        Way::Stage if entry.untracked => {
            let patch = new_file_patch(git, &entry.path, shown)?;
            let what = format!("staged {count} {noun} of {name}");
            to_index(
                git,
                journal,
                &entry.path,
                what,
                patch.partial(&chosen, false),
                false,
            )
        }
        Way::Stage => {
            let what = format!("staged {count} {noun} of {name}");
            to_index(
                git,
                journal,
                &entry.path,
                what,
                shown.partial(&chosen, false),
                false,
            )
        }
        Way::Unstage => {
            let what = format!("unstaged {count} {noun} of {name}");
            to_index(
                git,
                journal,
                &entry.path,
                what,
                shown.partial(&chosen, true),
                true,
            )
        }
        Way::Discard => {
            discard(git, journal, entry, shown, &chosen)?;
            Ok(format!(
                "Discarded {count} {noun} of {name}. Press z to bring them back."
            ))
        }
    }
}

fn to_index(
    git: &Git,
    journal: &mut Journal,
    path: &RepoPath,
    what: String,
    patch: Option<Vec<u8>>,
    reverse: bool,
) -> Result<String, Failure> {
    let Some(patch) = patch else {
        return refuse("No changed line is marked.");
    };
    let mut arguments = vec!["apply", "--cached", "--whitespace=nowarn"];
    if reverse {
        arguments.push("--reverse");
    }
    actions::journalled(
        git,
        journal,
        what.clone(),
        std::slice::from_ref(path),
        || {
            git.change(arguments, &patch)?;
            Ok(())
        },
    )?;
    Ok(actions::capitalised(&what))
}

/// Throw away the marked lines of the file on disk, after saving a copy.
fn discard(
    git: &Git,
    journal: &mut Journal,
    entry: &Entry,
    shown: &Patch,
    chosen: &Chosen,
) -> Result<(), Failure> {
    if let Some(reason) = actions::discard_refusal(entry) {
        return refuse(reason);
    }
    let path = &entry.path;
    let before = actions::file_state(git, path)?;
    if entry.untracked {
        let FileState::File { executable, .. } = before else {
            return refuse("Only the whole file can be taken here.");
        };
        let kept: Vec<u8> = fs::read(actions::inside(git, path)?)?
            .split_inclusive(|byte| *byte == b'\n')
            .enumerate()
            .filter(|(index, _)| !chosen.contains(&(0, *index)))
            .flat_map(|(_, line)| line.iter().copied())
            .collect();
        let blob = actions::store(git, &kept)?;
        actions::restore_state(git, path, &FileState::File { blob, executable })?;
    } else {
        let Some(patch) = shown.partial(chosen, true) else {
            return refuse("No changed line is marked.");
        };
        git.change(["apply", "--reverse", "--whitespace=nowarn"], &patch)?;
    }
    let after = actions::file_state(git, path)?;
    journal.push(Record::Discard {
        path: path.clone(),
        before,
        after,
    })?;
    Ok(())
}

/// The patch Git itself would make for a new file, with the conversions the
/// repository asks for. A throwaway index leaves the real one alone.
fn new_file_patch(git: &Git, path: &RepoPath, shown: &Patch) -> Result<Patch, Failure> {
    let folder = actions::private_folder(git);
    fs::create_dir_all(&folder)?;
    let index = folder.join(format!("pick-index-{}", std::process::id()));
    let _ = fs::remove_file(&index);
    let patch = against_nothing(git, &index, path);
    let _ = fs::remove_file(&index);
    let patch = patch?;
    let text = |patch: &Patch| -> Vec<Vec<u8>> {
        patch
            .hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .map(|line| line.text.strip_suffix(b"\r").unwrap_or(&line.text).to_vec())
            .collect()
    };
    match patch {
        Some(patch) if text(&patch) == text(shown) => Ok(patch),
        _ => refuse("Git stores this file differently, so only all of it can be staged."),
    }
}

fn against_nothing(
    git: &Git,
    index: &Path,
    path: &RepoPath,
) -> Result<Option<Patch>, Failure> {
    let empty = git.change(["hash-object", "-t", "tree", "--stdin"], &[])?;
    let git = git.with_environment("GIT_INDEX_FILE", index.as_os_str());
    let spec = path.pathspec();
    git.change([OsString::from("add"), "--".into(), spec.clone()], &[])?;
    let mut arguments: Vec<OsString> = vec!["diff".into(), "--cached".into()];
    arguments.extend(PATCH_OPTIONS.map(OsString::from));
    arguments.push(String::from_utf8_lossy(&empty).trim().into());
    arguments.push("--".into());
    arguments.push(spec);
    let captured = git.read(arguments, MAX_DIFF_BYTES * 2)?;
    Ok(Patch::parse(&captured.stdout).filter(|_| !captured.truncated))
}
