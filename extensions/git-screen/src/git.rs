//! Finding Git and running it.
//!
//! Every invocation has typed arguments and no shell. Reads never take the
//! index lock, never ask for a password and keep a bounded amount of output.
//! `core.fsmonitor=false` stops a repository's own configuration from naming a
//! program for Git to run when the screen only looks at it.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::text::printable;

/// Longest `PATH` and most entries searched for a program.
const MAX_PATH_BYTES: usize = 32 * 1024;
const MAX_PATH_ENTRIES: usize = 256;
/// Most bytes of an error message kept.
const MAX_ERROR_BYTES: u64 = 8 * 1024;
/// Most bytes of an answer to a short question.
pub const MAX_ANSWER_BYTES: usize = 64 * 1024;

/// Variables that would make Git use another repository, add settings or
/// change who a commit is by. A repository that is kept apart runs without
/// them.
const OUTSIDE_VARIABLES: [&str; 17] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_COMMON_DIR",
    "GIT_INDEX_FILE",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_NAMESPACE",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_TEMPLATE_DIR",
    "GIT_AUTHOR_NAME",
    "GIT_AUTHOR_EMAIL",
    "GIT_AUTHOR_DATE",
    "GIT_COMMITTER_NAME",
    "GIT_COMMITTER_EMAIL",
    "GIT_COMMITTER_DATE",
];

pub(crate) fn leave_outside(command: &mut Command) {
    for name in OUTSIDE_VARIABLES {
        command.env_remove(name);
    }
}

/// Why Git could not answer.
#[derive(Debug)]
pub enum GitError {
    /// No `git` program is on `PATH`.
    Missing,
    /// The folder is not inside a repository with working files.
    NotARepository(String),
    /// Git ran and refused; the text is its own first line.
    Refused(String),
    /// The program or a file could not be used.
    Io(io::Error),
}

impl fmt::Display for GitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => formatter.write_str(
                "Git was not found on PATH. Install Git, then run this again.",
            ),
            Self::NotARepository(message) => formatter.write_str(message),
            Self::Refused(message) => write!(formatter, "git: {message}"),
            Self::Io(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for GitError {}

impl From<io::Error> for GitError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// The captured answer of a read.
#[derive(Debug)]
pub struct Captured {
    pub stdout: Vec<u8>,
    /// More output existed than the caller asked to keep.
    pub truncated: bool,
}

/// One repository and the Git that serves it.
#[derive(Clone, Debug)]
pub struct Git {
    program: PathBuf,
    root: PathBuf,
    git_dir: PathBuf,
    /// The environment chose the repository, so the same choice is passed on
    /// as absolute paths after the folder changes.
    pinned: bool,
    /// Kept apart from the variables of the shell that started the screen.
    apart: bool,
    environment: Vec<(OsString, OsString)>,
}

/// Finds `name` in the absolute directories of `path`. A relative or empty
/// entry is skipped, so a program placed in the folder being looked at is never
/// chosen.
pub fn find_program(name: &str, path: &OsStr) -> Option<PathBuf> {
    if path.len() > MAX_PATH_BYTES {
        return None;
    }
    let file = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    std::env::split_paths(path)
        .take(MAX_PATH_ENTRIES)
        .filter(|directory| directory.is_absolute())
        .map(|directory| directory.join(&file))
        .find(|candidate| is_program(candidate))
}

fn is_program(candidate: &Path) -> bool {
    // Follows a link, so a package manager's symlink is accepted.
    let Ok(metadata) = candidate.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

/// Turn bytes Git printed into a path on this platform.
pub fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(os_from_bytes(bytes))
}

/// Turn bytes Git printed into an argument for this platform.
pub fn os_from_bytes(bytes: &[u8]) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(bytes.to_vec())
    }
    #[cfg(not(unix))]
    {
        OsString::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

fn first_line(bytes: &[u8]) -> String {
    let line = bytes
        .split(|byte| *byte == b'\n')
        .find(|line| !line.iter().all(u8::is_ascii_whitespace))
        .unwrap_or_default();
    printable(line)
}

impl Git {
    /// Open the repository that contains `folder`, with the Git on `PATH`.
    pub fn open(folder: &Path) -> Result<Self, GitError> {
        let program = std::env::var_os("PATH")
            .and_then(|path| find_program("git", &path))
            .ok_or(GitError::Missing)?;
        Self::open_with(program, folder, Vec::new())
    }

    /// Open with a chosen program and extra environment, which tests use to
    /// keep a person's own configuration out.
    pub fn open_with(
        program: PathBuf,
        folder: &Path,
        environment: Vec<(OsString, OsString)>,
    ) -> Result<Self, GitError> {
        Self::open_as(program, folder, environment, false)
    }

    /// Open a repository of the screen's own, such as the practice one. The
    /// shell's choice of repository, settings and author does not reach it.
    pub(crate) fn open_apart(
        program: PathBuf,
        folder: &Path,
        environment: Vec<(OsString, OsString)>,
    ) -> Result<Self, GitError> {
        Self::open_as(program, folder, environment, true)
    }

    fn open_as(
        program: PathBuf,
        folder: &Path,
        environment: Vec<(OsString, OsString)>,
        apart: bool,
    ) -> Result<Self, GitError> {
        let pinned = !apart
            && (std::env::var_os("GIT_DIR").is_some()
                || std::env::var_os("GIT_WORK_TREE").is_some());
        let ask = |argument: &str| -> Result<Vec<u8>, GitError> {
            let mut command = Command::new(&program);
            if apart {
                leave_outside(&mut command);
            }
            command
                .arg("-C")
                .arg(folder)
                .args(["-c", "core.fsmonitor=false", "rev-parse", argument])
                .envs(environment.iter().map(|(name, value)| (name, value)));
            let mut captured = capture(command, MAX_ANSWER_BYTES)?;
            while matches!(captured.stdout.last(), Some(b'\n' | b'\r')) {
                captured.stdout.pop();
            }
            Ok(captured.stdout)
        };
        let not_a_repository = |error| match error {
            GitError::Refused(message) => {
                GitError::NotARepository(format!("No Git working folder here: {message}"))
            }
            other => other,
        };
        let root = ask("--show-toplevel").map_err(not_a_repository)?;
        let git_dir = ask("--absolute-git-dir").map_err(not_a_repository)?;
        if root.is_empty() || git_dir.is_empty() {
            return Err(GitError::NotARepository(
                "This repository has no working files to show.".to_owned(),
            ));
        }
        Ok(Self {
            program,
            root: path_from_bytes(&root),
            git_dir: path_from_bytes(&git_dir),
            pinned,
            apart,
            environment,
        })
    }

    /// The repository of `folder`, such as another worktree, with the same Git
    /// and environment.
    pub fn at(&self, folder: &Path) -> Result<Self, GitError> {
        if self.pinned {
            return Err(GitError::NotARepository(
                "The environment fixes which repository is shown.".to_owned(),
            ));
        }
        Self::open_as(
            self.program.clone(),
            folder,
            self.environment.clone(),
            self.apart,
        )
    }

    /// The top folder of the working files.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The repository's private folder, which is never committed or pushed.
    pub fn git_dir(&self) -> &Path {
        &self.git_dir
    }

    /// The same repository with one more variable for every Git it runs.
    #[must_use]
    pub fn with_environment(&self, name: &str, value: &OsStr) -> Self {
        let mut git = self.clone();
        git.environment.push((name.into(), value.to_owned()));
        git
    }

    /// A command for this repository, with nothing added to the environment
    /// beyond what the caller of [`Git::open_with`] asked for. Hooks, signing
    /// and credential helpers see what they would on the command line.
    pub fn command<I, S>(&self, arguments: I) -> Command
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = Command::new(&self.program);
        if self.apart {
            leave_outside(&mut command);
        }
        if self.pinned {
            command
                .arg("--git-dir")
                .arg(&self.git_dir)
                .arg("--work-tree")
                .arg(&self.root);
        }
        command
            .arg("-C")
            .arg(&self.root)
            .args(["-c", "core.fsmonitor=false"])
            .args(arguments)
            .envs(self.environment.iter().map(|(name, value)| (name, value)));
        command
    }

    /// Point another program at this repository, as Git would see it.
    pub(crate) fn place(&self, command: &mut Command) {
        command
            .current_dir(&self.root)
            .envs(self.environment.iter().map(|(name, value)| (name, value)));
        if self.pinned {
            command
                .env("GIT_DIR", &self.git_dir)
                .env("GIT_WORK_TREE", &self.root);
        }
    }

    /// Ask a question: keep at most `limit` bytes of the answer.
    pub fn read<I, S>(&self, arguments: I, limit: usize) -> Result<Captured, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = self.command(arguments);
        command.env("LC_ALL", "C");
        capture(command, limit)
    }

    /// The first line of an answer, or `None` when Git says there is none.
    pub fn answer<I, S>(&self, arguments: I) -> Result<Option<String>, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        match self.read(arguments, MAX_ANSWER_BYTES) {
            Ok(captured) => {
                let line = first_line(&captured.stdout);
                Ok((!line.is_empty()).then_some(line))
            }
            Err(GitError::Refused(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Change the repository without a terminal: `input` is its standard
    /// input, and a password prompt fails instead of hanging.
    pub fn change<I, S>(&self, arguments: I, input: &[u8]) -> Result<Vec<u8>, GitError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        let mut command = self.command(arguments);
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn()?;
        let stdin = child.stdin.take();
        let output = std::thread::scope(|scope| {
            if let Some(mut stdin) = stdin {
                // A program that stops reading early reports why on stderr.
                scope.spawn(move || {
                    let _ = stdin.write_all(input);
                });
            }
            child.wait_with_output()
        })?;
        if output.status.success() {
            Ok(output.stdout)
        } else {
            Err(GitError::Refused(first_line(&output.stderr)))
        }
    }
}

pub(crate) fn capture(mut command: Command, limit: usize) -> Result<Captured, GitError> {
    command
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (kept, errors) = std::thread::scope(|scope| {
        let errors = scope.spawn(move || {
            let mut kept = Vec::new();
            if let Some(mut stderr) = stderr {
                let _ = (&mut stderr).take(MAX_ERROR_BYTES).read_to_end(&mut kept);
                let _ = io::copy(&mut stderr, &mut io::sink());
            }
            kept
        });
        let mut kept = Vec::new();
        let read = match stdout {
            Some(stdout) => stdout
                .take(limit as u64 + 1)
                .read_to_end(&mut kept)
                .map(|_| ()),
            None => Ok(()),
        };
        // The pipe closed when `take` was dropped, so a long answer ends Git.
        (read.map(|()| kept), errors.join().unwrap_or_default())
    });
    let mut stdout = kept?;
    let truncated = stdout.len() > limit;
    stdout.truncate(limit);
    let status = child.wait()?;
    if status.success() || truncated {
        Ok(Captured { stdout, truncated })
    } else {
        Err(GitError::Refused(first_line(&errors)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_absolute_folders_of_the_search_path_are_used() {
        let folder = tempfile::tempdir().expect("a folder");
        let name = if cfg!(windows) { "git.exe" } else { "git" };
        let program = folder.path().join(name);
        std::fs::write(&program, b"").expect("a file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
                .expect("executable");
        }
        let joined = std::env::join_paths([Path::new("relative"), folder.path()])
            .expect("a search path");
        assert_eq!(find_program("git", &joined), Some(program));
        assert_eq!(find_program("git", OsStr::new("relative")), None);
        assert_eq!(find_program("git", OsStr::new("")), None);
    }

    #[test]
    fn a_repository_kept_apart_drops_the_shells_choices() {
        let program = std::env::var_os("PATH")
            .and_then(|path| find_program("git", &path))
            .expect("these tests need Git");
        let folder = tempfile::tempdir().expect("a folder");
        let mut init = Command::new(&program);
        leave_outside(&mut init);
        init.arg("-C").arg(folder.path()).args(["init", "--quiet"]);
        capture(init, MAX_ANSWER_BYTES).expect("a repository");

        let own = vec![("GIT_CONFIG_NOSYSTEM".into(), "1".into())];
        let apart = Git::open_apart(program.clone(), folder.path(), own).expect("apart");
        let command = apart.command(["status"]);
        let changed: Vec<_> = command.get_envs().collect();
        for name in OUTSIDE_VARIABLES {
            let gone = changed.contains(&(OsStr::new(name), None));
            assert!(gone, "{name} would reach the repository");
        }
        // What the caller adds itself still arrives.
        let added = (OsStr::new("GIT_CONFIG_NOSYSTEM"), Some(OsStr::new("1")));
        assert!(changed.contains(&added), "{changed:?}");

        // The person's own repositories are opened as before.
        let ordinary =
            Git::open_with(program, folder.path(), Vec::new()).expect("ordinary");
        assert_eq!(ordinary.command(["status"]).get_envs().count(), 0);
    }

    #[test]
    fn a_message_is_one_defused_line() {
        assert_eq!(
            first_line(b"\n  \nfatal: \x1b[31mbad\nmore"),
            "fatal: ·[31mbad"
        );
        assert_eq!(first_line(b""), "");
    }
}
