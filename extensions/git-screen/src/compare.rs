//! Two branches beside each other: what each changed since they went apart,
//! such as two attempts at one task.
//!
//! Everything here only reads the repository.

use std::collections::BTreeMap;
use std::ffi::OsString;

use crate::actions::Failure;
use crate::branches::Branch;
use crate::diff::{self, Diff, MAX_DIFF_BYTES, PATCH_OPTIONS};
use crate::git::Git;
use crate::status::RepoPath;
use crate::text::printable;

/// Most bytes of the list of files one branch changed.
const MAX_LIST_BYTES: usize = 4 * 1024 * 1024;
/// Most files listed.
pub const MAX_FILES: usize = 5_000;

/// How much one branch changed a file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub added: u64,
    pub removed: u64,
    /// Not text, so its lines are not counted.
    pub binary: bool,
}

/// One of the two branches.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Side {
    pub name: String,
    pub commit: String,
    /// Commits since the two went apart.
    pub commits: usize,
}

/// A file at least one of them changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Touched {
    pub path: RepoPath,
    /// What the first and the second branch did to it.
    pub sides: [Option<Counts>; 2],
}

impl Touched {
    pub fn by_both(&self) -> bool {
        self.sides.iter().all(Option::is_some)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comparison {
    /// The newest commit both have.
    pub base: String,
    pub sides: [Side; 2],
    /// Those both changed first, then the first's, then the second's.
    pub files: Vec<Touched>,
    /// There were more than are listed.
    pub cut: bool,
}

/// What of a file is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    #[default]
    First,
    Second,
    /// How the second branch's file differs from the first's.
    Between,
}

/// The records of `git diff --numstat -z`, and whether some were left out.
fn counts(output: &[u8], truncated: bool) -> (Vec<(RepoPath, Counts)>, bool) {
    let mut found = Vec::new();
    let mut records = output.split(|byte| *byte == 0).peekable();
    while let Some(record) = records.next() {
        // The last piece is empty, or half a record when the list was cut.
        if records.peek().is_none() {
            break;
        }
        let mut fields = record.splitn(3, |byte| *byte == b'\t');
        let (Some(added), Some(removed), Some(path)) =
            (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let number = |field: &[u8]| std::str::from_utf8(field).ok()?.parse().ok();
        let counted = Counts {
            added: number(added).unwrap_or(0),
            removed: number(removed).unwrap_or(0),
            binary: added == b"-",
        };
        if found.len() == MAX_FILES {
            return (found, true);
        }
        found.push((RepoPath(path.to_vec()), counted));
    }
    (found, truncated)
}

fn changed(
    git: &Git,
    base: &str,
    commit: &str,
) -> Result<(Vec<(RepoPath, Counts)>, bool), Failure> {
    let listed = git.read(
        [
            "diff",
            "--numstat",
            "-z",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            base,
            commit,
            "--",
        ],
        MAX_LIST_BYTES,
    )?;
    Ok(counts(&listed.stdout, listed.truncated))
}

fn side(git: &Git, base: &str, branch: &Branch) -> Result<Side, Failure> {
    let range = format!("{base}..{}", branch.commit);
    let commits = git
        .answer(["rev-list", "--count", &range, "--"])?
        .and_then(|text| text.parse().ok())
        .unwrap_or(0);
    Ok(Side {
        name: printable(branch.name.as_bytes()),
        commit: branch.commit.clone(),
        commits,
    })
}

/// What `first` and `second` each changed since they went apart.
pub fn read(git: &Git, first: &Branch, second: &Branch) -> Result<Comparison, Failure> {
    let base = git
        .answer(["merge-base", &first.commit, &second.commit])?
        .ok_or_else(|| Failure("No commit that both have was found.".to_owned()))?;
    let mut files: BTreeMap<RepoPath, [Option<Counts>; 2]> = BTreeMap::new();
    let mut cut = false;
    for (at, branch) in [first, second].into_iter().enumerate() {
        let (found, short) = changed(git, &base, &branch.commit)?;
        cut |= short;
        for (path, counted) in found {
            if let Some(slot) = files.entry(path).or_default().get_mut(at) {
                *slot = Some(counted);
            }
        }
    }
    let mut files: Vec<Touched> = files
        .into_iter()
        .map(|(path, sides)| Touched { path, sides })
        .collect();
    // Where they can collide comes first; the names stay in order.
    files.sort_by_key(|file| match file.sides {
        [Some(_), Some(_)] => 0,
        [Some(_), None] => 1,
        _ => 2,
    });
    let sides = [side(git, &base, first)?, side(git, &base, second)?];
    Ok(Comparison {
        base,
        sides,
        files,
        cut,
    })
}

/// The change to the file at `at` that `look` asks for.
pub fn change(git: &Git, compared: &Comparison, at: usize, look: Look) -> Diff {
    let Some(file) = compared.files.get(at) else {
        return Diff::default();
    };
    let [first, second] = &compared.sides;
    let (from, to) = match look {
        Look::First if file.sides[0].is_none() => {
            return Diff::note(format!("{} did not change this file.", first.name));
        }
        Look::Second if file.sides[1].is_none() => {
            return Diff::note(format!("{} did not change this file.", second.name));
        }
        Look::First => (&compared.base, &first.commit),
        Look::Second => (&compared.base, &second.commit),
        Look::Between => (&first.commit, &second.commit),
    };
    let mut arguments: Vec<OsString> = ["diff", "--no-renames"]
        .iter()
        .chain(&PATCH_OPTIONS)
        .map(OsString::from)
        .collect();
    arguments.extend([from.into(), to.into(), "--".into(), file.path.pathspec()]);
    match git.read(arguments, MAX_DIFF_BYTES) {
        Ok(captured) => {
            let shown = diff::parse(&captured.stdout, captured.truncated);
            if shown.lines.is_empty() {
                Diff::note("Both have it the same.")
            } else {
                shown
            }
        }
        Err(error) => Diff::note(error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counted_files_are_read_with_binary_ones_and_a_cut_record_left_out() {
        let (found, cut) =
            counts(b"3\t1\tsrc/a b.rs\0-\t-\tlogo.png\x000\t2\tta\tb\0", false);
        let read: Vec<_> = found
            .iter()
            .map(|(path, one)| (path.0.as_slice(), one.added, one.removed, one.binary))
            .collect();
        assert_eq!(
            read,
            [
                (b"src/a b.rs".as_slice(), 3, 1, false),
                (b"logo.png".as_slice(), 0, 0, true),
                // A name with a tab keeps it.
                (b"ta\tb".as_slice(), 0, 2, false),
            ]
        );
        assert!(!cut);
        let (found, cut) = counts(b"1\t1\ta\x002\t2\thalf", true);
        assert_eq!(found.len(), 1);
        assert!(cut);
    }
}
