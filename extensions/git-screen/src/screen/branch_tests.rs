//! The branches view against real repositories.

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Mode, Severity, View};
use super::Session;

fn press(repo: &mut Repo, session: &mut Session<'_>, keys: &[Key]) {
    for key in keys {
        repo.press(session, std::slice::from_ref(key));
        session.load_view();
    }
}

fn names(session: &Session<'_>) -> Vec<String> {
    let list = &session.model.branches.list;
    list.iter().map(|branch| branch.name.clone()).collect()
}

/// Move to a branch by name.
fn select(repo: &mut Repo, session: &mut Session<'_>, name: &str) {
    press(repo, session, &[Key::Char('3'), Key::Char('g')]);
    for _ in 0..session.model.branches.list.len() {
        if session
            .model
            .branches
            .branch()
            .is_some_and(|b| b.name == name)
        {
            return;
        }
        press(repo, session, &[Key::Char('j')]);
    }
    panic!("{name} is not in {:?}", names(session));
}

fn on(repo: &Repo) -> String {
    repo.git(&["branch", "--show-current"])
}

fn done(session: &Session<'_>) {
    assert_eq!(said(session).0, Severity::Info, "{:?}", said(session));
}

/// `main` with one commit pushed, and `side` with one of its own.
fn two_branches() -> Repo {
    let repo = Repo::with_remote();
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    repo.write("side.txt", "s\n");
    repo.git(&["add", "side.txt"]);
    repo.git(&["commit", "--quiet", "-m", "Side work"]);
    repo.git(&["checkout", "--quiet", "main"]);
    repo
}

#[test]
fn a_branch_is_made_switched_to_and_both_are_undone() {
    let mut repo = two_branches();
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('3'), Key::Char('n')]);
    let mut keys: Vec<Key> = "new idea".chars().map(Key::Char).collect();
    keys.push(Key::Enter);
    press(&mut repo, &mut session, &keys);
    done(&session);
    assert_eq!(on(&repo), "new-idea");
    assert!(names(&session).contains(&"new-idea".to_owned()));
    repo.undo(&mut session);
    assert_eq!(on(&repo), "main");
    assert_eq!(repo.git(&["branch", "--list", "new-idea"]), "");

    select(&mut repo, &mut session, "side");
    assert_eq!(session.model.branches.about.only_here, 1);
    press(&mut repo, &mut session, &[Key::Char(' ')]);
    done(&session);
    assert_eq!(on(&repo), "side");
    repo.undo(&mut session);
    assert_eq!(on(&repo), "main");

    select(&mut repo, &mut session, "side");
    press(
        &mut repo,
        &mut session,
        &[Key::Char('n'), Key::Char('.'), Key::Enter],
    );
    assert_eq!(said(&session).0, Severity::Error);
    assert_eq!(on(&repo), "main");
}

#[test]
fn unsaved_changes_are_set_aside_and_brought_back() {
    let mut repo = two_branches();
    repo.write("a.txt", "staged\n");
    repo.git(&["add", "a.txt"]);
    repo.write("a.txt", "staged\nand more\n");
    repo.write("loose.txt", "loose\n");
    let mut session = repo.open();
    select(&mut repo, &mut session, "side");
    press(&mut repo, &mut session, &[Key::Char(' ')]);
    assert!(matches!(session.model.mode, Mode::Choose { .. }));
    press(&mut repo, &mut session, &[Key::Char('s')]);
    done(&session);
    assert_eq!(on(&repo), "side");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");

    repo.undo(&mut session);
    assert_eq!(on(&repo), "main");
    assert_eq!(repo.git(&["show", ":a.txt"]), "staged");
    assert_eq!(repo.read("a.txt"), "staged\nand more\n");
    assert_eq!(repo.read("loose.txt"), "loose\n");
    assert_eq!(repo.git(&["stash", "list"]), "");
}

#[test]
fn unsaved_changes_are_carried_or_the_switch_is_refused_whole() {
    let mut repo = two_branches();
    repo.write("a.txt", "mine\n");
    let mut session = repo.open();
    select(&mut repo, &mut session, "side");
    press(&mut repo, &mut session, &[Key::Char(' '), Key::Char('c')]);
    done(&session);
    assert_eq!(
        (on(&repo).as_str(), repo.read("a.txt").as_str()),
        ("side", "mine\n")
    );

    // A branch that changes the same file cannot take them along.
    repo.git(&["commit", "--quiet", "-am", "Mine on side"]);
    repo.write("a.txt", "newer\n");
    press(&mut repo, &mut session, &[Key::Char('R')]);
    select(&mut repo, &mut session, "main");
    press(&mut repo, &mut session, &[Key::Char(' '), Key::Char('c')]);
    assert_eq!(said(&session).0, Severity::Error);
    assert_eq!(
        (on(&repo).as_str(), repo.read("a.txt").as_str()),
        ("side", "newer\n")
    );
}

#[test]
fn a_remote_branch_gets_a_local_one_that_follows_it() {
    let mut repo = two_branches();
    repo.git(&["push", "--quiet", "origin", "side:shared/thing"]);
    repo.git(&["fetch", "--quiet"]);
    let mut session = repo.open();
    select(&mut repo, &mut session, "origin/shared/thing");
    press(&mut repo, &mut session, &[Key::Char(' ')]);
    done(&session);
    assert_eq!(on(&repo), "shared/thing");
    assert_eq!(
        repo.git(&["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/shared/thing"
    );
    assert!(!names(&session).contains(&"origin/shared/thing".to_owned()));
    repo.undo(&mut session);
    assert_eq!(on(&repo), "main");
    assert_eq!(repo.git(&["branch", "--list", "shared/thing"]), "");
}

#[test]
fn a_branch_is_merged_and_the_merge_undone() {
    let mut repo = two_branches();
    repo.write("main.txt", "m\n");
    repo.git(&["add", "main.txt"]);
    repo.git(&["commit", "--quiet", "-m", "Main work"]);
    let before = repo.git(&["rev-parse", "HEAD"]);
    let mut session = repo.open();
    select(&mut repo, &mut session, "side");
    press(&mut repo, &mut session, &[Key::Char('M'), Key::Char('y')]);
    done(&session);
    assert_eq!(repo.read("side.txt"), "s\n");
    select(&mut repo, &mut session, "side");
    assert!(session.model.branches.branch().is_some_and(|b| b.merged));
    repo.undo(&mut session);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
    assert!(!repo.work().join("side.txt").exists());
}

#[test]
fn deleted_and_tidied_branches_come_back_with_their_upstream() {
    let mut repo = two_branches();
    repo.git(&["push", "--quiet", "-u", "origin", "side"]);
    repo.git(&["branch", "finished"]);
    let tip = repo.git(&["rev-parse", "side"]);
    let mut session = repo.open();
    select(&mut repo, &mut session, "side");
    press(&mut repo, &mut session, &[Key::Char('d'), Key::Char('y')]);
    done(&session);
    assert_eq!(repo.git(&["branch", "--list", "side"]), "");
    repo.undo(&mut session);
    assert_eq!(repo.git(&["rev-parse", "side"]), tip);
    assert_eq!(
        repo.git(&["rev-parse", "--abbrev-ref", "side@{upstream}"]),
        "origin/side"
    );

    press(&mut repo, &mut session, &[Key::Char('D'), Key::Char('y')]);
    done(&session);
    assert_eq!(
        repo.git(&["branch", "--format=%(refname:short)"]),
        "main\nside"
    );
    repo.undo(&mut session);
    assert_eq!(
        repo.git(&["branch", "--list", "finished"]).trim(),
        "finished"
    );
}

#[test]
fn a_branch_starts_at_a_commit_of_the_history() {
    let mut repo = two_branches();
    repo.git(&["commit", "--quiet", "--allow-empty", "-m", "Later"]);
    let first = repo.git(&["rev-parse", "HEAD~1"]);
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('2')]);
    session.load_view();
    press(
        &mut repo,
        &mut session,
        &[Key::Char('j'), Key::Char('n'), Key::Char('x'), Key::Enter],
    );
    done(&session);
    assert_eq!(session.model.view, View::History);
    assert_eq!(on(&repo), "x");
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), first);
}

#[test]
fn a_step_is_left_alone_once_something_else_is_checked_out() {
    let mut repo = two_branches();
    let mut session = repo.open();
    select(&mut repo, &mut session, "side");
    press(&mut repo, &mut session, &[Key::Char(' ')]);
    repo.git(&["checkout", "--quiet", "main"]);
    press(&mut repo, &mut session, &[Key::Char('R'), Key::Char('z')]);
    press(&mut repo, &mut session, &[Key::Enter]);
    assert!(
        said(&session).1.contains("no longer on side"),
        "{:?}",
        said(&session)
    );
    assert_eq!(on(&repo), "main");
    assert!(matches!(
        session.model.steps.last().map(|step| step.record.title()),
        Some(title) if title == "switched to side"
    ));
}
