use super::*;

fn request(payload: &str) -> Option<ProgramStatusRequest> {
    let mut params: Vec<&[u8]> = vec![b"7501"];
    params.extend(payload.as_bytes().split(|byte| *byte == b';'));
    parse(&params)
}

fn report(payload: &str) -> ProgramReport {
    match request(payload) {
        Some(ProgramStatusRequest::Report(report)) => report,
        other => panic!("{payload}: expected a report, got {other:?}"),
    }
}

fn apply(records: &mut ProgramStatusRecords, payload: &str) -> bool {
    request(payload).is_some_and(|request| records.apply(request))
}

fn state(records: &ProgramStatusRecords) -> Option<ProgramState> {
    records.summary().map(|status| status.state)
}

/// `approve the edit`, `Build`.
const APPROVE: &str = "YXBwcm92ZSB0aGUgZWRpdA==";
const BUILD: &str = "QnVpbGQ=";

#[test]
fn a_full_report_reads_every_field() {
    let parsed = report(&format!(
        "state=blocked:id=jobs/a:kind=permission:progress=40:app=claude-code:title={BUILD}:msg={APPROVE}"
    ));
    assert_eq!(
        parsed,
        ProgramReport {
            id: "jobs/a".into(),
            state: ProgramState::Blocked,
            kind: Some(BlockedKind::Permission),
            progress: Some(40),
            app: Some("claude-code".into()),
            title: Some("Build".into()),
            message: Some("approve the edit".into()),
        }
    );
}

#[test]
fn the_query_and_the_clear_are_requests_of_their_own() {
    assert_eq!(request("?"), Some(ProgramStatusRequest::Query));
    assert_eq!(
        request("state=clear"),
        Some(ProgramStatusRequest::Clear { id: String::new() })
    );
    assert_eq!(
        request("state=clear:id=a/b"),
        Some(ProgramStatusRequest::Clear { id: "a/b".into() })
    );
    assert_eq!(parse(&[b"7501"]), None);
    assert!(SUPPORT_REPLY.starts_with("7501;?"));
}

#[test]
fn unknown_keys_and_malformed_pairs_are_skipped_and_the_last_value_wins() {
    let parsed = report(
        " state = idle :nonsense:Key=1:future=2:app=a b:state=working:x=1;y:progress=7",
    );
    assert_eq!(parsed.state, ProgramState::Working);
    assert_eq!(parsed.progress, Some(7));
    assert_eq!(parsed.app, None, "a value with a space is malformed");
    // `*` is outside the value alphabet, so only that pair is lost.
    assert_eq!(report("state=idle:msg=not*base64").message, None);
}

#[test]
fn fields_that_do_not_apply_or_read_wrong_count_as_absent() {
    let parsed = report("state=done:kind=auth:progress=50");
    assert_eq!((parsed.kind, parsed.progress), (None, None));
    for progress in ["101", "-1", "+5", "", "1.5", "300"] {
        let parsed = report(&format!("state=working:progress={progress}"));
        assert_eq!(parsed.progress, None, "{progress:?}");
    }
    assert_eq!(report("state=blocked:kind=coffee").kind, None);
    assert_eq!(report("state=idle:app=a/b").app, None);
    assert_eq!(report("state=idle:msg=").message, None);
}

#[test]
fn a_report_that_breaks_a_rule_is_discarded_whole() {
    let long_app = "a".repeat(MAX_APP_BYTES + 1);
    let long_key = "k".repeat(MAX_KEY_BYTES + 1);
    let long_segment = "s".repeat(MAX_ID_SEGMENT_BYTES + 1);
    let deep = ["a"; MAX_ID_DEPTH + 1].join("/");
    let long_title = "eHh4".repeat(MAX_TITLE_ENCODED_BYTES / 4 + 1);
    let cases = [
        "".to_owned(),
        "app=x".to_owned(),
        "state=busy".to_owned(),
        "state=working:id=".to_owned(),
        "state=working:id=a//b".to_owned(),
        "state=working:id=a/b=c".to_owned(),
        format!("state=working:id={long_segment}"),
        format!("state=working:id={deep}"),
        format!("state=working:app={long_app}"),
        format!("state=working:{long_key}=1"),
        "state=working:msg=a".to_owned(),
        // `a\nb` and an escape sequence.
        "state=working:msg=YQpi".to_owned(),
        "state=working:title=G1szMW0=".to_owned(),
        // Not UTF-8.
        "state=working:msg=/w==".to_owned(),
        format!("state=working:title={long_title}"),
    ];
    for case in cases {
        assert_eq!(request(&case), None, "{case}");
    }
}

#[test]
fn the_sequence_and_text_limits_are_exact() {
    // 2048 bytes of `x` is the longest message.
    let message = "eHh4".repeat(682) + "eHg=";
    assert_eq!(
        report(&format!("state=idle:msg={message}"))
            .message
            .map(|text| text.len()),
        Some(MAX_MESSAGE_BYTES)
    );
    let longer = "eHh4".repeat(683);
    assert_eq!(request(&format!("state=idle:msg={longer}")), None);

    let payload = |length: usize| {
        let head = "state=idle:future=";
        format!("{head}{}", "x".repeat(length - head.len()))
    };
    let longest = MAX_SEQUENCE_BYTES - FRAMING_BYTES;
    assert!(request(&payload(longest)).is_some());
    assert_eq!(request(&payload(longest + 1)), None);
}

#[test]
fn the_most_urgent_record_is_shown_and_the_latest_among_equals() {
    let mut records = ProgramStatusRecords::default();
    assert_eq!(records.summary(), None);
    for (payload, expected) in [
        ("state=idle", ProgramState::Idle),
        ("state=done:id=a", ProgramState::Done),
        ("state=working:id=b", ProgramState::Working),
        ("state=error:id=c", ProgramState::Error),
        ("state=blocked:id=d", ProgramState::Blocked),
        ("state=working:id=e", ProgramState::Blocked),
    ] {
        assert!(apply(&mut records, payload), "{payload}");
        assert_eq!(state(&records), Some(expected), "after {payload}");
    }
    assert!(apply(&mut records, "state=blocked:id=f:progress=1"));
    assert_eq!(records.summary().and_then(|s| s.progress), Some(1));
    assert!(apply(&mut records, "state=blocked:id=d"));
    assert_eq!(records.summary().and_then(|s| s.progress), None);
}

#[test]
fn a_report_replaces_its_record_and_a_repeat_is_not_news() {
    let mut records = ProgramStatusRecords::default();
    assert!(apply(&mut records, "state=working:progress=10:app=tool"));
    let first = records.summary().unwrap();
    assert!(!apply(&mut records, "state=working:progress=10:app=tool"));
    assert_eq!(records.summary(), Some(first.clone()));
    assert!(apply(&mut records, "state=working"));
    let replaced = records.summary().unwrap();
    assert_eq!((replaced.progress, replaced.app), (None, None));
    assert!(replaced.revision > first.revision);
}

#[test]
fn clear_removes_a_subtree_and_app_comes_from_the_nearest_ancestor() {
    let mut records = ProgramStatusRecords::default();
    apply(&mut records, "state=working:app=deploy");
    apply(&mut records, "state=working:id=us:app=region");
    apply(&mut records, "state=blocked:id=us/east");
    apply(&mut records, "state=error:id=usa");
    assert_eq!(records.summary().unwrap().app.as_deref(), Some("region"));

    assert!(apply(&mut records, "state=clear:id=us"));
    // `usa` is a sibling of `us`, not a child of it.
    assert_eq!(state(&records), Some(ProgramState::Error));
    assert_eq!(records.summary().unwrap().app.as_deref(), Some("deploy"));
    assert!(!apply(&mut records, "state=clear:id=us"));
    assert!(apply(&mut records, "state=clear"));
    assert!(records.is_empty());
}

#[test]
fn the_record_count_is_bounded_and_drops_the_least_recently_updated() {
    let mut records = ProgramStatusRecords::default();
    apply(&mut records, "state=blocked:id=old");
    for index in 0..MAX_RECORDS - 1 {
        apply(&mut records, &format!("state=working:id={index}"));
    }
    assert_eq!(state(&records), Some(ProgramState::Blocked));
    apply(&mut records, "state=working:id=one-more");
    assert_eq!(records.records.len(), MAX_RECORDS);
    assert_eq!(state(&records), Some(ProgramState::Working));
}

#[test]
fn an_ended_program_keeps_only_its_results() {
    let mut records = ProgramStatusRecords::default();
    for payload in [
        "state=idle:id=a",
        "state=working:id=b",
        "state=blocked:id=c",
        "state=done:id=d",
        "state=error:id=e",
    ] {
        apply(&mut records, payload);
    }
    assert!(records.end_program());
    assert_eq!(records.records.len(), 2);
    assert!(!records.end_program());
    assert!(records.reset());
    assert!(records.is_empty());
}

#[test]
fn seen_results_stay_quiet_until_the_next_command_removes_them() {
    let mut records = ProgramStatusRecords::default();
    apply(&mut records, "state=error:id=a");
    assert!(records.summary().unwrap().needs_user());
    apply(&mut records, "state=working:id=b");
    assert_eq!(state(&records), Some(ProgramState::Error));

    assert!(records.mark_seen());
    assert!(!records.mark_seen());
    // A failure the user saw no longer hides work in progress.
    assert_eq!(state(&records), Some(ProgramState::Working));
    records.end_program();
    let quiet = records.summary().unwrap();
    assert_eq!((quiet.state, quiet.seen), (ProgramState::Error, true));
    assert!(!quiet.needs_user());

    apply(&mut records, "state=done:id=fresh");
    assert!(records.start_command());
    let left = records.summary().unwrap();
    assert_eq!((left.state, left.seen), (ProgramState::Done, false));
}

#[test]
fn only_blocked_and_unnoticed_failures_need_the_user() {
    for (payload, needs) in [
        ("state=blocked", true),
        ("state=error", true),
        ("state=done", false),
        ("state=working", false),
        ("state=idle", false),
    ] {
        let mut records = ProgramStatusRecords::default();
        apply(&mut records, payload);
        assert_eq!(records.summary().unwrap().needs_user(), needs, "{payload}");
    }
}
