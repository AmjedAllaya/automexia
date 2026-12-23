//! Journeys through the screen: keys go in, a made-up GitHub answers.

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::text;

use super::model::{Effect, Mode, Model, Notice};
use super::{perform, view};
use crate::fixtures::{As, Fake};
use crate::gh::Source;
use crate::inbox::seconds;

fn now() -> u64 {
    seconds("2026-12-23T09:00:00Z")
}

fn press(model: &mut Model, sources: &[Source], keys: &[Key]) {
    for key in keys {
        // What the screen draws decides how far the cursor can go.
        view::render(model, 100, 30, now());
        if let Some(effect) = model.key(key) {
            perform(model, sources, &effect);
        }
    }
}

fn typed(model: &mut Model, sources: &[Source], words: &str) {
    press(model, sources, &[Key::Char('/')]);
    let keys: Vec<Key> = words.chars().map(Key::Char).collect();
    press(model, sources, &keys);
    press(model, sources, &[Key::Enter]);
}

fn screen(model: &mut Model, columns: usize, rows: usize) -> String {
    let frame = view::render(model, columns, rows, now());
    assert_eq!(frame.lines.len(), rows);
    frame.lines.iter().map(text).collect::<Vec<_>>().join("\n")
}

fn listed(sources: &[Source]) -> Model {
    let mut model = Model::default();
    perform(&mut model, sources, &Effect::Reload);
    model
}

fn opened() -> (Model, Fake, Vec<Source>) {
    let host = Fake::default();
    let sources = vec![host.source("")];
    (listed(&sources), host, sources)
}

#[test]
fn the_inbox_puts_who_waits_longest_first() {
    let (mut model, _, _) = opened();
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
    let (mut model, _, host) = opened();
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
    // Opened again from the list, it shows what it is for again.
    press(&mut model, &host, &[Key::Escape, Key::Enter]);
    assert_eq!(model.mode, Mode::Brief);
    assert!(screen(&mut model, 100, 30).contains("acme/web #41"));
}

#[test]
fn the_web_and_failures_are_handled() {
    let (mut model, host, sources) = opened();
    press(&mut model, &sources, &[Key::Char('o')]);
    assert_eq!(
        host.browsed.lock().expect("a list").as_slice(),
        ["acme/web#41"]
    );
    // The second request is not one the made-up GitHub has.
    press(&mut model, &sources, &[Key::Down, Key::Enter]);
    assert_eq!(model.mode, Mode::Inbox);
    assert_eq!(
        model.notice,
        Some(Notice::Error("GitHub: Not Found (HTTP 404)".to_owned()))
    );
}

#[test]
fn every_size_draws_exactly_its_own_lines() {
    let (mut model, _, host) = opened();
    for keys in [
        &[Key::Char('/'), Key::Char('x')][..],
        &[Key::Escape],
        &[Key::Enter],
        &[Key::Enter],
        &[Key::Char('?')],
    ] {
        press(&mut model, &host, keys);
        for (columns, rows) in [(10, 3), (40, 8), (100, 30)] {
            screen(&mut model, columns, rows);
        }
    }
}

#[test]
fn a_search_is_typed_listed_and_left() {
    let (mut model, host, sources) = opened();
    press(&mut model, &sources, &[Key::Down, Key::Char('/')]);
    // Letters that are keys elsewhere are only letters here.
    let keys: Vec<Key> = "token q?".chars().map(Key::Char).collect();
    press(&mut model, &sources, &keys);
    press(&mut model, &sources, &[Key::Backspace, Key::Backspace]);
    let typing = view::render(&mut model, 40, 10, now());
    assert_eq!(typing.cursor, Some((7, 8)));
    assert!(screen(&mut model, 100, 16).contains("/token "));

    press(&mut model, &sources, &[Key::Enter]);
    assert_eq!(
        host.asked().last().map(String::as_str),
        Some("search/issues is:pr involves:@me token")
    );
    let shown = screen(&mut model, 100, 16);
    for part in [
        "Search: token",
        "▸ #30 Fix token expiry",
        "merged · acme/web · dana",
        "Only pull requests that involve you were searched.",
    ] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    // Esc goes back to the inbox, to the line it was on.
    press(&mut model, &sources, &[Key::Escape]);
    assert_eq!((model.query.as_deref(), model.selected), (None, 1));
    assert!(screen(&mut model, 100, 16).contains("Waiting for your review"));

    typed(&mut model, &sources, "repo:acme/web token");
    assert!(!screen(&mut model, 100, 16).contains("that involve you"));
}

#[test]
fn a_pull_request_that_is_named_opens_at_once() {
    let (mut model, _, sources) = opened();
    typed(&mut model, &sources, "acme/web#41");
    assert_eq!(model.mode, Mode::Brief, "{:?}", model.notice);
    press(&mut model, &sources, &[Key::Escape]);

    model.mode = Mode::Inbox;
    typed(
        &mut model,
        &sources,
        "https://git.corp.test/acme/web/pull/41",
    );
    assert_eq!(
        model.notice,
        Some(Notice::Error(
            "GitHub: no account is signed in to git.corp.test.".to_owned()
        ))
    );
}

#[test]
fn several_accounts_share_one_list() {
    let dana = Fake::default();
    let work = Fake::new(As::Work);
    let old = Fake::new(As::Expired);
    let sources = vec![old.source("old"), dana.source("dana"), work.source("work")];
    let mut model = listed(&sources);
    let shown = screen(&mut model, 100, 20);
    for part in [
        "old: GitHub: Bad credentials (HTTP 401)",
        "3 waiting for your review",
        "#41 Fix token refresh",
        "acme/web · dana · 1d · dana",
        "corp/app · dana · 3h · work",
    ] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    // Both know #41; it is listed once, where it presses most.
    assert_eq!(shown.matches("#41").count(), 1, "{shown}");

    // Each is opened and browsed with the account that listed it.
    let report = model
        .inbox
        .items
        .iter()
        .position(|item| item.number == 5)
        .expect("listed");
    model.selected = report;
    press(&mut model, &sources, &[Key::Char('o')]);
    assert_eq!(
        work.browsed.lock().expect("a list").as_slice(),
        ["corp/app#5"]
    );
    // A named one is read with the first account that can.
    typed(&mut model, &sources, "acme/web#41");
    assert_eq!((model.mode, model.account), (Mode::Brief, 1));
}

#[test]
fn when_no_account_answers_the_reason_is_shown() {
    let sources = vec![Fake::new(As::Expired).source("")];
    let model = listed(&sources);
    assert_eq!(
        model.notice,
        Some(Notice::Error(
            "GitHub: Bad credentials (HTTP 401)".to_owned()
        ))
    );
}
