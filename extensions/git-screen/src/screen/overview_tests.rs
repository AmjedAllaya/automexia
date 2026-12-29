//! The list of repositories against real ones.

use std::fs;
use std::path::{Path, PathBuf};

use super::journey_tests::Repo;
use super::keys::Key;
use super::overview::{List, Step};
use crate::git::find_program;
use crate::overview::{self, Repository, State, Summary, MAX_DEPTH};

fn git() -> PathBuf {
    std::env::var_os("PATH")
        .and_then(|path| find_program("git", &path))
        .expect("these tests need Git")
}

fn summary(folder: &Path) -> Summary {
    match overview::read(&git(), folder).state {
        State::Read(summary) => summary,
        other => panic!("{other:?}"),
    }
}

fn shown(list: &mut List, columns: usize, rows: usize) -> String {
    let frame = list.frame(columns, rows);
    let lines = frame.lines.iter().map(|line| {
        let parts = line.iter().map(|(_, text)| text.as_str());
        parts.collect::<String>().trim_end().to_owned()
    });
    lines.collect::<Vec<_>>().join("\n")
}

#[test]
fn what_is_only_here_is_counted() {
    let repo = Repo::with_remote();
    let clean = summary(&repo.work());
    assert!(!clean.needs_a_look(), "{clean:?}");
    assert_eq!(clean.branch.as_deref(), Some("main"));
    assert!(clean.remote);

    // A commit on a branch that is not checked out counts too.
    repo.git(&["checkout", "--quiet", "-b", "topic"]);
    repo.write("b.txt", "two\n");
    repo.git(&["add", "b.txt"]);
    repo.git(&["commit", "--quiet", "-m", "Second"]);
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write("a.txt", "one\nset aside\n");
    repo.git(&["stash", "push", "--quiet"]);
    repo.write("a.txt", "one\nchanged\n");
    repo.write("new.txt", "new\n");

    let waiting = summary(&repo.work());
    assert_eq!(
        (waiting.changed, waiting.unpushed, waiting.stashes),
        (2, 1, 1),
        "{waiting:?}"
    );
    assert!(waiting.needs_a_look());
}

#[test]
fn a_stopped_merge_and_a_repository_without_a_remote_are_named() {
    let repo = Repo::new();
    repo.write("a.txt", "one\n");
    repo.git(&["add", "a.txt"]);
    repo.git(&["commit", "--quiet", "-m", "First"]);
    repo.git(&["checkout", "--quiet", "-b", "side"]);
    repo.write("a.txt", "side\n");
    repo.git(&["commit", "--quiet", "-am", "Side"]);
    repo.git(&["checkout", "--quiet", "main"]);
    repo.write("a.txt", "main\n");
    repo.git(&["commit", "--quiet", "-am", "Main"]);
    repo.git(&["merge", "side"]);

    let stopped = summary(&repo.work());
    assert_eq!(stopped.unfinished, Some("merge"));
    // With no remote there is nowhere to have pushed to.
    assert_eq!((stopped.remote, stopped.unpushed), (false, 0));
}

#[test]
fn a_repository_that_names_programs_is_not_read_and_nothing_runs() {
    let repo = Repo::with_remote();
    let marker = repo.home.path().join("ran");
    let program = format!("touch '{}'", marker.to_string_lossy().replace('\\', "/"));
    repo.git(&["config", "filter.planted.clean", &program]);
    repo.write(".gitattributes", "*.txt filter=planted\n");
    repo.write("a.txt", "changed\n");

    let read = overview::read(&git(), &repo.work());
    assert_eq!(read.state, State::NotRead);
    assert!(!marker.exists(), "reading ran the repository's program");
}

#[test]
fn repositories_are_found_below_a_folder_but_not_everywhere() {
    let home = tempfile::tempdir().expect("a folder");
    let repository = |path: &str| {
        let folder = home.path().join(path);
        fs::create_dir_all(folder.join(".git")).expect("folders");
        folder
    };
    let first = repository("api");
    let second = repository("work/site");
    // Inside a repository, hidden, installed packages and too deep.
    repository("api/vendored");
    repository(".cache/hidden");
    repository("work/node_modules/package");
    repository("a/b/c/d/too-deep");

    let found = overview::find(home.path());
    assert_eq!(found.folders, [first.clone(), second]);
    assert!(found.more, "something was below {MAX_DEPTH} levels");

    // The folder itself can be the repository.
    let found = overview::find(&first);
    assert_eq!(found.folders, [first]);
    assert!(!found.more);
}

#[test]
fn the_list_puts_waiting_work_first_and_opens_what_is_chosen() {
    let entry = |name: &str, state: State| Repository {
        folder: Path::new("projects").join(name),
        state,
    };
    let clean = State::Read(Summary {
        branch: Some("main".to_owned()),
        remote: true,
        ..Summary::default()
    });
    let waiting = State::Read(Summary {
        branch: Some("fix-login".to_owned()),
        changed: 2,
        unpushed: 1,
        stashes: 1,
        behind: 3,
        unfinished: Some("rebase"),
        remote: true,
    });
    let repositories = vec![
        entry("aaa", clean),
        entry("bbb\x1b[2J", State::Failed("git: broken".to_owned())),
        entry("web", waiting),
        entry("zzz", State::NotRead),
    ];
    let mut list = List::new(PathBuf::from("projects"), repositories, true);

    let screen = shown(&mut list, 120, 12);
    let expected = "Repositories in projects   1 of 4 need a look";
    assert!(screen.starts_with(expected), "{screen}");
    let web = screen.find("web").expect("web");
    let clean_row = screen.find("aaa").expect("aaa");
    assert!(web < clean_row, "{screen}");
    let notes = "rebase not finished, 2 changed, ↑1 to push, 1 set aside, ↓3 to pull";
    assert!(screen.contains(notes), "{screen}");
    assert!(screen.contains("main       clean"), "{screen}");
    assert!(screen.contains("folders deep"), "{screen}");
    assert!(!screen.contains('\x1b'), "{screen:?}");

    assert_eq!(list.key(&Key::Char('k')), Step::Stay);
    let open = Step::Open(Path::new("projects").join("web"));
    assert_eq!(list.key(&Key::Enter), open);
    list.key(&Key::Char('G'));
    let last = Step::Open(Path::new("projects").join("aaa"));
    assert_eq!(list.key(&Key::Enter), last);
    assert_eq!(list.key(&Key::Char('r')), Step::ReadAgain);
    assert_eq!(list.key(&Key::Escape), Step::Leave);

    // A short, narrow pane keeps the chosen row in sight and every line fits.
    let small = list.frame(30, 6);
    assert_eq!(small.lines.len(), 6);
    let text = shown(&mut list, 30, 6);
    assert!(text.contains("▸ aaa"), "{text}");
    for line in text.lines() {
        assert!(crate::text::width(line) <= 30, "{line:?}");
    }

    let plain = list.plain();
    assert!(plain.contains("web"), "{plain}");
    assert_eq!(plain.lines().count(), 6, "{plain}");

    let mut none = List::new(PathBuf::from("empty"), Vec::new(), false);
    assert!(shown(&mut none, 100, 8).contains("No Git repository"));
    assert_eq!(none.key(&Key::Enter), Step::Stay);
    assert_eq!(none.key(&Key::Char('j')), Step::Stay);
}
