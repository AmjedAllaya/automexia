//! Journeys through conflicts: take a side, go on, or give up.

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Focus, Mode, Severity};
use super::view::render;
use super::Session;

const BASE: &str = "top\n1\n2\n3\n4\n5\n6\n7\n8\n9\nbottom\n";

/// `main` and `side` change the first and the last line differently.
fn diverged() -> Repo {
    let repo = Repo::with_remote();
    repo.write("a.txt", BASE);
    repo.git(&["commit", "--quiet", "-am", "Base"]);
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    repo.write(
        "a.txt",
        &BASE
            .replace("top", "side top")
            .replace("bottom", "side bottom"),
    );
    repo.git(&["commit", "--quiet", "-am", "Side"]);
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write(
        "a.txt",
        &BASE
            .replace("top", "main top")
            .replace("bottom", "main bottom"),
    );
    repo.git(&["commit", "--quiet", "-am", "Main"]);
    repo
}

fn screen_text(session: &mut Session<'_>) -> String {
    render(&mut session.model, 120, 30)
        .lines
        .iter()
        .map(|line| {
            line.iter()
                .map(|(_, text)| text.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn each_conflict_takes_a_side_by_name_and_the_merge_is_committed() {
    let mut repo = diverged();
    repo.git(&["merge", "side"]);
    let conflicted = repo.read("a.txt");
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Enter]);
    assert_eq!(session.model.focus, Focus::Diff);
    let text = screen_text(&mut session);
    for expected in [
        "conflict 1 of 2",
        "── main",
        "── side",
        "o main   t side   b both",
        "merge not finished: C goes on, X aborts",
    ] {
        assert!(text.contains(expected), "{expected}\n{text}");
    }

    // The other side of the first conflict, then this side of the last one.
    repo.press(&mut session, &[Key::Char('t')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert!(repo.read("a.txt").starts_with("side top\n1\n"));
    assert!(screen_text(&mut session).contains("conflict 1 of 1"));
    repo.press(&mut session, &[Key::Char('o')]);
    let merged = BASE
        .replace("top", "side top")
        .replace("bottom", "main bottom");
    assert_eq!(repo.read("a.txt"), merged);
    assert!(said(&session).1.contains("No conflicts are left"));

    // Undo gives the last conflict back, and taking it again solves it.
    repo.press(&mut session, &[Key::Char('z'), Key::Enter, Key::Char('y')]);
    assert!(repo.read("a.txt").contains("<<<<<<< HEAD\nmain bottom\n"));
    assert_eq!(session.model.steps[0].record.title(), "took side in a.txt");
    repo.press(&mut session, &[Key::Char('o')]);
    assert_eq!(repo.read("a.txt"), merged);
    assert_ne!(repo.read("a.txt"), conflicted);

    repo.press(&mut session, &[Key::Escape, Key::Char(' ')]);
    assert!(!session.model.status.has_conflicts());
    repo.press(&mut session, &[Key::Char('C')]);
    assert!(matches!(
        &session.model.mode,
        Mode::Message { area, .. } if area.text == "Merge branch 'side'"
    ));
    repo.press(&mut session, &[Key::Control('s')]);
    assert_eq!(
        repo.git(&["log", "-1", "--format=%s"]),
        "Merge branch 'side'"
    );
    assert_eq!(repo.git(&["rev-list", "--count", "--merges", "HEAD"]), "1");
    assert_eq!(session.model.findings.unfinished, None);
}

#[test]
fn a_merge_is_given_up_only_after_yes() {
    let mut repo = diverged();
    let before = repo.git(&["rev-parse", "HEAD"]);
    let ours = repo.read("a.txt");
    repo.git(&["merge", "side"]);
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char('X'), Key::Char('n')]);
    assert_eq!(session.model.findings.unfinished, Some("merge"));
    repo.press(&mut session, &[Key::Char('X'), Key::Char('y')]);
    assert_eq!(said(&session).1, "The merge is given up.");
    assert_eq!(session.model.findings.unfinished, None);
    assert_eq!(repo.read("a.txt"), ours);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
    repo.press(&mut session, &[Key::Char('X')]);
    assert!(said(&session).1.contains("Nothing"));
}

#[test]
fn a_rebase_goes_on_after_its_conflicts_are_solved() {
    let mut repo = diverged();
    repo.git(&["config", "core.editor", "true"]);
    repo.git(&["rebase", "side"]);
    let mut session = repo.open();
    assert_eq!(session.model.findings.unfinished, Some("rebase"));
    repo.press(&mut session, &[Key::Enter]);
    let text = screen_text(&mut session);
    assert!(text.contains("── the new base"), "{text}");
    assert!(text.contains("── your commit "), "{text}");
    repo.press(&mut session, &[Key::Char('C')]);
    assert!(said(&session).1.contains("Solve the conflicts first"));

    repo.press(&mut session, &[Key::Char('b'), Key::Char('b')]);
    let both = BASE
        .replace("top\n", "side top\nmain top\n")
        .replace("bottom\n", "side bottom\nmain bottom\n");
    assert_eq!(repo.read("a.txt"), both);
    repo.press(&mut session, &[Key::Escape, Key::Char(' '), Key::Char('C')]);
    assert_eq!(said(&session).1, "The rebase is finished. z takes it back.");
    assert_eq!(session.model.findings.unfinished, None);
    assert_eq!(repo.git(&["log", "-2", "--format=%s"]), "Main\nSide");
    assert_eq!(repo.read("a.txt"), both);
}

#[test]
fn a_file_edited_since_it_was_shown_is_left_alone() {
    let mut repo = diverged();
    repo.git(&["merge", "side"]);
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Enter]);
    repo.write("a.txt", "edited elsewhere\n");
    repo.press(&mut session, &[Key::Char('t')]);
    assert_eq!(said(&session).0, Severity::Error);
    assert_eq!(repo.read("a.txt"), "edited elsewhere\n");
    assert!(session.model.steps.is_empty());
}

#[test]
fn a_removed_file_says_how_it_is_solved() {
    let mut repo = Repo::with_remote();
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    repo.git(&["rm", "--quiet", "a.txt"]);
    repo.git(&["commit", "--quiet", "-m", "Remove"]);
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write("a.txt", "kept\n");
    repo.git(&["commit", "--quiet", "-am", "Change"]);
    repo.git(&["merge", "side"]);
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Enter, Key::Char('t')]);
    assert_eq!(repo.read("a.txt"), "kept\n");
    let text = screen_text(&mut session);
    assert!(!text.contains("conflict 1 of"), "{text}");
}
