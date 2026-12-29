//! Reading exports of each service, packed and unpacked.

use std::path::Path;

use crate::model::{Chat, Source, Speaker};
use crate::{fixtures, import};

fn read(path: &Path) -> Result<(import::Tally, Vec<Chat>), String> {
    let mut chats = Vec::new();
    let tally = import::read(path, &mut |chat| {
        chats.push(chat);
        Ok(())
    })?;
    Ok((tally, chats))
}

fn texts(chat: &Chat) -> Vec<(Speaker, &str)> {
    chat.messages
        .iter()
        .map(|message| (message.speaker, message.text.as_str()))
        .collect()
}

fn put(folder: &Path, name: &str, content: &str) -> std::path::PathBuf {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
    std::fs::write(&path, content).expect("written");
    path
}

#[test]
fn a_claude_file_keeps_what_was_said_and_names_attached_files() {
    let home = tempfile::tempdir().expect("a folder");
    let path = put(home.path(), "anything.json", &fixtures::claude());
    let (tally, chats) = read(&path).expect("read");
    assert_eq!(tally.chats, 1);
    assert_eq!(
        texts(&chats[0]),
        [
            (Speaker::You, "When do we ship?\n\n[file: plan.md]"),
            (Speaker::Assistant, "On Friday."),
        ]
    );
}

#[test]
fn chatgpt_keeps_the_current_branch_without_tool_calls_or_hidden_text() {
    let home = tempfile::tempdir().expect("a folder");
    let path = put(home.path(), "conversations.json", &fixtures::chatgpt());
    let (_, chats) = read(&path).expect("read");
    assert_eq!(chats[0].source, Source::ChatGpt);
    assert_eq!(chats[0].title, "Cache bug");
    assert_eq!(
        texts(&chats[0]),
        [
            (Speaker::You, "[attachment]\n\nWhy is it stale?"),
            (Speaker::Assistant, "The key lacks the tenant."),
        ]
    );
}

#[test]
fn gemini_prompts_are_grouped_by_conversation_and_else_by_day() {
    let home = tempfile::tempdir().expect("a folder");
    put(
        home.path(),
        "Takeout/My Activity/Gemini Apps/MyActivity.json",
        &fixtures::gemini(),
    );
    let (tally, chats) = read(home.path()).expect("read");
    assert_eq!((tally.chats, tally.skipped), (2, 1));
    let day = &chats[0];
    assert_eq!(day.title, "Gemini prompts of 2026-11-30");
    assert_eq!(texts(day), [(Speaker::You, "A question of its own")]);
    let conversation = &chats[1];
    assert_eq!(conversation.external_id, "abc123");
    assert_eq!(conversation.title, "How do I roll back?");
    assert_eq!(
        texts(conversation)[2..],
        [
            (Speaker::You, "and then?"),
            (Speaker::Assistant, "Then test it."),
        ]
    );
}

#[test]
fn folders_without_chats_and_broken_files_say_why() {
    let home = tempfile::tempdir().expect("a folder");
    assert!(read(home.path()).unwrap_err().starts_with("no chat export"));
    put(
        home.path(),
        "Takeout/My Activity/Gemini Apps/MyActivity.html",
        "<p>",
    );
    assert!(read(home.path()).unwrap_err().contains("choose JSON"));
    let broken = put(home.path(), "broken.json", "[{\"uuid\": ");
    assert!(read(&broken).unwrap_err().contains("could not be read"));
    let other = put(home.path(), "other.json", "{\"a\": 1}");
    assert!(read(&other).unwrap_err().starts_with("no chat export"));
    assert!(read(&home.path().join("missing"))
        .unwrap_err()
        .contains("cannot be opened"));
}

#[test]
fn a_problem_saving_stops_the_import() {
    let home = tempfile::tempdir().expect("a folder");
    let path = put(home.path(), "conversations.json", &fixtures::claude());
    let failed = import::read(&path, &mut |_| Err("the disk is full".to_owned()));
    assert!(failed.unwrap_err().contains("the disk is full"));
}
