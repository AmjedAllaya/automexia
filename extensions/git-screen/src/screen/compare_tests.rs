//! Two branches compared, against real repositories.

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Mode, Severity};
use super::view::render;
use super::Session;
use crate::compare::{Look, MAX_FILES};
use crate::diff::LineKind;
use crate::text::width;

fn press(repo: &mut Repo, session: &mut Session<'_>, keys: &[Key]) {
    for key in keys {
        repo.press(session, std::slice::from_ref(key));
        session.load_view();
    }
}

/// Mark or choose a branch by name.
fn mark(repo: &mut Repo, session: &mut Session<'_>, name: &str) {
    press(repo, session, &[Key::Char('3'), Key::Char('g')]);
    for _ in 0..session.model.branches.list.len() {
        let here = session.model.branches.branch();
        if here.is_some_and(|branch| branch.name == name) {
            press(repo, session, &[Key::Char('=')]);
            return;
        }
        press(repo, session, &[Key::Char('j')]);
    }
    panic!("{name} is not listed");
}

fn commit_all(repo: &Repo, message: &str) {
    repo.git(&["add", "--all"]);
    repo.git(&["commit", "--quiet", "-m", message]);
}

/// Two attempts from `main`: both change `a.txt`, each adds its own file.
fn two_attempts() -> Repo {
    let repo = Repo::new();
    repo.write("a.txt", "from main\n");
    commit_all(&repo, "Start");
    repo.git(&["checkout", "--quiet", "-b", "one"]);
    repo.write("a.txt", "from one\n");
    repo.write("only one.txt", "1\n");
    commit_all(&repo, "First attempt");
    repo.git(&["checkout", "--quiet", "main"]);
    repo.git(&["checkout", "--quiet", "-b", "two"]);
    repo.write("a.txt", "from two\n");
    commit_all(&repo, "Second attempt");
    repo.write("[2].txt", "2\n");
    commit_all(&repo, "Its own file");
    repo.git(&["checkout", "--quiet", "main"]);
    repo
}

fn compared<'a>(session: &'a Session<'_>) -> &'a super::compare::Shown {
    match &session.model.mode {
        Mode::Compare(shown) => shown,
        other => panic!("{other:?}: {:?}", said(session)),
    }
}

fn added(session: &Session<'_>) -> Vec<String> {
    let lines = &compared(session).diff.lines;
    lines
        .iter()
        .filter(|line| line.kind == LineKind::Added)
        .map(|line| line.text.clone())
        .collect()
}

#[test]
fn two_attempts_are_set_beside_each_other_without_touching_either() {
    let mut repo = two_attempts();
    let before = repo.git(&["for-each-ref"]);
    let mut session = repo.open();
    mark(&mut repo, &mut session, "one");
    assert_eq!(said(&session).0, Severity::Info);
    mark(&mut repo, &mut session, "two");

    let shown = compared(&session);
    let [first, second] = &shown.comparison.sides;
    assert_eq!((first.name.as_str(), first.commits), ("one", 1));
    assert_eq!((second.name.as_str(), second.commits), ("two", 2));
    let files: Vec<_> = shown
        .comparison
        .files
        .iter()
        .map(|file| (file.path.shown(), file.by_both()))
        .collect();
    // What both changed leads, then the first's, then the second's.
    assert_eq!(
        files,
        [
            ("a.txt".to_owned(), true),
            ("only one.txt".to_owned(), false),
            ("[2].txt".to_owned(), false),
        ]
    );
    assert!(added(&session).iter().any(|line| line.contains("from one")));
    press(&mut repo, &mut session, &[Key::Char('2')]);
    assert!(added(&session).iter().any(|line| line.contains("from two")));
    press(&mut repo, &mut session, &[Key::Char('=')]);
    let between = &compared(&session).diff.lines;
    assert!(between
        .iter()
        .any(|line| line.kind == LineKind::Removed && line.text.contains("from one")));
    assert!(added(&session).iter().any(|line| line.contains("from two")));

    // The second attempt left the first one's own file alone.
    press(&mut repo, &mut session, &[Key::Char('j'), Key::Char('2')]);
    assert!(compared(&session).diff.lines[0]
        .text
        .contains("two did not change this file"));
    press(&mut repo, &mut session, &[Key::Char('1')]);
    assert_eq!(compared(&session).look, Look::First);
    assert_eq!(added(&session).len(), 1);

    // A name that looks like a pattern is that file only.
    press(&mut repo, &mut session, &[Key::Char('j'), Key::Char('2')]);
    assert_eq!(added(&session).len(), 1);

    // Reading scrolls the change; esc goes to the files, then to the branches.
    press(&mut repo, &mut session, &[Key::Enter, Key::Char('j')]);
    assert!(compared(&session).reading);
    press(&mut repo, &mut session, &[Key::Escape]);
    assert!(!compared(&session).reading);
    press(&mut repo, &mut session, &[Key::Escape]);
    assert!(matches!(session.model.mode, Mode::Browse));
    assert_eq!(session.model.branches.marked, None);
    assert_eq!(repo.git(&["for-each-ref"]), before);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
}

#[test]
fn a_mark_is_taken_back_and_unrelated_branches_are_refused() {
    let mut repo = two_attempts();
    repo.git(&["checkout", "--quiet", "--orphan", "elsewhere"]);
    commit_all(&repo, "Unrelated");
    repo.git(&["checkout", "--quiet", "main"]);
    let mut session = repo.open();
    mark(&mut repo, &mut session, "one");
    press(&mut repo, &mut session, &[Key::Char('=')]);
    assert_eq!(session.model.branches.marked, None);
    assert!(matches!(session.model.mode, Mode::Browse));
    mark(&mut repo, &mut session, "one");
    press(&mut repo, &mut session, &[Key::Escape]);
    assert_eq!(session.model.branches.marked, None);

    mark(&mut repo, &mut session, "one");
    mark(&mut repo, &mut session, "elsewhere");
    assert!(matches!(session.model.mode, Mode::Browse));
    assert_eq!(said(&session).0, Severity::Error);
    assert!(said(&session).1.contains("that both have"));

    // A marked branch that goes away takes the mark with it.
    mark(&mut repo, &mut session, "one");
    repo.git(&["branch", "--quiet", "-D", "one"]);
    press(&mut repo, &mut session, &[Key::Char('R')]);
    assert_eq!(session.model.branches.marked, None);
}

#[test]
fn a_branch_that_holds_the_other_compares_with_nothing_on_one_side() {
    let mut repo = two_attempts();
    let mut session = repo.open();
    mark(&mut repo, &mut session, "main");
    mark(&mut repo, &mut session, "one");
    let comparison = &compared(&session).comparison;
    assert_eq!(comparison.sides[0].commits, 0);
    assert_eq!(comparison.sides[1].commits, 1);
    assert!(comparison.files.iter().all(|file| !file.by_both()));
    assert!(!comparison.cut);
    assert!(comparison.files.len() < MAX_FILES);
}

/// The screen as text, checked to fit its pane.
fn drawn(session: &mut Session<'_>, columns: usize) -> String {
    let frame = render(&mut session.model, columns, 20);
    let lines: Vec<String> = frame
        .lines
        .iter()
        .map(|line| line.iter().map(|(_, text)| text.as_str()).collect())
        .collect();
    assert!(lines.len() <= 20);
    for line in &lines {
        assert!(width(line) <= columns, "{line:?} is wider than {columns}");
    }
    lines.join("\n")
}

#[test]
fn the_comparison_is_drawn_side_by_side_or_one_at_a_time() {
    let mut repo = two_attempts();
    let mut session = repo.open();
    mark(&mut repo, &mut session, "one");
    assert!(drawn(&mut session, 100).contains("= one"));
    mark(&mut repo, &mut session, "two");

    let wide = drawn(&mut session, 120);
    assert!(wide.contains("1 one: 1 commit, 2 files, +2 −1"), "{wide}");
    assert!(wide.contains("2 two: 2 commits, 2 files, +2 −1"), "{wide}");
    assert!(wide.contains("1 file was changed by both, listed first."));
    assert!(wide.contains("▸ 1 2 a.txt"), "{wide}");
    assert!(wide.contains("What 1 (one) did"));
    assert!(wide.contains("from one"));

    // A narrow pane shows the files, then the change.
    let narrow = drawn(&mut session, 50);
    assert!(narrow.contains("▸ 1 2 a.txt") && !narrow.contains("from one"));
    press(&mut repo, &mut session, &[Key::Enter]);
    let narrow = drawn(&mut session, 50);
    assert!(narrow.contains("from one") && !narrow.contains("only one.txt"));
    assert!(narrow.contains("esc files"));
    drawn(&mut session, 12);
}
