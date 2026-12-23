//! Keys driven against a real store.

use std::io::Write;

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::Frame;

use crate::model::{Chat, Message, Source, Speaker};
use crate::screen::model::{Model, Open};
use crate::screen::view::render;
use crate::screen::Session;
use crate::store::Store;
use crate::{fixtures, import};

fn store(home: &std::path::Path) -> Store {
    let mut store = Store::open(home.join("chats"), fixtures::files()).expect("a store");
    let export = home.join("export.zip");
    let file = std::fs::File::create(&export).expect("a file");
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for (name, content) in [
        ("claude/conversations.json", fixtures::claude()),
        ("conversations-000.json", fixtures::chatgpt()),
    ] {
        zip.start_file(name, options).expect("an entry");
        zip.write_all(content.as_bytes()).expect("written");
    }
    zip.finish().expect("closed");
    import::read(&export, &mut |chat| {
        store.save(chat, 1_796_300_000).map(drop)
    })
    .expect("imported");
    store
}

fn shown(frame: &Frame) -> String {
    frame
        .lines
        .iter()
        .map(|line| {
            line.iter()
                .map(|(_, text)| text.as_str())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn press(session: &mut Session<'_>, keys: &[Key]) -> String {
    for key in keys {
        if let Some(effect) = session.model.key(key.clone()) {
            assert!(session.perform(effect));
        }
        render(&mut session.model, 70, 16);
    }
    shown(&render(&mut session.model, 70, 16))
}

#[test]
fn search_read_mark_and_export_a_chat() {
    let home = tempfile::tempdir().expect("a folder");
    let mut store = store(home.path());
    let mut session = Session::new(&mut store, home.path().to_path_buf());

    let screen = press(&mut session, &[]);
    assert!(screen.starts_with("Chats  2 shown"), "{screen}");
    assert!(
        screen.contains("▸ 2026-12-02  Claude   Release plan"),
        "{screen}"
    );

    // Words from a message, not the title.
    let typed: Vec<Key> = "/tenant".chars().map(Key::Char).collect();
    let screen = press(&mut session, &typed);
    assert!(screen.contains("Search: tenant"), "{screen}");
    let screen = press(&mut session, &[Key::Enter]);
    assert!(screen.contains("1 shown  matching \"tenant\""), "{screen}");
    assert!(screen.contains("Cache bug"), "{screen}");

    let screen = press(&mut session, &[Key::Enter]);
    assert!(screen.contains("message 1 of 2 · 0 marked"), "{screen}");
    assert!(screen.contains("Why is it stale?"), "{screen}");

    let screen = press(&mut session, &[Key::Down, Key::Char(' ')]);
    assert!(screen.contains("message 2 of 2 · 1 marked"), "{screen}");
    assert!(screen.contains("● ChatGPT · 2026-"), "{screen}");

    let screen = press(&mut session, &[Key::Char('e')]);
    assert!(
        screen.contains("Wrote 1 marked message to chat-cache-bug.md"),
        "{screen}"
    );
    let written = std::fs::read_to_string(home.path().join("chat-cache-bug.md"))
        .expect("the export");
    assert!(written.contains("The key lacks the tenant."));
    assert!(!written.contains("Why is it stale?"));

    let screen = press(&mut session, &[Key::Escape, Key::Escape]);
    assert!(screen.contains("2 shown"), "{screen}");
    assert!(screen.contains("● 1"), "the list shows the mark: {screen}");
}

#[test]
fn removing_needs_a_yes() {
    let home = tempfile::tempdir().expect("a folder");
    let mut store = store(home.path());
    let mut session = Session::new(&mut store, home.path().to_path_buf());

    let screen = press(&mut session, &[Key::Char('d')]);
    assert!(
        screen.contains("Remove \"Release plan\" and its marks?"),
        "{screen}"
    );
    let screen = press(&mut session, &[Key::Enter]);
    assert!(
        screen.contains("Kept.") && screen.contains("2 shown"),
        "{screen}"
    );
    let screen = press(&mut session, &[Key::Char('d'), Key::Char('y')]);
    assert!(
        screen.contains("Removed.") && screen.contains("1 shown"),
        "{screen}"
    );
    assert_eq!(
        session.model.key(Key::Char('q')),
        Some(crate::screen::model::Effect::Quit)
    );
}

#[test]
fn a_tiny_pane_and_an_empty_store_draw_without_trouble() {
    let home = tempfile::tempdir().expect("a folder");
    let mut empty =
        Store::open(home.path().join("chats"), fixtures::files()).expect("a store");
    let mut session = Session::new(&mut empty, home.path().to_path_buf());
    let screen = press(&mut session, &[Key::Down, Key::Enter, Key::Char('d')]);
    assert!(screen.contains("No saved chats yet"), "{screen}");
    for (columns, rows) in [(0, 0), (1, 1), (5, 3)] {
        let frame = render(&mut session.model, columns, rows);
        assert!(frame.lines.len() <= rows.max(1));
    }
}

#[test]
fn moving_keeps_context_and_a_long_message_is_scrolled() {
    let chat = Chat::new(
        Source::Claude,
        "a",
        "Long",
        ["one", "two", &"line\n".repeat(30), "last"]
            .iter()
            .filter_map(|text| Message::new(Speaker::You, text, None))
            .collect(),
    );
    let mut model = Model::new(Vec::new());
    model.open = Some(Open::new(chat));
    // Ten lines of body. The screen is drawn before a key can arrive.
    render(&mut model, 40, 15);
    let mut press = |key: Key| {
        model.key(key);
        let screen = shown(&render(&mut model, 40, 15));
        let open = model.open.as_ref().expect("open");
        (open.current, open.scroll, screen)
    };
    let (current, scroll, screen) = press(Key::Down);
    assert_eq!((current, scroll), (1, 0), "the first message stays in view");
    assert!(screen.contains("one"), "{screen}");
    // A message taller than the pane starts at the top.
    let (current, scroll, _) = press(Key::Down);
    assert_eq!((current, scroll), (2, 6));
    let (current, scroll, _) = press(Key::PageDown);
    assert_eq!((current, scroll), (2, 15), "still reading the long one");
    let (current, scroll, _) = press(Key::Up);
    assert_eq!((current, scroll), (2, 6), "first back to its start");
    let (current, _, screen) = press(Key::End);
    assert_eq!(current, 3);
    assert!(screen.contains("last"), "{screen}");
    let (current, scroll, _) = press(Key::Home);
    assert_eq!((current, scroll), (0, 0));
}
