//! `automexia connect` starts the system OpenSSH client with exactly the saved
//! server's arguments and gives back its exit status.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Output, Stdio};

/// A folder with a private configuration and an `ssh` that records its
/// arguments and ends with status 37.
fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("bin")).unwrap();
    let ssh = root.path().join("bin/ssh");
    std::fs::write(
        &ssh,
        "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$AMX_RECORD\"\nexit 37\n",
    )
    .unwrap();
    std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o700)).unwrap();
    root
}

fn connect(root: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_automexia"))
        .arg("connect")
        .args(arguments)
        .env_clear()
        .env("PATH", root.join("bin"))
        .env("HOME", root)
        .env("AUTOMEXIA_CONFIG_HOME", root.join("config"))
        .env("AMX_RECORD", root.join("record"))
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

fn recorded(root: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(root.join("record")).unwrap();
    std::fs::remove_file(root.join("record")).unwrap();
    text.lines().map(str::to_owned).collect()
}

#[test]
fn a_saved_server_opens_with_the_hub_arguments_and_keeps_the_exit_status() {
    let root = fixture();
    let root = root.path();
    let saved = connect(root, &["add", "web-01", "deploy@web.example.com:2222"]);
    assert!(saved.status.success(), "{saved:?}");
    assert!(!root.join("record").exists(), "saving must not connect");

    let opened = connect(root, &["web-01"]);
    assert_eq!(opened.status.code(), Some(37), "{opened:?}");
    assert!(opened.stdout.is_empty() && opened.stderr.is_empty());
    let arguments = recorded(root);
    assert_eq!(
        arguments[arguments.len() - 5..],
        ["-l", "deploy", "-p", "2222", "web.example.com"]
    );
    for guard in [
        "-oForwardAgent=no",
        "-oPermitLocalCommand=no",
        "-oStrictHostKeyChecking=ask",
    ] {
        assert!(arguments.iter().any(|argument| argument == guard));
    }

    let ran = connect(root, &["web", "systemctl status", "nginx"]);
    assert_eq!(ran.status.code(), Some(37));
    let arguments = recorded(root);
    assert_eq!(
        arguments[arguments.len() - 3..],
        ["web.example.com", "systemctl status", "nginx"]
    );
}

#[test]
fn a_host_that_is_not_saved_reaches_ssh_without_added_options() {
    let root = fixture();
    let root = root.path();
    for (typed, wanted) in [
        ("bastion", &["bastion"][..]),
        (
            "ops@db.example.com:2222",
            &["-p", "2222", "ops@db.example.com"],
        ),
    ] {
        let opened = connect(root, &[typed]);
        assert_eq!(opened.status.code(), Some(37), "{opened:?}");
        assert_eq!(recorded(root), wanted);
    }
}

#[test]
fn nothing_is_started_when_the_server_is_unclear() {
    let root = fixture();
    let root = root.path();
    for name in ["web-01", "web-02"] {
        assert!(connect(root, &["add", name, "web.example.com"])
            .status
            .success());
    }
    let tagged = ["add", "--tag", "production", "shop", "shop.example.com"];
    assert!(connect(root, &tagged).status.success());
    for (typed, reason) in [
        (&["web"][..], "web-01, web-02"),
        (&["sh"], "marked production"),
        (&["web-01", "--", "-oProxyCommand=x"], "starts with a dash"),
    ] {
        let refused = connect(root, typed);
        assert_eq!(refused.status.code(), Some(1), "{refused:?}");
        let reported = String::from_utf8(refused.stderr).unwrap();
        assert!(reported.contains(reason), "{reported}");
        assert!(!root.join("record").exists());
    }
}
