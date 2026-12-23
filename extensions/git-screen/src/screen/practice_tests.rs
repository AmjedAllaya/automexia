//! Every exercise the practice repository offers, done with its keys.

use std::fs;

use super::journey_tests::{said, Captured, HOST};
use super::keys::Key;
use super::model::{Mode, Section, Severity};
use super::{view, Session};
use crate::git::{find_program, Git, MAX_ANSWER_BYTES};
use crate::practice::Practice;
use crate::status::RepoPath;

struct Player {
    home: tempfile::TempDir,
    git: Git,
    session: Session<'static>,
    terminal: Captured,
    /// Removes its folder when the player is dropped.
    _practice: Practice,
}

impl Player {
    fn new() -> Self {
        let program = std::env::var_os("PATH")
            .and_then(|path| find_program("git", &path))
            .expect("these tests need Git");
        let home = tempfile::tempdir().expect("a folder");
        let practice =
            Practice::create(program, Some(home.path())).expect("a practice repository");
        let git = practice.git();
        let session = Session::new(git.clone(), &HOST).practising();
        Self {
            home,
            git,
            session,
            terminal: Captured::default(),
            _practice: practice,
        }
    }

    fn ask(&self, arguments: &[&str]) -> String {
        let answer = self
            .git
            .read(arguments, MAX_ANSWER_BYTES)
            .expect("Git answers");
        String::from_utf8_lossy(&answer.stdout)
            .trim_end()
            .to_owned()
    }

    fn press(&mut self, keys: &[Key]) {
        for key in keys {
            if let Some(effect) = self.session.model.key(key.clone()) {
                self.session.perform(effect, &mut self.terminal);
            }
            self.session.load_diff(false);
            self.session.load_view();
        }
    }

    fn letters(&mut self, letters: &str) {
        let keys: Vec<_> = letters.chars().map(Key::Char).collect();
        self.press(&keys);
    }

    /// Move to a changed file.
    fn select(&mut self, name: &str) {
        let wanted = Some((Section::Changes, RepoPath::new(name)));
        self.letters("1");
        self.session.model.selected = 0;
        self.session.load_diff(false);
        for _ in 0..self.session.model.rows.len() {
            if self.session.model.shown() == wanted {
                break;
            }
            self.press(&[Key::Down]);
        }
        assert_eq!(self.session.model.shown(), wanted);
    }

    /// Move to the file that is in conflict.
    fn select_conflict(&mut self) {
        self.letters("1");
        self.session.model.selected = 0;
        for _ in 0..self.session.model.rows.len() {
            if self
                .session
                .model
                .entry()
                .is_some_and(|entry| entry.conflicted)
            {
                break;
            }
            self.press(&[Key::Down]);
        }
        self.session.load_diff(false);
    }

    fn agree(&mut self) {
        assert!(
            matches!(self.session.model.mode, Mode::Confirm { .. }),
            "{:?} {:?}",
            self.session.model.mode,
            self.session.model.notice
        );
        self.letters("y");
    }

    fn file(&self, name: &str) -> String {
        fs::read_to_string(self.git.root().join(name)).unwrap_or_default()
    }

    fn screen(&mut self) -> String {
        let frame = view::render(&mut self.session.model, 100, 40);
        format!("{frame:?}")
    }
}

#[test]
fn it_starts_with_something_of_every_kind_to_look_at() {
    let player = Player::new();
    let status = &player.session.model.status;
    assert_eq!((status.ahead, status.behind), (0, 1));
    assert_eq!(
        player.ask(&["diff", "--cached", "--name-only"]),
        "notes.txt"
    );
    assert_eq!(player.ask(&["diff", "--name-only"]), "cart.py");
    assert_eq!(
        player.ask(&["ls-files", "--others"]),
        ".env.local\ncoupons.txt"
    );
    assert_eq!(player.ask(&["stash", "list"]).lines().count(), 1);
    assert_eq!(
        player.ask(&["branch", "--format=%(refname:short)"]),
        "feature/discount\nmain"
    );
    let findings = &player.session.model.findings;
    let warned = &findings.secrets;
    assert_eq!(warned, &[RepoPath::new(".env.local")], "{findings:?}");
    let (severity, text) = said(&player.session);
    assert_eq!(severity, Severity::Info);
    assert!(text.starts_with("Practice only"), "{text}");
    // Nothing of this machine's settings or hooks is in it.
    assert_eq!(
        player.ask(&["config", "user.email"]),
        "practice@example.invalid"
    );
    let hooks = player.git.git_dir().join("hooks");
    assert_eq!(fs::read_dir(hooks).map_or(0, Iterator::count), 0);
    let authors = player.ask(&["log", "--all", "--format=%ae %ce"]);
    for word in authors.split_whitespace() {
        assert!(word.ends_with("@example.invalid"), "{word}");
    }
}

#[test]
fn every_exercise_can_be_done_with_its_keys() {
    let mut player = Player::new();

    // 1: stage only some lines of a file.
    player.select("cart.py");
    player.press(&[Key::Enter]);
    player.letters("a ");
    player.press(&[Key::Escape]);
    let staged = player.ask(&["diff", "--cached", "--", "cart.py"]);
    assert!(staged.contains("if price >= 0"), "{staged}");
    assert!(!staged.contains("default=None"), "{staged}");

    // 2: commit.
    player.letters("cKeep prices positive");
    player.press(&[Key::Control('s')]);
    assert_eq!(
        player.ask(&["log", "-1", "--format=%s"]),
        "Keep prices positive"
    );

    // 3: throw a change away and bring it back.
    player.select("cart.py");
    player.letters("d");
    player.agree();
    assert!(!player.file("cart.py").contains("default=None"));
    player.letters("z");
    player.press(&[Key::Enter]);
    player.agree();
    assert!(player.file("cart.py").contains("default=None"));

    // 4: get the teammate's commit, then send yours.
    player.letters("pr");
    assert!(player.file("README.md").contains("nine to five"));
    assert_eq!(player.session.model.status.behind, 0);
    player.letters("P");
    assert_eq!(
        player.session.model.status.ahead,
        0,
        "{:?}",
        said(&player.session)
    );
    assert!(player.file("cart.py").contains("default=None"));

    // 5: bring back what was set aside.
    player.letters("4 ");
    assert!(player.file("ideas.md").contains("Gift cards"));

    // 6: merge the branch that conflicts, solve it and finish.
    player.letters("3");
    for _ in 0..player.session.model.branches.list.len() {
        let chosen = player.session.model.branches.branch();
        if chosen.is_some_and(|branch| branch.name == "feature/discount") {
            break;
        }
        player.press(&[Key::Down]);
    }
    player.letters("M");
    if matches!(player.session.model.mode, Mode::Confirm { .. }) {
        player.agree();
    }
    assert!(player.session.model.status.has_conflicts());
    player.select_conflict();
    player.press(&[Key::Enter]);
    player.letters("t ");
    assert!(
        !player.session.model.status.has_conflicts(),
        "{:?}",
        said(&player.session)
    );
    player.press(&[Key::Escape]);
    player.letters("C");
    player.press(&[Key::Control('s')]);
    assert!(player.file("prices.txt").contains("cheese  3.50"));
    assert_eq!(
        player.ask(&["log", "-1", "--format=%p"]).split(' ').count(),
        2
    );

    // 7: search the history.
    player.letters("2/Raise");
    player.press(&[Key::Enter]);
    assert!(player.screen().contains("Raise the price of cheese"));
}

#[test]
fn the_exercises_are_listed_with_the_keys_only_here() {
    let mut player = Player::new();
    player.letters("?");
    let shown = player.screen();
    assert!(shown.contains("Things to try"), "{shown}");
    assert!(shown.contains("feature/discount"), "{shown}");

    player.session.model.practice = false;
    assert!(!player.screen().contains("Things to try"));
}

#[test]
fn the_folder_is_gone_afterwards() {
    let player = Player::new();
    let root = player.git.root().to_owned();
    assert!(root.is_dir());
    let Player {
        home, _practice, ..
    } = player;
    drop(_practice);
    assert!(!root.exists());
    assert_eq!(fs::read_dir(home.path()).expect("the home").count(), 0);
}
