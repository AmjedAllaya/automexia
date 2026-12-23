//! Opening a pull request, with a stand-in for `gh` that answers like it.

// The stand-in is a shell script.
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Mode, Severity};
use super::Session;

const ADDRESS: &str = "https://github.com/o/r/pull/7";

/// Notes what it is asked. A file beside it says which way to answer.
const STAND_IN: &str = r#"#!/bin/sh
here=$(dirname "$0")
printf '%s\n' "$@" >>"$here/asked"
case "$1 $2" in
"pr view")
    for word in "$@"; do [ "$word" = --web ] && exit 0; done
    if [ -f "$here/opened" ]; then
        echo '{"number":7,"url":"https://github.com/o/r/pull/7","state":"OPEN"}'
    else
        echo 'no pull requests found for branch "x"' >&2
        exit 1
    fi
    ;;
"repo view") echo '{"defaultBranchRef":{"name":"main"}}' ;;
"pr create")
    if [ -f "$here/refuse" ]; then
        echo 'pull request create failed: not allowed' >&2
        exit 1
    fi
    for word in "$@"; do
        case "$word" in --body-file=*) cat "${word#--body-file=}" >"$here/body" ;; esac
    done
    : >"$here/opened"
    echo https://github.com/o/r/pull/7
    ;;
esac
"#;

struct Hub {
    folder: tempfile::TempDir,
}

impl Hub {
    fn new() -> Self {
        let folder = tempfile::tempdir().expect("a folder");
        let program = folder.path().join("gh");
        fs::write(&program, STAND_IN).expect("a stand-in");
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))
            .expect("it can run");
        Self { folder }
    }

    fn open(&self, repo: &Repo) -> Session<'static> {
        let mut session = repo.open();
        session.hub = Some(self.folder.path().join("gh"));
        session
    }

    fn file(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.file(name)).unwrap_or_default()
    }
}

/// A pushed branch with one commit over `main`, and a committed template.
fn feature() -> Repo {
    let repo = Repo::with_remote();
    repo.git(&["switch", "--quiet", "-c", "feat/faster-search"]);
    fs::create_dir(repo.work().join(".github")).expect("a folder");
    repo.write(
        ".github/PULL_REQUEST_TEMPLATE.md",
        "## What\n\n## Checked\n",
    );
    repo.git(&["add", ".github"]);
    repo.git(&["commit", "--quiet", "-m", "Search faster"]);
    repo.git(&["push", "--quiet", "-u", "origin", "feat/faster-search"]);
    repo
}

fn press(repo: &mut Repo, session: &mut Session<'_>, keys: &[Key]) {
    repo.press(session, keys);
}

fn typed(text: &str) -> Vec<Key> {
    text.chars().map(Key::Char).collect()
}

fn form(session: &Session<'_>) -> String {
    match &session.model.mode {
        Mode::Propose(compose) => compose.text.text.clone(),
        other => panic!("no form: {other:?}, {:?}", session.model.notice),
    }
}

#[test]
fn a_pushed_branch_becomes_a_pull_request() {
    let mut repo = feature();
    let hub = Hub::new();
    let mut session = hub.open(&repo);
    press(&mut repo, &mut session, &[Key::Char('o')]);
    assert_eq!(form(&session), "Search faster\n\n## What\n\n## Checked");

    press(&mut repo, &mut session, &typed(" now"));
    press(&mut repo, &mut session, &[Key::Tab]);
    press(&mut repo, &mut session, &typed("@lee, team/search"));
    press(&mut repo, &mut session, &[Key::Enter, Key::Control('d')]);
    press(&mut repo, &mut session, &[Key::Control('s')]);

    assert_eq!(session.model.mode, Mode::Browse);
    let (severity, text) = said(&session);
    assert_eq!(severity, Severity::Info, "{text}");
    assert!(text.contains(ADDRESS), "{text}");
    let asked = hub.read("asked");
    for word in [
        "--base=main",
        "--title=Search faster now",
        "--draft",
        "--reviewer=lee",
        "--reviewer=team/search",
    ] {
        assert!(asked.lines().any(|line| line == word), "{word}: {asked}");
    }
    assert_eq!(hub.read("body"), "## What\n\n## Checked");
    let private = repo.work().join(".git/automexia");
    assert!(!private.join("pull-request-body.md").exists());

    // The same key then offers to show it.
    press(&mut repo, &mut session, &[Key::Char('o')]);
    match &session.model.mode {
        Mode::Confirm { question, .. } => assert!(question.contains("#7")),
        other => panic!("no question: {other:?}"),
    }
    press(&mut repo, &mut session, &[Key::Char('y')]);
    assert_eq!(said(&session).1, "Opened in your browser.");
    assert!(hub.read("asked").lines().any(|line| line == "--web"));
}

#[test]
fn what_is_typed_is_kept_on_leaving_and_when_opening_is_refused() {
    let mut repo = feature();
    let hub = Hub::new();
    let mut session = hub.open(&repo);
    press(&mut repo, &mut session, &[Key::Char('o')]);
    press(&mut repo, &mut session, &typed("!"));
    press(&mut repo, &mut session, &[Key::Control('d'), Key::Escape]);
    assert_eq!(session.model.mode, Mode::Browse);

    // Another visit, even after leaving the screen.
    let mut session = hub.open(&repo);
    press(&mut repo, &mut session, &[Key::Char('o')]);
    assert!(form(&session).starts_with("Search faster!\n"));
    assert!(matches!(&session.model.mode, Mode::Propose(compose) if compose.draft));

    fs::write(hub.file("refuse"), "").expect("a switch");
    press(&mut repo, &mut session, &[Key::Control('s')]);
    let (severity, text) = said(&session);
    assert_eq!(severity, Severity::Error);
    assert_eq!(text, "gh: pull request create failed: not allowed");
    assert!(form(&session).starts_with("Search faster!"));
}

#[test]
fn a_branch_that_is_not_sent_is_not_proposed() {
    let mut repo = Repo::with_remote();
    let hub = Hub::new();
    repo.git(&["switch", "--quiet", "-c", "topic"]);
    let mut session = hub.open(&repo);
    press(&mut repo, &mut session, &[Key::Char('o')]);
    assert_eq!(said(&session).1, "Send this branch first with P.");

    repo.git(&["push", "--quiet", "-u", "origin", "topic"]);
    repo.write("a.txt", "two\n");
    repo.git(&["commit", "--quiet", "-am", "Second"]);
    session.refresh();
    press(&mut repo, &mut session, &[Key::Char('o')]);
    assert!(said(&session).1.contains("Press P first."));
    assert_eq!(
        hub.read("asked"),
        "",
        "gh is not asked about an unsent branch"
    );
}

#[test]
fn a_branch_with_nothing_new_is_not_proposed() {
    let mut repo = Repo::with_remote();
    let hub = Hub::new();
    let mut session = hub.open(&repo);
    press(&mut repo, &mut session, &[Key::Char('o')]);
    assert!(said(&session)
        .1
        .starts_with("main already has these commits."));
}

#[test]
fn without_gh_the_key_says_what_to_install() {
    let mut repo = feature();
    let mut session = repo.open();
    session.hub = None;
    press(&mut repo, &mut session, &[Key::Char('o')]);
    assert!(said(&session).1.contains("install gh"));
    assert_eq!(session.model.mode, Mode::Browse);
}

#[test]
fn a_push_offers_the_next_step_only_off_the_main_branch() {
    let mut repo = Repo::with_remote();
    let hub = Hub::new();
    repo.write("a.txt", "two\n");
    repo.git(&["commit", "--quiet", "-am", "Second"]);
    let mut session = hub.open(&repo);
    press(&mut repo, &mut session, &[Key::Char('P')]);
    assert_eq!(said(&session).1, "Pushed.");

    repo.git(&["switch", "--quiet", "-c", "topic"]);
    session.refresh();
    press(&mut repo, &mut session, &[Key::Char('P')]);
    assert_eq!(said(&session).1, "Pushed. Press o to open a pull request.");
}
