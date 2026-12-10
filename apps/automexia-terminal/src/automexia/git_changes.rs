//! Opt-in check for uncommitted changes in a session's Git repository.
//!
//! ADR 0105 authorizes exactly one process here: `git status`, run by the
//! application's discovery worker for a repository that passive discovery has
//! already found, and only while the user has chosen a Git changes marker. This
//! is not a general Git runner and it is not an extension capability.
//!
//! The command is typed (an executable and exact arguments, never a shell),
//! cannot write to the repository, cannot prompt, cannot start a file-system
//! monitor, is bounded in time and output, and is cancelled and killed with the
//! work that asked for it. A missing Git, a repository Git refuses, a timeout or
//! any other failure all mean "unknown", which shows no marker.

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use automexia_extension_runtime::CancellationToken;
use rio_backend::config::presentation::GitChangesMarker;

/// Longest one check may run before Git is killed.
const DEADLINE: Duration = Duration::from_millis(1500);
const POLL: Duration = Duration::from_millis(5);
/// Output is only compared with "empty", so a small bound is plenty. The rest
/// is drained so Git never blocks on a full pipe.
const MAX_OUTPUT_BYTES: u64 = 16 * 1024;
/// How long to wait for the reader after Git has exited.
const READER_GRACE: Duration = Duration::from_millis(250);
/// A result is reused for at least this long, so quick prompts in a row cost
/// one check.
const MIN_REUSE: Duration = Duration::from_secs(1);
/// A slow repository is checked less often: a result is reused for four times
/// as long as the check took, up to this bound.
const MAX_REUSE: Duration = Duration::from_secs(30);
/// After Git is found missing, spawning is not retried for this long.
const MISSING_GIT_RETRY: Duration = Duration::from_secs(60);
/// Most repositories remembered at once.
const MAX_ENTRIES: usize = 32;

/// What one run of Git concluded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Clean,
    Dirty,
    /// Git could not be started: it is not installed or not on the search path.
    Missing,
    /// Git ran but gave no answer: an error, a refusal, a timeout or a cancel.
    Failed,
}

/// Runs the status check. A seam so the decision logic can be tested without Git.
pub(super) trait StatusRunner {
    fn run(
        &self,
        directory: &Path,
        marker: GitChangesMarker,
        cancellation: &CancellationToken,
    ) -> (Outcome, Duration);
}

/// Runs the real `git` program, with the time it may take and the time its
/// output reader may take to finish after it exits.
pub(super) struct SystemGit {
    deadline: Duration,
    reader_grace: Duration,
}

impl SystemGit {
    /// The limits used by the application.
    pub(super) const PRODUCTION: Self = Self {
        deadline: DEADLINE,
        reader_grace: READER_GRACE,
    };
}

impl StatusRunner for SystemGit {
    fn run(
        &self,
        directory: &Path,
        marker: GitChangesMarker,
        cancellation: &CancellationToken,
    ) -> (Outcome, Duration) {
        let started = Instant::now();
        let outcome = run_git(directory, marker, cancellation, self);
        (outcome, started.elapsed())
    }
}

/// The exact arguments after `git -C <directory>`.
///
/// * `core.fsmonitor=false` stops a repository's own configuration from naming
///   a program that Git would run, and keeps Git from starting its background
///   monitor, so opening a folder never executes repository-supplied code.
/// * `--porcelain=v2` is the stable format, so user configuration cannot change
///   what an empty or non-empty answer means.
/// * `--no-renames` and `--ignore-submodules=dirty` skip work that cannot change
///   whether anything is modified.
pub(super) fn status_arguments(marker: GitChangesMarker) -> Option<Vec<&'static str>> {
    let untracked = match marker {
        GitChangesMarker::Off => return None,
        GitChangesMarker::Tracked => "--untracked-files=no",
        GitChangesMarker::All => "--untracked-files=normal",
    };
    Some(vec![
        "-c",
        "core.fsmonitor=false",
        "status",
        "--porcelain=v2",
        "--no-renames",
        "--ignore-submodules=dirty",
        untracked,
    ])
}

/// Longest `PATH` and most entries searched for Git.
const MAX_PATH_BYTES: usize = 32 * 1024;
const MAX_PATH_ENTRIES: usize = 256;

#[cfg(windows)]
const GIT_FILE: &str = "git.exe";
#[cfg(not(windows))]
const GIT_FILE: &str = "git";

/// Finds Git in the absolute directories of `path`. A relative or empty entry
/// is skipped, so a `git` placed in a folder the user happens to open is never
/// chosen, and the operating system's own search (which can include the current
/// directory on Windows) is never relied on.
fn find_git(path: &OsStr) -> Option<PathBuf> {
    if path.len() > MAX_PATH_BYTES {
        return None;
    }
    for directory in std::env::split_paths(path).take(MAX_PATH_ENTRIES) {
        if !directory.is_absolute() {
            continue;
        }
        let candidate = directory.join(GIT_FILE);
        // Follows a link, so a package manager's symlink is accepted.
        let Ok(metadata) = candidate.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            if metadata.permissions().mode() & 0o111 == 0 {
                continue;
            }
        }
        return Some(candidate);
    }
    None
}

/// Environment variables that would send Git to a different repository than the
/// session's folder, or that make it write or wait.
const REMOVED_ENVIRONMENT: [&str; 6] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_PREFIX",
    "GIT_NAMESPACE",
];

fn run_git(
    directory: &Path,
    marker: GitChangesMarker,
    cancellation: &CancellationToken,
    limits: &SystemGit,
) -> Outcome {
    let Some(arguments) = status_arguments(marker) else {
        return Outcome::Failed;
    };
    let Some(program) = std::env::var_os("PATH").and_then(|path| find_git(&path)) else {
        return Outcome::Missing;
    };
    let mut command = Command::new(program);
    command
        .arg("-C")
        .arg(directory)
        .args(arguments)
        // Never write the index, wait for a password, or localize the answer.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for name in REMOVED_ENVIRONMENT {
        command.env_remove(name);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window flashes up when a desktop app starts Git.
        command.creation_flags(0x0800_0000);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Outcome::Missing;
        }
        Err(_) => return Outcome::Failed,
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Outcome::Failed;
    };
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut kept = Vec::new();
        let _ = std::io::copy(&mut stdout.by_ref().take(MAX_OUTPUT_BYTES), &mut kept);
        let _ = std::io::copy(&mut stdout, &mut std::io::sink());
        let _ = sender.send(!kept.is_empty());
    });
    let deadline = Instant::now() + limits.deadline;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if cancellation.is_cancelled() || Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Outcome::Failed;
            }
            Ok(None) => thread::sleep(POLL),
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Outcome::Failed;
            }
        }
    };
    if !status.success() {
        return Outcome::Failed;
    }
    match receiver.recv_timeout(limits.reader_grace) {
        Ok(true) => Outcome::Dirty,
        Ok(false) => Outcome::Clean,
        Err(_) => Outcome::Failed,
    }
}

#[derive(Debug)]
struct Entry {
    directory: PathBuf,
    marker: GitChangesMarker,
    checked_at: Instant,
    took: Duration,
    result: Option<bool>,
}

#[derive(Debug, Default)]
struct State {
    entries: Vec<Entry>,
    missing_until: Option<Instant>,
}

/// Remembers recent answers and decides when Git is worth running again.
pub(super) struct Checker<R: StatusRunner> {
    runner: R,
    state: Mutex<State>,
}

fn reuse_for(took: Duration) -> Duration {
    took.saturating_mul(4).clamp(MIN_REUSE, MAX_REUSE)
}

impl<R: StatusRunner> Checker<R> {
    pub(super) fn new(runner: R) -> Self {
        Self {
            runner,
            state: Mutex::new(State::default()),
        }
    }

    #[cfg(test)]
    pub(super) fn runner(&self) -> &R {
        &self.runner
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether `directory`'s repository has uncommitted changes, or `None` when
    /// that is unknown or not requested. Blocks for at most the deadline, so it
    /// belongs on a worker thread.
    pub(super) fn changes(
        &self,
        directory: &Path,
        marker: GitChangesMarker,
        cancellation: &CancellationToken,
        now: Instant,
    ) -> Option<bool> {
        if !marker.is_enabled() || cancellation.is_cancelled() {
            return None;
        }
        {
            let state = self.lock();
            if state.missing_until.is_some_and(|until| now < until) {
                return None;
            }
            if let Some(entry) = state.entries.iter().find(|entry| {
                entry.marker == marker
                    && entry.directory == directory
                    && now.saturating_duration_since(entry.checked_at)
                        < reuse_for(entry.took)
            }) {
                return entry.result;
            }
        }
        // The lock is not held while Git runs.
        let (outcome, took) = self.runner.run(directory, marker, cancellation);
        if cancellation.is_cancelled() {
            return None;
        }
        let result = match outcome {
            Outcome::Clean => Some(false),
            Outcome::Dirty => Some(true),
            Outcome::Missing => {
                self.lock().missing_until = Some(now + MISSING_GIT_RETRY);
                return None;
            }
            Outcome::Failed => None,
        };
        let mut state = self.lock();
        state
            .entries
            .retain(|entry| !(entry.directory == directory && entry.marker == marker));
        if state.entries.len() >= MAX_ENTRIES {
            if let Some(oldest) = state
                .entries
                .iter()
                .enumerate()
                .min_by_key(|(_, entry)| entry.checked_at)
                .map(|(index, _)| index)
            {
                state.entries.swap_remove(oldest);
            }
        }
        state.entries.push(Entry {
            directory: directory.to_path_buf(),
            marker,
            checked_at: now,
            took,
            result,
        });
        result
    }

    #[cfg(test)]
    fn remembered(&self) -> usize {
        self.lock().entries.len()
    }
}

/// The process-wide checker used by discovery.
pub(super) fn system() -> &'static Checker<SystemGit> {
    static CHECKER: OnceLock<Checker<SystemGit>> = OnceLock::new();
    CHECKER.get_or_init(|| Checker::new(SystemGit::PRODUCTION))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A runner that returns scripted answers and records what it was asked.
    struct Script {
        answers: RefCell<Vec<(Outcome, Duration)>>,
        calls: RefCell<Vec<(PathBuf, GitChangesMarker)>>,
    }

    impl Script {
        fn new(answers: &[(Outcome, Duration)]) -> Self {
            let mut answers = answers.to_vec();
            answers.reverse();
            Self {
                answers: RefCell::new(answers),
                calls: RefCell::new(Vec::new()),
            }
        }
    }

    impl StatusRunner for Script {
        fn run(
            &self,
            directory: &Path,
            marker: GitChangesMarker,
            _cancellation: &CancellationToken,
        ) -> (Outcome, Duration) {
            self.calls
                .borrow_mut()
                .push((directory.to_path_buf(), marker));
            self.answers
                .borrow_mut()
                .pop()
                .unwrap_or((Outcome::Failed, Duration::ZERO))
        }
    }

    const QUICK: Duration = Duration::from_millis(20);

    fn token() -> CancellationToken {
        CancellationToken::default()
    }

    #[test]
    fn the_arguments_are_typed_read_only_and_never_include_the_off_choice() {
        assert_eq!(status_arguments(GitChangesMarker::Off), None);
        for (marker, untracked) in [
            (GitChangesMarker::Tracked, "--untracked-files=no"),
            (GitChangesMarker::All, "--untracked-files=normal"),
        ] {
            let arguments = status_arguments(marker).unwrap();
            assert_eq!(
                arguments,
                [
                    "-c",
                    "core.fsmonitor=false",
                    "status",
                    "--porcelain=v2",
                    "--no-renames",
                    "--ignore-submodules=dirty",
                    untracked
                ]
            );
            // Nothing here can name a path, a pager, a hook or a shell.
            assert!(arguments.iter().all(|argument| !argument.contains(' ')));
        }
    }

    #[test]
    fn off_never_runs_git_and_a_cancelled_request_never_starts_it() {
        let checker = Checker::new(Script::new(&[(Outcome::Dirty, QUICK)]));
        let now = Instant::now();
        assert_eq!(
            checker.changes(Path::new("/r"), GitChangesMarker::Off, &token(), now),
            None
        );
        let cancelled = token();
        cancelled.cancel();
        assert_eq!(
            checker.changes(Path::new("/r"), GitChangesMarker::Tracked, &cancelled, now),
            None
        );
        assert!(checker.runner.calls.borrow().is_empty());
    }

    #[test]
    fn outcomes_map_to_a_marker_state_and_failures_are_unknown() {
        let now = Instant::now();
        for (outcome, expected) in [
            (Outcome::Clean, Some(false)),
            (Outcome::Dirty, Some(true)),
            (Outcome::Failed, None),
            (Outcome::Missing, None),
        ] {
            let checker = Checker::new(Script::new(&[(outcome, QUICK)]));
            assert_eq!(
                checker.changes(
                    Path::new("/repo"),
                    GitChangesMarker::Tracked,
                    &token(),
                    now
                ),
                expected,
                "{outcome:?}"
            );
        }
    }

    #[test]
    fn a_recent_answer_is_reused_and_an_old_one_is_replaced() {
        let checker = Checker::new(Script::new(&[
            (Outcome::Dirty, QUICK),
            (Outcome::Clean, QUICK),
        ]));
        let start = Instant::now();
        let directory = Path::new("/repo");
        let marker = GitChangesMarker::Tracked;
        assert_eq!(
            checker.changes(directory, marker, &token(), start),
            Some(true)
        );
        // Two prompts in quick succession cost one check.
        assert_eq!(
            checker.changes(
                directory,
                marker,
                &token(),
                start + Duration::from_millis(900)
            ),
            Some(true)
        );
        assert_eq!(checker.runner.calls.borrow().len(), 1);
        // Past the minimum reuse the repository is checked again.
        assert_eq!(
            checker.changes(
                directory,
                marker,
                &token(),
                start + MIN_REUSE + Duration::from_millis(1)
            ),
            Some(false)
        );
        assert_eq!(checker.runner.calls.borrow().len(), 2);
        assert_eq!(
            checker.remembered(),
            1,
            "one entry per repository and choice"
        );
    }

    #[test]
    fn a_slow_repository_is_checked_less_often_but_never_beyond_the_bound() {
        assert_eq!(reuse_for(Duration::ZERO), MIN_REUSE);
        assert_eq!(
            reuse_for(Duration::from_millis(500)),
            Duration::from_secs(2)
        );
        assert_eq!(reuse_for(Duration::from_secs(60)), MAX_REUSE);
        let checker = Checker::new(Script::new(&[
            (Outcome::Dirty, Duration::from_millis(900)),
            (Outcome::Clean, QUICK),
        ]));
        let start = Instant::now();
        let directory = Path::new("/big");
        let marker = GitChangesMarker::All;
        assert_eq!(
            checker.changes(directory, marker, &token(), start),
            Some(true)
        );
        // 900 ms took, so the answer is reused for 3.6 s, not just one second.
        assert_eq!(
            checker.changes(directory, marker, &token(), start + Duration::from_secs(3)),
            Some(true)
        );
        assert_eq!(checker.runner.calls.borrow().len(), 1);
        assert_eq!(
            checker.changes(directory, marker, &token(), start + Duration::from_secs(4)),
            Some(false)
        );
    }

    #[test]
    fn a_failed_check_is_remembered_so_a_timeout_does_not_repeat_every_prompt() {
        let checker = Checker::new(Script::new(&[(Outcome::Failed, DEADLINE)]));
        let start = Instant::now();
        let directory = Path::new("/huge");
        let marker = GitChangesMarker::All;
        assert_eq!(checker.changes(directory, marker, &token(), start), None);
        assert_eq!(
            checker.changes(directory, marker, &token(), start + Duration::from_secs(5)),
            None
        );
        assert_eq!(checker.runner.calls.borrow().len(), 1);
    }

    #[test]
    fn the_choice_and_the_repository_are_part_of_the_key() {
        let checker = Checker::new(Script::new(&[
            (Outcome::Clean, QUICK),
            (Outcome::Dirty, QUICK),
            (Outcome::Clean, QUICK),
        ]));
        let now = Instant::now();
        assert_eq!(
            checker.changes(Path::new("/a"), GitChangesMarker::Tracked, &token(), now),
            Some(false)
        );
        // Counting untracked files is a different question.
        assert_eq!(
            checker.changes(Path::new("/a"), GitChangesMarker::All, &token(), now),
            Some(true)
        );
        assert_eq!(
            checker.changes(Path::new("/b"), GitChangesMarker::All, &token(), now),
            Some(false)
        );
        assert_eq!(checker.runner.calls.borrow().len(), 3);
    }

    #[test]
    fn a_missing_git_is_not_spawned_again_until_the_retry_time_passes() {
        let checker = Checker::new(Script::new(&[
            (Outcome::Missing, Duration::ZERO),
            (Outcome::Clean, QUICK),
        ]));
        let start = Instant::now();
        let marker = GitChangesMarker::Tracked;
        assert_eq!(
            checker.changes(Path::new("/a"), marker, &token(), start),
            None
        );
        // Another folder inside the window does not try again either.
        assert_eq!(
            checker.changes(
                Path::new("/b"),
                marker,
                &token(),
                start + Duration::from_secs(30)
            ),
            None
        );
        assert_eq!(checker.runner.calls.borrow().len(), 1);
        // Once Git may have been installed, it is tried once more.
        assert_eq!(
            checker.changes(
                Path::new("/b"),
                marker,
                &token(),
                start + MISSING_GIT_RETRY + Duration::from_secs(1)
            ),
            Some(false)
        );
    }

    #[test]
    fn the_memory_of_repositories_is_bounded_and_drops_the_oldest() {
        let answers = vec![(Outcome::Clean, QUICK); MAX_ENTRIES + 8];
        let checker = Checker::new(Script::new(&answers));
        let start = Instant::now();
        for index in 0..MAX_ENTRIES + 8 {
            checker.changes(
                Path::new(&format!("/repo-{index}")),
                GitChangesMarker::Tracked,
                &token(),
                start + Duration::from_millis(index as u64),
            );
        }
        assert_eq!(checker.remembered(), MAX_ENTRIES);
        let state = checker.lock();
        assert!(
            !state
                .entries
                .iter()
                .any(|entry| entry.directory == Path::new("/repo-0")),
            "the oldest repository is the one forgotten"
        );
    }

    #[test]
    fn a_request_cancelled_while_git_ran_publishes_nothing_and_remembers_nothing() {
        struct CancelsDuringRun;
        impl StatusRunner for CancelsDuringRun {
            fn run(
                &self,
                _directory: &Path,
                _marker: GitChangesMarker,
                cancellation: &CancellationToken,
            ) -> (Outcome, Duration) {
                cancellation.cancel();
                (Outcome::Dirty, QUICK)
            }
        }
        let checker = Checker::new(CancelsDuringRun);
        assert_eq!(
            checker.changes(
                Path::new("/repo"),
                GitChangesMarker::Tracked,
                &token(),
                Instant::now()
            ),
            None
        );
        assert_eq!(checker.remembered(), 0);
    }

    #[test]
    fn git_is_found_only_in_absolute_executable_path_entries() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let join = |parts: &[&Path]| std::env::join_paths(parts).unwrap();

        // Nothing there yet.
        assert_eq!(find_git(&join(&[first.path(), second.path()])), None);

        // A directory with the same name is not a program.
        std::fs::create_dir(first.path().join(GIT_FILE)).unwrap();
        assert_eq!(find_git(&join(&[first.path(), second.path()])), None);

        let make = |directory: &Path| {
            let file = directory.join(GIT_FILE);
            std::fs::write(&file, b"#!/bin/sh\n").unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
            file
        };
        let found = make(second.path());
        assert_eq!(
            find_git(&join(&[first.path(), second.path()])),
            Some(found.clone())
        );
        // The earliest usable entry wins.
        let earlier = tempfile::tempdir().unwrap();
        let earlier_file = make(earlier.path());
        assert_eq!(
            find_git(&join(&[earlier.path(), second.path()])),
            Some(earlier_file)
        );
        assert_eq!(find_git(OsStr::new("")), None);
        assert_eq!(find_git(&join(&[Path::new("relative-dir")])), None);
        assert_eq!(find_git(&join(&[Path::new(".")])), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_file_without_the_execute_bit_is_not_git() {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join(GIT_FILE);
        std::fs::write(&file, b"data").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let path = std::env::join_paths([directory.path()]).unwrap();
        assert_eq!(find_git(&path), None);
    }

    #[test]
    fn an_oversized_or_overlong_path_is_not_searched() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join(GIT_FILE);
        std::fs::write(&file, b"#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        // Git sits after more entries than are searched.
        let mut entries: Vec<PathBuf> = (0..MAX_PATH_ENTRIES)
            .map(|_| PathBuf::from("relative"))
            .collect();
        entries.push(directory.path().to_path_buf());
        assert_eq!(find_git(&std::env::join_paths(&entries).unwrap()), None);
        // A path above the byte bound is refused outright.
        let huge = std::ffi::OsString::from("a".repeat(MAX_PATH_BYTES + 1));
        assert_eq!(find_git(&huge), None);
    }

    /// Whether the code under test can find Git, the same way it looks.
    fn git_installed() -> bool {
        std::env::var_os("PATH")
            .and_then(|path| find_git(&path))
            .is_some()
    }

    /// Git isolated from the machine's own configuration.
    fn git(directory: &Path, arguments: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(directory)
            .args(arguments)
            .env(
                "GIT_CONFIG_GLOBAL",
                if cfg!(windows) { "NUL" } else { "/dev/null" },
            )
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    fn repository() -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        git(directory.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(directory.path().join("tracked.txt"), "one\n").unwrap();
        git(directory.path(), &["add", "tracked.txt"]);
        git(
            directory.path(),
            &["-c", "commit.gpgsign=false", "commit", "-q", "-m", "first"],
        );
        directory
    }

    /// Generous limits: these tests check what Git answers, not how fast the
    /// machine is, so a busy test run must not turn an answer into a timeout.
    const PATIENT: SystemGit = SystemGit {
        deadline: Duration::from_secs(60),
        reader_grace: Duration::from_secs(10),
    };

    fn real(directory: &Path, marker: GitChangesMarker) -> Outcome {
        PATIENT.run(directory, marker, &token()).0
    }

    #[test]
    fn real_git_tells_clean_edited_staged_and_new_files_apart() {
        if !git_installed() {
            return;
        }
        let repo = repository();
        let path = repo.path();
        for marker in [GitChangesMarker::Tracked, GitChangesMarker::All] {
            assert_eq!(real(path, marker), Outcome::Clean, "{marker:?} clean");
        }
        // An untracked file is only noticed when asked for.
        std::fs::write(path.join("new.txt"), "x\n").unwrap();
        assert_eq!(real(path, GitChangesMarker::Tracked), Outcome::Clean);
        assert_eq!(real(path, GitChangesMarker::All), Outcome::Dirty);
        // An edit to a tracked file is noticed either way.
        std::fs::write(path.join("tracked.txt"), "two\n").unwrap();
        assert_eq!(real(path, GitChangesMarker::Tracked), Outcome::Dirty);
        // A staged change stays dirty after the edit is staged.
        git(path, &["add", "tracked.txt"]);
        assert_eq!(real(path, GitChangesMarker::Tracked), Outcome::Dirty);
        git(
            path,
            &["-c", "commit.gpgsign=false", "commit", "-q", "-m", "second"],
        );
        assert_eq!(real(path, GitChangesMarker::Tracked), Outcome::Clean);
    }

    #[test]
    fn real_git_reads_a_subfolder_and_ignored_files_do_not_count() {
        if !git_installed() {
            return;
        }
        let repo = repository();
        let path = repo.path();
        std::fs::write(path.join(".gitignore"), "ignored.log\n").unwrap();
        git(path, &["add", ".gitignore"]);
        git(
            path,
            &["-c", "commit.gpgsign=false", "commit", "-q", "-m", "ignore"],
        );
        std::fs::write(path.join("ignored.log"), "noise\n").unwrap();
        std::fs::create_dir(path.join("sub")).unwrap();
        assert_eq!(
            real(&path.join("sub"), GitChangesMarker::All),
            Outcome::Clean
        );
    }

    #[test]
    fn real_git_never_writes_the_repository_while_it_checks() {
        if !git_installed() {
            return;
        }
        let repo = repository();
        let path = repo.path();
        // Touch a file so the index is stale: a plain `git status` would refresh
        // and rewrite it. The check must leave the index byte for byte alone.
        std::fs::write(path.join("tracked.txt"), "one\n").unwrap();
        let index = path.join(".git").join("index");
        let before = std::fs::read(&index).unwrap();
        assert_eq!(real(path, GitChangesMarker::Tracked), Outcome::Clean);
        assert_eq!(std::fs::read(&index).unwrap(), before);
        assert!(!path.join(".git").join("index.lock").exists());
    }

    // The fixture is a shell script made executable with Unix permissions.
    #[cfg(unix)]
    #[test]
    fn real_git_does_not_run_a_program_named_by_the_repository() {
        if !git_installed() {
            return;
        }
        let repo = repository();
        let path = repo.path();
        let marker = path.join("hook-ran");
        let script = path.join("hook.sh");
        std::fs::write(
            &script,
            format!("#!/bin/sh\ntouch '{}'\nprintf ''\n", marker.display()),
        )
        .unwrap();
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755))
                .unwrap();
        }
        // A repository whose own configuration names a file-system monitor hook.
        git(
            path,
            &["config", "core.fsmonitor", &script.display().to_string()],
        );
        // Prove the premise: Git itself does run the program when allowed...
        let _ = Command::new("git")
            .arg("-C")
            .arg(path)
            .args(["status", "--porcelain=v2"])
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output();
        assert!(
            marker.exists(),
            "the fixture must be able to run the program"
        );
        std::fs::remove_file(&marker).unwrap();
        // ...and the check refuses to.
        assert_ne!(real(path, GitChangesMarker::Tracked), Outcome::Missing);
        assert!(!marker.exists(), "the repository's program must not run");
    }

    #[test]
    fn a_folder_that_is_not_a_repository_or_does_not_exist_is_unknown() {
        if !git_installed() {
            return;
        }
        let folder = tempfile::tempdir().unwrap();
        assert_eq!(
            real(folder.path(), GitChangesMarker::Tracked),
            Outcome::Failed
        );
        assert_eq!(
            real(&folder.path().join("missing"), GitChangesMarker::Tracked),
            Outcome::Failed
        );
    }

    #[test]
    fn the_environment_cannot_point_git_at_another_repository() {
        if !git_installed() {
            return;
        }
        let dirty = repository();
        std::fs::write(dirty.path().join("tracked.txt"), "changed\n").unwrap();
        let clean = repository();
        // A GIT_DIR inherited from the application must not win over the folder.
        let other = dirty.path().join(".git");
        let previous = std::env::var_os("GIT_DIR");
        std::env::set_var("GIT_DIR", &other);
        let outcome = real(clean.path(), GitChangesMarker::Tracked);
        match previous {
            Some(value) => std::env::set_var("GIT_DIR", value),
            None => std::env::remove_var("GIT_DIR"),
        }
        assert_eq!(outcome, Outcome::Clean);
    }

    #[test]
    fn a_cancelled_run_kills_git_promptly() {
        if !git_installed() {
            return;
        }
        let repo = repository();
        let cancelled = token();
        cancelled.cancel();
        let started = Instant::now();
        let (outcome, _) =
            PATIENT.run(repo.path(), GitChangesMarker::Tracked, &cancelled);
        // A request already cancelled may finish first on a fast machine; what
        // must never happen is waiting out the deadline.
        assert!(started.elapsed() < PATIENT.deadline, "{outcome:?}");
    }
}
