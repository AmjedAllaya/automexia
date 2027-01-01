//! What a person reads from the command line: messages, not internal structures.

use std::process::{Command, Output};

fn automexia(args: &[&str]) -> Output {
    let config = tempfile::tempdir().expect("make a configuration folder");
    Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args(args)
        .env("AUTOMEXIA_CONFIG_HOME", config.path())
        .output()
        .expect("start automexia")
}

#[test]
fn a_failed_command_prints_its_message() {
    let output = automexia(&["cd", "nosuchplace", "--print"]);

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim_end(),
        "Error: unknown place; run amx cd to list the places"
    );
}

#[test]
fn shortcuts_are_listed_and_found_as_they_are_written() {
    let output = automexia(&[
        "--list-keybinds",
        "--platform",
        "windows",
        "--explain",
        "ctrl+shift+v",
    ]);
    let text = String::from_utf8_lossy(&output.stdout);

    assert!(output.status.success(), "{text}");
    assert!(
        text.lines()
            .any(|line| line.starts_with("ctrl+shift+v ") && line.ends_with("Paste")),
        "{text}"
    );
}
