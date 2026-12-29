//! Journeys through more folders of one repository.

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

/// Open the branches and move to `name`.
fn select(repo: &mut Repo, session: &mut Session<'_>, name: &str) {
    press(
        repo,
        session,
        &[Key::Char('1'), Key::Char('3'), Key::Char('g')],
    );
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

fn with_side() -> Repo {
    let repo = Repo::with_remote();
    repo.git(&["branch", "side"]);
    repo
}

/// Make a worktree for `side` from the branches.
fn make_folder(repo: &mut Repo, session: &mut Session<'_>) {
    select(repo, session, "side");
    press(repo, session, &[Key::Char('w'), Key::Char('y')]);
    done(session);
}

#[test]
fn a_branch_gets_its_own_folder_which_is_removed_only_when_clean() {
    let mut repo = with_side();
    repo.write("a.txt", "unsaved\n");
    let beside = repo.home.path().join("work-side");
    let mut session = repo.open();
    make_folder(&mut repo, &mut session);
    assert_eq!(repo.git_in(&beside, &["branch", "--show-current"]), "side");
    assert_eq!(repo.read("a.txt"), "unsaved\n");

    select(&mut repo, &mut session, "side");
    std::fs::write(beside.join("a.txt"), "theirs\n").expect("a file");
    press(&mut repo, &mut session, &[Key::Char('d'), Key::Char('y')]);
    assert_eq!(said(&session).0, Severity::Error);
    assert!(beside.exists());
    repo.git_in(&beside, &["checkout", "--quiet", "a.txt"]);
    press(&mut repo, &mut session, &[Key::Char('d'), Key::Char('y')]);
    done(&session);
    assert!(!beside.exists());
    repo.undo(&mut session);
    assert!(beside.exists());

    // Deleted by hand: the screen says so and forgets it when asked.
    std::fs::remove_dir_all(&beside).expect("removed");
    select(&mut repo, &mut session, "side");
    press(&mut repo, &mut session, &[Key::Char(' ')]);
    assert!(said(&session).1.contains("is gone"), "{:?}", said(&session));
    press(&mut repo, &mut session, &[Key::Char('d'), Key::Char('y')]);
    done(&session);
    assert_eq!(repo.git(&["worktree", "list"]).lines().count(), 1);
}

#[test]
fn the_screen_moves_between_the_folders() {
    let mut repo = with_side();
    let mut session = repo.open();
    make_folder(&mut repo, &mut session);
    select(&mut repo, &mut session, "side");
    press(&mut repo, &mut session, &[Key::Char(' ')]);
    done(&session);
    assert_eq!(session.model.name, "work-side");
    assert_eq!(session.model.status.branch.as_deref(), Some("side"));
    assert_eq!(session.model.view, View::Changes);

    select(&mut repo, &mut session, "main");
    press(&mut repo, &mut session, &[Key::Char('w')]);
    done(&session);
    assert_eq!(session.model.name, "work");
    assert_eq!(session.model.status.branch.as_deref(), Some("main"));
}

#[test]
fn a_new_folder_is_taken_back_and_a_remote_branch_gets_a_local_one() {
    let mut repo = with_side();
    repo.git(&["push", "--quiet", "origin", "side"]);
    repo.git(&["branch", "--quiet", "-D", "side"]);
    let beside = repo.home.path().join("work-side");
    let mut session = repo.open();
    select(&mut repo, &mut session, "origin/side");
    press(&mut repo, &mut session, &[Key::Char('w'), Key::Char('y')]);
    done(&session);
    assert_eq!(
        repo.git_in(&beside, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/side"
    );
    repo.undo(&mut session);
    done(&session);
    assert!(!beside.exists());
}
