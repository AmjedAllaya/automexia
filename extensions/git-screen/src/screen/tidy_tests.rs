//! Journeys that reorder, join and drop commits.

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

fn keys(typed: &str) -> Vec<Key> {
    typed.chars().map(Key::Char).collect()
}

fn commit(repo: &Repo, file: &str, content: &str, title: &str) {
    repo.write(file, content);
    repo.git(&["add", file]);
    repo.git(&["commit", "--quiet", "-m", title]);
}

/// A branch with three commits of its own.
fn three() -> Repo {
    let repo = Repo::with_remote();
    repo.git(&["config", "core.editor", "true"]);
    repo.git(&["checkout", "--quiet", "-b", "work"]);
    commit(&repo, "b.txt", "b\n", "Add b");
    commit(&repo, "b.txt", "b fixed\n", "Fix b");
    commit(&repo, "c.txt", "c\n", "Debug prints");
    repo
}

fn log(repo: &Repo) -> String {
    repo.git(&["log", "--format=%s", "main.."])
}

/// Open the history and tidy from the commit `title`.
fn tidy_from(repo: &mut Repo, session: &mut Session<'_>, title: &str) {
    press(repo, session, &[Key::Char('2'), Key::Char('g')]);
    for _ in 0..session.model.history.log.entries.len() {
        let found = session.model.history.commit();
        if found.is_some_and(|commit| commit.title == title) {
            break;
        }
        press(repo, session, &[Key::Char('j')]);
    }
    press(repo, session, &[Key::Char('i')]);
}

fn listed(session: &Session<'_>) -> Vec<String> {
    let Mode::Tidy(tidy) = &session.model.mode else {
        panic!("{:?} {:?}", session.model.mode, session.model.notice);
    };
    tidy.plan
        .items
        .iter()
        .map(|item| format!("{} {}", item.action.word(), item.title))
        .collect()
}

#[test]
fn commits_are_joined_and_dropped_after_a_preview_and_brought_back() {
    let mut repo = three();
    let before = repo.git(&["rev-parse", "HEAD"]);
    repo.write("b.txt", "unsaved\n");
    let mut session = repo.open();
    tidy_from(&mut repo, &mut session, "Add b");
    assert_eq!(
        listed(&session),
        ["pick Add b", "pick Fix b", "pick Debug prints"]
    );
    press(&mut repo, &mut session, &[Key::Enter]);
    assert!(said(&session).1.contains("Nothing is changed"));
    press(&mut repo, &mut session, &keys("jfd"));
    press(&mut repo, &mut session, &[Key::Enter]);
    let Mode::Confirm { detail, .. } = &session.model.mode else {
        panic!("{:?}", session.model.mode);
    };
    assert_eq!(detail[..2], ["Add b + Fix b", "dropped: Debug prints"]);
    // "No" goes back to the list as it was.
    press(&mut repo, &mut session, &[Key::Char('n')]);
    assert_eq!(listed(&session)[2], "drop Debug prints");
    press(&mut repo, &mut session, &[Key::Enter, Key::Char('y')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert_eq!(log(&repo), "Add b");
    assert_eq!(repo.git(&["show", "HEAD:b.txt"]), "b fixed");
    assert_eq!(repo.read("c.txt"), "");
    assert_eq!(repo.read("b.txt"), "unsaved\n");

    press(&mut repo, &mut session, &[Key::Char('1')]);
    repo.undo(&mut session);
    assert_eq!(repo.git(&["rev-parse", "HEAD"]), before);
    assert_eq!(repo.read("b.txt"), "unsaved\n");
}

#[test]
fn a_commit_is_moved_down_and_a_clash_is_solved() {
    let mut repo = three();
    let mut session = repo.open();
    tidy_from(&mut repo, &mut session, "Add b");
    // The fix cannot come before the file it changes.
    press(&mut repo, &mut session, &keys("J"));
    assert_eq!(listed(&session)[0], "pick Fix b");
    press(&mut repo, &mut session, &[Key::Enter, Key::Char('y')]);
    assert!(
        said(&session).1.contains("C goes on"),
        "{:?}",
        said(&session)
    );
    press(
        &mut repo,
        &mut session,
        &[Key::Char('1'), Key::Char('X'), Key::Char('y')],
    );
    assert_eq!(log(&repo), "Debug prints\nFix b\nAdd b");

    tidy_from(&mut repo, &mut session, "Fix b");
    press(&mut repo, &mut session, &keys("J"));
    press(&mut repo, &mut session, &[Key::Enter, Key::Char('y')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert_eq!(log(&repo), "Fix b\nDebug prints\nAdd b");
}

#[test]
fn shared_commits_of_main_and_merges_are_left_alone() {
    let mut repo = three();
    repo.git(&["checkout", "--quiet", "main"]);
    let mut session = repo.open();
    tidy_from(&mut repo, &mut session, "First");
    assert_eq!(session.model.mode, Mode::Browse);
    assert!(
        said(&session).1.contains("shared on main"),
        "{:?}",
        said(&session)
    );

    repo.git(&["merge", "--quiet", "--no-ff", "work", "-m", "Merge work"]);
    let mut session = repo.open();
    tidy_from(&mut repo, &mut session, "Merge work");
    assert!(said(&session).1.contains("merge"), "{:?}", said(&session));
}

#[test]
#[ignore = "benchmark: run with --release -- --ignored --nocapture"]
fn benchmark_listing_the_most_commits_tidied() {
    let repo = Repo::with_remote();
    repo.git(&["checkout", "--quiet", "-b", "work"]);
    for number in 0..crate::tidy::MAX_TIDIED {
        commit(
            &repo,
            "n.txt",
            &format!("{number}\n"),
            &format!("Step {number}"),
        );
    }
    let oldest = repo.git(&["rev-parse", "HEAD~99"]);
    let session = repo.open();
    let rounds: u32 = 50;
    let start = std::time::Instant::now();
    for _ in 0..rounds {
        let plan = crate::tidy::read(&session.git, &oldest).expect("a plan");
        assert_eq!(plan.items.len(), crate::tidy::MAX_TIDIED);
    }
    println!("{:?} to list 100 commits", start.elapsed() / rounds);
}
