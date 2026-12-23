//! Whole journeys through the screen: keys go in, a real repository changes.

use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::keys::Key;
use super::model::{Mode, Section, Severity};
use super::{typed, Handover, Session};
use crate::command::HostFacts;
use crate::git::{find_program, Git};
use crate::status::RepoPath;

pub(super) const HOST: HostFacts = HostFacts {
    enabled: || true,
    present_help: str::to_owned,
    open_file: |_, _| Ok(()),
    practice_home: || None,
};

/// Runs what would take the terminal, without one.
#[derive(Default)]
pub(super) struct Captured {
    ran: Vec<String>,
}

impl Handover for Captured {
    fn run(&mut self, mut command: Command) -> io::Result<bool> {
        self.ran.push(typed(&command));
        Ok(command.stdin(Stdio::null()).output()?.status.success())
    }
}

/// A repository of its own, away from this machine's Git configuration.
pub(super) struct Repo {
    pub(super) home: tempfile::TempDir,
    program: PathBuf,
    terminal: Captured,
}

impl Repo {
    pub(super) fn new() -> Self {
        let program = std::env::var_os("PATH")
            .and_then(|path| find_program("git", &path))
            .expect("these tests need Git");
        let home = tempfile::tempdir().expect("a folder");
        fs::write(
            home.path().join(".gitconfig"),
            "[user]\n\tname = Test\n\temail = test@example.invalid\n\
             [init]\n\tdefaultBranch = main\n\
             [commit]\n\tgpgsign = false\n\
             [core]\n\tautocrlf = false\n",
        )
        .expect("a configuration");
        let repo = Self {
            home,
            program,
            terminal: Captured::default(),
        };
        fs::create_dir(repo.work()).expect("a folder");
        repo.git(&["init", "--quiet"]);
        repo
    }

    /// With one commit pushed to a bare repository beside it.
    pub(super) fn with_remote() -> Self {
        let repo = Self::new();
        let remote = repo.home.path().join("remote.git");
        repo.git_in(
            repo.home.path(),
            &["init", "--quiet", "--bare", "remote.git"],
        );
        repo.write("a.txt", "one\n");
        repo.git(&["add", "a.txt"]);
        repo.git(&["commit", "--quiet", "-m", "First"]);
        repo.git(&["remote", "add", "origin", &remote.to_string_lossy()]);
        repo.git(&["push", "--quiet", "-u", "origin", "main"]);
        repo
    }

    pub(super) fn work(&self) -> PathBuf {
        self.home.path().join("work")
    }

    fn environment(&self) -> Vec<(OsString, OsString)> {
        let global = self.home.path().join(".gitconfig");
        [
            ("HOME", self.home.path().as_os_str().to_owned()),
            ("GIT_CONFIG_GLOBAL", global.into_os_string()),
            ("GIT_CONFIG_NOSYSTEM", "1".into()),
        ]
        .into_iter()
        .map(|(name, value)| (OsString::from(name), value))
        .collect()
    }

    pub(super) fn git_in(&self, folder: &Path, arguments: &[&str]) -> String {
        let output = Command::new(&self.program)
            .arg("-C")
            .arg(folder)
            .args(arguments)
            .envs(self.environment())
            .stdin(Stdio::null())
            .output()
            .expect("Git runs");
        String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_owned()
    }

    pub(super) fn git(&self, arguments: &[&str]) -> String {
        self.git_in(&self.work(), arguments)
    }

    pub(super) fn write(&self, name: &str, content: &str) {
        fs::write(self.work().join(name), content).expect("a file");
    }

    pub(super) fn read(&self, name: &str) -> String {
        fs::read_to_string(self.work().join(name)).unwrap_or_default()
    }

    pub(super) fn open(&self) -> Session<'static> {
        let git = Git::open_with(self.program.clone(), &self.work(), self.environment())
            .expect("a repository");
        Session::new(git, &HOST)
    }

    pub(super) fn press(&mut self, session: &mut Session<'_>, keys: &[Key]) {
        for key in keys {
            if let Some(effect) = session.model.key(key.clone()) {
                session.perform(effect, &mut self.terminal);
                session.load_diff(false);
            } else {
                session.load_diff(false);
            }
        }
    }

    /// Move the cursor to a file in a section.
    pub(super) fn select(
        &mut self,
        session: &mut Session<'_>,
        section: Section,
        name: &str,
    ) {
        let wanted = Some((section, RepoPath::new(name)));
        session.model.selected = 0;
        for _ in 0..session.model.rows.len() {
            if session.model.shown() == wanted {
                break;
            }
            self.press(session, &[Key::Down]);
        }
        assert_eq!(session.model.shown(), wanted);
        session.load_diff(false);
    }

    pub(super) fn commit(&mut self, session: &mut Session<'_>, title: &str) {
        let mut keys = vec![Key::Char('c')];
        keys.extend(title.chars().map(Key::Char));
        keys.push(Key::Control('s'));
        self.press(session, &keys);
    }

    /// z, choose the newest step, agree.
    pub(super) fn undo(&mut self, session: &mut Session<'_>) {
        self.press(session, &[Key::Char('z'), Key::Enter]);
        assert!(
            matches!(session.model.mode, Mode::Confirm { .. }),
            "{:?}",
            session.model.notice
        );
        self.press(session, &[Key::Char('y')]);
    }
}

pub(super) fn said(session: &Session<'_>) -> (Severity, String) {
    let notice = session.model.notice.clone().expect("a notice");
    (notice.severity, notice.text)
}

#[test]
fn open_stage_commit_push_and_undo() {
    let mut repo = Repo::with_remote();
    repo.write("a.txt", "one\ntwo\n");
    repo.write("new.txt", "fresh\n");
    let mut session = repo.open();
    repo.select(&mut session, Section::Changes, "a.txt");
    assert!(session
        .model
        .diff
        .lines
        .iter()
        .any(|line| line.text == "+two"));

    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "a.txt");

    repo.commit(&mut session, "Add two");
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Add two");
    assert_eq!(session.model.status.ahead, 1);
    assert_eq!(session.model.draft, "");

    repo.undo(&mut session);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "First");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "a.txt");

    repo.commit(&mut session, "Again");
    repo.press(&mut session, &[Key::Char('P')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    let remote = repo.home.path().join("remote.git");
    assert_eq!(repo.git_in(&remote, &["log", "-1", "--format=%s"]), "Again");
    assert_eq!(session.model.status.ahead, 0);

    // A pushed commit is reversed with a new one, not rewritten.
    repo.undo(&mut session);
    assert_eq!(
        repo.git(&["log", "--format=%s"]),
        "Revert \"Again\"\nAgain\nFirst"
    );
    assert_eq!(repo.read("a.txt"), "one\n");
    assert_eq!(repo.read("new.txt"), "fresh\n");
}

#[test]
fn discarded_work_and_deleted_files_come_back() {
    let mut repo = Repo::with_remote();
    repo.write("a.txt", "one\nmine\n");
    repo.write(".env", "SECRET=1\n");
    let mut session = repo.open();
    assert_eq!(session.model.findings.secrets, [RepoPath::new(".env")]);

    repo.select(&mut session, Section::Changes, "a.txt");
    repo.press(&mut session, &[Key::Char('d'), Key::Char('y')]);
    assert_eq!(repo.read("a.txt"), "one\n");
    repo.select(&mut session, Section::Changes, ".env");
    repo.press(&mut session, &[Key::Char('d'), Key::Char('y')]);
    assert!(!repo.work().join(".env").exists());

    repo.undo(&mut session);
    assert_eq!(repo.read(".env"), "SECRET=1\n");
    // The journal survives closing the screen.
    let mut session = repo.open();
    repo.undo(&mut session);
    assert_eq!(repo.read("a.txt"), "one\nmine\n");
    assert!(session.model.steps.is_empty());
}

#[test]
fn undo_says_when_it_would_replace_newer_work_and_keeps_it() {
    let mut repo = Repo::with_remote();
    repo.write("a.txt", "older edit\n");
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char('d'), Key::Char('y')]);
    repo.write("a.txt", "newer edit\n");

    repo.press(&mut session, &[Key::Char('z'), Key::Enter]);
    assert!(matches!(
        &session.model.mode,
        Mode::Confirm { detail, .. } if detail.iter().any(|line| line.contains("changed since"))
    ));
    repo.press(&mut session, &[Key::Char('y')]);
    assert_eq!(repo.read("a.txt"), "older edit\n");
    repo.undo(&mut session);
    assert_eq!(repo.read("a.txt"), "newer edit\n");
}

#[test]
fn undoing_a_stage_restores_exactly_what_was_staged_before() {
    let mut repo = Repo::with_remote();
    repo.write("a.txt", "two\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", "three\n");
    let mut session = repo.open();
    repo.select(&mut session, Section::Changes, "a.txt");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(repo.git(&["show", ":a.txt"]), "three");
    repo.undo(&mut session);
    assert_eq!(repo.git(&["show", ":a.txt"]), "two");
    assert_eq!(repo.read("a.txt"), "three\n");
}

#[test]
fn deletions_and_new_files_are_staged_and_the_stage_is_undone() {
    let mut repo = Repo::with_remote();
    fs::remove_file(repo.work().join("a.txt")).expect("removed");
    repo.write("é new.txt", "x\n");
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char('a')]);
    assert_eq!(
        repo.git(&[
            "-c",
            "core.quotePath=false",
            "diff",
            "--cached",
            "--name-status"
        ]),
        "D\ta.txt\nA\té new.txt"
    );
    repo.undo(&mut session);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    assert!(!repo.work().join("a.txt").exists());
    assert_eq!(repo.read("é new.txt"), "x\n");
}

#[test]
fn a_secret_in_a_staged_file_is_named_even_with_an_unusual_name() {
    let mut repo = Repo::with_remote();
    repo.write("clé config.txt", &format!("key = AKIA{}\n", "Q".repeat(16)));
    let mut session = repo.open();
    assert!(session.model.findings.secrets.is_empty());
    repo.press(&mut session, &[Key::Char('a')]);
    assert_eq!(
        session.model.findings.secrets,
        [RepoPath::new("clé config.txt")]
    );
}

#[test]
fn the_last_commit_is_changed_only_before_it_is_pushed() {
    let mut repo = Repo::with_remote();
    repo.write("a.txt", "two\n");
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char('a')]);
    repo.commit(&mut session, "Typo");

    repo.press(&mut session, &[Key::Char('A')]);
    repo.press(&mut session, &[Key::Char('!'), Key::Control('s')]);
    assert_eq!(repo.git(&["log", "--format=%s"]), "Typo!\nFirst");
    repo.undo(&mut session);
    assert_eq!(repo.git(&["log", "--format=%s"]), "Typo\nFirst");

    repo.press(&mut session, &[Key::Char('P'), Key::Char('A')]);
    assert!(
        said(&session).1.contains("already pushed"),
        "{:?}",
        said(&session)
    );
    assert_eq!(session.model.mode, Mode::Browse);
}

#[test]
fn a_pull_moves_forward_and_can_be_undone() {
    let mut repo = Repo::with_remote();
    repo.git_in(
        repo.home.path(),
        &["clone", "--quiet", "remote.git", "other"],
    );
    let other = repo.home.path().join("other");
    fs::write(other.join("b.txt"), "theirs\n").expect("a file");
    repo.git_in(&other, &["add", "b.txt"]);
    repo.git_in(&other, &["commit", "--quiet", "-m", "Theirs"]);
    repo.git_in(&other, &["push", "--quiet"]);

    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char('p')]);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Theirs");
    repo.undo(&mut session);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "First");
    assert_eq!(session.model.status.behind, 1);
}

#[test]
fn before_the_first_commit_staging_and_undoing_work() {
    let mut repo = Repo::new();
    repo.write("start.txt", "hello\n");
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char(' ')]);
    assert!(session.model.status.has_staged());
    repo.press(&mut session, &[Key::Char(' ')]);
    assert!(!session.model.status.has_staged());
    repo.press(&mut session, &[Key::Char(' ')]);
    repo.commit(&mut session, "Start");
    assert_eq!(repo.git(&["log", "--format=%s"]), "Start");
    repo.press(&mut session, &[Key::Char('P')]);
    assert!(
        said(&session).1.contains("no remote"),
        "{:?}",
        said(&session)
    );
    repo.undo(&mut session);
    assert_eq!(session.model.status.commit, None);
    assert!(session.model.status.has_staged());
    assert_eq!(repo.read("start.txt"), "hello\n");
}

#[test]
fn a_conflict_is_shown_and_solved() {
    let mut repo = Repo::with_remote();
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    repo.write("a.txt", "side\n");
    repo.git(&["commit", "--quiet", "-am", "Side"]);
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write("a.txt", "main\n");
    repo.git(&["commit", "--quiet", "-am", "Main"]);
    repo.git(&["merge", "side"]);

    let mut session = repo.open();
    assert_eq!(session.model.findings.unfinished, Some("merge"));
    assert!(session.model.status.has_conflicts());
    repo.press(&mut session, &[Key::Char('c')]);
    assert_eq!(session.model.mode, Mode::Browse);
    repo.press(&mut session, &[Key::Char(' ')]);
    assert!(matches!(session.model.mode, Mode::Confirm { .. }));
    repo.press(&mut session, &[Key::Char('n')]);
    assert!(session.model.status.has_conflicts());

    repo.write("a.txt", "both\n");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert!(!session.model.status.has_conflicts());
    // The message Git prepared is there to be kept.
    repo.press(&mut session, &[Key::Char('c'), Key::Control('s')]);
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]),
        "Merge branch 'side'"
    );
    // Moving the branch back would lose the merge, so it is not offered.
    assert!(session.model.steps.is_empty());
}

#[test]
fn a_damaged_journal_is_set_aside_and_never_overwritten() {
    let mut repo = Repo::with_remote();
    let folder = repo.work().join(".git/automexia");
    fs::create_dir_all(&folder).expect("a folder");
    fs::write(folder.join("undo.json"), "{not a journal").expect("a file");
    repo.write("a.txt", "two\n");
    let mut session = repo.open();
    assert!(
        said(&session).1.contains("could not be read"),
        "{:?}",
        said(&session)
    );
    assert_eq!(
        fs::read_to_string(folder.join("undo.unreadable")).expect("kept"),
        "{not a journal"
    );
    repo.press(&mut session, &[Key::Char('a')]);
    assert_eq!(repo.open().model.steps.len(), 1);
}

#[test]
fn what_the_screen_keeps_is_forgotten_only_after_yes() {
    let mut repo = Repo::with_remote();
    let folder = repo.work().join(".git/automexia");
    repo.write("a.txt", "two\n");
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char('a'), Key::Char('c')]);
    session.model.key(Key::Char('s'));
    repo.press(&mut session, &[Key::Control('s')]);
    repo.write("a.txt", "three\n");
    repo.press(
        &mut session,
        &[Key::Char('R'), Key::Char('a'), Key::Char('c')],
    );
    session.model.key(Key::Char('k'));
    repo.press(&mut session, &[Key::Escape]);
    fs::write(folder.join("undo.unreadable"), "old").expect("a file");
    let kept = ["undo.json", "commit-draft", "commit-message"];
    assert!(kept.iter().all(|name| folder.join(name).exists()));
    let history = repo.git(&["log", "--format=%H"]);

    repo.press(
        &mut session,
        &[Key::Char('z'), Key::Char('x'), Key::Char('n')],
    );
    assert!(matches!(session.model.mode, Mode::Timeline { .. }));
    assert!(kept.iter().all(|name| folder.join(name).exists()));

    repo.press(&mut session, &[Key::Char('x'), Key::Char('y')]);
    assert_eq!(said(&session).0, Severity::Info);
    assert!(session.model.steps.is_empty() && session.model.draft.is_empty());
    for name in kept.iter().chain(&["undo.unreadable"]) {
        assert!(!folder.join(name).exists(), "{name}");
    }
    // Files and history are as they were.
    assert_eq!(repo.read("a.txt"), "three\n");
    assert_eq!(repo.git(&["log", "--format=%H"]), history);
    assert!(repo.open().model.steps.is_empty());
}

#[cfg(unix)]
#[test]
fn a_saved_copy_is_never_written_outside_the_repository() {
    use std::os::unix::fs::symlink;
    let mut repo = Repo::with_remote();
    let outside = repo.home.path().join("outside");
    fs::create_dir_all(repo.work().join("folder")).expect("a folder");
    fs::create_dir_all(&outside).expect("a folder");
    repo.write("folder/note.txt", "mine\n");
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char('d'), Key::Char('y')]);
    // The folder is now a link that leads out of the repository.
    let _ = fs::remove_dir_all(repo.work().join("folder"));
    symlink(&outside, repo.work().join("folder")).expect("a link");
    repo.press(&mut session, &[Key::Char('z'), Key::Enter]);
    assert_eq!(said(&session).0, Severity::Error);
    assert!(!outside.join("note.txt").exists());
}

#[cfg(unix)]
#[test]
fn a_failing_hook_keeps_the_message() {
    use std::os::unix::fs::PermissionsExt;
    let mut repo = Repo::with_remote();
    let hook = repo.work().join(".git/hooks/pre-commit");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").expect("a hook");
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).expect("runnable");
    repo.write("a.txt", "two\n");
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char('a')]);
    repo.commit(&mut session, "Blocked");
    assert_eq!(said(&session).0, Severity::Error);
    assert_eq!(repo.git(&["log", "--format=%s"]), "First");
    assert_eq!(repo.open().model.draft, "Blocked");
}

#[cfg(unix)]
#[test]
fn odd_names_are_taken_literally_and_modes_and_links_survive() {
    use std::os::unix::fs::{symlink, PermissionsExt};
    let mut repo = Repo::with_remote();
    for name in ["*", ":(top)x", "with space é.txt", "-n"] {
        repo.write(name, "new\n");
    }
    repo.write("run.sh", "#!/bin/sh\n");
    fs::set_permissions(
        repo.work().join("run.sh"),
        fs::Permissions::from_mode(0o755),
    )
    .expect("runnable");
    symlink("a.txt", repo.work().join("link")).expect("a link");

    let mut session = repo.open();
    repo.select(&mut session, Section::Changes, "*");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "*");
    for name in ["run.sh", "link", ":(top)x", "-n"] {
        repo.select(&mut session, Section::Changes, name);
        repo.press(&mut session, &[Key::Char('d'), Key::Char('y')]);
        assert!(repo.work().join(name).symlink_metadata().is_err(), "{name}");
        repo.undo(&mut session);
    }
    assert_eq!(repo.read(":(top)x"), "new\n");
    let mode = fs::metadata(repo.work().join("run.sh")).expect("a file");
    assert_eq!(mode.permissions().mode() & 0o111, 0o111);
    assert_eq!(
        fs::read_link(repo.work().join("link")).expect("a link"),
        Path::new("a.txt")
    );
}
