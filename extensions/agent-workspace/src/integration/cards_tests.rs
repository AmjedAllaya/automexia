use std::fs;

use super::*;
use crate::agent::AgentKind;
use crate::event::{EventKind, HookEvent, Outcome, ToolCall};
use crate::protocol::HookRequest;

struct Fixture {
    _dir: tempfile::TempDir,
    spool: Spool,
    places: Places,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let places = Places {
        spool: dir.path().join("spool"),
        audit: dir.path().join("audit/audit.jsonl"),
        rules: Some(dir.path().join("rules.toml")),
        managed: None,
        instance: "a1b2".to_owned(),
    };
    Fixture {
        spool: Spool::new(&places.spool),
        places,
        _dir: dir,
    }
}

fn request(pane: &str, tool: ToolCall) -> HookRequest {
    HookRequest::new(
        PaneId::new(pane).unwrap(),
        HookEvent {
            agent: AgentKind::ClaudeCode,
            kind: EventKind::PermissionRequest,
            session_id: None,
            cwd: Some("/work/project".to_owned()),
            tool: Some(tool),
        },
    )
}

fn tool(name: &str, command: Option<&str>, paths: &[&str]) -> ToolCall {
    ToolCall {
        name: name.to_owned(),
        command: command.map(str::to_owned),
        paths: paths.iter().map(|path| (*path).to_owned()).collect(),
        plan: None,
        echo: None,
    }
}

fn outcome(spool: &Spool, request: &HookRequest) -> Outcome {
    spool
        .await_response(
            &request.id,
            Duration::from_secs(1),
            Duration::from_millis(5),
        )
        .unwrap()
        .outcome
}

#[test]
fn a_waiting_approval_is_a_card_that_the_window_answers() {
    let f = fixture();
    let mut session = Session::new(Some(f.places.clone()));
    assert_eq!(session.poll(), None, "nothing waits yet");
    let info = f.spool.host(HOST_STALE_AFTER).expect("the window hosts");
    assert!(f.spool.is_window_host(info.pid));

    let asked = request(
        "a1b2-7",
        tool("Bash", Some("cd build\nrm -rf out --token s3cret"), &[]),
    );
    f.spool.submit(&asked).unwrap();
    let cards = session.poll().expect("a new card");
    let [card] = cards.as_slice() else {
        panic!("one card, got {cards:?}");
    };
    assert_eq!(card.title(), "Claude Code wants to run a command");
    assert_eq!(card.body(), "cd build\nrm -rf out --token [REDACTED]");
    assert!(!card.body_is_cut());
    assert_eq!(card.context(), Some("in /work/project"));
    assert_eq!(card.route_id(), Some(7));
    assert!(card.warning().is_some_and(|w| w.starts_with("High risk:")));
    assert_eq!(session.poll(), None, "unchanged cards are not repeated");

    session.answer(card.id(), DecisionAnswer::Allow);
    assert_eq!(session.poll(), Some(Vec::new()));
    assert_eq!(outcome(&f.spool, &asked), Outcome::Allow);
    assert!(f.places.audit.is_file(), "the answer is audited");

    session.close();
    assert_eq!(f.spool.host(HOST_STALE_AFTER), None);
}

#[test]
fn an_answer_for_an_earlier_host_is_not_applied_to_a_later_one() {
    let f = fixture();
    let mut first = Session::new(Some(f.places.clone()));
    first.poll();
    f.spool
        .submit(&request("a1b2-1", tool("Bash", Some("make one"), &[])))
        .unwrap();
    let stale = first.poll().unwrap()[0].id();
    first.close();

    let mut second = Session::new(Some(f.places.clone()));
    second.poll();
    let asked = request("a1b2-1", tool("Bash", Some("make two"), &[]));
    f.spool.submit(&asked).unwrap();
    let cards = second.poll().unwrap();
    second.answer(stale, DecisionAnswer::Allow);
    assert_eq!(second.poll(), None, "the new card still waits");
    second.answer(cards[0].id(), DecisionAnswer::Deny);
    assert_eq!(second.poll(), Some(Vec::new()));
    assert!(matches!(outcome(&f.spool, &asked), Outcome::Deny { .. }));
}

#[test]
fn another_host_keeps_hosting_and_a_takeover_hands_cards_back() {
    let f = fixture();
    let mut owner = Session::new(Some(f.places.clone()));
    owner.poll();
    let mut other = Session::new(Some(f.places.clone()));
    assert_eq!(other.poll(), None);
    assert!(other.running.is_none(), "one host at a time");

    let asked = request("a1b2-1", tool("Bash", Some("make deploy"), &[]));
    f.spool.submit(&asked).unwrap();
    assert_eq!(owner.poll().map(|cards| cards.len()), Some(1));

    f.spool.request_takeover().unwrap();
    assert_eq!(owner.poll(), Some(Vec::new()));
    assert!(owner.running.is_none());
    assert_eq!(f.spool.host(HOST_STALE_AFTER), None);
    assert_eq!(outcome(&f.spool, &asked), Outcome::Defer);
    owner.next_attempt = Instant::now();
    owner.poll();
    assert!(
        owner.running.is_none(),
        "stays back while a board is starting"
    );
    f.spool.clear_takeover();
    owner.next_attempt = Instant::now();
    owner.poll();
    assert!(
        owner.running.is_some(),
        "hosts again once the board is gone"
    );
}

#[test]
fn file_edits_and_plans_say_what_is_asked() {
    let f = fixture();
    let mut session = Session::new(Some(f.places.clone()));
    session.poll();
    let paths: Vec<String> = (0..10).map(|n| format!("src/file{n}.rs")).collect();
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    f.spool
        .submit(&request("zzzz-3", tool("MultiEdit", None, &paths)))
        .unwrap();
    let mut plan = tool("ExitPlanMode", None, &[]);
    plan.plan = Some("\n1. Read\n2. Write\n".to_owned());
    f.spool.submit(&request("a1b2-2", plan)).unwrap();
    let cards = session.poll().unwrap();
    let edit = cards
        .iter()
        .find(|card| card.title() == "Claude Code wants to change files")
        .expect("the edit card");
    assert!(edit.body().starts_with("src/file0.rs\nsrc/file1.rs\n"));
    assert!(edit.body().ends_with("\nand 2 more"));
    assert_eq!(edit.route_id(), None, "a pane of another Automexia");
    let plan = cards
        .iter()
        .find(|card| card.title() == "Claude Code proposes a plan")
        .expect("the plan card");
    assert_eq!(plan.body(), "1. Read\n2. Write");
    assert_eq!(
        plan.warning(),
        Some("Allowing it starts the work in this plan.")
    );
    assert_eq!(plan.route_id(), Some(2));
}

#[test]
fn a_long_command_is_shown_in_full_and_a_longer_one_says_it_is_cut() {
    let f = fixture();
    let mut session = Session::new(Some(f.places.clone()));
    session.poll();
    // One line, longer than what the board and the audit log keep.
    let long = format!("make {}end", "target ".repeat(400));
    f.spool
        .submit(&request("a1b2-1", tool("Bash", Some(&long), &[])))
        .unwrap();
    let cards = session.poll().unwrap();
    assert_eq!(cards[0].body(), long);
    assert!(!cards[0].body_is_cut());
    session.answer(cards[0].id(), DecisionAnswer::Deny);
    session.poll();

    let longer = format!("make {}end", "target ".repeat(4000));
    f.spool
        .submit(&request("a1b2-1", tool("Bash", Some(&longer), &[])))
        .unwrap();
    let cards = session.poll().unwrap();
    assert!(cards[0].body().starts_with("make target target"));
    assert!(cards[0].body_is_cut());
}

#[test]
fn an_unreadable_audit_log_keeps_the_window_out() {
    let f = fixture();
    fs::create_dir_all(f.places.audit.parent().unwrap()).unwrap();
    fs::write(&f.places.audit, "not a log\n").unwrap();
    let mut session = Session::new(Some(f.places.clone()));
    assert_eq!(session.poll(), None);
    assert!(session.running.is_none());
    assert_eq!(f.spool.host(HOST_STALE_AFTER), None);
    assert!(session.reported.is_some());
    let mut nowhere = Session::new(None);
    assert_eq!(nowhere.poll(), None);
}
