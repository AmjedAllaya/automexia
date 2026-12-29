//! A search that also looks in this folder and the saved chats.

use std::fs;
use std::path::Path;
use std::process::Command;

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::text;

use super::model::{Mode, Model};
use super::{perform, view};
use crate::fixtures::Fake;
use crate::forge::Source;
use crate::inbox::seconds;
use crate::search::{Chats, Hit, Place};

/// Stands in for the application's saved chats.
const CHATS: Chats = Chats {
    search: |words| {
        let asked_about = words.iter().any(|word| word == "token");
        let hit = Hit {
            place: Place::Chat,
            key: "c1".to_owned(),
            title: "Why the \u{1b}[31mtoken expires".to_owned(),
            about: "Claude · 4 messages".to_owned(),
        };
        if asked_about {
            vec![hit]
        } else {
            Vec::new()
        }
    },
    read: |key| match key {
        "c1" => Ok(vec![
            "You:".to_owned(),
            "It \u{1b}[2Jexpires early.".to_owned(),
        ]),
        _ => Err("gone".to_owned()),
    },
};

fn now() -> u64 {
    seconds("2026-12-23T09:00:00Z")
}

fn screen(model: &mut Model) -> String {
    let frame = view::render(model, 90, 30, now());
    assert_eq!(frame.lines.len(), 30);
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

fn typed(model: &mut Model, sources: &[Source], words: &str) {
    press(model, sources, &[Key::Char('/')]);
    let keys: Vec<Key> = words.chars().map(Key::Char).collect();
    press(model, sources, &keys);
    press(model, sources, &[Key::Enter]);
}

fn git(folder: &Path, arguments: &[&str]) {
    let ran = Command::new("git")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(["-c", "core.hooksPath=none", "-c", "commit.gpgsign=false"])
        .args(arguments)
        .current_dir(folder)
        .output()
        .expect("git");
    assert!(ran.status.success(), "{arguments:?}: {ran:?}");
}

/// A clone with a commit and a recorded decision about tokens.
fn clone() -> crate::trial::tests::Setup {
    let setup = crate::trial::tests::setup(&[]);
    let folder = setup.clone.join("docs/decisions");
    fs::create_dir_all(&folder).unwrap();
    let record = "# Keep them short\n\nA long token cannot be taken back.\n";
    fs::write(folder.join("2026-12-01-keep.md"), record).unwrap();
    git(&setup.clone, &["add", "-A"]);
    let message = "Refresh the Token before it ends";
    git(&setup.clone, &["commit", "--quiet", "-m", message]);
    setup
}

/// Move down to the row that shows `words`.
fn go_to(model: &mut Model, sources: &[Source], words: &str) {
    for _ in 0..30 {
        let found = screen(model)
            .lines()
            .any(|line| line.starts_with('▸') && line.contains(words));
        if found {
            return;
        }
        press(model, sources, &[Key::Char('j')]);
    }
    panic!("{words} is not listed:\n{}", screen(model));
}

#[test]
fn a_search_finds_and_reads_commits_decisions_and_chats() {
    let setup = clone();
    let sources = [Fake::default().source("")];
    let mut model = Model::default();
    model.work.here = Some(setup.clone.clone());
    model.beside.chats = Some(CHATS);
    typed(&mut model, &sources, "token");
    let listed = screen(&mut model);
    for part in [
        "Commits in this folder",
        "Refresh the Token before it ends",
        "Decisions in this folder",
        "Keep them short",
        "Saved chats",
        "Claude · 4 messages",
    ] {
        assert!(listed.contains(part), "{part}\n{listed}");
    }
    assert!(!listed.contains('\u{1b}'), "{listed}");

    for (row, shown) in [
        ("Refresh the Token", "docs/decisions/2026-12-01-keep.md"),
        ("Keep them short", "A long token cannot be taken back."),
        ("token expires", "expires early."),
    ] {
        go_to(&mut model, &sources, row);
        press(&mut model, &sources, &[Key::Enter]);
        assert_eq!(model.mode, Mode::Found, "{:?}", model.notice);
        let read = screen(&mut model);
        assert!(read.contains(shown), "{shown}\n{read}");
        assert!(!read.contains('\u{1b}'), "{read}");
        press(&mut model, &sources, &[Key::Escape]);
        assert_eq!(model.mode, Mode::Inbox);
    }

    // Leaving the results leaves what was found with them.
    press(&mut model, &sources, &[Key::Escape]);
    assert!(model.beside.hits.is_empty());
}

#[test]
fn what_is_here_is_found_when_no_service_answers() {
    let setup = clone();
    let mut model = Model::default();
    model.work.here = Some(setup.clone.clone());
    typed(&mut model, &[], "token");
    let listed = screen(&mut model);
    assert!(listed.contains("Keep them short"), "{listed}");
    assert!(listed.contains("Not signed in."), "{listed}");
    assert!(!listed.contains("Nothing matched"), "{listed}");
    // A pull request named by its place is opened, not looked for here.
    typed(&mut model, &[], "acme/web#41");
    assert!(model.pull.is_none());
}
