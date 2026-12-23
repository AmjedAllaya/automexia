//! Journeys that keep a file out of Git, or in Git LFS.

use super::journey_tests::{said, Repo};
use super::keys::Key;
use super::model::{Section, Severity};
use super::view::plain;
use crate::git::Git;
use crate::storage;

#[test]
fn a_staged_secret_is_left_out_and_comes_back() {
    let mut repo = Repo::with_remote();
    repo.write(".env", "KEY=1\n");
    repo.git(&["add", ".env"]);

    let mut session = repo.open();
    assert!(plain(&session.model).contains("possible secret: .env (i leaves it out)"));
    repo.select(&mut session, Section::Staged, ".env");
    repo.press(&mut session, &[Key::Char('i')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert_eq!(repo.read(".env"), "KEY=1\n");
    assert_eq!(repo.read(".gitignore"), "/.env\n");
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
    assert_eq!(
        repo.git(&["status", "--porcelain", "--untracked-files=all"]),
        "?? .gitignore"
    );

    repo.undo(&mut session);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert!(!repo.work().join(".gitignore").exists());
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), ".env");
}

#[test]
fn ignoring_refuses_what_it_cannot_do() {
    let mut repo = Repo::with_remote();
    repo.write("a.txt", "changed\n");
    std::fs::create_dir(repo.work().join("sub")).expect("a folder");
    repo.write("sub/.gitignore", "!keep.log\n");
    repo.write("sub/keep.log", "kept\n");

    let mut session = repo.open();
    repo.select(&mut session, Section::Changes, "a.txt");
    repo.press(&mut session, &[Key::Char('i')]);
    assert!(said(&session).1.starts_with("Git already tracks this file"));

    // The folder's own list brings it back, so the line is taken out again.
    repo.select(&mut session, Section::Changes, "sub/keep.log");
    repo.press(&mut session, &[Key::Char('i')]);
    assert!(
        said(&session).1.starts_with("Another rule"),
        "{:?}",
        said(&session)
    );
    assert!(!repo.work().join(".gitignore").exists());
}

#[test]
fn a_file_is_given_to_git_lfs_and_taken_back() {
    let mut repo = Repo::with_remote();
    repo.write("big.bin", "not really big\n");
    let mut session = repo.open();
    repo.select(&mut session, Section::Changes, "big.bin");

    let git = Git::open(&repo.work()).expect("a repository");
    if !storage::lfs_available(&git) {
        repo.press(&mut session, &[Key::Char('L')]);
        assert!(said(&session).1.starts_with("Git LFS is not installed"));
        return;
    }
    repo.press(&mut session, &[Key::Char('L'), Key::Char('y')]);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert!(repo
        .git(&["cat-file", "blob", ":0:big.bin"])
        .starts_with("version https://git-lfs.github.com/spec/"));
    assert!(repo.read(".gitattributes").contains("filter=lfs"));
    assert_eq!(repo.read("big.bin"), "not really big\n");

    repo.undo(&mut session);
    assert_eq!(said(&session).0, Severity::Info, "{:?}", said(&session));
    assert!(!repo.work().join(".gitattributes").exists());
    assert_eq!(repo.git(&["diff", "--cached", "--name-only"]), "");
}
