//! The `automexia git` command is served by the Git screen extension. These
//! tests run the real desktop executable: the command is listed, parses its own
//! arguments, reads a real repository and can be switched off.

use std::path::Path;
use std::process::{Command, Output, Stdio};

fn automexia(config_home: &Path, folder: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args(args)
        .current_dir(folder)
        .env("AUTOMEXIA_CONFIG_HOME", config_home)
        .env(
            "GIT_CONFIG_GLOBAL",
            config_home.join("no-git-configuration"),
        )
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .expect("start the desktop executable")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn git(folder: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(args)
        .stdin(Stdio::null())
        .status()
        .expect("these tests need Git");
    assert!(status.success(), "git {args:?}");
}

#[test]
fn the_command_is_listed_and_explains_itself() {
    let home = tempfile::tempdir().unwrap();
    let help = automexia(home.path(), home.path(), &["--help"]);
    assert_eq!(help.status.code(), Some(0), "{help:?}");
    assert!(
        text(&help.stdout)
            .lines()
            .any(|line| line.trim_start().starts_with("git ")),
        "{}",
        text(&help.stdout)
    );
    let own = automexia(home.path(), home.path(), &["git", "--help"]);
    assert_eq!(own.status.code(), Some(0), "{own:?}");
    assert!(
        text(&own.stdout).contains("Usage: automexia git"),
        "{own:?}"
    );
    let mistake = automexia(home.path(), home.path(), &["git", "--no-such-flag"]);
    assert_eq!(mistake.status.code(), Some(2), "{mistake:?}");
}

#[test]
fn without_a_terminal_the_changes_of_the_current_folder_are_printed() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    git(work.path(), &["init", "--quiet"]);
    std::fs::write(work.path().join("notes.txt"), "hello\n").unwrap();
    let output = automexia(home.path(), work.path(), &["git"]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let shown = text(&output.stdout);
    assert!(shown.contains("Changes:\n  new      notes.txt"), "{shown}");
}

#[test]
fn outside_a_repository_and_when_switched_off_it_says_why() {
    let home = tempfile::tempdir().unwrap();
    let empty = tempfile::tempdir().unwrap();
    let outside = automexia(home.path(), empty.path(), &["git"]);
    assert_eq!(outside.status.code(), Some(1), "{outside:?}");
    assert!(
        text(&outside.stderr).starts_with("Error: No Git working folder here"),
        "{outside:?}"
    );

    let switch = home.path().join("extensions/automexia.git-screen");
    std::fs::create_dir_all(&switch).unwrap();
    std::fs::write(switch.join("disabled"), "").unwrap();
    let off = automexia(home.path(), empty.path(), &["git"]);
    assert_eq!(off.status.code(), Some(1), "{off:?}");
    assert!(text(&off.stderr).contains("turned off"), "{off:?}");
}
