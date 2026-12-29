//! Importing, searching and drawing a large set of saved chats.

use std::hint::black_box;
use std::path::Path;

use criterion::{criterion_group, criterion_main, Criterion};

use automexia_chats::screen::model::{Model, Open};
use automexia_chats::screen::view::render;
use automexia_chats::store::{Files, Store};

fn files() -> Files {
    Files {
        ensure_folder: |folder| {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())
        },
        read: |path: &Path, _| std::fs::read(path).map_err(|error| error.to_string()),
        write: |path, bytes| {
            std::fs::write(path, bytes).map_err(|error| error.to_string())
        },
    }
}

/// 500 chats of 20 messages, about 4 MB.
fn export() -> String {
    let chats: Vec<_> = (0..500)
        .map(|chat| {
            let messages: Vec<_> = (0..20)
                .map(|message| {
                    serde_json::json!({
                        "sender": if message % 2 == 0 { "human" } else { "assistant" },
                        "created_at": "2026-12-01T10:00:00Z",
                        "text": "Review the change and say what could break. ".repeat(9),
                    })
                })
                .collect();
            serde_json::json!({"uuid": format!("chat-{chat}"), "name": "Review",
                               "chat_messages": messages})
        })
        .collect();
    serde_json::Value::Array(chats).to_string()
}

fn chats(c: &mut Criterion) {
    let Ok(home) = tempfile::tempdir() else {
        return;
    };
    let file = home.path().join("conversations.json");
    if std::fs::write(&file, export()).is_err() {
        return;
    }
    c.bench_function("parse_500_chats", |b| {
        b.iter(|| {
            automexia_chats::import::read(black_box(&file), &mut |chat| {
                black_box(chat);
                Ok(())
            })
        })
    });
    let Ok(mut store) = Store::open(home.path().join("chats"), files()) else {
        return;
    };
    let _ =
        automexia_chats::import::read(&file, &mut |chat| store.save(chat, 0).map(drop));
    let _ = store.flush();
    c.bench_function("list_500_chats", |b| {
        b.iter(|| Store::open(home.path().join("chats"), files()).map(|s| s.list()))
    });
    c.bench_function("search_500_chats", |b| {
        b.iter(|| store.search(black_box("nothing-matches")))
    });
    let Some(first) = store.list().into_iter().next() else {
        return;
    };
    let Ok(chat) = store.load(&first.id) else {
        return;
    };
    let mut model = Model::new(store.list());
    model.open = Some(Open::new(chat));
    c.bench_function("draw_chat", |b| {
        b.iter(|| render(black_box(&mut model), 100, 40))
    });
}

criterion_group!(benches, chats);
criterion_main!(benches);
