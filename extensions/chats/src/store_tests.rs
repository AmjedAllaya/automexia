//! Keeping chats, their marks and the index.

use crate::fixtures;
use crate::model::{Chat, Message, Source, Speaker};
use crate::store::{Saved, Store};

fn chat(messages: &[(&str, i64)]) -> Chat {
    let messages = messages
        .iter()
        .filter_map(|&(text, time)| Message::new(Speaker::You, text, Some(time)))
        .collect();
    Chat::new(Source::Claude, "one", "Plan", messages)
}

fn open(home: &std::path::Path) -> Store {
    Store::open(home.join("chats"), fixtures::files()).expect("a store")
}

#[test]
fn importing_again_keeps_marks_even_on_messages_that_are_gone() {
    let home = tempfile::tempdir().expect("a folder");
    let mut store = open(home.path());
    let first = chat(&[("keep me", 1), ("deleted later", 2)]);
    let id = first.id();
    assert_eq!(store.save(first.clone(), 100), Ok(Saved::New));
    store.mark(&id, 0, true).expect("marked");
    store.mark(&id, 1, true).expect("marked");
    assert_eq!(store.save(first, 200), Ok(Saved::Unchanged));

    let newer = chat(&[("keep me", 1), ("something new", 3)]);
    assert_eq!(store.save(newer.clone(), 300), Ok(Saved::Updated));
    let held = store.load(&id).expect("held");
    let marks: Vec<_> = held
        .messages
        .iter()
        .map(|message| (message.text.as_str(), message.marked))
        .collect();
    assert_eq!(
        marks,
        [
            ("keep me", true),
            ("something new", false),
            ("deleted later", true)
        ]
    );
    // The same newer export again changes nothing and adds nothing.
    assert_eq!(store.save(newer, 400), Ok(Saved::Unchanged));
}

#[test]
fn an_older_export_does_not_replace_a_newer_copy() {
    let home = tempfile::tempdir().expect("a folder");
    let mut store = open(home.path());
    let newer = chat(&[("a", 1), ("b", 9)]);
    let id = newer.id();
    store.save(newer, 100).expect("saved");
    assert_eq!(store.save(chat(&[("a", 1)]), 200), Ok(Saved::Unchanged));
    assert_eq!(store.load(&id).expect("held").messages.len(), 2);
}

#[test]
fn a_lost_or_stale_index_is_rebuilt_from_the_files() {
    let home = tempfile::tempdir().expect("a folder");
    let mut store = open(home.path());
    let saved = chat(&[("a", 1)]);
    let id = saved.id();
    store.save(saved, 100).expect("saved");
    drop(store);
    let index = home.path().join("chats/index.json");
    std::fs::write(&index, "not json").expect("broken");
    assert_eq!(open(home.path()).list()[0].id, id);

    std::fs::remove_file(home.path().join(format!("chats/{id}.json"))).expect("removed");
    assert!(open(home.path()).list().is_empty());
}

#[test]
fn only_names_of_this_store_are_accepted() {
    let home = tempfile::tempdir().expect("a folder");
    let mut store = open(home.path());
    assert!(store.load("../index").is_err());
    assert!(store.remove("..").is_err());
    assert!(store.find("").is_err());
    store.save(chat(&[("a", 1)]), 1).expect("saved");
    let id = store.list()[0].id.clone();
    assert_eq!(store.find(&id[..4].to_uppercase()), Ok(id));
}
