use clap::Parser;

use super::*;

#[derive(Parser)]
struct Line {
    #[command(flatten)]
    command: CheckpointCommand,
}

fn run(git: &SystemGit, folder: &Path, args: &[&str]) -> String {
    let line = Line::parse_from(["checkpoint"].iter().chain(args));
    answer(git, &line.command, folder).unwrap()
}

#[test]
fn a_person_lists_looks_at_and_restores_a_checkpoint() {
    let folder = tempfile::tempdir().unwrap();
    let global = folder.path().join("gitconfig");
    std::fs::write(&global, "[user]\nname = A\nemail = a@example.invalid\n").unwrap();
    let app = folder.path().join("app");
    std::fs::create_dir(&app).unwrap();
    let git = SystemGit::new()
        .with_env("GIT_CONFIG_NOSYSTEM", "1")
        .with_env("GIT_CONFIG_GLOBAL", &global);
    let init = crate::worktree::Git::run(&git, &app, &["init", "-q"]).unwrap();
    assert!(init.success, "{}", init.stderr);

    let empty = run(&git, &app, &["list"]);
    assert!(empty.starts_with("No checkpoints here yet."), "{empty}");

    std::fs::write(app.join("a.txt"), "before\n").unwrap();
    Repository::open(git.clone(), Place::Here(app.clone()), BUDGET)
        .unwrap()
        .save("codex: add retry")
        .unwrap();
    std::fs::write(app.join("a.txt"), "after\n").unwrap();
    std::fs::write(app.join("b.txt"), "new\n").unwrap();

    let list = run(&git, folder.path(), &["list", "--repo", "app"]);
    assert!(list.contains("      2  codex: add retry"), "{list}");

    let shown = run(&git, &app, &["show", "1"]);
    assert!(shown.contains("change back  a.txt"), "{shown}");
    assert!(shown.contains("delete       b.txt"), "{shown}");

    let asked = run(&git, &app, &["restore", "1"]);
    assert!(asked.ends_with("Nothing was changed. Add --yes to restore.\n"));
    assert_eq!(
        std::fs::read_to_string(app.join("a.txt")).unwrap(),
        "after\n"
    );

    let done = run(&git, &app, &["restore", "1", "--yes"]);
    assert!(done.contains("Restored: 1 put back, 1 deleted."), "{done}");
    assert_eq!(
        std::fs::read_to_string(app.join("a.txt")).unwrap(),
        "before\n"
    );
    assert!(!app.join("b.txt").exists());

    let same = run(&git, &app, &["show", "2"]);
    assert!(
        same.contains("already as this checkpoint has them"),
        "{same}"
    );

    let line = Line::parse_from(["checkpoint", "show", "9"]);
    let missing = answer(&git, &line.command, &app).unwrap_err().to_string();
    assert!(missing.starts_with("there is no checkpoint 9"), "{missing}");
}
