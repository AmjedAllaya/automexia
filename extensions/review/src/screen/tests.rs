//! Journeys through the screen: keys go in, a made-up GitHub answers.

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::text;

use super::model::{Effect, Mode, Model, Notice};
use super::{perform, view};
use crate::fixtures::Fake;
use crate::inbox::seconds;

fn now() -> u64 {
    seconds("2026-12-23T09:00:00Z")
}

fn press(model: &mut Model, host: &Fake, keys: &[Key]) {
    for key in keys {
        // What the screen draws decides how far the cursor can go.
        view::render(model, 100, 30, now());
        if let Some(effect) = model.key(key) {
            perform(model, host, &effect);
        }
    }
}

fn screen(model: &mut Model, columns: usize, rows: usize) -> String {
    let frame = view::render(model, columns, rows, now());
    assert_eq!(frame.lines.len(), rows);
    frame.lines.iter().map(text).collect::<Vec<_>>().join("\n")
}

fn opened() -> (Model, Fake) {
    let host = Fake::default();
    let mut model = Model::default();
    perform(&mut model, &host, &Effect::Reload);
    (model, host)
}

#[test]
fn the_inbox_puts_who_waits_longest_first() {
    let (mut model, _) = opened();
    let shown = screen(&mut model, 100, 16);
    let order: Vec<_> = [
        "Waiting for your review",
        "▸ #41 Fix token refresh",
        "#7 Newer request",
        "Yours",
        "#9 My own change",
        "You take part in",
        "#3 Old talk",
    ]
    .iter()
    .map(|part| {
        shown
            .find(part)
            .unwrap_or_else(|| panic!("{part}\n{shown}"))
    })
    .collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{shown}");
    assert!(shown.contains("2 waiting for your review"), "{shown}");
    assert!(shown.contains("acme/web · dana · 1d"), "{shown}");
    let plain = view::plain(&model, now());
    assert!(plain.starts_with("Waiting for your review:\n  acme/web#41  Fix"));
}

#[test]
fn a_pull_request_is_briefed_then_read_in_order() {
    let (mut model, host) = opened();
    press(&mut model, &host, &[Key::Enter]);
    assert_eq!(model.mode, Mode::Brief, "{:?}", model.notice);
    let brief = screen(&mut model, 100, 30);
    for part in [
        "acme/web #41",
        "read at a1f9c3e",
        "by dana · fix-token → main",
        "+3 −1 in 2 files · about 1 min",
        "Checks: 1 of 3 passed",
        "✗ lint failed",
        "… tests running",
        "✓ sam approved",
        "1 comment on the lines",
        "src/auth/token.rs  +1 −1  ! touches sign-in or secrets",
        "Stops the random logouts.",
    ] {
        assert!(brief.contains(part), "{part}\n{brief}");
    }
    // What someone wrote cannot colour or move the terminal.
    assert!(!brief.contains('\u{1b}'), "{brief}");

    press(&mut model, &host, &[Key::Enter]);
    let code = screen(&mut model, 100, 30);
    for part in [
        "1/2  src/auth/token.rs",
        "   31 +    fetch(id)?",
        "      sam:",
        "        What if fetch fails?",
    ] {
        assert!(code.contains(part), "{part}\n{code}");
    }

    press(&mut model, &host, &[Key::Char(' ')]);
    assert!(screen(&mut model, 100, 30).contains("2/2  docs/login.md"));
    press(&mut model, &host, &[Key::Char(' ')]);
    assert_eq!(model.mode, Mode::Brief);
    assert_eq!(
        model.notice,
        Some(Notice::Info("You have viewed every file.".to_owned()))
    );
    assert!(screen(&mut model, 100, 30).contains("✓ docs/login.md"));
    // Reading it again keeps what was viewed, as nothing changed.
    press(&mut model, &host, &[Key::Char('R')]);
    assert!(model.is_viewed(0) && model.is_viewed(1));
}

#[test]
fn the_web_and_failures_are_handled() {
    let (mut model, host) = opened();
    press(&mut model, &host, &[Key::Char('o')]);
    assert_eq!(
        host.browsed.lock().expect("a list").as_slice(),
        ["acme/web#41"]
    );
    // The second request is not one the made-up GitHub has.
    press(&mut model, &host, &[Key::Down, Key::Enter]);
    assert_eq!(model.mode, Mode::Inbox);
    assert_eq!(
        model.notice,
        Some(Notice::Error("GitHub: Not Found (HTTP 404)".to_owned()))
    );
}

#[test]
fn every_size_draws_exactly_its_own_lines() {
    let (mut model, host) = opened();
    for keys in [&[][..], &[Key::Enter], &[Key::Enter], &[Key::Char('?')]] {
        press(&mut model, &host, keys);
        for (columns, rows) in [(10, 3), (40, 8), (100, 30)] {
            screen(&mut model, columns, rows);
        }
    }
}
