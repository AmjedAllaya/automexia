//! `automexia config check` run as the real executable, as a person and the
//! release upgrade gate run it: it says whether a file loads, exits with a
//! code a script can use, and changes nothing.

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};

fn automexia(config_home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args(args)
        .env("AUTOMEXIA_CONFIG_HOME", config_home)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .expect("start the desktop executable")
}

fn said(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Every file under `directory` with its content.
fn contents(directory: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(contents(&path));
        } else {
            found.push((path.display().to_string(), fs::read(&path).unwrap()));
        }
    }
    found.sort();
    found
}

#[test]
fn it_checks_the_configuration_automexia_would_load() {
    let home = tempfile::tempdir().unwrap();
    fs::write(
        home.path().join("config.toml"),
        "confirm-before-quit = false\n",
    )
    .unwrap();
    let before = contents(home.path());

    let output = automexia(home.path(), &["config", "check", "--strict"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        said(&output).contains("Automexia loads this file."),
        "{output:?}"
    );
    assert_eq!(contents(home.path()), before, "the check wrote something");
}

#[test]
fn its_exit_code_tells_a_script_what_it_found() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("candidate.toml");
    let name = file.to_str().unwrap();

    fs::write(&file, "confirm-before-quitt = false\n").unwrap();
    let output = automexia(home.path(), &["config", "check", name]);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        said(&output).contains("`confirm-before-quitt` is not a setting"),
        "{output:?}"
    );
    let strict = automexia(home.path(), &["config", "check", name, "--strict"]);
    assert_eq!(strict.status.code(), Some(1), "{strict:?}");

    fs::write(&file, "line-height = \"tall\"\n").unwrap();
    let broken = automexia(home.path(), &["config", "check", name]);
    assert_eq!(broken.status.code(), Some(1), "{broken:?}");
    assert!(said(&broken).contains("error: "), "{broken:?}");
}

#[test]
fn with_no_configuration_file_it_creates_none() {
    let home = tempfile::tempdir().unwrap();

    let output = automexia(home.path(), &["config", "check"]);

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(
        said(&output).contains("starts with its defaults"),
        "{output:?}"
    );
    assert_eq!(
        contents(home.path()),
        Vec::new(),
        "the check wrote something"
    );
}
