//! Journeys that move a branch and its remote: fetch, rebase, update and
//! replace.

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Mode, Severity};
use super::Session;

fn press(repo: &mut Repo, session: &mut Session<'_>, keys: &[Key]) {
    for key in keys {
        repo.press(session, std::slice::from_ref(key));
        session.load_view();
    }
}

/// Open the branches and move to `name`.
fn select(repo: &mut Repo, session: &mut Session<'_>, name: &str) {
    press(repo, session, &[Key::Char('3'), Key::Char('g')]);
    for _ in 0..session.model.branches.list.len() {
        let found = session.model.branches.branch();
        if found.is_some_and(|branch| branch.name == name) {
            return;
        }
        press(repo, session, &[Key::Char('j')]);
    }
    panic!("no branch {name}");
}

fn done(session: &Session<'_>) {
    assert_eq!(said(session).0, Severity::Info, "{:?}", said(session));
}

/// The step `z` would offer first.
fn newest(session: &Session<'_>) -> String {
    let step = session.model.steps.last().expect("a step");
    step.record.title()
}

fn commit(repo: &Repo, file: &str, content: &str, title: &str) {
    repo.write(file, content);
    repo.git(&["add", file]);
    repo.git(&["commit", "--quiet", "-m", title]);
}

/// `side`, pushed, with one commit; `main` moved on by one as well. `side` is
/// checked out.
fn diverged() -> Repo {
    let repo = Repo::with_remote();
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    commit(&repo, "side.txt", "s\n", "Side work");
    repo.git(&["push", "--quiet", "-u", "origin", "side"]);
    repo.git(&["checkout", "--quiet", "main"]);
    commit(&repo, "main.txt", "m\n", "Main work");
    repo.git(&["checkout", "--quiet", "side"]);
    repo
}

/// Someone else adds a commit to `branch` on the remote.
fn colleague(repo: &Repo, branch: &str, file: &str, title: &str) {
    let home = repo.home.path();
    let theirs = home.join("colleague");
    if !theirs.exists() {
        repo.git_in(home, &["clone", "--quiet", "remote.git", "colleague"]);
    }
    repo.git_in(&theirs, &["fetch", "--quiet"]);
    repo.git_in(&theirs, &["checkout", "--quiet", branch]);
    std::fs::write(theirs.join(file), "theirs\n").expect("a file");
    repo.git_in(&theirs, &["add", file]);
    repo.git_in(&theirs, &["commit", "--quiet", "-m", title]);
    repo.git_in(&theirs, &["push", "--quiet"]);
}

fn log(repo: &Repo, revision: &str) -> String {
    repo.git(&["log", "--format=%s", revision, "--"])
}

#[test]
fn a_rebase_is_previewed_made_and_taken_back() {
    let mut repo = diverged();
    let before = repo.git(&["rev-parse", "HEAD"]);
    repo.write("side.txt", "unsaved\n");
    let mut session = repo.open();
    select(&mut repo, &mut session, "main");
    press(&mut repo, &mut session, &[Key::Char('r')]);
    let Mode::Confirm { detail, .. } = &session.model.mode else {
        panic!("{:?}", session.model.mode);
    };
    assert!(detail[1].contains("origin/side"), "{detail:?}");
    press(&mut repo, &mut session, &[Key::Char('y')]);
    done(&session);
    assert_eq!(log(&repo, "HEAD"), "Side work\nMain work\nFirst");
    assert_eq!(repo.read("side.txt"), "unsaved\n");
    assert_eq!(newest(&session), "rebased side");

    repo.undo(&mut session);
    done(&session);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
    assert_eq!(repo.read("side.txt"), "unsaved\n");
}

#[test]
fn a_replaced_branch_names_what_goes_and_keeps_others_work() {
    let mut repo = diverged();
    let old = repo.git(&["rev-parse", "--short", "HEAD"]);
    repo.git(&["rebase", "--quiet", "main"]);
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('P')]);
    let Mode::Confirm {
        question, detail, ..
    } = &session.model.mode
    else {
        panic!("{:?}", session.model.mode);
    };
    assert_eq!(question, "Replace origin/side with your branch?");
    assert!(detail[1].ends_with("Side work"), "{detail:?}");
    press(&mut repo, &mut session, &[Key::Char('n')]);
    assert_eq!(repo.git(&["rev-parse", "--short", "origin/side"]), old);

    press(&mut repo, &mut session, &[Key::Char('P'), Key::Char('y')]);
    done(&session);
    assert!(said(&session).1.contains(&old), "{:?}", said(&session));
    assert_eq!(
        repo.git(&["rev-parse", "origin/side"]),
        repo.git(&["rev-parse", "HEAD"])
    );

    // Someone else pushes; rewriting here must not drop their commit.
    colleague(&repo, "side", "theirs.txt", "Their work");
    repo.git(&["commit", "--quiet", "--amend", "-m", "Side work, again"]);
    press(&mut repo, &mut session, &[Key::Char('f')]);
    done(&session);
    press(&mut repo, &mut session, &[Key::Char('P'), Key::Char('y')]);
    assert_eq!(said(&session).0, Severity::Error);
    assert!(
        said(&session).1.contains("never had"),
        "{:?}",
        said(&session)
    );
    let remote = repo.home.path().join("remote.git");
    assert_eq!(
        repo.git_in(&remote, &["log", "-1", "--format=%s", "side"]),
        "Their work"
    );

    // Bringing their commit in first makes the next push an ordinary one.
    press(&mut repo, &mut session, &[Key::Char('p'), Key::Char('r')]);
    done(&session);
    assert!(log(&repo, "HEAD").contains("Their work"));
    press(&mut repo, &mut session, &[Key::Char('P')]);
    assert_eq!(session.model.mode, Mode::Browse);
    done(&session);
    assert_eq!(
        repo.git(&["rev-parse", "origin/side"]),
        repo.git(&["rev-parse", "HEAD"])
    );
}

#[test]
fn a_main_branch_is_never_force_pushed() {
    let mut repo = Repo::with_remote();
    repo.git(&["commit", "--quiet", "--amend", "-m", "Rewritten"]);
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('P')]);
    assert_eq!(session.model.mode, Mode::Browse);
    assert!(said(&session).1.contains("does not force-push main"));
    assert_eq!(log(&repo, "origin/main"), "First");
}

#[test]
fn the_newest_main_is_brought_in_by_rebase_or_by_merge() {
    for (choice, expected) in [('r', 0), ('m', 1)] {
        let mut repo = diverged();
        repo.git(&["push", "--quiet", "origin", "main"]);
        colleague(&repo, "main", "theirs.txt", "Their work");
        let mut session = repo.open();
        press(
            &mut repo,
            &mut session,
            &[Key::Char('3'), Key::Char('u'), Key::Char(choice)],
        );
        done(&session);
        assert!(log(&repo, "HEAD").contains("Their work"), "{choice}");
        assert_eq!(
            repo.git(&["rev-list", "--count", "--merges", "HEAD"]),
            expected.to_string()
        );
        repo.undo(&mut session);
        done(&session);
        assert_eq!(log(&repo, "HEAD"), "Side work\nFirst");
    }
}

#[test]
fn a_stopped_rebase_goes_on_and_can_still_be_taken_back() {
    let mut repo = Repo::with_remote();
    repo.git(&["config", "core.editor", "true"]);
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    commit(&repo, "a.txt", "side\n", "Side");
    let before = repo.git(&["rev-parse", "HEAD"]);
    repo.git(&["checkout", "--quiet", "main"]);
    commit(&repo, "a.txt", "main\n", "Main");
    repo.git(&["checkout", "--quiet", "side"]);

    let mut session = repo.open();
    select(&mut repo, &mut session, "main");
    press(&mut repo, &mut session, &[Key::Char('r'), Key::Char('y')]);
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
    assert_eq!(log(&repo, "HEAD"), "Side\nMain\nFirst");
    assert_eq!(newest(&session), "rebased side");
    repo.undo(&mut session);
    done(&session);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
}

#[test]
#[ignore = "benchmark: run with --release -- --ignored --nocapture"]
fn benchmark_checking_before_a_replacement() {
    let repo = diverged();
    repo.git(&["rebase", "--quiet", "main"]);
    let session = repo.open();
    let rounds: u32 = 50;
    let start = std::time::Instant::now();
    for _ in 0..rounds {
        let to = crate::sync::replacement(&session.git).expect("a target");
        let lost = crate::sync::missing(&session.git).expect("commits");
        assert_eq!((to.branch.as_str(), lost.len()), ("side", 1));
    }
    println!(
        "{:?} to check the target and name what goes",
        start.elapsed() / rounds
    );
}
