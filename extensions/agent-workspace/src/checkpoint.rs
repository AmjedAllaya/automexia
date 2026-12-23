//! Checkpoints: a copy of a project's files, saved before each prompt.
//!
//! A checkpoint is an ordinary Git commit that no branch points to, kept under
//! [`REF_PREFIX`], apart for each worktree. Saving one works on a copy of the
//! index, so it never changes HEAD, the index or a file. It holds every tracked
//! file and every new file Git does not ignore, except files that look like
//! secrets and very large ones.
//!
//! Restoring is deliberate and reversible: it first saves what is there now,
//! then puts back the files that differ. It never overwrites a file it has no
//! copy of.

mod place;

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::Deserializer;
use sha2::{Digest, Sha256};

pub use place::Place;

use crate::agent::AgentKind;
use crate::worktree::{Git, GitFailure, GitOutput, SystemGit};

/// Where checkpoints are kept: `main/` for a repository's first folder and
/// `linked/<name>/` for each of its other worktrees. They are not under
/// `refs/worktree/`, because `git gc` run in one worktree can delete what
/// another one keeps there.
pub const REF_PREFIX: &str = "refs/automexia/checkpoints/";
/// How long the checkpoints of a removed worktree stay.
const KEEP_REMOVED: Duration = Duration::from_secs(14 * 24 * 60 * 60);
/// How many checkpoints a worktree keeps.
pub const KEEP: usize = 50;
/// The longest prompt line kept as a checkpoint's title, in characters.
const MAX_TITLE_CHARS: usize = 80;
const MAX_NEW_FILES: usize = 5000;
const MAX_NEW_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_NEW_TOTAL_BYTES: u64 = 100 * 1024 * 1024;
/// A listing this long may have been cut off by the Git runner.
const LONGEST_LISTING: usize = 1000 * 1024;
/// How much of a command line one batch of paths may use. Windows allows
/// about 32 thousand characters.
const BATCH_BYTES: usize = 16 * 1024;
const BATCH_PATHS: usize = 500;
/// A scratch folder this old was left behind by a process that was stopped.
const STALE_SCRATCH: Duration = Duration::from_secs(60 * 60);
const SCRATCH_PREFIX: &str = "checkpoint-";
const AUTHOR: &str = "Automexia checkpoint";
const AUTHOR_EMAIL: &str = "checkpoint@automexia.invalid";
/// Git settings every command here runs with: no hooks, no file monitor, and
/// no refusal to add a file for its line endings.
const CONFIGURATION: [&str; 3] = [
    "core.fsmonitor=false",
    "core.safecrlf=false",
    "advice.addEmbeddedRepo=false",
];

#[derive(Debug)]
pub enum CheckpointError {
    NotARepository,
    /// Git could not be run or did not finish.
    GitUnavailable(GitFailure),
    /// Git ran and reported a failure.
    Git(String),
    Io(String),
    NoSuchCheckpoint(usize),
    /// What is there now could not be saved completely, so nothing may be
    /// overwritten.
    Incomplete,
    TooManyChanges,
}

impl std::fmt::Display for CheckpointError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotARepository => f.write_str("this folder is not in a Git repository"),
            Self::GitUnavailable(GitFailure::NotInstalled) => {
                f.write_str("Git is not installed or not on the search path")
            }
            Self::GitUnavailable(GitFailure::Timeout) => {
                f.write_str("Git did not finish in time")
            }
            Self::GitUnavailable(GitFailure::Io(error)) => {
                write!(f, "Git could not be run: {error}")
            }
            Self::Git(error) => write!(f, "Git reported: {error}"),
            Self::Io(error) => f.write_str(error),
            Self::NoSuchCheckpoint(number) => write!(
                f,
                "there is no checkpoint {number}; `automexia agent checkpoint list` \
                 shows the ones there are"
            ),
            Self::Incomplete => f.write_str(
                "Git could not save all of the current files, so nothing was changed",
            ),
            Self::TooManyChanges => f.write_str(
                "too many files differ to restore them here; use \
                 `git restore --source=<commit> --worktree -- .`",
            ),
        }
    }
}

impl std::error::Error for CheckpointError {}

impl From<io::Error> for CheckpointError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

/// A saved checkpoint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Checkpoint {
    /// 1 is the newest.
    pub number: usize,
    pub commit: String,
    tree: String,
    reference: String,
    /// When it was saved, in this machine's time.
    pub saved: String,
    /// The agent and the first line of its prompt.
    pub title: String,
}

/// What saving did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Saved {
    /// False when the files were the same as at the last checkpoint.
    pub written: bool,
    /// New files that were not copied: secrets, very large ones, or all of
    /// them when there are too many.
    pub left_out: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChangeKind {
    /// Changed since the checkpoint.
    Changed,
    /// Created since the checkpoint.
    Added,
    /// Deleted since the checkpoint.
    Deleted,
}

/// A file that differs from a checkpoint.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Change {
    pub path: String,
    pub kind: ChangeKind,
}

/// What restoring a checkpoint would do, or did.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Restore {
    pub checkpoint: Checkpoint,
    /// Files put back or deleted.
    pub changes: Vec<Change>,
    /// Files that differ and are left as they are, because no copy of what is
    /// there now could be made, or Git was told not to look at them.
    pub left_alone: Vec<String>,
}

/// The copy of the index one save works on, removed when dropped.
struct Scratch {
    host: PathBuf,
    /// The index as Git is to be told about it.
    index: String,
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.host);
    }
}

/// The working files written to the object database.
struct Snapshot {
    tree: String,
    scratch: Scratch,
    /// Every tracked file could be added.
    complete: bool,
    left_out: usize,
}

/// One worktree and the way to run Git on it.
#[derive(Debug)]
pub struct Repository {
    place: Place,
    git: SystemGit,
    top: PathBuf,
    git_dir: String,
    /// The folder under [`REF_PREFIX`] for this worktree, ending in `/`.
    refs: String,
    deadline: Instant,
}

impl Repository {
    /// The worktree that holds `place`. Everything done with the result must
    /// finish within `budget`.
    pub fn open(
        git: SystemGit,
        place: Place,
        budget: Duration,
    ) -> Result<Self, CheckpointError> {
        let mut repository = Self {
            top: place.directory().to_owned(),
            git_dir: String::new(),
            refs: String::new(),
            place,
            git,
            deadline: Instant::now() + budget,
        };
        let found = repository
            .output(&[], &["rev-parse", "--show-toplevel", "--absolute-git-dir"])?;
        let mut lines = found.stdout.lines();
        let (Some(top), Some(git_dir), true) =
            (lines.next(), lines.next(), found.success)
        else {
            return Err(CheckpointError::NotARepository);
        };
        repository.top = PathBuf::from(top);
        repository.git_dir = git_dir.to_owned();
        // Only the folder of a linked worktree names the common one.
        let linked =
            fs::metadata(repository.place.host_path(&format!("{git_dir}/commondir")))
                .is_ok();
        repository.refs = match git_dir.rsplit('/').next() {
            Some(name) if linked => format!("{REF_PREFIX}linked/{}/", ref_name(name)),
            _ => format!("{REF_PREFIX}main/"),
        };
        Ok(repository)
    }

    /// Run Git in the worktree, whatever it answers.
    fn output(
        &self,
        environment: &[(&str, &str)],
        args: &[&str],
    ) -> Result<GitOutput, CheckpointError> {
        let left = self.deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(CheckpointError::GitUnavailable(GitFailure::Timeout));
        }
        let hooks = format!("core.hooksPath={}/automexia/no-hooks", self.git_dir);
        let mut full = Vec::new();
        for setting in CONFIGURATION {
            full.extend(["-c", setting]);
        }
        if !self.git_dir.is_empty() {
            full.extend(["-c", &hooks]);
        }
        full.extend_from_slice(args);
        self.place
            .git(&self.git, environment)
            .with_timeout(left)
            .run(&self.top, &full)
            .map_err(CheckpointError::GitUnavailable)
    }

    /// Run Git and return what it printed, or its complaint.
    fn text(
        &self,
        environment: &[(&str, &str)],
        args: &[&str],
    ) -> Result<String, CheckpointError> {
        let output = self.output(environment, args)?;
        if output.success {
            Ok(output.stdout)
        } else {
            Err(CheckpointError::Git(crate::board::sanitize(
                output.stderr.trim(),
                300,
            )))
        }
    }

    fn file(&self, path: &str) -> PathBuf {
        let top = self.top.to_string_lossy();
        self.place
            .host_path(&format!("{}/{path}", top.trim_end_matches('/')))
    }

    fn scratch(&self) -> Result<Scratch, CheckpointError> {
        let ours = self.place.host_path(&format!("{}/automexia", self.git_dir));
        fs::create_dir_all(&ours)?;
        remove_stale_scratch(&ours);
        let name = format!("{SCRATCH_PREFIX}{}-{}", std::process::id(), now_nanos());
        let host = ours.join(&name);
        fs::create_dir(&host)?;
        let scratch = Scratch {
            host,
            index: format!("{}/automexia/{name}/index", self.git_dir),
        };
        let index = self.place.host_path(&format!("{}/index", self.git_dir));
        copy_keeping_time(&index, &scratch.host.join("index"))?;
        Ok(scratch)
    }

    /// Write the working files as a tree, without touching the real index.
    fn snapshot(&self) -> Result<Snapshot, CheckpointError> {
        let scratch = self.scratch()?;
        let index = [("GIT_INDEX_FILE", scratch.index.as_str())];
        let tracked = self.output(&index, &["add", "-u", "--ignore-errors"])?;
        let mut complete = tracked.success;
        let listing = self.text(
            &index,
            &["ls-files", "-z", "--others", "--exclude-standard"],
        )?;
        let (new, left_out) = self.new_files(&listing);
        for batch in batches(&new) {
            let mut args = vec!["--literal-pathspecs", "add", "--ignore-errors", "--"];
            args.extend(batch);
            complete &= self.output(&index, &args)?.success;
        }
        let tree = self.text(&index, &["write-tree"])?.trim().to_owned();
        Ok(Snapshot {
            tree,
            scratch,
            complete,
            left_out,
        })
    }

    /// The new files worth copying, and how many are left out.
    fn new_files<'a>(&self, listing: &'a str) -> (Vec<&'a str>, usize) {
        let all: Vec<&str> = listing.split('\0').filter(|p| !p.is_empty()).collect();
        let cut_off = !listing.is_empty()
            && (!listing.ends_with('\0') || listing.len() >= LONGEST_LISTING);
        if cut_off || all.len() > MAX_NEW_FILES {
            return (Vec::new(), all.len());
        }
        let mut total = 0_u64;
        let mut kept = Vec::new();
        let mut left_out = 0;
        for path in all {
            // A nested repository is listed as a folder, and a name that is
            // not Unicode cannot be handed back to Git.
            let usable = !path.ends_with('/')
                && !path.contains(char::REPLACEMENT_CHARACTER)
                && !looks_secret(path);
            let size = usable
                .then(|| fs::symlink_metadata(self.file(path)).ok())
                .flatten()
                .map(|found| found.len());
            match size {
                Some(size)
                    if size <= MAX_NEW_FILE_BYTES
                        && total + size <= MAX_NEW_TOTAL_BYTES =>
                {
                    total += size;
                    kept.push(path);
                }
                _ => left_out += 1,
            }
        }
        (kept, left_out)
    }

    /// Save the working files as a checkpoint called `title`, unless they are
    /// as the last one has them.
    pub fn save(&self, title: &str) -> Result<Saved, CheckpointError> {
        let snapshot = self.snapshot()?;
        let written = self.record(&snapshot.tree, title)?;
        Ok(Saved {
            written,
            left_out: snapshot.left_out,
        })
    }

    fn record(&self, tree: &str, title: &str) -> Result<bool, CheckpointError> {
        if self
            .list()?
            .first()
            .is_some_and(|latest| latest.tree == tree)
        {
            return Ok(false);
        }
        let head = self.output(&[], &["rev-parse", "--verify", "--quiet", "HEAD"])?;
        let mut args = vec!["commit-tree", tree, "-m", title];
        if head.success {
            args.extend(["-p", head.stdout.trim()]);
        }
        let identity = [
            ("GIT_AUTHOR_NAME", AUTHOR),
            ("GIT_AUTHOR_EMAIL", AUTHOR_EMAIL),
            ("GIT_COMMITTER_NAME", AUTHOR),
            ("GIT_COMMITTER_EMAIL", AUTHOR_EMAIL),
        ];
        let commit = self.text(&identity, &args)?;
        // Zero padding keeps the names in the order they were made.
        let name = format!(
            "{}{:020}-{}",
            self.refs,
            now_nanos() / 1_000,
            std::process::id()
        );
        self.text(&[], &["update-ref", &name, commit.trim()])?;
        for old in self.list()?.into_iter().skip(KEEP) {
            self.text(&[], &["update-ref", "-d", &old.reference])?;
        }
        self.forget_removed_worktrees()?;
        Ok(true)
    }

    /// Delete the checkpoints of worktrees that are gone, once they are old.
    fn forget_removed_worktrees(&self) -> Result<(), CheckpointError> {
        let linked = format!("{REF_PREFIX}linked/");
        let listing =
            self.text(&[], &["for-each-ref", "--format=%(refname)", &linked])?;
        if listing.is_empty() {
            return Ok(());
        }
        // A linked worktree's folder is `<common>/worktrees/<name>`.
        let common = match self.git_dir.rsplit_once("/worktrees/") {
            Some((common, _)) if self.refs.starts_with(&linked) => common,
            _ => &self.git_dir,
        };
        let folder = self.place.host_path(&format!("{common}/worktrees"));
        let present: Vec<String> = match fs::read_dir(folder) {
            Ok(entries) => entries
                .flatten()
                .map(|entry| ref_name(&entry.file_name().to_string_lossy()))
                .collect(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        let oldest = (now_nanos() / 1_000).saturating_sub(KEEP_REMOVED.as_micros());
        for reference in listing.lines() {
            let Some((name, made)) = reference
                .strip_prefix(&linked)
                .and_then(|rest| rest.split_once('/'))
            else {
                continue;
            };
            let old = made
                .split('-')
                .next()
                .and_then(|time| time.parse::<u128>().ok())
                .is_some_and(|time| time < oldest);
            if old && !present.iter().any(|kept| kept == name) {
                self.text(&[], &["update-ref", "-d", reference])?;
            }
        }
        Ok(())
    }

    /// The checkpoints of this worktree, newest first.
    pub fn list(&self) -> Result<Vec<Checkpoint>, CheckpointError> {
        let listing = self.text(
            &[],
            &[
                "for-each-ref",
                "--sort=-refname",
                "--format=%(refname)%09%(objectname)%09%(tree)%09\
                 %(committerdate:format-local:%Y-%m-%d %H:%M)%09%(contents:subject)",
                &self.refs,
            ],
        )?;
        Ok(listing
            .lines()
            .filter_map(parse_checkpoint)
            .zip(1..)
            .map(|(checkpoint, number)| Checkpoint {
                number,
                ..checkpoint
            })
            .collect())
    }

    /// How many files differ between each of `checkpoints` (newest first) and
    /// the next one, the newest being compared with the files as they are.
    pub fn changed_after(
        &self,
        checkpoints: &[Checkpoint],
    ) -> Result<Vec<usize>, CheckpointError> {
        if checkpoints.is_empty() {
            return Ok(Vec::new());
        }
        let now = self.snapshot()?;
        let mut newer = now.tree.clone();
        let mut counts = Vec::with_capacity(checkpoints.len());
        for checkpoint in checkpoints {
            counts.push(self.differences(&checkpoint.tree, &newer)?.len());
            newer.clone_from(&checkpoint.tree);
        }
        Ok(counts)
    }

    fn checkpoint(&self, number: usize) -> Result<Checkpoint, CheckpointError> {
        self.list()?
            .into_iter()
            .find(|checkpoint| checkpoint.number == number)
            .ok_or(CheckpointError::NoSuchCheckpoint(number))
    }

    /// The files that differ between two trees. Submodules are not listed.
    fn differences(&self, from: &str, to: &str) -> Result<Vec<Change>, CheckpointError> {
        let listing =
            self.text(&[], &["diff-tree", "-r", "-z", "--no-renames", from, to])?;
        if listing.len() >= LONGEST_LISTING {
            return Err(CheckpointError::TooManyChanges);
        }
        Ok(parse_differences(&listing))
    }

    /// Files Git was told to assume unchanged, or to leave out of the working
    /// tree: no copy of what they hold now is in a checkpoint.
    fn pinned(&self, changes: &[Change]) -> Result<Vec<String>, CheckpointError> {
        let paths: Vec<&str> = changes.iter().map(|c| c.path.as_str()).collect();
        let mut pinned = Vec::new();
        for batch in batches(&paths) {
            let mut args = vec!["--literal-pathspecs", "ls-files", "-v", "-z", "--"];
            args.extend(batch);
            let listing = self.text(&[], &args)?;
            pinned.extend(listing.split('\0').filter_map(|entry| {
                let (tag, path) = entry.split_once(' ')?;
                let skipped = tag == "S" || tag.chars().all(char::is_lowercase);
                skipped.then(|| path.to_owned())
            }));
        }
        Ok(pinned)
    }

    /// Whether something is at `path`, or in place of one of its folders, that
    /// putting the file back would destroy.
    fn blocked(&self, path: &str) -> bool {
        let folders = path.match_indices('/').map(|(end, _)| &path[..end]);
        let in_the_way = folders.into_iter().any(|folder| {
            fs::symlink_metadata(self.file(folder)).is_ok_and(|found| !found.is_dir())
        });
        in_the_way
            || fs::symlink_metadata(self.file(path)).is_ok_and(|found| {
                !found.is_dir()
                    || fs::read_dir(self.file(path))
                        .map_or(true, |mut entries| entries.next().is_some())
            })
    }

    /// What restoring checkpoint `number` would do. Nothing is changed.
    pub fn preview(&self, number: usize) -> Result<Restore, CheckpointError> {
        let checkpoint = self.checkpoint(number)?;
        let now = self.snapshot()?;
        let changes = self.differences(&checkpoint.tree, &now.tree)?;
        let pinned = self.pinned(&changes)?;
        let (left, changes): (Vec<Change>, Vec<Change>) =
            changes.into_iter().partition(|change| {
                pinned.contains(&change.path)
                    // A file that is there but not in the copy of now. A
                    // folder is judged once the new files are gone.
                    || (change.kind == ChangeKind::Deleted
                        && fs::symlink_metadata(self.file(&change.path))
                            .is_ok_and(|found| !found.is_dir()))
            });
        Ok(Restore {
            checkpoint,
            changes,
            left_alone: left.into_iter().map(|change| change.path).collect(),
        })
    }

    /// Put the files of checkpoint `number` back, after saving what is there
    /// now as a checkpoint of its own.
    pub fn restore(&self, number: usize) -> Result<Restore, CheckpointError> {
        let checkpoint = self.checkpoint(number)?;
        let now = self.snapshot()?;
        if !now.complete {
            return Err(CheckpointError::Incomplete);
        }
        self.record(&now.tree, &format!("automexia: before restoring {number}"))?;
        let changes = self.differences(&checkpoint.tree, &now.tree)?;
        let pinned = self.pinned(&changes)?;
        let (mut left, changes): (Vec<Change>, Vec<Change>) = changes
            .into_iter()
            .partition(|change| pinned.contains(&change.path));
        let index = [("GIT_INDEX_FILE", now.scratch.index.as_str())];
        let (added, wanted): (Vec<Change>, Vec<Change>) = changes
            .into_iter()
            .partition(|change| change.kind == ChangeKind::Added);
        // Deleting first lets a file take the place of a folder and back.
        let paths: Vec<&str> = added.iter().map(|c| c.path.as_str()).collect();
        for batch in batches(&paths) {
            let mut args = vec![
                "--literal-pathspecs",
                "rm",
                "-f",
                "-q",
                "--ignore-unmatch",
                "--",
            ];
            args.extend(batch);
            self.text(&index, &args)?;
        }
        let (blocked, wanted): (Vec<Change>, Vec<Change>) =
            wanted.into_iter().partition(|change| {
                change.kind == ChangeKind::Deleted && self.blocked(&change.path)
            });
        left.extend(blocked);
        let paths: Vec<&str> = wanted.iter().map(|c| c.path.as_str()).collect();
        let source = format!("--source={}", checkpoint.commit);
        for batch in batches(&paths) {
            let mut args = vec![
                "--literal-pathspecs",
                "restore",
                &source,
                "--worktree",
                "--",
            ];
            args.extend(batch);
            self.text(&index, &args)?;
        }
        Ok(Restore {
            checkpoint,
            changes: added.into_iter().chain(wanted).collect(),
            left_alone: left.into_iter().map(|change| change.path).collect(),
        })
    }
}

/// A worktree's name as one part of a ref name. A changed name gets a mark of
/// the original, so two of them stay apart.
fn ref_name(name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    if safe == name {
        return safe;
    }
    let digest = Sha256::digest(name.as_bytes());
    let mark: String = digest.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("{safe}-{mark}")
}

fn now_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos())
}

fn remove_stale_scratch(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry
            .file_name()
            .to_string_lossy()
            .starts_with(SCRATCH_PREFIX);
        let old = entry
            .metadata()
            .and_then(|found| found.modified())
            .is_ok_and(|time| time.elapsed().is_ok_and(|age| age > STALE_SCRATCH));
        if ours && old {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}

/// Copy the index with its time, which Git compares with the files' times to
/// decide which of them it must read again. A repository with nothing added
/// yet has no index.
fn copy_keeping_time(from: &Path, to: &Path) -> io::Result<()> {
    let time = match fs::metadata(from) {
        Ok(found) => found.modified()?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    fs::copy(from, to)?;
    File::options().write(true).open(to)?.set_modified(time)
}

/// Split paths so that no command line gets too long.
fn batches<'a>(paths: &[&'a str]) -> Vec<Vec<&'a str>> {
    let mut all: Vec<Vec<&str>> = Vec::new();
    let mut size = 0;
    for path in paths {
        let full = all.last().is_none_or(|batch| batch.len() >= BATCH_PATHS)
            || size + path.len() > BATCH_BYTES;
        if full {
            all.push(Vec::new());
            size = 0;
        }
        size += path.len() + 1;
        if let Some(batch) = all.last_mut() {
            batch.push(path);
        }
    }
    all
}

/// Whether a new file's name says it holds secrets, so it is not copied into
/// the repository.
fn looks_secret(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if let Some(rest) = name.strip_prefix(".env") {
        let template = [".example", ".sample", ".template", ".dist"];
        return rest.is_empty() || (rest.starts_with('.') && !template.contains(&rest));
    }
    const NAMES: [&str; 11] = [
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        ".netrc",
        "_netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        ".htpasswd",
        "credentials",
    ];
    const ENDINGS: [&str; 6] = [".pem", ".key", ".p12", ".pfx", ".kdbx", ".tfstate"];
    const STARTS: [&str; 3] = ["secrets.", "client_secret", "credentials."];
    NAMES.contains(&name.as_str())
        || ENDINGS.iter().any(|ending| name.ends_with(ending))
        || STARTS.iter().any(|start| name.starts_with(start))
}

/// How long a hook may spend on a checkpoint before the agent goes on without
/// one.
const HOOK_BUDGET: Duration = Duration::from_secs(10);
const PROMPT_EVENT: &str = "UserPromptSubmit";

/// The parts of a prompt event a checkpoint needs.
#[derive(Debug, Default)]
struct Prompt {
    event: Option<String>,
    cwd: Option<String>,
    prompt: Option<String>,
}

struct Fill<'a>(&'a mut Prompt);

impl<'de> Visitor<'de> for Fill<'_> {
    type Value = ();

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("a hook event")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "hook_event_name" => self.0.event = map.next_value()?,
                "cwd" => self.0.cwd = map.next_value()?,
                "prompt" => self.0.prompt = map.next_value()?,
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        Ok(())
    }
}

/// Read a prompt event field by field. A very long prompt is cut off, and the
/// fields before it are what matter.
fn read_prompt(payload: &[u8]) -> Prompt {
    let mut prompt = Prompt::default();
    let mut json = serde_json::Deserializer::from_slice(payload);
    let _ = json.deserialize_map(Fill(&mut prompt));
    prompt
}

/// Save a checkpoint if `payload` says `agent` is about to work on a prompt.
/// `process` is the hook's current folder. Returns why none was saved, for a
/// diagnostic; a hook never fails over it.
pub fn on_prompt(
    git: SystemGit,
    agent: AgentKind,
    payload: &[u8],
    process: &Path,
) -> Option<String> {
    let named = payload
        .windows(PROMPT_EVENT.len())
        .any(|part| part == PROMPT_EVENT.as_bytes());
    if !named {
        return None;
    }
    let prompt = read_prompt(payload);
    if prompt.event.as_deref() != Some(PROMPT_EVENT) {
        return None;
    }
    let Some(place) = Place::for_hook(prompt.cwd.as_deref(), process, cfg!(windows))
    else {
        return Some("no checkpoint: the event names no folder to use".into());
    };
    Repository::open(git, place, HOOK_BUDGET)
        .and_then(|repository| repository.save(&title(agent, prompt.prompt.as_deref())))
        .err()
        .map(|error| format!("no checkpoint: {error}"))
}

/// A checkpoint's title: the agent and the first line it was asked, without
/// anything that looks like a secret.
pub fn title(agent: AgentKind, prompt: Option<&str>) -> String {
    let line = prompt
        .into_iter()
        .flat_map(str::lines)
        .map(str::trim)
        .find(|line| !line.is_empty());
    let shown = line.map(|line| {
        crate::board::sanitize(&crate::command::redact_prose(line), MAX_TITLE_CHARS)
    });
    format!(
        "{}: {}",
        agent.id(),
        shown.as_deref().unwrap_or("(prompt not shown)")
    )
}

fn parse_checkpoint(line: &str) -> Option<Checkpoint> {
    let mut fields = line.splitn(5, '\t');
    Some(Checkpoint {
        number: 0,
        reference: fields.next()?.to_owned(),
        commit: fields.next()?.to_owned(),
        tree: fields.next()?.to_owned(),
        saved: fields.next()?.to_owned(),
        title: crate::board::sanitize(fields.next()?, 200),
    })
}

/// Read `git diff-tree -r -z`: `:<old mode> <new mode> <ids> <status>`, then
/// the path, each ended by a NUL.
fn parse_differences(listing: &str) -> Vec<Change> {
    let mut fields = listing.split('\0');
    let mut changes = Vec::new();
    while let (Some(header), Some(path)) = (fields.next(), fields.next()) {
        let words: Vec<&str> = header.trim_start_matches(':').split(' ').collect();
        let [old_mode, new_mode, _, _, status] = words[..] else {
            continue;
        };
        // A submodule is a repository of its own; its files are not here.
        if old_mode == "160000" || new_mode == "160000" {
            continue;
        }
        let kind = match status {
            "A" => ChangeKind::Added,
            "D" => ChangeKind::Deleted,
            _ => ChangeKind::Changed,
        };
        changes.push(Change {
            path: path.to_owned(),
            kind,
        });
    }
    changes
}

#[cfg(test)]
#[path = "checkpoint_tests.rs"]
mod tests;
