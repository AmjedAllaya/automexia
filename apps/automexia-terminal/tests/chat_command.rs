//! The `automexia chat` command is served by the Chats extension. These tests
//! run the real desktop executable: the command is listed, imports an export
//! into the configuration folder, reads it back and can be switched off.

use std::path::Path;
use std::process::{Command, Output, Stdio};

fn automexia(config_home: &Path, folder: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_automexia"))
        .args(args)
        .current_dir(folder)
        .env("AUTOMEXIA_CONFIG_HOME", config_home)
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .output()
        .expect("start the desktop executable")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

const EXPORT: &str = r#"[{"uuid": "a", "name": "Release plan", "chat_messages": [
  {"sender": "human", "created_at": "2026-12-02T09:00:00Z",
   "text": "When do we ship?"},
  {"sender": "assistant", "created_at": "2026-12-02T09:01:00Z",
   "text": "On Friday."}
]}]"#;

#[test]
fn the_command_is_listed_and_explains_itself() {
    let home = tempfile::tempdir().unwrap();
    let help = automexia(home.path(), home.path(), &["--help"]);
    assert_eq!(help.status.code(), Some(0), "{help:?}");
    assert!(
        text(&help.stdout)
            .lines()
            .any(|line| line.trim_start().starts_with("chat ")),
        "{}",
        text(&help.stdout)
    );
    let own = automexia(home.path(), home.path(), &["chat", "--help"]);
    assert_eq!(own.status.code(), Some(0), "{own:?}");
    assert!(
        text(&own.stdout).contains("Usage: automexia chat"),
        "{own:?}"
    );
    let mistake = automexia(home.path(), home.path(), &["chat", "--no-such-flag"]);
    assert_eq!(mistake.status.code(), Some(2), "{mistake:?}");
}

#[test]
fn an_export_is_imported_listed_searched_and_shown() {
    let home = tempfile::tempdir().unwrap();
    let work = tempfile::tempdir().unwrap();
    std::fs::write(work.path().join("conversations.json"), EXPORT).unwrap();
    let imported = automexia(
        home.path(),
        work.path(),
        &["chat", "import", "conversations.json"],
    );
    assert_eq!(imported.status.code(), Some(0), "{imported:?}");
    assert!(
        text(&imported.stdout).starts_with("Read 1 chat: 1 new"),
        "{imported:?}"
    );
    // Without a terminal the chats are listed.
    let list = automexia(home.path(), work.path(), &["chat"]);
    let shown = text(&list.stdout);
    assert!(
        shown.ends_with("  2026-12-02  Claude   Release plan  (2 messages)\n"),
        "{list:?}"
    );
    let name = shown.split(' ').next().unwrap();
    let found = automexia(
        home.path(),
        work.path(),
        &["chat", "list", "--search", "friday"],
    );
    assert_eq!(text(&found.stdout), shown, "{found:?}");
    let read = automexia(home.path(), work.path(), &["chat", "show", name]);
    assert!(
        text(&read.stdout).contains("## Claude · 2026-12-02 09:01 UTC\n\nOn Friday."),
        "{read:?}"
    );
    assert!(home.path().join("chats").is_dir(), "kept with the settings");
}

#[test]
fn a_switched_off_extension_says_so() {
    let home = tempfile::tempdir().unwrap();
    let switch = home.path().join("extensions/automexia.chats");
    std::fs::create_dir_all(&switch).unwrap();
    std::fs::write(switch.join("disabled"), "").unwrap();
    let off = automexia(home.path(), home.path(), &["chat", "list"]);
    assert_eq!(off.status.code(), Some(1), "{off:?}");
    assert!(text(&off.stderr).contains("Chats is turned off"), "{off:?}");
    assert!(!home.path().join("chats").exists(), "nothing was written");
}
