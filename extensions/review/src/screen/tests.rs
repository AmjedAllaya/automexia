//! Journeys through the screen: keys go in, a made-up GitHub answers.

use std::time::Duration;

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::text;
use base64::Engine;

use super::drafted::Drafted;
use super::model::{Effect, Mode, Model, Notice};
use super::trying::State;
use super::{perform, view};
use crate::fixtures::{As, Fake};
use crate::gh::Source;
use crate::inbox::seconds;
use crate::suggest::Suggestions;
use crate::trial::Outcome;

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
        "Checks: 1 of 4 passed",
        "✗ lint failed",
        "… tests running",
        "✓ sam approved",
        "1 open conversation on the lines",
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

/// Words typed into the editor, then put away.
fn write(model: &mut Model, sources: &[Source], words: &str) {
    let keys: Vec<Key> = words.chars().map(Key::Char).collect();
    press(model, sources, &keys);
    press(model, sources, &[Key::Escape]);
}

fn sent(host: &Fake) -> Vec<(String, serde_json::Value)> {
    host.sent
        .lock()
        .expect("a list")
        .iter()
        .map(|(what, body)| {
            let body = serde_json::from_str(body).unwrap_or_default();
            (what.clone(), body)
        })
        .collect()
}

/// Open #41 and put the cursor on the line the change adds.
fn on_the_added_line() -> (Model, Fake, Vec<Source>) {
    let (mut model, host, sources) = opened();
    press(&mut model, &sources, &[Key::Enter, Key::Enter]);
    let code = screen(&mut model, 100, 30);
    assert!(code.contains("1/2  src/auth/token.rs"), "{code}");
    press(&mut model, &sources, &[Key::Down, Key::Down, Key::Down]);
    (model, host, sources)
}

#[test]
fn a_comment_is_written_on_a_line_and_sent_with_the_review() {
    let (mut model, host, sources) = on_the_added_line();
    press(&mut model, &sources, &[Key::Char('c')]);
    let writing = view::render(&mut model, 60, 12, now());
    let shown = writing
        .lines
        .iter()
        .map(text)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(shown.contains("Comment on src/auth/token.rs:31"), "{shown}");
    assert!(writing.cursor.is_some());
    // Letters that are keys elsewhere are only letters here.
    write(&mut model, &sources, "qS: keep the old one?");
    let code = screen(&mut model, 100, 30);
    for part in ["you, not sent:", "qS: keep the old one?"] {
        assert!(code.contains(part), "{part}\n{code}");
    }

    press(&mut model, &sources, &[Key::Char('S')]);
    let review = screen(&mut model, 100, 30);
    for part in [
        "1 comment on lines · 0 of 2 files viewed",
        "▸ Comment only",
        "src/auth/token.rs:31  qS: keep the old one?",
        "Not viewed yet",
    ] {
        assert!(review.contains(part), "{part}\n{review}");
    }
    // Nothing is sent without words, except an approval.
    press(&mut model, &sources, &[Key::Enter]);
    assert_eq!(
        model.notice,
        Some(Notice::Error("Write a summary first: press e.".to_owned()))
    );
    assert!(sent(&host).is_empty());

    press(&mut model, &sources, &[Key::Char('e')]);
    write(&mut model, &sources, "One question.");
    press(&mut model, &sources, &[Key::Down, Key::Down, Key::Enter]);
    let (path, body) = sent(&host).pop().expect("a review");
    assert_eq!(path, "POST repos/acme/web/pulls/41/reviews");
    assert_eq!(
        body,
        serde_json::json!({
            "commit_id": "a1f9c3e0",
            "event": "REQUEST_CHANGES",
            "body": "One question.",
            "comments": [{
                "path": "src/auth/token.rs",
                "line": 31,
                "side": "RIGHT",
                "body": "qS: keep the old one?",
            }],
        })
    );
    // It leaves the queue and the next one is opened. The made-up GitHub
    // does not have it, which is said without losing that this one was sent.
    let Some(Notice::Info(notice)) = &model.notice else {
        panic!("{:?}", model.notice);
    };
    assert!(
        notice.starts_with("Sent: you asked for changes to acme/web#41. The next"),
        "{notice}"
    );
    assert!(model.drafts.is_empty());
    assert!(!screen(&mut model, 100, 30).contains("#41 Fix"));
    assert_eq!(model.mode, Mode::Inbox);
}

#[test]
fn commits_that_arrive_first_stop_the_review_and_keep_the_words() {
    let (mut model, host, sources) = on_the_added_line();
    press(&mut model, &sources, &[Key::Char('c')]);
    write(&mut model, &sources, "Why?");
    *host.pushed.lock().expect("a flag") = true;
    // Approve takes no words.
    press(
        &mut model,
        &sources,
        &[Key::Char('S'), Key::Down, Key::Enter],
    );
    assert!(sent(&host).is_empty());
    let shown = screen(&mut model, 120, 30);
    assert!(shown.contains("Not sent: new commits arrived."), "{shown}");

    // Read again: the comment goes with its line.
    press(&mut model, &sources, &[Key::Char('R')]);
    assert_eq!(model.mode, Mode::Submit);
    let review = screen(&mut model, 100, 30);
    assert!(review.contains("src/auth/token.rs:36  Why?"), "{review}");
    press(&mut model, &sources, &[Key::Enter]);
    let (_, body) = sent(&host).pop().expect("a review");
    assert_eq!(body["commit_id"], "c0ffee00");
    assert_eq!(body["event"], "APPROVE");
    assert_eq!(body["comments"][0]["line"], 36);
}

#[test]
fn comments_are_changed_removed_and_not_lost_by_leaving() {
    let (mut model, host, sources) = on_the_added_line();
    press(&mut model, &sources, &[Key::Char('c')]);
    write(&mut model, &sources, "one");
    // On your own words, under the conversation, the same key edits them.
    press(&mut model, &sources, &vec![Key::Down; 5]);
    press(&mut model, &sources, &[Key::Char('c')]);
    write(&mut model, &sources, " and two");
    let code = screen(&mut model, 100, 30);
    assert!(code.contains("one and two"), "{code}");

    // Leaving asks once while words are not sent.
    press(&mut model, &sources, &[Key::Escape, Key::Escape]);
    assert_eq!(model.key(&Key::Char('q')), None);
    assert!(matches!(model.notice, Some(Notice::Info(_))));
    assert_eq!(model.key(&Key::Char('q')), Some(Effect::Quit));

    press(&mut model, &sources, &[Key::Enter, Key::Char('S')]);
    press(
        &mut model,
        &sources,
        &[Key::Down, Key::Down, Key::Down, Key::Char('x')],
    );
    assert!(model.drafts.is_empty(), "{:?}", model.drafts);
    assert_eq!(model.key(&Key::Char('q')), Some(Effect::Quit));
    assert!(sent(&host).is_empty());
}

#[test]
fn a_stack_is_shown_and_merging_above_an_open_request_is_said() {
    let mut host = Fake::default();
    host.stacked = true;
    let sources = vec![host.source("")];
    let mut model = listed(&sources);
    press(&mut model, &sources, &[Key::Enter]);
    let shown = screen(&mut model, 100, 40);
    let under = shown
        .find("  #38 Start the release")
        .expect("the one below");
    let this = shown.find("▸   #41 Fix token refresh").expect("this one");
    let over = shown
        .find("      #44 Log refreshes")
        .expect("the one above");
    assert!(shown.contains("Part of a stack"), "{shown}");
    assert!(under < this && this < over, "{shown}");
    assert!(!shown.contains("#45"), "{shown}");

    // With a request still open below, merging says where the change goes.
    press(&mut model, &sources, &[Key::Char('m')]);
    let shown = screen(&mut model, 100, 24);
    let warned = "! main is the branch of #38, still open: this merges into it.";
    assert!(shown.contains(warned), "{shown}");
}

/// The merge screen of #41.
fn merging(host: &Fake, sources: &[Source]) -> Model {
    let mut model = listed(sources);
    press(&mut model, sources, &[Key::Enter, Key::Char('m')]);
    assert_eq!(model.mode, Mode::Merge, "{:?}", model.notice);
    assert!(sent(host).is_empty());
    model
}

#[test]
fn a_merge_is_chosen_confirmed_and_done() {
    let host = Fake::default();
    let sources = vec![host.source("")];
    let mut model = merging(&host, &sources);
    let shown = screen(&mut model, 100, 20);
    for part in [
        "Merge #41 into main",
        "✓ Nothing GitHub reports stands in the way.",
        "▸ Squash and merge",
        "  Merge commit",
        "  [ ] delete fix-token",
    ] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    // Delete the branch too, then choose, and first say no.
    press(
        &mut model,
        &sources,
        &[Key::Char('G'), Key::Char(' '), Key::Char('g'), Key::Enter],
    );
    let asked = screen(&mut model, 100, 20);
    assert!(
        asked.contains("Squash and merge #41 into main? y / n"),
        "{asked}"
    );
    press(&mut model, &sources, &[Key::Char('n')]);
    assert!(sent(&host).is_empty());

    press(&mut model, &sources, &[Key::Enter, Key::Char('y')]);
    let done = sent(&host);
    assert_eq!(done[0].0, "PUT repos/acme/web/pulls/41/merge");
    assert_eq!(
        done[0].1,
        serde_json::json!({"sha": "a1f9c3e0", "merge_method": "squash"})
    );
    assert_eq!(done[1].0, "DELETE repos/acme/web/git/refs/heads/fix-token");
    assert_eq!(model.mode, Mode::Inbox);
    assert_eq!(
        model.notice,
        Some(Notice::Info("Merged acme/web#41.".to_owned()))
    );
    assert!(!screen(&mut model, 100, 16).contains("#41 Fix"));
}

#[test]
fn a_blocked_merge_says_why_and_can_wait() {
    let host = Fake::default();
    *host.blocked.lock().expect("a flag") = true;
    let sources = vec![host.source("")];
    let mut model = merging(&host, &sources);
    press(&mut model, &sources, &[Key::Enter]);
    assert!(model.confirm.is_none());
    assert_eq!(
        model.notice,
        Some(Notice::Error(
            "Not yet: The repository's rules block it (o shows which).".to_owned()
        ))
    );
    // The row under the two methods turns waiting on.
    press(
        &mut model,
        &sources,
        &[
            Key::Down,
            Key::Down,
            Key::Char(' '),
            Key::Char('g'),
            Key::Enter,
        ],
    );
    press(&mut model, &sources, &[Key::Char('y')]);
    assert_eq!(sent(&host)[0].0, "AUTO acme/web#41 --squash a1f9c3e0");
}

#[test]
fn commits_that_were_not_read_are_not_merged() {
    let (mut model, host, sources) = opened();
    press(&mut model, &sources, &[Key::Enter]);
    *host.pushed.lock().expect("a flag") = true;
    press(&mut model, &sources, &[Key::Char('m')]);
    assert_eq!(model.mode, Mode::Brief);
    assert_eq!(
        model.notice,
        Some(Notice::Error(
            "New commits arrived since you read it. R reads them first.".to_owned()
        ))
    );
}

#[test]
fn a_failed_check_shows_its_log_and_runs_again() {
    let (mut model, host, sources) = opened();
    press(&mut model, &sources, &[Key::Enter, Key::Char('C')]);
    let list = screen(&mut model, 100, 16);
    for part in ["▸ ✗ e2e  2m 5s", "  ✗ lint", "  … tests", "  ✓ build"] {
        assert!(list.contains(part), "{part}\n{list}");
    }
    press(&mut model, &sources, &[Key::Enter]);
    let log = screen(&mut model, 100, 16);
    for part in ["login page opens", "error: assertion failed: logged in"] {
        assert!(log.contains(part), "{part}\n{log}");
    }
    press(&mut model, &sources, &[Key::Escape, Key::Down, Key::Enter]);
    assert_eq!(model.mode, Mode::Checks);
    assert!(
        matches!(&model.notice, Some(Notice::Info(text)) if text.contains("Actions"))
    );

    press(&mut model, &sources, &[Key::Char('r')]);
    assert!(sent(&host).is_empty());
    press(&mut model, &sources, &[Key::Char('y')]);
    assert_eq!(
        sent(&host)[0].0,
        "POST repos/acme/web/actions/runs/55/rerun-failed-jobs"
    );
}

#[test]
fn a_conversation_is_answered_and_resolved() {
    let (mut model, host, sources) = on_the_added_line();
    press(&mut model, &sources, &[Key::Down]);
    let code = screen(&mut model, 100, 30);
    for part in [
        "      sam:",
        "        dana:",
        "          It returns the error.",
        "r reply   v resolve",
    ] {
        assert!(code.contains(part), "{part}\n{code}");
    }
    press(&mut model, &sources, &[Key::Char('r')]);
    write(&mut model, &sources, "Good.");
    // Nothing is sent without yes, and the words are kept.
    press(&mut model, &sources, &[Key::Char('n')]);
    assert!(sent(&host).is_empty());
    assert!(screen(&mut model, 100, 30).contains("you, not sent:"));
    press(
        &mut model,
        &sources,
        &[Key::Char('r'), Key::Escape, Key::Char('y')],
    );
    let (what, body) = sent(&host).pop().expect("a reply");
    assert_eq!(what, "POST repos/acme/web/pulls/41/comments/900/replies");
    assert_eq!(body, serde_json::json!({"body": "Good."}));
    assert!(model.replies.is_empty());
    assert_eq!(model.mode, Mode::Reading);

    press(&mut model, &sources, &[Key::Char('v'), Key::Char('y')]);
    assert_eq!(sent(&host).pop().expect("resolved").0, "RESOLVE T1 true");
    let code = screen(&mut model, 100, 30);
    assert!(
        code.contains("✓ resolved · sam: What if fetch fails? (+1)"),
        "{code}"
    );
    press(&mut model, &sources, &[Key::Escape]);
    assert!(screen(&mut model, 100, 30)
        .contains("0 open conversations on the lines · 1 resolved"));
}

#[test]
fn a_merge_request_sits_beside_pull_requests_and_is_read_the_same_way() {
    let github = Fake::default();
    let gitlab = crate::gitlab::fixtures::Fake::default();
    let sources = vec![github.source(""), gitlab.source()];
    let mut model = listed(&sources);
    let shown = screen(&mut model, 100, 24);
    for part in [
        "#41 Fix token refresh",
        "!7 Change 7",
        "acme/tools/web · sam",
    ] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    typed(&mut model, &sources, "acme/tools/web!7");
    assert_eq!((model.mode, model.account), (Mode::Brief, 1));
    let shown = screen(&mut model, 100, 30);
    for part in ["acme/tools/web !7", "Fix token refresh", "✗ e2e"] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    // The web opens on the service it is on.
    press(&mut model, &sources, &[Key::Char('o')]);
    assert_eq!(gitlab.told(), ["BROWSE acme/tools/web!7".to_owned()]);
    assert_eq!(github.browsed.lock().expect("a list").len(), 0);
}

#[test]
fn an_azure_devops_pull_request_is_read_in_the_same_screen() {
    let github = Fake::default();
    let azure = crate::azure::fixtures::Fake::default();
    let sources = vec![github.source(""), azure.source()];
    let mut model = listed(&sources);
    let shown = screen(&mut model, 100, 24);
    for part in [
        "#41 Fix token refresh",
        "!42 Tidy the logs",
        "Web Shop/api · Dana",
    ] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    typed(&mut model, &sources, "Web Shop/api!41");
    assert_eq!((model.mode, model.account), (Mode::Brief, 1));
    let shown = screen(&mut model, 100, 30);
    for part in ["Web Shop/api !41", "Fix token refresh", "✗ CI"] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
}

#[test]
fn with_no_account_the_screen_says_how_to_sign_in() {
    let model = listed(&[]);
    assert!(matches!(
        &model.notice,
        Some(Notice::Error(text)) if text.contains("glab auth login")
    ));
}

/// #41 with a comment an app drafted on the line it adds.
fn with_a_draft(folder: &std::path::Path) -> (Model, Fake, Vec<Source>, Drafted) {
    let held = Suggestions::new(folder.join("drafts"), crate::fixtures::files());
    let (mut model, host, sources) = opened();
    press(&mut model, &sources, &[Key::Enter]);
    let pull = model.pull.as_ref().expect("a pull request");
    let line = super::content::anchors(pull, "src/auth/token.rs")
        .into_iter()
        .find(|anchor| anchor.line == 31 && !anchor.old_side)
        .expect("the added line");
    held.add(
        "github.com",
        "acme/web#41",
        "codex",
        &line,
        "Handle the error.",
    )
    .expect("drafted");
    let mut drafted = Drafted::new(Some(held));
    drafted.offer(&mut model, &sources);
    (model, host, sources, drafted)
}

fn waiting(folder: &std::path::Path) -> usize {
    Suggestions::new(folder.join("drafts"), crate::fixtures::files())
        .list("github.com", "acme/web#41")
        .expect("listed")
        .len()
}

#[test]
fn a_drafted_comment_is_shown_as_such_and_kept_until_dealt_with() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut model, host, sources, mut drafted) = with_a_draft(folder.path());
    assert_eq!(
        model.notice,
        Some(Notice::Info(
            "1 drafted comment was added. It is sent only if you send it.".to_owned()
        ))
    );
    press(&mut model, &sources, &[Key::Enter]);
    let code = screen(&mut model, 100, 30);
    for part in ["codex drafted this, not sent:", "Handle the error."] {
        assert!(code.contains(part), "{part}\n{code}");
    }
    // Reading it again adds nothing twice.
    drafted.offer(&mut model, &sources);
    assert_eq!(model.drafts["acme/web#41"].remarks.len(), 1);
    // Untouched, it is kept, so leaving needs no second thought.
    press(&mut model, &sources, &[Key::Escape, Key::Escape]);
    assert_eq!(model.key(&Key::Char('q')), Some(Effect::Quit));
    drafted.forget(&mut model);
    assert_eq!(waiting(folder.path()), 1);

    // Deleting it forgets it.
    press(&mut model, &sources, &[Key::Enter, Key::Char('S')]);
    press(
        &mut model,
        &sources,
        &[Key::Down, Key::Down, Key::Down, Key::Char('x')],
    );
    assert!(model.drafts.is_empty(), "{:?}", model.drafts);
    drafted.forget(&mut model);
    assert_eq!(waiting(folder.path()), 0);
    assert!(sent(&host).is_empty());
}

#[test]
fn a_drafted_comment_goes_out_only_with_the_persons_review() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut model, host, sources, mut drafted) = with_a_draft(folder.path());
    drafted.forget(&mut model);
    assert!(sent(&host).is_empty());
    assert_eq!(waiting(folder.path()), 1);
    // Approve takes no words.
    press(
        &mut model,
        &sources,
        &[Key::Char('S'), Key::Down, Key::Enter],
    );
    drafted.forget(&mut model);
    let (_, body) = sent(&host).pop().expect("a review");
    assert_eq!(body["comments"][0]["body"], "Handle the error.");
    assert_eq!(waiting(folder.path()), 0);
}

#[test]
fn the_review_page_points_out_what_an_app_drafted_until_you_change_it() {
    let folder = tempfile::tempdir().expect("a folder");
    let (mut model, _, sources, _) = with_a_draft(folder.path());
    press(&mut model, &sources, &[Key::Char('S')]);
    let page = screen(&mut model, 100, 30);
    for part in [
        "1 comment drafted by an app: read before sending.",
        "src/auth/token.rs:31  (codex) Handle the error.",
    ] {
        assert!(page.contains(part), "{part}\n{page}");
    }
    // Changed, the words are yours.
    press(
        &mut model,
        &sources,
        &[Key::Down, Key::Down, Key::Down, Key::Enter],
    );
    write(&mut model, &sources, " Please.");
    if model.mode != Mode::Submit {
        press(&mut model, &sources, &[Key::Char('S')]);
    }
    let page = screen(&mut model, 100, 30);
    assert!(page.contains("Handle the error. Please."), "{page}");
    assert!(!page.contains("drafted by"), "{page}");
}

/// The cursor on a conversation whose reply suggests a change.
fn on_a_suggestion() -> (Model, Fake, Vec<Source>) {
    let mut host = Fake::default();
    host.suggests = true;
    let sources = vec![host.source("")];
    let mut model = listed(&sources);
    press(&mut model, &sources, &[Key::Enter, Key::Enter]);
    press(
        &mut model,
        &sources,
        &[Key::Down, Key::Down, Key::Down, Key::Down],
    );
    (model, host, sources)
}

#[test]
fn a_suggested_change_is_committed_only_after_yes() {
    let (mut model, host, sources) = on_a_suggestion();
    let code = screen(&mut model, 100, 30);
    assert!(code.contains("a apply   r reply"), "{code}");
    press(&mut model, &sources, &[Key::Char('a')]);
    let asked = screen(&mut model, 100, 30);
    // The file is one the summary marks, so the question says why.
    let question = "Commit dana's change to line 31 of fix-token?";
    assert!(asked.contains("touches sign-in or secrets"), "{asked}");
    assert!(asked.contains(question), "{asked}");
    press(&mut model, &sources, &[Key::Char('n')]);
    assert!(sent(&host).is_empty());

    press(&mut model, &sources, &[Key::Char('a'), Key::Char('y')]);
    let (what, body) = sent(&host).pop().expect("a commit");
    assert_eq!(what, "PUT repos/acme/web/contents/src/auth/token.rs");
    assert_eq!(body["branch"], "fix-token");
    assert_eq!(body["sha"], "b10b");
    assert_eq!(
        body["message"],
        "Apply a suggested change to src/auth/token.rs"
    );
    let engine = base64::engine::general_purpose::STANDARD;
    let made = engine
        .decode(body["content"].as_str().unwrap_or_default())
        .expect("base64");
    let made = String::from_utf8(made).expect("text");
    assert!(
        made.ends_with("fn refresh(id: u32) {\n    fetch(id)?;\n}\n"),
        "{made}"
    );
    assert_eq!(made.lines().count(), 32);
    assert!(
        matches!(&model.notice, Some(Notice::Info(text)) if text.starts_with("Committed")),
        "{:?}",
        model.notice
    );
}

#[test]
fn a_suggestion_is_not_committed_over_newer_commits() {
    let (mut model, host, sources) = on_a_suggestion();
    *host.pushed.lock().expect("a flag") = true;
    press(&mut model, &sources, &[Key::Char('a'), Key::Char('y')]);
    assert!(sent(&host).is_empty());
    assert!(
        matches!(&model.notice, Some(Notice::Error(text)) if text.contains("New commits")),
        "{:?}",
        model.notice
    );
}

#[test]
fn a_conversation_without_a_suggestion_says_so() {
    let (mut model, host, sources) = on_the_added_line();
    press(&mut model, &sources, &[Key::Down, Key::Char('a')]);
    assert!(model.confirm.is_none());
    assert!(
        matches!(&model.notice, Some(Notice::Info(text)) if text.contains("No change"))
    );
    assert!(sent(&host).is_empty());
}

#[test]
fn a_decision_is_written_and_committed_only_after_yes() {
    let (mut model, host, sources) = opened();
    press(&mut model, &sources, &[Key::Enter, Key::Char('D')]);
    let writing = screen(&mut model, 80, 20);
    assert!(
        writing.contains("First line: what was decided."),
        "{writing}"
    );
    let mut keys: Vec<Key> = "Use passkeys".chars().map(Key::Char).collect();
    keys.push(Key::Enter);
    keys.extend("Fewer support requests.".chars().map(Key::Char));
    keys.push(Key::Escape);
    press(&mut model, &sources, &keys);
    assert!(
        screen(&mut model, 100, 30).contains("Commit this decision to fix-token? y / n")
    );
    press(&mut model, &sources, &[Key::Char('n')]);
    assert!(sent(&host).is_empty());

    // What was written is kept, and leaving says it is not sent.
    press(&mut model, &sources, &[Key::Char('q')]);
    assert!(
        matches!(&model.notice, Some(Notice::Info(text)) if text.contains("not sent"))
    );
    press(
        &mut model,
        &sources,
        &[Key::Char('D'), Key::Escape, Key::Char('y')],
    );
    let (what, body) = sent(&host).pop().expect("a commit");
    let day = crate::decision::date(super::now());
    let path = format!("docs/decisions/{day}-use-passkeys.md");
    assert_eq!(what, format!("PUT repos/acme/web/contents/{path}"));
    assert_eq!(body["branch"], "fix-token");
    assert_eq!(body["message"], "Record a decision: Use passkeys");
    assert!(body.get("sha").is_none(), "{body}");
    let engine = base64::engine::general_purpose::STANDARD;
    let made = engine
        .decode(body["content"].as_str().unwrap_or_default())
        .expect("base64");
    assert_eq!(
        String::from_utf8(made).expect("text"),
        format!(
            "# Use passkeys\n\n- Date: {day}\n- Pull request: acme/web#41\n\
             - Files: src/auth/token.rs, docs/login.md\n\nFewer support requests.\n"
        )
    );
    assert!(model.decisions.is_empty());
    let recorded = format!("Recorded as {path}.");
    assert!(matches!(&model.notice, Some(Notice::Info(text)) if *text == recorded));
}

#[test]
fn a_pull_request_is_read_commit_by_commit_without_writing_anything() {
    let (mut model, host, sources) = opened();
    press(&mut model, &sources, &[Key::Enter, Key::Char('H')]);
    assert_eq!(model.mode, Mode::Commits);
    let list = screen(&mut model, 100, 20);
    for part in [
        "2 commits, oldest first",
        "▸ 0a11  Add fetch",
        "dana · 1d",
        "Sam · 2h",
    ] {
        assert!(list.contains(part), "{part}\n{list}");
    }
    assert!(!list.contains('\u{1b}'));

    press(&mut model, &sources, &[Key::Enter]);
    let one = screen(&mut model, 100, 20);
    for part in [
        "commit 1/2  Add fetch  ·  1/1  src/auth/token.rs",
        "fetch(id)?",
    ] {
        assert!(one.contains(part), "{part}\n{one}");
    }
    // The conversations and every way to write belong to the whole change.
    assert!(!one.contains("What if fetch fails?"), "{one}");
    for key in ['c', 'r', 'v', 'a', 'S', 'D', 'm', 'C'] {
        press(&mut model, &sources, &[Key::Char(key)]);
        assert_eq!(model.mode, Mode::Commit, "{key}");
        assert!(model.writing.is_none() && model.confirm.is_none(), "{key}");
    }

    press(&mut model, &sources, &[Key::Char('n')]);
    let two = screen(&mut model, 100, 20);
    assert!(
        two.contains("commit 2/2  Test · it  ·  1/2  tests/token.rs"),
        "{two}"
    );
    press(&mut model, &sources, &[Key::Char(']')]);
    assert!(screen(&mut model, 100, 20).contains("2/2  notes.md"));
    press(&mut model, &sources, &[Key::Char('p'), Key::Escape]);
    assert_eq!(model.mode, Mode::Commits);
    press(&mut model, &sources, &[Key::Escape]);
    assert_eq!(model.mode, Mode::Brief);
    assert!(sent(&host).is_empty());

    // Read again from a commit, it starts with what it is for.
    press(
        &mut model,
        &sources,
        &[Key::Char('H'), Key::Enter, Key::Char('R')],
    );
    assert_eq!(model.mode, Mode::Brief);
    assert!(model.steps.is_none());
    screen(&mut model, 20, 5);
}

#[test]
fn every_key_is_listed_on_an_ordinary_screen() {
    let (mut model, _, sources) = opened();
    press(&mut model, &sources, &[Key::Char('?')]);
    let help = screen(&mut model, 80, 24);
    for part in ["Record a decision", "commit by commit", "Leave"] {
        assert!(help.contains(part), "{part}\n{help}");
    }
}

#[test]
fn trying_a_change_asks_first_and_its_result_can_go_into_the_review() {
    let (mut model, _, sources) = opened();
    model.can_try = true;
    model
        .trial_commands
        .insert("acme/web".to_owned(), "cargo test".to_owned());
    press(&mut model, &sources, &[Key::Enter, Key::Char('t')]);
    let editor = screen(&mut model, 80, 16);
    assert!(
        editor.contains("The command that tries this change"),
        "{editor}"
    );
    assert!(editor.contains("cargo test"), "{editor}");

    press(&mut model, &sources, &[Key::Enter]);
    assert_eq!(model.mode, Mode::Trial);
    let asking = screen(&mut model, 80, 16);
    for part in [
        "Command  cargo test",
        "Code by  dana",
        "removed afterwards",
        "It runs as you",
        "y run it   e edit the command   esc back",
    ] {
        assert!(asking.contains(part), "{part}\n{asking}");
    }
    // Only `y` starts it.
    assert_eq!(model.key(&Key::Enter), None);
    let command = "cargo test".to_owned();
    assert_eq!(model.key(&Key::Char('y')), Some(Effect::Try { command }));
    assert_eq!(model.key(&Key::Char('x')), Some(Effect::StopTrial));
    model
        .trial
        .as_mut()
        .unwrap()
        .output
        .push("running 3 tests".to_owned());
    let running = screen(&mut model, 80, 16);
    assert!(running.contains("Running…"), "{running}");
    assert!(running.contains("running 3 tests"), "{running}");

    model.trial_ended(Outcome::Passed(Duration::from_secs(12)));
    assert!(screen(&mut model, 80, 16).contains("Passed in 12 s"));
    press(&mut model, &sources, &[Key::Escape]);
    let brief = screen(&mut model, 80, 30);
    assert!(
        brief.contains("Tried: cargo test passed in 12 s"),
        "{brief}"
    );

    press(&mut model, &sources, &[Key::Char('S')]);
    let submit = screen(&mut model, 80, 24);
    assert!(submit.contains("t add the trial"), "{submit}");
    press(&mut model, &sources, &[Key::Char('t'), Key::Char('t')]);
    let summary = model.draft().unwrap().summary.clone();
    let commit = model.pull.as_ref().unwrap().commit.clone();
    assert_eq!(
        summary,
        format!(
            "I ran `cargo test` on {}: it passed in 12 s.",
            commit.get(..7).unwrap_or(&commit)
        )
    );
}

#[test]
fn a_command_that_needs_a_shell_stays_in_the_editor() {
    let (mut model, _, sources) = opened();
    model.can_try = true;
    press(&mut model, &sources, &[Key::Enter, Key::Char('t')]);
    let keys: Vec<Key> = "a && b".chars().map(Key::Char).collect();
    press(&mut model, &sources, &keys);
    press(&mut model, &sources, &[Key::Enter]);
    assert!(model.writing.is_some() && model.trial.is_none());
    let shown = screen(&mut model, 80, 16);
    assert!(shown.contains("without a shell"), "{shown}");
    press(&mut model, &sources, &[Key::Escape]);
    assert!(model.writing.is_none());
    assert_eq!(model.mode, Mode::Brief);
}

#[test]
fn without_a_private_folder_nothing_is_tried() {
    let (mut model, _, sources) = opened();
    press(&mut model, &sources, &[Key::Enter, Key::Char('t')]);
    assert!(model.writing.is_none());
    assert!(screen(&mut model, 80, 16).contains("no private folder"));
}

/// What the run loop does between keys, with a real clone and a real program.
#[test]
fn a_trial_runs_behind_the_screen_and_reports_back() {
    let setup = crate::trial::tests::setup(&[]);
    let mut model = Model::default();
    let mut trier = super::Trier::new(
        Some(setup.trials.clone()),
        Some(setup.clone.clone()),
        &mut model,
    );
    model.show_pull(setup.pull.clone());
    let run = |model: &mut Model, trier: &mut super::Trier, typed: &str| {
        model.key(&Key::Char('t'));
        let had = model.writing.as_ref().map_or(0, |w| w.area.text.len());
        for _ in 0..had {
            model.key(&Key::Backspace);
        }
        model.key(&Key::Paste(typed.to_owned()));
        model.key(&Key::Enter);
        let effect = model.key(&Key::Char('y')).expect("an effect");
        assert!(trier.perform(model, &effect));
    };
    let finish = |model: &mut Model, trier: &mut super::Trier| {
        let began = std::time::Instant::now();
        while model.trial.as_ref().unwrap().state == State::Running {
            assert!(began.elapsed() < Duration::from_secs(20));
            trier.poll(model);
            std::thread::sleep(Duration::from_millis(10));
        }
    };

    run(&mut model, &mut trier, "git log --format=%s -1");
    finish(&mut model, &mut trier);
    let shown = screen(&mut model, 80, 16);
    assert!(shown.contains("Passed in"), "{shown}");
    assert!(shown.contains("the change"), "{shown}");
    assert_eq!(model.trial_commands["acme/web"], "git log --format=%s -1");
    assert_eq!(
        setup.trials.commands()["acme/web"],
        "git log --format=%s -1"
    );

    // A program that cannot start leaves the question on the screen.
    model.key(&Key::Escape);
    run(&mut model, &mut trier, "no-such-program-anywhere");
    assert_eq!(model.trial.as_ref().unwrap().state, State::Asking);
    let shown = screen(&mut model, 80, 16);
    assert!(shown.contains("is not on PATH"), "{shown}");
    assert!(!trier.poll(&mut model));
}

#[test]
fn the_summary_recalls_what_was_decided_about_its_files() {
    let (mut model, _, sources) = opened();
    press(&mut model, &sources, &[Key::Enter]);
    let brief = screen(&mut model, 80, 30);
    for part in [
        "Decided before about these files",
        "Keep tokens short (src/auth/token.rs)",
        "A long token cannot be taken back.",
    ] {
        assert!(brief.contains(part), "{part}\n{brief}");
    }
    assert!(!brief.contains("One theme"), "{brief}");
    assert!(!brief.contains("Not a record"), "{brief}");
}

#[test]
fn what_a_change_brings_is_said_in_its_brief_and_before_merging() {
    let mut host = Fake::default();
    host.flawed = true;
    let sources = vec![host.source("")];
    let mut model = listed(&sources);
    press(&mut model, &sources, &[Key::Enter]);
    let brief = screen(&mut model, 100, 40);
    let order: Vec<_> = [
        "Security",
        "! tokens 1.2.0 has a critical severity flaw",
        "! CodeQL, high: Token is logged at src/auth/token.rs:31",
        "! left-pad 0.0.1 has a low severity flaw",
        "Checks:",
    ]
    .iter()
    .map(|part| {
        brief
            .find(part)
            .unwrap_or_else(|| panic!("{part}\n{brief}"))
    })
    .collect();
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{brief}");
    // Only what the change brings, and none of it can colour the terminal.
    assert!(!brief.contains("Old finding"), "{brief}");
    assert!(!brief.contains("Gone with it"), "{brief}");
    assert!(!brief.contains('\u{1b}'), "{brief}");

    press(&mut model, &sources, &[Key::Char('m')]);
    let merging = screen(&mut model, 100, 30);
    assert!(merging.contains("It has security alerts"), "{merging}");
}

#[test]
fn a_key_on_an_added_line_is_pointed_out_where_it_is() {
    let (mut model, _, sources) = opened();
    press(&mut model, &sources, &[Key::Enter]);
    let clean = screen(&mut model, 100, 30);
    assert!(clean.contains("GitHub reports no flaws"), "{clean}");
    assert!(!clean.contains("Security\n"), "{clean}");

    let pull = model.pull.as_mut().expect("a pull request");
    pull.alerts.keys = vec![("src/auth/token.rs".to_owned(), 31)];
    let brief = screen(&mut model, 100, 40);
    for part in [
        "! src/auth/token.rs:31 adds what looks like a key or token",
        "! holds a key or token",
    ] {
        assert!(brief.contains(part), "{part}\n{brief}");
    }
    // It is the first file to read, and says so there too.
    press(&mut model, &sources, &[Key::Enter]);
    let code = screen(&mut model, 100, 30);
    assert!(code.contains("! key or token on line 31"), "{code}");
}
