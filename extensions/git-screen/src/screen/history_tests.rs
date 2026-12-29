//! The history view against real repositories.

use std::fs;

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Focus, Mode, Severity, View};
use super::Session;

fn press(repo: &mut Repo, session: &mut Session<'_>, keys: &[Key]) {
    for key in keys {
        repo.press(session, std::slice::from_ref(key));
        session.load_view();
    }
}

fn typed(repo: &mut Repo, session: &mut Session<'_>, search: &str) -> Vec<String> {
    press(repo, session, &[Key::Char('/')]);
    if !session.model.history.query.is_empty() {
        press(repo, session, &[Key::Escape, Key::Escape, Key::Char('/')]);
    }
    let mut keys: Vec<Key> = search.chars().map(Key::Char).collect();
    keys.push(Key::Enter);
    press(repo, session, &keys);
    titles(session)
}

fn titles(session: &Session<'_>) -> Vec<String> {
    session
        .model
        .history
        .log
        .entries
        .iter()
        .filter_map(|entry| entry.commit.as_ref())
        .map(|commit| commit.title.clone())
        .collect()
}

fn detail(session: &Session<'_>) -> String {
    let lines = &session.model.history.detail.lines;
    lines
        .iter()
        .map(|line| line.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn commit_file(repo: &Repo, name: &str, content: &str, title: &str) {
    repo.write(name, content);
    repo.git(&["add", name]);
    repo.git(&["commit", "--quiet", "-m", title]);
}

/// `First` on the remote, then two commits, one of them by someone else.
fn three_commits() -> Repo {
    let repo = Repo::with_remote();
    commit_file(&repo, "login.rs", "let ttl = 60;\n", "Add login");
    repo.write("a.txt", "one\ntwo\n");
    repo.git(&[
        "commit",
        "--quiet",
        "-am",
        "Longer file\n\nWith a body.",
        "--author=Kim Lee <kim@example.invalid>",
    ]);
    repo
}

#[test]
fn commits_are_listed_read_and_searched() {
    let mut repo = three_commits();
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('2')]);
    assert_eq!(titles(&session), ["Longer file", "Add login", "First"]);
    let shown = detail(&session);
    for expected in ["Kim Lee", "With a body.", "a.txt", "+two", "1 file changed"] {
        assert!(shown.contains(expected), "{expected}\n{shown}");
    }
    press(&mut repo, &mut session, &[Key::Char('j')]);
    assert!(detail(&session).contains("+let ttl = 60;"));
    press(&mut repo, &mut session, &[Key::Enter, Key::Char('j')]);
    assert_eq!(session.model.focus, Focus::Diff);
    assert_eq!(session.model.history.scroll, 1);
    press(&mut repo, &mut session, &[Key::Escape]);
    assert_eq!(session.model.focus, Focus::List);

    assert_eq!(typed(&mut repo, &mut session, "LOGIN"), ["Add login"]);
    assert_eq!(
        typed(&mut repo, &mut session, "author:kim"),
        ["Longer file"]
    );
    assert_eq!(typed(&mut repo, &mut session, "file:GIN.r"), ["Add login"]);
    assert_eq!(typed(&mut repo, &mut session, "line:ttl = "), ["Add login"]);
    let hash = repo.git(&["rev-parse", "--short", "HEAD~2"]);
    assert_eq!(typed(&mut repo, &mut session, &hash), ["First"]);
    assert!(typed(&mut repo, &mut session, "--all").is_empty());
    assert!(typed(&mut repo, &mut session, "file:*").is_empty());
    press(&mut repo, &mut session, &[Key::Escape]);
    assert_eq!(titles(&session).len(), 3);
}

#[test]
fn a_commit_is_reverted_and_the_revert_undone() {
    let mut repo = three_commits();
    let mut session = repo.open();
    press(
        &mut repo,
        &mut session,
        &[
            Key::Char('2'),
            Key::Char('j'),
            Key::Char('t'),
            Key::Char('y'),
        ],
    );
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]),
        "Revert \"Add login\""
    );
    assert!(!repo.work().join("login.rs").exists());
    assert_eq!(titles(&session)[0], "Revert \"Add login\"");

    repo.undo(&mut session);
    session.load_view();
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Longer file");
}

#[test]
fn every_branch_is_shown_on_request_and_another_is_not_reverted() {
    let mut repo = Repo::with_remote();
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    commit_file(&repo, "side.txt", "s\n", "Side work");
    repo.git(&["checkout", "--quiet", "main"]);
    commit_file(&repo, "main.txt", "m\n", "Main work");
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('2')]);
    assert_eq!(titles(&session), ["Main work", "First"]);
    press(&mut repo, &mut session, &[Key::Char('a')]);
    assert_eq!(titles(&session).len(), 3);
    while session
        .model
        .history
        .commit()
        .is_some_and(|commit| commit.title != "Side work")
    {
        press(&mut repo, &mut session, &[Key::Char('j')]);
    }
    press(&mut repo, &mut session, &[Key::Char('t'), Key::Char('y')]);
    assert!(
        said(&session).1.contains("not on this branch"),
        "{:?}",
        said(&session)
    );
    assert_eq!(repo.git(&["log", "-1", "--format=%s"]), "Main work");

    // A merge shows what it brought in, and its revert takes that back.
    repo.git(&["merge", "--quiet", "--no-ff", "-m", "Merge side", "side"]);
    press(&mut repo, &mut session, &[Key::Char('R'), Key::Char('g')]);
    assert_eq!(titles(&session)[0], "Merge side");
    assert!(detail(&session).contains("+s"), "{}", detail(&session));
    press(&mut repo, &mut session, &[Key::Char('t'), Key::Char('y')]);
    assert!(!repo.work().join("side.txt").exists());
    assert!(repo.work().join("main.txt").exists());
}

#[test]
fn commits_made_elsewhere_appear_and_older_ones_load_on_demand() {
    let mut repo = Repo::with_remote();
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('2')]);
    assert_eq!(titles(&session), ["First"]);
    commit_file(&repo, "b.txt", "b\n", "From another pane");
    assert!(session.refresh(), "the new commit is noticed");
    assert_eq!(titles(&session), ["From another pane", "First"]);
    assert_eq!(
        session.model.history.commit().map(|c| c.title.as_str()),
        Some("First"),
        "the cursor stays on its commit"
    );
    assert!(!session.refresh());

    session.model.history.limit = 1;
    session.load_view();
    assert!(session.model.history.log.more);
    press(&mut repo, &mut session, &[Key::Char('g'), Key::Char('j')]);
    assert!(session.model.history.limit > 1);
}

#[test]
fn entering_a_view_shows_what_was_done_in_another() {
    let mut repo = three_commits();
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('2'), Key::Char('3')]);
    repo.write("c.txt", "c\n");
    press(
        &mut repo,
        &mut session,
        &[Key::Char('1'), Key::Char('R'), Key::Char('a')],
    );
    repo.commit(&mut session, "Made here");
    press(&mut repo, &mut session, &[Key::Char('2')]);
    assert_eq!(titles(&session)[0], "Made here");
    press(&mut repo, &mut session, &[Key::Char('3')]);
    let about = &session.model.branches.about.lines.lines;
    assert!(about.iter().any(|line| line.text.ends_with("Made here")));
}

#[test]
fn a_repository_without_commits_has_an_empty_history() {
    let mut repo = Repo::new();
    let mut session = repo.open();
    press(
        &mut repo,
        &mut session,
        &[Key::Char('2'), Key::Char('j'), Key::Enter, Key::Char('t')],
    );
    assert_eq!(session.model.view, View::History);
    assert_eq!(session.model.mode, Mode::Browse);
    assert!(titles(&session).is_empty());
    fs::write(repo.work().join("f"), "x").expect("a file");
    press(
        &mut repo,
        &mut session,
        &[Key::Char('1'), Key::Char('R'), Key::Char(' ')],
    );
    assert!(session.model.status.has_staged());
}
