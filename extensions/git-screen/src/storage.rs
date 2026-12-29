//! Keeping a file out of Git, or keeping its content in Git LFS.
//!
//! Both edit one list at the top of the working files and take the file's old
//! entry out of the index, so one record takes the whole step back.

use std::ffi::OsString;

use crate::actions::{self, Failure};
use crate::git::{Git, MAX_ANSWER_BYTES};
use crate::status::{Change, Entry, RepoPath};
use crate::undo::{FileState, Journal, Record};

const IGNORE_LIST: &str = ".gitignore";
const ATTRIBUTE_LIST: &str = ".gitattributes";
const POINTER_START: &[u8] = b"version https://git-lfs.github.com/spec/";

/// Why `entry` cannot be left out of Git, if it cannot.
pub fn ignore_refusal(entry: &Entry) -> Option<&'static str> {
    if entry.conflicted {
        Some("Solve the conflict first.")
    } else if entry.submodule {
        Some("A submodule is not ignored.")
    } else if !entry.untracked && entry.index != Some(Change::Added) {
        Some("Git already tracks this file, so ignoring it would change nothing.")
    } else {
        None
    }
}

/// Why `entry` cannot be given to Git LFS, if it cannot.
pub fn lfs_refusal(entry: &Entry) -> Option<&'static str> {
    let deleted =
        entry.worktree == Some(Change::Deleted) || entry.index == Some(Change::Deleted);
    if entry.conflicted {
        Some("Solve the conflict first.")
    } else if entry.submodule || entry.path.0.ends_with(b"/") {
        Some("Only a file can be kept in Git LFS.")
    } else if deleted {
        Some("This file is deleted.")
    } else {
        None
    }
}

/// The line of `.gitignore` that matches `path` and nothing else.
pub fn pattern(path: &RepoPath) -> Option<Vec<u8>> {
    if path.0.iter().any(|byte| matches!(byte, b'\n' | b'\r')) {
        return None;
    }
    let mut line = vec![b'/'];
    let end = path
        .0
        .iter()
        .rposition(|byte| *byte != b' ')
        .map_or(0, |at| at + 1);
    for (at, byte) in path.0.iter().enumerate() {
        // Wildcards, and spaces Git would drop from the end of a line.
        if matches!(byte, b'\\' | b'*' | b'?' | b'[') || at >= end {
            line.push(b'\\');
        }
        line.push(*byte);
    }
    Some(line)
}

/// `content` with `line` added, keeping the endings it already uses.
fn with_line(content: &[u8], line: &[u8]) -> Vec<u8> {
    let ending: &[u8] = if content.windows(2).any(|pair| pair == b"\r\n") {
        b"\r\n"
    } else {
        b"\n"
    };
    let mut all = content.to_vec();
    if !all.is_empty() && !all.ends_with(b"\n") {
        all.extend_from_slice(ending);
    }
    all.extend_from_slice(line);
    all.extend_from_slice(ending);
    all
}

/// Run `change`, which edits `list` and the index entries of `paths`, and
/// record it as one step. A change that fails is taken back.
fn listed_change(
    git: &Git,
    journal: &mut Journal,
    list: &str,
    paths: &[RepoPath],
    what: String,
    change: impl FnOnce() -> Result<(), Failure>,
) -> Result<(), Failure> {
    let list = RepoPath::new(list);
    let before = actions::file_state(git, &list)?;
    if matches!(before, FileState::Link { .. }) {
        return Err(Failure(format!(
            "{} is a link, so it is not edited from here.",
            list.shown()
        )));
    }
    let index_before = actions::index_entries(git, paths)?;
    let changed = change();
    let after = actions::file_state(git, &list)?;
    let index_after = actions::index_entries(git, paths)?;
    let index = actions::index_changes(paths, &index_before, &index_after);
    if let Err(failure) = changed {
        actions::restore_state(git, &list, &before)?;
        let wanted: Vec<_> = index
            .into_iter()
            .map(|one| (one.path, one.before))
            .collect();
        actions::set_index(git, &wanted)?;
        return Err(failure);
    }
    journal.push(Record::Listed {
        list,
        before,
        after,
        index,
        what,
    })
}

/// Take a new file out of the next commit and name it in `.gitignore`. The
/// file itself stays as it is.
pub fn ignore(
    git: &Git,
    journal: &mut Journal,
    entry: &Entry,
) -> Result<String, Failure> {
    if let Some(reason) = ignore_refusal(entry) {
        return Err(Failure(reason.to_owned()));
    }
    let path = entry.path.clone();
    let name = path.shown();
    let line = pattern(&path)
        .ok_or_else(|| Failure(format!("{name} cannot be written in .gitignore.")))?;
    let what = format!("ignored {name}");
    listed_change(
        git,
        journal,
        IGNORE_LIST,
        std::slice::from_ref(&path),
        what,
        || {
            if entry.index.is_some() {
                let mut arguments = out_of_index();
                arguments.push(path.pathspec());
                git.change(arguments, &[])?;
            }
            let list = actions::inside(git, &RepoPath::new(IGNORE_LIST))?;
            let content = match std::fs::read(&list) {
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
                read => read?,
            };
            std::fs::write(&list, with_line(&content, &line))?;
            // Another rule may bring the file back.
            let check = ["check-ignore", "--quiet", "--no-index", "--"];
            let mut arguments: Vec<OsString> = check.iter().map(OsString::from).collect();
            // Led by `./`, a name starting with `:` is still a name.
            let mut named = OsString::from("./");
            named.push(path.to_path());
            arguments.push(named);
            git.read(arguments, MAX_ANSWER_BYTES).map_err(|_| {
                Failure(format!("Another rule keeps {name} from being ignored."))
            })?;
            Ok(())
        },
    )?;
    Ok(format!(
        "{name} stays on disk, out of Git. Stage .gitignore to share that."
    ))
}

fn out_of_index() -> Vec<OsString> {
    ["rm", "--cached", "--force", "--quiet", "-r", "--"]
        .iter()
        .map(OsString::from)
        .collect()
}

/// Whether Git can run Git LFS here.
pub fn lfs_available(git: &Git) -> bool {
    git.read(["lfs", "version"], MAX_ANSWER_BYTES).is_ok()
}

/// Whether Git LFS already takes the files its list names.
pub fn lfs_configured(git: &Git) -> Result<bool, Failure> {
    Ok(git
        .answer(["config", "--get", "filter.lfs.clean"])?
        .is_some())
}

/// Name `entry` in `.gitattributes` for Git LFS and stage both, so the commit
/// holds a small pointer and the content is uploaded on push.
pub fn keep_in_lfs(
    git: &Git,
    journal: &mut Journal,
    entry: &Entry,
) -> Result<String, Failure> {
    if let Some(reason) = lfs_refusal(entry) {
        return Err(Failure(reason.to_owned()));
    }
    if !lfs_configured(git)? {
        git.change(["lfs", "install", "--local"], &[])?;
    }
    let path = entry.path.clone();
    let name = path.shown();
    let paths = [path.clone(), RepoPath::new(ATTRIBUTE_LIST)];
    let what = format!("kept {name} in Git LFS");
    listed_change(git, journal, ATTRIBUTE_LIST, &paths, what, || {
        let mut track: Vec<OsString> = ["lfs", "track", "--filename", "--"]
            .iter()
            .map(OsString::from)
            .collect();
        track.push(path.to_path().into_os_string());
        git.change(track, &[])?;
        // An entry already there is kept as it is unless it is added afresh.
        if entry.index.is_some() || !entry.untracked {
            let mut arguments = out_of_index();
            arguments.push(path.pathspec());
            git.change(arguments, &[])?;
        }
        let mut add: Vec<OsString> = vec!["add".into(), "--".into()];
        add.extend(paths.iter().map(RepoPath::pathspec));
        git.change(add, &[])?;
        let mut staged = OsString::from(":0:");
        staged.push(path.to_path());
        let content =
            git.read([OsString::from("cat-file"), "blob".into(), staged], 512)?;
        if !content.stdout.starts_with(POINTER_START) {
            return Err(Failure(format!("Git LFS did not take {name}.")));
        }
        Ok(())
    })?;
    Ok(format!(
        "{name} is staged for Git LFS. Its content is uploaded when you push."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ignore_line_matches_one_path_literally() {
        let line = |path: &str| pattern(&RepoPath::new(path));
        assert_eq!(line("a/b.bin"), Some(b"/a/b.bin".to_vec()));
        assert_eq!(line("#[1]*?.log"), Some(br"/#\[1]\*\?.log".to_vec()));
        assert_eq!(line("trail  "), Some(br"/trail\ \ ".to_vec()));
        assert_eq!(line("two\nlines"), None);
    }

    #[test]
    fn a_line_is_added_with_the_endings_in_use() {
        assert_eq!(with_line(b"", b"/x"), b"/x\n");
        assert_eq!(with_line(b"a", b"/x"), b"a\n/x\n");
        assert_eq!(with_line(b"a\r\n", b"/x"), b"a\r\n/x\r\n");
    }
}
