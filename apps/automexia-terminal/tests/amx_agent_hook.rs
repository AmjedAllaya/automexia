//! The console launcher serves an agent's hook itself instead of starting the
//! desktop executable. Each test runs a private copy of `amx` in a folder that
//! has no `automexia` beside it, so a launch attempt can only fail: success
//! proves the hook was served in the launcher's own process.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

const PERMISSION: &[u8] = br#"{"session_id":"s","cwd":"/w","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"make"}}"#;

struct Lone {
    _folder: tempfile::TempDir,
    launcher: PathBuf,
    spool: tempfile::TempDir,
}

fn lone_launcher() -> Lone {
    let folder = tempfile::tempdir().expect("private launcher folder");
    let source = PathBuf::from(env!("CARGO_BIN_EXE_amx"));
    let launcher = folder
        .path()
        .join(source.file_name().expect("launcher name"));
    std::fs::copy(&source, &launcher).expect("copy the launcher");
    Lone {
        _folder: folder,
        launcher,
        spool: tempfile::tempdir().expect("empty spool folder"),
    }
}

fn run(lone: &Lone, args: &[&str], on_error: &str) -> Output {
    let mut child = Command::new(&lone.launcher)
        .args(args)
        .env("AUTOMEXIA_AGENT_SPOOL", lone.spool.path())
        .env("AUTOMEXIA_AGENT_PANE", "test-1")
        .env("AUTOMEXIA_AGENT_ON_ERROR", on_error)
        .env_remove("AUTOMEXIA_AGENT_CHECKPOINTS")
        .env_remove("AUTOMEXIA_AGENT_DEBUG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the launcher");
    // A launcher that forwards without reading may exit first; that is fine.
    let _ = child
        .stdin
        .take()
        .expect("piped stdin")
        .write_all(PERMISSION);
    child.wait_with_output().expect("wait for the launcher")
}

#[test]
fn the_launcher_serves_a_hook_without_starting_the_desktop_executable() {
    let lone = lone_launcher();
    // No host is running and the pane asks to fail closed, so the hook itself
    // must print a denial. Forwarding would have failed with exit code 127.
    let output = run(&lone, &["agent", "hook", "--agent", "claude-code"], "deny");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let answer: serde_json::Value =
        serde_json::from_slice(&output.stdout).expect("a JSON decision");
    assert_eq!(answer["hookSpecificOutput"]["decision"]["behavior"], "deny");
}

#[test]
fn a_hook_with_no_host_defers_by_default_and_says_nothing() {
    let lone = lone_launcher();
    let output = run(&lone, &["agent", "hook", "--agent", "codex"], "defer");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

#[test]
fn every_other_command_is_still_forwarded_to_the_desktop_executable() {
    let lone = lone_launcher();
    for args in [
        &["agent", "board"][..],
        &["agent", "hook"][..],
        &["agent", "hook", "--agent", "gemini"][..],
        &["agent", "hook", "--agent", "claude-code", "--extra"][..],
        &["agent", "hook", "--agent=claude-code"][..],
        &["--version"][..],
    ] {
        let output = run(&lone, args, "defer");
        assert_eq!(
            output.status.code(),
            Some(127),
            "{args:?} must be forwarded, and no desktop executable sits beside the copy: {output:?}"
        );
        assert!(output.stdout.is_empty(), "{args:?}");
    }
}
