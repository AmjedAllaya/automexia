//! Journeys that set changes aside, bring them back and copy commits.

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Severity, View};
use super::Session;

fn press(repo: &mut Repo, session: &mut Session<'_>, keys: &[Key]) {
    for key in keys {
        repo.press(session, std::slice::from_ref(key));
        session.load_view();
    }
}

fn done(session: &Session<'_>) {
    assert_eq!(said(session).0, Severity::Info, "{:?}", said(session));
}

fn listed(repo: &Repo) -> String {
    repo.git(&["stash", "list", "--format=%gs"])
}

/// One changed file and one new one.
fn changed() -> Repo {
    let repo = Repo::with_remote();
    repo.write("a.txt", "changed\n");
    repo.write("new.txt", "fresh\n");
    repo
}

#[test]
fn changes_are_set_aside_restored_and_each_step_taken_back() {
    let mut repo = changed();
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('s'), Key::Char('a')]);
    done(&session);
    assert_eq!(repo.git(&["status", "--porcelain"]), "");
    repo.undo(&mut session);
    assert_eq!(repo.read("a.txt"), "changed\n");
    assert_eq!(repo.read("new.txt"), "fresh\n");
    assert_eq!(listed(&repo), "");

    press(&mut repo, &mut session, &[Key::Char('s'), Key::Char('a')]);
    press(&mut repo, &mut session, &[Key::Char('4')]);
    assert_eq!(session.model.view, View::Stashes);
    assert_eq!(session.model.stashes.list.len(), 1);
    let about = &session.model.stashes.about.lines;
    for expected in ["a.txt", "new.txt", "+changed", "+fresh"] {
        assert!(
            about.iter().any(|line| line.text == expected),
            "{expected} {about:?}"
        );
    }

    // Keep a copy, then take it off the list and back on.
    press(&mut repo, &mut session, &[Key::Char('a')]);
    done(&session);
    assert_eq!(repo.read("new.txt"), "fresh\n");
    assert_eq!(session.model.stashes.list.len(), 1);
    press(&mut repo, &mut session, &[Key::Char('d'), Key::Char('y')]);
    done(&session);
    assert_eq!(listed(&repo), "");
    repo.undo(&mut session);
    session.load_view();
    assert_eq!(session.model.stashes.list.len(), 1);

    // Restoring takes it off the list.
    repo.git(&["checkout", "--quiet", "a.txt"]);
    repo.git(&["clean", "--quiet", "--force"]);
    press(&mut repo, &mut session, &[Key::Char('R'), Key::Char(' ')]);
    done(&session);
    assert_eq!(repo.read("a.txt"), "changed\n");
    assert_eq!(listed(&repo), "");
    assert!(session.model.stashes.list.is_empty());
}

#[test]
fn one_file_is_set_aside_and_the_rest_stays() {
    let mut repo = changed();
    let mut session = repo.open();
    repo.select(&mut session, super::model::Section::Changes, "new.txt");
    press(&mut repo, &mut session, &[Key::Char('s'), Key::Char('f')]);
    done(&session);
    assert_eq!(repo.read("a.txt"), "changed\n");
    assert_eq!(repo.read("new.txt"), "");
}

#[test]
fn a_clash_keeps_the_entry_on_the_list() {
    let mut repo = changed();
    repo.git(&["stash", "push", "--quiet"]);
    repo.write("a.txt", "committed meanwhile\n");
    repo.git(&["commit", "--quiet", "-am", "Meanwhile"]);
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('4'), Key::Char(' ')]);
    assert_eq!(said(&session).0, Severity::Error);
    assert!(
        said(&session).1.contains("Conflicts"),
        "{:?}",
        said(&session)
    );
    assert!(session.model.status.has_conflicts());
    assert_eq!(session.model.stashes.list.len(), 1);
}

/// `side` with one commit that changes `a.txt`; `main` checked out.
fn other_branch(content: &str) -> Repo {
    let repo = Repo::with_remote();
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    repo.write("a.txt", content);
    repo.git(&["commit", "--quiet", "-am", "Side change"]);
    repo.git(&["checkout", "--quiet", "main"]);
    repo
}

/// Open the history of every branch on the commit `title`.
fn find(repo: &mut Repo, session: &mut Session<'_>, title: &str) {
    press(
        repo,
        session,
        &[Key::Char('2'), Key::Char('a'), Key::Char('g')],
    );
    for _ in 0..session.model.history.log.entries.len() {
        let found = session.model.history.commit();
        if found.is_some_and(|commit| commit.title == title) {
            return;
        }
        press(repo, session, &[Key::Char('j')]);
    }
    panic!("no commit {title}");
}

#[test]
fn a_commit_is_copied_onto_this_branch_and_taken_back() {
    let mut repo = other_branch("side\n");
    let before = repo.git(&["rev-parse", "HEAD"]);
    let mut session = repo.open();
    find(&mut repo, &mut session, "Side change");
    press(&mut repo, &mut session, &[Key::Char('y'), Key::Char('y')]);
    done(&session);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Side change");
    assert_eq!(repo.read("a.txt"), "side\n");
    assert_eq!(repo.git(&["branch", "--show-current"]), "main");

    find(&mut repo, &mut session, "First");
    press(&mut repo, &mut session, &[Key::Char('y'), Key::Char('y')]);
    assert!(
        said(&session).1.contains("already on main"),
        "{:?}",
        said(&session)
    );

    repo.undo(&mut session);
    done(&session);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
}

#[test]
fn a_stopped_copy_goes_on_and_can_be_taken_back() {
    let mut repo = other_branch("side\n");
    repo.git(&["config", "core.editor", "true"]);
    repo.write("a.txt", "main\n");
    repo.git(&["commit", "--quiet", "-am", "Main change"]);
    let before = repo.git(&["rev-parse", "HEAD"]);
    let mut session = repo.open();
    find(&mut repo, &mut session, "Side change");
    press(&mut repo, &mut session, &[Key::Char('y'), Key::Char('y')]);
    assert!(
        said(&session).1.contains("C goes on"),
        "{:?}",
        said(&session)
    );
    press(&mut repo, &mut session, &[Key::Char('1'), Key::Enter]);
    press(
        &mut repo,
        &mut session,
        &[Key::Char('t'), Key::Escape, Key::Char(' '), Key::Char('C')],
    );
    done(&session);
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Side change");
    repo.undo(&mut session);
    done(&session);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
}

#[test]
#[ignore = "benchmark: run with --release -- --ignored --nocapture"]
fn benchmark_reading_a_long_list_of_entries() {
    let repo = Repo::with_remote();
    for number in 0..100 {
        repo.write("a.txt", &format!("{number}\n"));
        repo.git(&["stash", "push", "--quiet"]);
    }
    let session = repo.open();
    let rounds: u32 = 50;
    let start = std::time::Instant::now();
    for _ in 0..rounds {
        let list = crate::stash::list(&session.git).expect("a list");
        assert_eq!(list.len(), 100);
        crate::stash::about(&session.git, &list[0]).expect("its changes");
    }
    println!(
        "{:?} to read 100 entries and one's changes",
        start.elapsed() / rounds
    );
}
