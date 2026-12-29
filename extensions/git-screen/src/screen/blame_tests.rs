//! Journeys through the blame view.

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Mode, View};
use super::view::{render, text};
use super::Session;

fn press(repo: &mut Repo, session: &mut Session<'_>, keys: &[Key]) {
    for key in keys {
        repo.press(session, std::slice::from_ref(key));
        session.load_view();
    }
}

fn screen(session: &mut Session<'_>) -> String {
    let frame = render(&mut session.model, 80, 16);
    frame.lines.iter().map(text).collect::<Vec<_>>().join("\n")
}

fn selected(session: &Session<'_>) -> (usize, String) {
    let Mode::Blame(shown) = &session.model.mode else {
        panic!("{:?}", session.model.mode);
    };
    let line = shown.blame.lines.get(shown.selected).expect("a line");
    (shown.selected, line.text.clone())
}

/// `a.txt` with lines from two commits.
fn two_commits() -> Repo {
    let repo = Repo::with_remote();
    repo.write("a.txt", "one\ntwo\nthree\n");
    repo.git(&["commit", "--quiet", "-am", "Add two and three"]);
    repo
}

#[test]
fn a_line_leads_from_the_change_to_its_commit() {
    let mut repo = two_commits();
    repo.write("a.txt", "one\ntwo\nTHREE\n");
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('b')]);
    assert_eq!(selected(&session), (2, "THREE".to_owned()));
    let shown = screen(&mut session);
    assert!(shown.contains("Blame of a.txt"), "{shown}");
    assert!(shown.contains("not committed yet"), "{shown}");
    press(&mut repo, &mut session, &[Key::Enter]);
    assert!(said(&session).1.contains("not committed"));

    press(&mut repo, &mut session, &[Key::Char('k')]);
    let shown = screen(&mut session);
    assert!(shown.contains("Test: Add two and three"), "{shown}");
    press(&mut repo, &mut session, &[Key::Enter]);
    assert_eq!(session.model.view, View::History);
    let commit = session.model.history.commit().expect("a commit");
    assert_eq!(commit.title, "Add two and three");

    // From the history the file is blamed as it was at that commit.
    press(&mut repo, &mut session, &[Key::Char('b')]);
    assert_eq!(selected(&session), (0, "one".to_owned()));
    assert!(screen(&mut session).contains("First"));
    press(&mut repo, &mut session, &[Key::Char('G')]);
    assert_eq!(selected(&session), (2, "three".to_owned()));
    press(&mut repo, &mut session, &[Key::Escape]);
    assert_eq!(session.model.mode, Mode::Browse);
    assert_eq!(repo.read("a.txt"), "one\ntwo\nTHREE\n");
}

#[test]
fn a_new_file_has_nothing_to_blame_and_a_deleted_one_shows_its_last_state() {
    let mut repo = two_commits();
    repo.write("new.txt", "n\n");
    let mut session = repo.open();
    press(&mut repo, &mut session, &[Key::Char('b')]);
    assert_eq!(session.model.mode, Mode::Browse);
    assert!(said(&session).1.contains("new"));

    std::fs::remove_file(repo.work().join("new.txt")).expect("removed");
    std::fs::remove_file(repo.work().join("a.txt")).expect("removed");
    press(&mut repo, &mut session, &[Key::Char('R'), Key::Char('b')]);
    assert_eq!(selected(&session).1, "one");
}
