//! Cost of encoding one key event, across the encodings an embedder reaches:
//! legacy text and cursor keys, function keys, `modifyOtherKeys` level 2, and
//! the kitty keyboard protocol. The batch is fixed so a regression in any one
//! path moves the total.

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use librio::key::{
    encode, EncodeContext, Key, KeyAction, KeyEvent, KittyFlags, Modifiers,
};

fn event(key: Key, mods: Modifiers, text: Option<&str>, action: KeyAction) -> KeyEvent {
    KeyEvent {
        key: Some(key),
        action,
        mods,
        text: text.map(str::to_owned),
        ..Default::default()
    }
}

fn batch() -> Vec<KeyEvent> {
    let mut events = Vec::new();
    for c in "the quick brown fox".chars() {
        let text = c.to_string();
        events.push(event(
            Key::Char(c),
            Modifiers::empty(),
            Some(&text),
            KeyAction::Press,
        ));
    }
    for key in [
        Key::Up,
        Key::Down,
        Key::Left,
        Key::Right,
        Key::Home,
        Key::End,
    ] {
        events.push(event(key, Modifiers::empty(), None, KeyAction::Press));
        events.push(event(key, Modifiers::CTRL, None, KeyAction::Press));
    }
    for n in 1..=12 {
        events.push(event(Key::F(n), Modifiers::empty(), None, KeyAction::Press));
        events.push(event(Key::F(n), Modifiers::SHIFT, None, KeyAction::Press));
    }
    for (key, text) in [
        (Key::Char('p'), "p"),
        (Key::Char('h'), "H"),
        (Key::Char(';'), ";"),
    ] {
        events.push(event(
            key,
            Modifiers::CTRL | Modifiers::SHIFT,
            Some(text),
            KeyAction::Press,
        ));
        events.push(event(key, Modifiers::ALT, Some(text), KeyAction::Press));
    }
    for key in [Key::Enter, Key::Tab, Key::Backspace, Key::Escape] {
        events.push(event(key, Modifiers::empty(), None, KeyAction::Press));
        events.push(event(key, Modifiers::ALT, None, KeyAction::Press));
        events.push(event(
            key,
            Modifiers::CTRL | Modifiers::ALT,
            None,
            KeyAction::Press,
        ));
        events.push(event(key, Modifiers::empty(), None, KeyAction::Release));
    }
    events
}

/// F13 to F25 apart from the rest, so a run on an encoder that has no legacy
/// sequence for them still compares the other events like for like.
fn extended_function_keys() -> Vec<KeyEvent> {
    let mut events = Vec::new();
    for n in 13..=25 {
        events.push(event(Key::F(n), Modifiers::empty(), None, KeyAction::Press));
        events.push(event(Key::F(n), Modifiers::SHIFT, None, KeyAction::Press));
    }
    events
}

fn bench(c: &mut Criterion) {
    for (name, events) in [("batch", batch()), ("f13_to_f25", extended_function_keys())] {
        bench_batch(c, name, &events);
    }
}

fn bench_batch(c: &mut Criterion, batch_name: &str, events: &[KeyEvent]) {
    let contexts = [
        (
            "legacy",
            EncodeContext {
                alt_is_meta: true,
                ..Default::default()
            },
        ),
        (
            "modify_other_keys_2",
            EncodeContext {
                modify_other_keys: Some(2),
                alt_is_meta: true,
                ..Default::default()
            },
        ),
        (
            "kitty_all",
            EncodeContext {
                kitty: KittyFlags::DISAMBIGUATE
                    | KittyFlags::REPORT_EVENT_TYPES
                    | KittyFlags::REPORT_ALL_AS_ESC,
                alt_is_meta: true,
                ..Default::default()
            },
        ),
    ];

    let mut group = c.benchmark_group(format!("key_encode_{batch_name}"));
    group.throughput(Throughput::Elements(events.len() as u64));
    for (name, ctx) in &contexts {
        group.bench_function(*name, |b| {
            b.iter(|| {
                let mut bytes = 0usize;
                for event in events {
                    if let Some(out) = encode(event, ctx) {
                        bytes += out.len();
                    }
                }
                std::hint::black_box(bytes)
            });
        });
    }
    group.finish();
}

criterion_group!(benches, bench);
criterion_main!(benches);
