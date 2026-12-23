//! The `automexia mcp` command is served by the AI app connector. These tests
//! run the real desktop executable the way an AI app does: it starts it, writes
//! one message on each line and reads the answers.

use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use serde_json::{json, Value};

fn automexia(config_home: &Path, args: &[&str], input: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args(args)
        .current_dir(config_home)
        .env("AUTOMEXIA_CONFIG_HOME", config_home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the desktop executable");
    child
        .stdin
        .take()
        .expect("an input")
        .write_all(input.as_bytes())
        .expect("sent");
    child.wait_with_output().expect("it ends with its input")
}

fn turn_on(config_home: &Path) {
    let switch = config_home.join("extensions/automexia.connector");
    std::fs::create_dir_all(&switch).unwrap();
    std::fs::write(switch.join("installed"), "").unwrap();
}

/// What an app sends to save a chat, after saying who it is.
fn saving() -> String {
    let messages = [
        json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25",
            "capabilities": {},
            "clientInfo": { "name": "an-app", "version": "1" },
        }}),
        json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
        json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
            "name": "chat_save",
            "arguments": {
                "title": "Release plan",
                "messages": [{ "from": "user", "text": "When do we ship?" }],
            },
        }}),
    ];
    messages
        .iter()
        .map(|message| format!("{message}\n"))
        .collect()
}

fn replies(output: &Output) -> Vec<Value> {
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(|line| serde_json::from_str(line).expect("only protocol messages"))
        .collect()
}

#[test]
fn an_app_saves_a_chat_once_the_connector_is_turned_on() {
    let home = tempfile::tempdir().unwrap();
    let off = replies(&automexia(home.path(), &["mcp"], &saving()));
    assert_eq!(off.len(), 2, "a notification gets no answer: {off:?}");
    assert_eq!(off[1]["result"]["isError"], true);
    assert!(off[1]["result"]["content"][0]["text"]
        .as_str()
        .unwrap()
        .contains("turned off"));
    assert!(!home.path().join("chats").exists(), "nothing was written");

    turn_on(home.path());
    let on = replies(&automexia(home.path(), &["mcp"], &saving()));
    assert_eq!(on[0]["result"]["serverInfo"]["name"], "automexia");
    assert_eq!(on[1]["result"]["isError"], false, "{on:?}");
    let list = automexia(home.path(), &["chat", "list"], "");
    assert!(
        String::from_utf8_lossy(&list.stdout)
            .contains("AI app   Release plan  (1 message)"),
        "{list:?}"
    );
}

#[test]
fn the_setup_is_shown_and_mistakes_exit_with_two() {
    let home = tempfile::tempdir().unwrap();
    let setup = automexia(home.path(), &["mcp", "setup"], "");
    assert_eq!(setup.status.code(), Some(0), "{setup:?}");
    let shown = String::from_utf8_lossy(&setup.stdout);
    assert!(shown.contains("First turn it on"), "{shown}");
    assert!(shown.contains("codex mcp add automexia -- "), "{shown}");
    let mistake = automexia(home.path(), &["mcp", "--no-such-flag"], "");
    assert_eq!(mistake.status.code(), Some(2), "{mistake:?}");
}
