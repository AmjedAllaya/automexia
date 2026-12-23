//! What the screen does to a repository, and the record of how to take it back.
//!
//! Everything that changes files or the index saves the earlier state first: a
//! file's content goes into the repository's object store, which is local and
//! never pushed, and the journal notes where. Git prunes such unreferenced
//! content after its usual grace period of two weeks.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use crate::git::{Git, GitError, MAX_ANSWER_BYTES};
use crate::status::{Change, Entry, RepoPath, Status};
use crate::undo::{FileState, IndexEntry, Journal, PathIndex, Record};

/// A file larger than this is not copied before it is discarded, so the screen
/// refuses to discard it.
pub const MAX_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;
/// Most paths and path bytes given to one Git process.
const CHUNK_PATHS: usize = 200;
const CHUNK_BYTES: usize = 8 * 1024;

/// A sentence for the person at the screen about why nothing, or not
/// everything, happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure(pub String);

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for Failure {}

impl From<GitError> for Failure {
    fn from(error: GitError) -> Self {
        Self(error.to_string())
    }
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self(error.to_string())
    }
}

fn chunks(paths: &[RepoPath]) -> Vec<&[RepoPath]> {
    let mut chunks = Vec::new();
    let mut start = 0;
    let mut bytes = 0;
    for (index, path) in paths.iter().enumerate() {
        if index > start
            && (index - start >= CHUNK_PATHS || bytes + path.0.len() > CHUNK_BYTES)
        {
            chunks.extend(paths.get(start..index));
            start = index;
            bytes = 0;
        }
        bytes += path.0.len();
    }
    if start < paths.len() {
        chunks.extend(paths.get(start..));
    }
    chunks
}

fn with_paths(start: &[&str], paths: &[RepoPath]) -> Vec<OsString> {
    let mut arguments: Vec<OsString> = start.iter().map(OsString::from).collect();
    arguments.push("--".into());
    arguments.extend(paths.iter().map(RepoPath::pathspec));
    arguments
}

/// What is staged for each of `paths`. A path without an entry is not in the
/// index; a conflicted path has no single entry and is left out.
pub fn index_entries(
    git: &Git,
    paths: &[RepoPath],
) -> Result<BTreeMap<RepoPath, IndexEntry>, Failure> {
    let mut found = BTreeMap::new();
    for chunk in chunks(paths) {
        let listed = git.read(
            with_paths(&["ls-files", "--stage", "--full-name", "-z"], chunk),
            crate::status::MAX_STATUS_BYTES,
        )?;
        for record in listed.stdout.split(|byte| *byte == 0) {
            let Some(tab) = record.iter().position(|byte| *byte == b'\t') else {
                continue;
            };
            let (details, path) = record.split_at(tab);
            let details = String::from_utf8_lossy(details);
            let mut words = details.split(' ');
            let (Some(mode), Some(blob), Some("0")) =
                (words.next(), words.next(), words.next())
            else {
                continue;
            };
            found.insert(
                RepoPath(path.get(1..).unwrap_or_default().to_vec()),
                IndexEntry {
                    mode: mode.to_owned(),
                    blob: blob.to_owned(),
                },
            );
        }
    }
    Ok(found)
}

/// Make the index say exactly `wanted` for each path.
pub fn set_index(
    git: &Git,
    wanted: &[(RepoPath, Option<IndexEntry>)],
) -> Result<(), Failure> {
    let mut removed = Vec::new();
    let mut added = Vec::new();
    for (path, entry) in wanted {
        match entry {
            None => {
                removed.extend_from_slice(&path.0);
                removed.push(0);
            }
            Some(entry) => {
                added.extend_from_slice(entry.mode.as_bytes());
                added.push(b' ');
                added.extend_from_slice(entry.blob.as_bytes());
                added.push(b'\t');
                added.extend_from_slice(&path.0);
                added.push(0);
            }
        }
    }
    if !removed.is_empty() {
        git.change(
            ["update-index", "--force-remove", "-z", "--stdin"],
            &removed,
        )?;
    }
    if !added.is_empty() {
        git.change(["update-index", "-z", "--index-info"], &added)?;
    }
    Ok(())
}

fn paths_of(entries: &[&Entry]) -> Vec<RepoPath> {
    let mut paths = Vec::new();
    for entry in entries {
        paths.push(entry.path.clone());
        if let Some(original) = &entry.original {
            paths.push(original.clone());
        }
    }
    paths
}

/// The paths whose index entries differ between the two readings.
pub(crate) fn index_changes(
    paths: &[RepoPath],
    before: &BTreeMap<RepoPath, IndexEntry>,
    after: &BTreeMap<RepoPath, IndexEntry>,
) -> Vec<PathIndex> {
    paths
        .iter()
        .filter_map(|path| {
            let before = before.get(path).cloned();
            let after = after.get(path).cloned();
            (before != after).then(|| PathIndex {
                path: path.clone(),
                before,
                after,
            })
        })
        .collect()
}

/// Run `change` on the index and journal what it did to `paths`.
pub(crate) fn journalled(
    git: &Git,
    journal: &mut Journal,
    what: String,
    paths: &[RepoPath],
    change: impl FnOnce() -> Result<(), Failure>,
) -> Result<(), Failure> {
    let before = index_entries(git, paths)?;
    change()?;
    let after = index_entries(git, paths)?;
    let changed = index_changes(paths, &before, &after);
    if !changed.is_empty() {
        journal.push(Record::Index {
            paths: changed,
            what,
        })?;
    }
    Ok(())
}

fn describe(verb: &str, entries: &[&Entry]) -> String {
    match entries {
        [entry] => format!("{verb} {}", entry.path.shown()),
        _ => format!("{verb} {} files", entries.len()),
    }
}

/// Stage the files on disk, including deletions.
pub fn stage(
    git: &Git,
    journal: &mut Journal,
    entries: &[&Entry],
) -> Result<String, Failure> {
    // An earlier name that is gone from disk and index matches nothing.
    let added: Vec<RepoPath> = entries.iter().map(|entry| entry.path.clone()).collect();
    let what = describe("staged", entries);
    journalled(git, journal, what.clone(), &paths_of(entries), || {
        for chunk in chunks(&added) {
            git.change(with_paths(&["add", "--all"], chunk), &[])?;
        }
        Ok(())
    })?;
    Ok(capitalised(&what))
}

/// Take files out of what will be committed, keeping the files as they are.
pub fn unstage(
    git: &Git,
    journal: &mut Journal,
    entries: &[&Entry],
    unborn: bool,
) -> Result<String, Failure> {
    let paths = paths_of(entries);
    let what = describe("unstaged", entries);
    journalled(git, journal, what.clone(), &paths, || {
        for chunk in chunks(&paths) {
            // Before the first commit there is no `HEAD` to reset to.
            let start: &[&str] = if unborn {
                &["rm", "--cached", "--force", "--quiet", "-r"]
            } else {
                &["reset", "--quiet", "HEAD"]
            };
            git.change(with_paths(start, chunk), &[])?;
        }
        Ok(())
    })?;
    Ok(capitalised(&what))
}

pub(crate) fn capitalised(text: &str) -> String {
    let mut characters = text.chars();
    match characters.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), characters.as_str()),
        None => String::new(),
    }
}

/// Whether the file still holds conflict markers.
pub fn has_conflict_markers(git: &Git, path: &RepoPath) -> bool {
    let full = git.root().join(path.to_path());
    let small = full
        .metadata()
        .is_ok_and(|data| data.is_file() && data.len() <= MAX_SNAPSHOT_BYTES);
    small
        && fs::read(full).is_ok_and(|content| {
            content.split(|byte| *byte == b'\n').any(|line| {
                line.starts_with(b"<<<<<<< ") || line.starts_with(b">>>>>>> ")
            })
        })
}

/// Tell Git a conflicted file is solved.
pub fn resolve(git: &Git, path: &RepoPath) -> Result<String, Failure> {
    git.change(
        with_paths(&["add", "--all"], std::slice::from_ref(path)),
        &[],
    )?;
    Ok(format!("Marked {} as solved.", path.shown()))
}

/// The full path of `path`, refused when it could reach outside the working
/// files or into the repository's private folder.
pub fn inside(git: &Git, path: &RepoPath) -> Result<PathBuf, Failure> {
    let relative = path.to_path();
    let refused = || Failure(format!("{} is outside the working files.", path.shown()));
    let mut components = relative.components().peekable();
    if components.peek().is_none() {
        return Err(refused());
    }
    if !components.all(|component| {
        matches!(component, Component::Normal(name) if !name.eq_ignore_ascii_case(".git"))
    }) {
        return Err(refused());
    }
    let full = git.root().join(&relative);
    let root = fs::canonicalize(git.root())?;
    // A folder on the way may have become a link that leads elsewhere.
    let existing = full
        .ancestors()
        .skip(1)
        .find(|ancestor| ancestor.symlink_metadata().is_ok())
        .ok_or_else(refused)?;
    if !fs::canonicalize(existing)?.starts_with(&root) {
        return Err(refused());
    }
    Ok(full)
}

pub(crate) fn store(git: &Git, content: &[u8]) -> Result<String, Failure> {
    let stored = git.change(["hash-object", "-w", "--stdin", "--no-filters"], content)?;
    let name = String::from_utf8_lossy(&stored).trim().to_owned();
    if name.is_empty() {
        return Err(Failure("Git did not save a copy.".to_owned()));
    }
    Ok(name)
}

fn link_bytes(target: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        target.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        target.to_string_lossy().replace('\\', "/").into_bytes()
    }
}

/// The file at `path` as it is now, with its content saved.
pub fn file_state(git: &Git, path: &RepoPath) -> Result<FileState, Failure> {
    let full = inside(git, path)?;
    let data = match full.symlink_metadata() {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(FileState::Absent)
        }
        Err(error) => return Err(error.into()),
    };
    if data.file_type().is_symlink() {
        let target = link_bytes(&fs::read_link(&full)?);
        return Ok(FileState::Link {
            blob: store(git, &target)?,
        });
    }
    if !data.is_file() {
        return Err(Failure(format!("{} is not a file.", path.shown())));
    }
    if data.len() > MAX_SNAPSHOT_BYTES {
        return Err(Failure(format!(
            "{} is too large to keep a copy of, so it is left as it is.",
            path.shown()
        )));
    }
    #[cfg(unix)]
    let executable = {
        use std::os::unix::fs::PermissionsExt;
        data.permissions().mode() & 0o111 != 0
    };
    #[cfg(not(unix))]
    let executable = false;
    Ok(FileState::File {
        blob: store(git, &fs::read(&full)?)?,
        executable,
    })
}

fn stored(git: &Git, blob: &str) -> Result<Vec<u8>, Failure> {
    let captured = git.read(
        ["cat-file", "blob", blob],
        usize::try_from(MAX_SNAPSHOT_BYTES).unwrap_or(usize::MAX),
    )?;
    if captured.truncated {
        return Err(Failure(
            "The saved copy is too large to restore.".to_owned(),
        ));
    }
    Ok(captured.stdout)
}

/// Make the file at `path` what `state` says.
pub fn restore_state(
    git: &Git,
    path: &RepoPath,
    state: &FileState,
) -> Result<(), Failure> {
    let full = inside(git, path)?;
    let content = match state {
        FileState::Absent => None,
        FileState::File { blob, .. } | FileState::Link { blob } => {
            Some(stored(git, blob)?)
        }
    };
    let occupied = full.symlink_metadata().ok();
    if occupied.as_ref().is_some_and(fs::Metadata::is_dir) {
        return Err(Failure(format!("{} is now a folder.", path.shown())));
    }
    let Some(content) = content else {
        if occupied.is_some() {
            fs::remove_file(&full)?;
        }
        return Ok(());
    };
    if let Some(folder) = full.parent() {
        fs::create_dir_all(folder)?;
    }
    #[cfg(unix)]
    if matches!(state, FileState::Link { .. }) {
        if occupied.is_some() {
            fs::remove_file(&full)?;
        }
        std::os::unix::fs::symlink(crate::git::os_from_bytes(&content), &full)?;
        return Ok(());
    }
    // Written beside the file and renamed, so it is never half restored.
    let mut name = full.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".automexia-restore-{}", std::process::id()));
    let temporary = full.with_file_name(name);
    let written = fs::write(&temporary, &content).and_then(|()| {
        #[cfg(unix)]
        if let FileState::File { executable, .. } = state {
            use std::os::unix::fs::PermissionsExt;
            let mode = if let Some(data) = &occupied {
                data.permissions().mode() & 0o777
            } else {
                0o644
            };
            let mode = if *executable {
                mode | (mode & 0o444) >> 2
            } else {
                mode & !0o111
            };
            fs::set_permissions(&temporary, fs::Permissions::from_mode(mode))?;
        }
        fs::rename(&temporary, &full)
    });
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    Ok(written?)
}

/// Why `entry` cannot be discarded, if it cannot.
pub fn discard_refusal(entry: &Entry) -> Option<&'static str> {
    if entry.conflicted {
        Some("Solve the conflict first; a conflicted file is not discarded.")
    } else if entry.submodule {
        Some("A submodule is not discarded: u puts it back.")
    } else if entry.untracked && entry.path.0.ends_with(b"/") {
        Some("A folder with its own repository is not deleted from here.")
    } else if !entry.untracked && entry.worktree == Some(Change::Added) {
        Some("This file was only marked to be added; unstage it instead.")
    } else if entry.worktree.is_none() {
        Some("Unstage it first with space, then discard.")
    } else {
        None
    }
}

/// Throw away a file's unstaged change, after saving a copy.
pub fn discard(
    git: &Git,
    journal: &mut Journal,
    entry: &Entry,
) -> Result<String, Failure> {
    if let Some(reason) = discard_refusal(entry) {
        return Err(Failure(reason.to_owned()));
    }
    let path = &entry.path;
    let before = file_state(git, path)?;
    if entry.untracked {
        restore_state(git, path, &FileState::Absent)?;
    } else {
        git.change(
            with_paths(&["checkout", "--quiet"], std::slice::from_ref(path)),
            &[],
        )?;
    }
    let after = file_state(git, path)?;
    journal.push(Record::Discard {
        path: path.clone(),
        before,
        after,
    })?;
    Ok(format!(
        "Discarded {}. Press z to bring it back.",
        path.shown()
    ))
}

/// The commit that is checked out.
pub fn head(git: &Git) -> Result<Option<String>, Failure> {
    Ok(git.answer(["rev-parse", "--verify", "--quiet", "HEAD"])?)
}

/// Whether `commit` is already on a remote, so that rewriting it would need a
/// forced push.
pub fn is_published(git: &Git, commit: &str) -> Result<bool, Failure> {
    let branches = git.read(
        ["branch", "--remotes", "--contains", commit],
        MAX_ANSWER_BYTES,
    )?;
    Ok(!branches.stdout.is_empty())
}

/// The message as Git should record it: a title, a blank line, then the rest.
pub fn commit_message(written: &str) -> String {
    let mut lines: Vec<&str> = written.trim_end().lines().map(str::trim_end).collect();
    while lines.first().is_some_and(|line| line.is_empty()) {
        lines.remove(0);
    }
    if lines.get(1).is_some_and(|line| !line.is_empty()) {
        lines.insert(1, "");
    }
    let mut message = lines.join("\n");
    message.push('\n');
    message
}

/// Where the screen keeps its own files, inside the repository's private
/// folder.
pub fn private_folder(git: &Git) -> PathBuf {
    git.git_dir().join("automexia")
}

/// Give up on a merge, rebase, cherry-pick, revert or bisect that stopped.
pub fn abort(git: &Git, operation: &str) -> Result<String, Failure> {
    let arguments: [&str; 2] = if operation == "bisect" {
        ["bisect", "reset"]
    } else {
        [operation, "--abort"]
    };
    git.change(arguments, &[])?;
    Ok(format!("The {operation} is given up."))
}

/// Delete a file the screen keeps; one that is not there is already gone.
pub fn remove_if_there(file: &Path) -> Result<(), Failure> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Delete the message of the last commit made here.
pub fn forget_message(git: &Git) -> Result<(), Failure> {
    remove_if_there(&private_folder(git).join("commit-message"))
}

/// What is needed to record a commit after it ran.
pub struct PendingCommit {
    previous: Option<String>,
    amend: bool,
    summary: String,
    concluding: bool,
}

/// The commit to run with the terminal, so hooks and signing can use it.
pub fn prepare_commit(
    git: &Git,
    written: &str,
    amend: bool,
) -> Result<(Command, PendingCommit), Failure> {
    let message = commit_message(written);
    if message.trim().is_empty() {
        return Err(Failure("Write a message first.".to_owned()));
    }
    let previous = head(git)?;
    if amend {
        let Some(commit) = &previous else {
            return Err(Failure("There is no commit to change yet.".to_owned()));
        };
        if is_published(git, commit)? {
            return Err(Failure(
                "The last commit is already pushed. Make a new commit instead."
                    .to_owned(),
            ));
        }
    }
    let folder = private_folder(git);
    fs::create_dir_all(&folder)?;
    let file = folder.join("commit-message");
    fs::write(&file, &message)?;
    let mut command = git.command(["commit"]);
    if amend {
        command.arg("--amend");
    }
    command.arg("--file").arg(file);
    let pending = PendingCommit {
        previous,
        amend,
        summary: message.lines().next().unwrap_or_default().to_owned(),
        concluding: crate::checks::unfinished_operation(git.git_dir()).is_some(),
    };
    Ok((command, pending))
}

/// A commit that takes back `commit` of this branch. For a merge, what it
/// brought in from the other side.
pub fn prepare_revert(
    git: &Git,
    commit: &str,
    title: &str,
    merge: bool,
) -> Result<(Command, PendingCommit), Failure> {
    if crate::checks::unfinished_operation(git.git_dir()).is_some() {
        return Err(Failure(
            "Finish the merge or rebase first, then revert.".to_owned(),
        ));
    }
    if git
        .read(["merge-base", "--is-ancestor", commit, "HEAD"], 1)
        .is_err()
    {
        return Err(Failure("That commit is not on this branch.".to_owned()));
    }
    let mut command = git.command(["revert", "--no-edit"]);
    if merge {
        command.args(["--mainline", "1"]);
    }
    command.arg(commit);
    let pending = PendingCommit {
        previous: head(git)?,
        amend: false,
        summary: format!("Revert \"{title}\""),
        concluding: false,
    };
    Ok((command, pending))
}

/// Record a commit that succeeded.
pub fn record_commit(
    git: &Git,
    journal: &mut Journal,
    pending: PendingCommit,
) -> Result<String, Failure> {
    let PendingCommit {
        previous,
        amend,
        summary,
        concluding,
    } = pending;
    let Some(created) = head(git)? else {
        return Err(Failure("Git made no commit.".to_owned()));
    };
    let short = created.get(..7).unwrap_or(&created).to_owned();
    let verb = if amend { "Changed" } else { "Committed" };
    // A commit that finishes a merge or rebase cannot be taken back by moving
    // the branch alone, so it is not offered.
    if !concluding {
        journal.push(Record::Commit {
            previous,
            created,
            amend,
            summary: summary.clone(),
        })?;
    }
    Ok(format!(
        "{verb} {short} {}. Press P to push.",
        crate::text::printable(summary.as_bytes())
    ))
}

/// The remote a branch without an upstream is pushed to.
pub(crate) fn push_remote(git: &Git, branch: &str) -> Result<String, Failure> {
    let listed = git.read(["remote"], MAX_ANSWER_BYTES)?;
    let listed = String::from_utf8_lossy(&listed.stdout);
    let remotes: Vec<&str> = listed.lines().filter(|line| !line.is_empty()).collect();
    for key in [
        format!("branch.{branch}.pushRemote"),
        "remote.pushDefault".to_owned(),
    ] {
        if let Some(name) = git.answer(["config", "--get", &key])? {
            return Ok(name);
        }
    }
    match remotes.as_slice() {
        [] => Err(Failure(
            "There is no remote yet. Add one with: git remote add origin <address>"
                .to_owned(),
        )),
        [only] => Ok((*only).to_owned()),
        many if many.contains(&"origin") => Ok("origin".to_owned()),
        _ => Err(Failure(
            "Several remotes exist. Push once with git push -u <remote> <branch>."
                .to_owned(),
        )),
    }
}

/// The push for the current branch. A branch without an upstream gets one.
pub fn push_command(git: &Git, status: &Status) -> Result<Command, Failure> {
    let Some(branch) = &status.branch else {
        return Err(Failure(
            "You are not on a branch, so there is nothing to push.".to_owned(),
        ));
    };
    if status.commit.is_none() {
        return Err(Failure("Commit something first.".to_owned()));
    }
    if status.upstream.is_some() {
        return Ok(git.command(["push"]));
    }
    // The exact name, because the shown one has control characters replaced.
    let exact = git
        .answer(["symbolic-ref", "--short", "HEAD"])?
        .unwrap_or_else(|| branch.clone());
    let remote = push_remote(git, &exact)?;
    Ok(git.command(["push", "--set-upstream", &remote, &exact]))
}

/// A pull that only moves the branch forward, so it never leaves a merge half
/// done.
pub fn pull_command(git: &Git, status: &Status) -> Result<Command, Failure> {
    if status.upstream.is_none() {
        return Err(Failure(
            "This branch has no remote branch yet. Push it first with P.".to_owned(),
        ));
    }
    Ok(git.command(["pull", "--no-rebase", "--ff-only"]))
}

/// Record a pull that moved the branch.
pub fn record_pull(
    git: &Git,
    journal: &mut Journal,
    previous: Option<String>,
) -> Result<String, Failure> {
    match (previous, head(git)?) {
        (Some(previous), Some(now)) if previous != now => {
            journal.push(Record::Pull { previous, now })?;
            Ok("Pulled the new commits.".to_owned())
        }
        _ => Ok("Already up to date.".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_body_is_separated_from_its_title() {
        assert_eq!(commit_message("Title"), "Title\n");
        assert_eq!(commit_message("\nTitle  \nbody\n\n"), "Title\n\nbody\n");
        assert_eq!(commit_message("Title\n\nbody"), "Title\n\nbody\n");
    }

    #[test]
    fn long_lists_of_paths_are_split_and_complete() {
        let paths: Vec<RepoPath> = (0..1_000)
            .map(|index| RepoPath::new(&format!("folder/{index:0>60}")))
            .collect();
        let split = chunks(&paths);
        assert!(split.len() > 1);
        assert!(split.iter().all(|chunk| chunk.len() <= CHUNK_PATHS
            && chunk.iter().map(|path| path.0.len()).sum::<usize>() <= CHUNK_BYTES + 70));
        assert_eq!(split.concat(), paths);
        assert!(chunks(&[]).is_empty());
    }
}
