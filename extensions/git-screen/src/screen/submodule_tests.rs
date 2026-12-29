//! Journeys with a submodule: download it, notice it is behind, record it.

use std::fs;

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Mode, Section, Severity};
use super::view::{plain, render, text};
use super::Session;

/// A repository with the submodule `lib`, which holds two commits and is
/// recorded at the second.
fn with_submodule() -> Repo {
    let repo = Repo::with_remote();
    // Git does not clone a submodule from a folder unless told to.
    let settings = repo.home.path().join(".gitconfig");
    let mut content = fs::read_to_string(&settings).expect("a configuration");
    content.push_str("[protocol \"file\"]\n\tallow = always\n");
    fs::write(settings, content).expect("a configuration");

    let library = repo.home.path().join("library");
    repo.git_in(repo.home.path(), &["init", "--quiet", "library"]);
    for (content, title) in [("one\n", "One"), ("two\n", "Two")] {
        fs::write(library.join("code.txt"), content).expect("a file");
        repo.git_in(&library, &["add", "code.txt"]);
        repo.git_in(&library, &["commit", "--quiet", "-m", title]);
    }
    repo.git(&[
        "submodule",
        "add",
        "--quiet",
        &library.to_string_lossy(),
        "lib",
    ]);
    repo.git(&["commit", "--quiet", "-m", "Add lib"]);
    repo
}

fn inner(repo: &Repo, arguments: &[&str]) -> String {
    repo.git_in(&repo.work().join("lib"), arguments)
}

fn warned(session: &Session<'_>) -> String {
    plain(&session.model)
}

fn confirm_detail(session: &Session<'_>) -> Vec<String> {
    match &session.model.mode {
        Mode::Confirm { detail, .. } => detail.clone(),
        _ => panic!("no question: {:?}", session.model.notice),
    }
}

#[test]
fn a_missing_submodule_is_downloaded_and_emptied_again() {
    let mut repo = with_submodule();
    repo.git(&["submodule", "deinit", "--quiet", "--force", "lib"]);
    fs::remove_dir_all(repo.work().join(".git/modules/lib")).expect("removed");

    let mut session = repo.open();
    assert!(warned(&session).contains("submodule lib is not downloaded: u gets it"));
    repo.press(&mut session, &[Key::Char('u')]);
    assert!(confirm_detail(&session)[0].starts_with("lib: downloaded from "));
    repo.press(&mut session, &[Key::Char('y')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert_eq!(repo.read("lib/code.txt"), "two\n");
    assert!(!warned(&session).contains("submodule"));

    repo.undo(&mut session);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert!(!repo.work().join("lib/code.txt").exists());
}

#[test]
fn a_submodule_left_behind_is_not_swept_up_and_is_updated() {
    let mut repo = with_submodule();
    inner(&repo, &["checkout", "--quiet", "HEAD~1"]);
    let behind = inner(&repo, &["rev-parse", "HEAD"]);

    let mut session = repo.open();
    assert!(warned(&session).contains("submodule lib is behind: u updates it"));
    let frame = render(&mut session.model, 100, 20);
    assert!(frame
        .lines
        .iter()
        .any(|line| text(line).contains("! behind")));
    repo.select(&mut session, Section::Changes, "lib");
    assert!(session
        .model
        .diff
        .lines
        .iter()
        .any(|line| line.text == "  < Two"));

    repo.press(&mut session, &[Key::Char('a')]);
    assert!(said(&session).1.starts_with("lib is behind"));
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");

    repo.press(&mut session, &[Key::Char('u'), Key::Char('y')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert_eq!(repo.read("lib/code.txt"), "two\n");
    assert_eq!(repo.git(&["status", "--porcelain"]), "");

    repo.undo(&mut session);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert_eq!(inner(&repo, &["rev-parse", "HEAD"]), behind);
}

#[test]
fn new_commits_are_recorded_and_edits_inside_are_not() {
    let mut repo = with_submodule();
    fs::write(repo.work().join("lib/code.txt"), "edited\n").expect("a file");

    let mut session = repo.open();
    repo.select(&mut session, Section::Changes, "lib");
    repo.press(&mut session, &[Key::Char(' ')]);
    assert!(said(&session).1.contains("commit inside it first"));

    inner(&repo, &["commit", "--quiet", "-a", "-m", "Three"]);
    repo.press(&mut session, &[Key::Char('R')]);
    // New work is not a problem to warn about.
    assert!(!warned(&session).contains("submodule lib"));
    repo.press(&mut session, &[Key::Char('u')]);
    assert!(confirm_detail(&session)[0].contains("leaving out 1 of its own"));
    repo.press(&mut session, &[Key::Char('n'), Key::Char(' ')]);
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "lib");
}

#[test]
fn warnings_that_do_not_fit_one_line_take_more() {
    let repo = with_submodule();
    inner(&repo, &["checkout", "--quiet", "HEAD~1"]);
    repo.write(".env", "KEY=1\n");

    let mut session = repo.open();
    let drawn = |session: &mut Session<'_>, rows| -> Vec<String> {
        let frame = render(&mut session.model, 60, rows);
        frame.lines.iter().map(text).collect()
    };
    let tall = drawn(&mut session, 20);
    assert!(tall[1].starts_with("! possible secret: .env"), "{tall:?}");
    assert!(tall[2].starts_with("! submodule lib is behind"), "{tall:?}");
    assert_eq!(tall.len(), 20);
    // A short pane keeps the one line.
    let short = drawn(&mut session, 10);
    assert!(short[2].starts_with('─'), "{short:?}");
    assert_eq!(short.len(), 10);
}

#[test]
fn without_submodules_there_is_nothing_to_update() {
    let mut repo = Repo::with_remote();
    let mut session = repo.open();
    repo.press(&mut session, &[Key::Char('u')]);
    assert_eq!(said(&session).1, "This repository has no submodules.");
}

/// Run by hand: `cargo test -p automexia-git-screen --release --
/// --ignored what_submodules_cost`.
#[test]
#[ignore = "a measurement, not a check"]
fn what_submodules_cost() {
    let repo = with_submodule();
    let plain = Repo::with_remote();
    inner(&repo, &["checkout", "--quiet", "HEAD~1"]);
    for (name, repo) in [("none", &plain), ("one behind", &repo)] {
        let mut session = repo.open();
        let started = std::time::Instant::now();
        for _ in 0..20 {
            session.refresh();
        }
        eprintln!("{name}: {:?} a refresh", started.elapsed() / 20);
    }
}
