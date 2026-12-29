//! Journeys through the work assigned to you.

use std::path::Path;
use std::process::Command;

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::text;

use super::model::{Mode, Model, Notice};
use super::{perform, view};
use crate::azure::fixtures::Fake as Azure;
use crate::fixtures::Fake;
use crate::forge::Source;
use crate::gitlab::fixtures::Fake as GitLab;
use crate::inbox::seconds;

fn now() -> u64 {
    seconds("2026-12-23T09:00:00Z")
}

fn screen(model: &mut Model) -> String {
    let frame = view::render(model, 80, 24, now());
    assert_eq!(frame.lines.len(), 24);
    frame.lines.iter().map(text).collect::<Vec<_>>().join("\n")
}

fn press(model: &mut Model, sources: &[Source], keys: &[Key]) {
    for key in keys {
        screen(model);
        if let Some(effect) = model.key(key) {
            perform(model, sources, &effect);
        }
    }
}

fn said(model: &Model) -> &str {
    match &model.notice {
        Some(Notice::Info(said) | Notice::Error(said)) => said,
        None => "",
    }
}

#[test]
fn issues_are_listed_read_and_left() {
    let host = Fake::default();
    let sources = [host.source("")];
    let mut model = Model::default();
    press(&mut model, &sources, &[Key::Char('i')]);
    assert_eq!(model.mode, Mode::Issues, "{:?}", model.notice);
    let list = screen(&mut model);
    for part in [
        "Reviews · issues",
        "2 open, assigned to you",
        "▸ #12 Fix login button",
        "[bug] acme/web · 1d",
        "#4 Say how to",
        "acme/docs · 22d",
    ] {
        assert!(list.contains(part), "{part}\n{list}");
    }
    // What someone wrote cannot colour or move the terminal.
    assert!(!list.contains('\u{1b}'), "{list}");

    press(&mut model, &sources, &[Key::Enter]);
    assert_eq!(model.mode, Mode::Issue, "{:?}", model.notice);
    let read = screen(&mut model);
    for part in [
        "acme/web#12",
        "Fix login button",
        "bug",
        "Nothing happens when it is pressed.",
        "sam:",
        "Happens in every browser.",
    ] {
        assert!(read.contains(part), "{part}\n{read}");
    }
    assert!(!read.contains("template"), "{read}");
    // Keys that arrive together may run past the end; it stops there.
    for key in [Key::Char('G'), Key::Char('j'), Key::PageDown] {
        model.key(&key);
    }
    assert!(screen(&mut model).contains("Happens in every browser."));

    press(&mut model, &sources, &[Key::Char('o')]);
    let browsed = host.browsed.lock().map(|all| all.clone());
    assert_eq!(browsed.unwrap_or_default(), ["issue acme/web#12"]);

    press(&mut model, &sources, &[Key::Escape]);
    assert_eq!(model.mode, Mode::Issues);
    press(&mut model, &sources, &[Key::Char('j'), Key::Char('R')]);
    // Reading the list again keeps the place.
    assert!(screen(&mut model).contains("▸ #4 Say how to"));
    press(&mut model, &sources, &[Key::Escape]);
    assert_eq!(model.mode, Mode::Inbox);
}

#[test]
fn the_issues_of_every_service_share_one_list() {
    let gitlab = GitLab::default();
    let azure = Azure::default();
    let sources = [Fake::default().source(""), gitlab.source(), azure.source()];
    let mut model = Model::default();
    press(&mut model, &sources, &[Key::Char('i')]);
    assert!(
        model.work.assigned.problems.is_empty(),
        "{model_problems:?}",
        model_problems = model.work.assigned.problems
    );
    let listed: Vec<String> = model
        .work
        .assigned
        .issues
        .iter()
        .map(crate::issues::Issue::reference)
        .collect();
    // The newest change first, and a reference that is no project is left out.
    assert_eq!(
        listed,
        [
            "acme/tools/web#5",
            "Web Shop#31",
            "acme/web#12",
            "acme/docs#4"
        ]
    );

    press(&mut model, &sources, &[Key::Enter]);
    let read = screen(&mut model);
    assert!(read.contains("The token is kept too long."), "{read}");
    assert!(read.contains("An hour is enough."), "{read}");
    // What GitLab noted about a change is not a comment.
    assert!(!read.contains("changed the title"), "{read}");

    press(
        &mut model,
        &sources,
        &[Key::Escape, Key::Char('j'), Key::Enter],
    );
    let read = screen(&mut model);
    for part in ["It empties.", "Every night.", "Sam Lee:", "Seen twice."] {
        assert!(read.contains(part), "{part}\n{read}");
    }
    assert!(!read.contains('<'), "{read}");
    // Reading work items changes nothing.
    assert!(azure.sent().is_empty());
}

fn git(folder: &Path, arguments: &[&str]) -> String {
    let ran = Command::new("git")
        .args(arguments)
        .current_dir(folder)
        .output()
        .expect("git");
    assert!(ran.status.success(), "{arguments:?}: {ran:?}");
    String::from_utf8_lossy(&ran.stdout).trim().to_owned()
}

#[test]
fn a_branch_is_started_only_after_yes_in_a_clone_of_its_repository() {
    let setup = crate::trial::tests::setup(&[]);
    let sources = [Fake::default().source("")];
    let mut model = Model::default();
    model.work.here = Some(setup.clone.clone());
    press(&mut model, &sources, &[Key::Char('i'), Key::Char('b')]);
    let asked = screen(&mut model);
    let question = "Switch to new 12-fix-login-button from origin/main? y / n";
    assert!(asked.contains(question), "{asked}");

    press(&mut model, &sources, &[Key::Char('n')]);
    assert_eq!(git(&setup.clone, &["branch", "--show-current"]), "main");

    press(&mut model, &sources, &[Key::Char('b'), Key::Char('y')]);
    assert!(
        said(&model).contains("Now on the new branch"),
        "{}",
        said(&model)
    );
    let now_on = git(&setup.clone, &["branch", "--show-current"]);
    assert_eq!(now_on, "12-fix-login-button");

    // The name is taken, so Git refuses and nothing moves.
    git(&setup.clone, &["switch", "--quiet", "main"]);
    press(&mut model, &sources, &[Key::Char('b'), Key::Char('y')]);
    assert!(
        matches!(model.notice, Some(Notice::Error(_))),
        "{:?}",
        model.notice
    );
    assert_eq!(git(&setup.clone, &["branch", "--show-current"]), "main");

    // The other issue is of a repository this folder is not a clone of.
    press(&mut model, &sources, &[Key::Char('j'), Key::Char('b')]);
    assert_eq!(said(&model), "This folder is not a clone of acme/docs.");
    assert!(model.confirm.is_none());

    model.work.here = Some(setup.root.path().to_owned());
    press(&mut model, &sources, &[Key::Char('b')]);
    assert!(said(&model).contains("inside a clone"), "{}", said(&model));
}

#[test]
fn a_work_item_is_started_in_any_repository_of_its_project() {
    let setup = crate::trial::tests::setup(&[]);
    let address = "https://acme@dev.azure.com/acme/Web%20Shop/_git/api";
    git(&setup.clone, &["remote", "set-url", "origin", address]);
    let sources = [Azure::default().source()];
    let mut model = Model::default();
    model.work.here = Some(setup.clone.clone());
    press(&mut model, &sources, &[Key::Char('i'), Key::Char('b')]);
    let asked = screen(&mut model);
    assert!(
        asked.contains("Switch to new 31-keep-the-basket"),
        "{asked}"
    );
    // A long name is shortened so that the question stays whole.
    model.confirm = None;
    model.work.assigned.issues[0].title = "word ".repeat(30);
    press(&mut model, &sources, &[Key::Char('b')]);
    let asked = screen(&mut model);
    assert!(asked.contains("from origin/main? y / n"), "{asked}");
}
