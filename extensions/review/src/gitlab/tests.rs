//! A merge request read, reviewed and merged.

use base64::Engine;

use super::fixtures::{Fake, PROJECT};
use crate::fix::{self, Suggested};
use crate::forge::{Error, Kind};
use crate::inbox::{self, Group};
use crate::merge::Method;
use crate::pull::{Outcome, PullRequest, Verdict};
use crate::submit::{Anchor, Decision, Draft, Review};

fn read(host: &Fake) -> PullRequest {
    host.source().forge.load(PROJECT, 7).expect("read")
}

/// A line of the change: added, removed or unchanged.
fn line(line: u64, old_side: bool, old_line: Option<u64>) -> Anchor {
    Anchor {
        path: "src/token.rs".to_owned(),
        renamed_from: None,
        line,
        old_side,
        old_line,
        text: String::new(),
    }
}

fn written(decision: Decision, lines: &[Anchor]) -> Review {
    let mut draft = Draft {
        summary: "Looks close.".to_owned(),
        remarks: Vec::new(),
    };
    for (index, on) in lines.iter().enumerate() {
        draft.set_remark(on.clone(), &format!("Comment {index}"));
    }
    Review {
        commit: "c0ffee00".to_owned(),
        decision,
        draft,
    }
}

fn send(host: &Fake, review: &Review) -> Result<Option<String>, Error> {
    host.source().forge.review(PROJECT, 7, review)
}

#[test]
fn what_waits_for_you_comes_first_and_is_listed_once() {
    let host = Fake::default();
    let found = inbox::load(&[host.source()]).expect("a list");
    let listed: Vec<_> = found
        .items
        .iter()
        .map(|item| (item.group, item.reference()))
        .collect();
    let expected = [
        (Group::ReviewRequested, 7),
        (Group::Yours, 9),
        (Group::Involved, 3),
    ]
    .map(|(group, number)| (group, format!("{PROJECT}!{number}")));
    assert_eq!(listed, expected);
    assert!(host.asked().contains(
        &"merge_requests scope=all state=opened reviewer_username=dana \
          per_page=50 order_by=updated_at"
            .to_owned()
    ));
}

#[test]
fn a_merge_request_reads_like_a_pull_request() {
    let pull = read(&Fake::default());
    assert_eq!(pull.kind, Kind::GitLab);
    assert_eq!(pull.reference(), "acme/tools/web!7");
    assert_eq!(
        (pull.head.as_str(), pull.base.as_str()),
        ("fix-token", "main")
    );
    assert_eq!((pull.additions, pull.deletions, pull.changed), (1, 1, 2));
    assert!(pull.branch_here);
    let renamed = pull
        .files
        .iter()
        .find(|file| file.path == "docs/new.md")
        .expect("renamed");
    assert_eq!(renamed.previous.as_deref(), Some("docs/old.md"));
    assert_eq!(renamed.patch, None);
    let checks: Vec<_> = pull
        .checks
        .iter()
        .map(|check| (check.name.as_str(), check.outcome, check.job))
        .collect();
    assert_eq!(
        checks,
        [
            ("e2e", Outcome::Failed, Some((70, 2))),
            ("lint (allowed to fail)", Outcome::Failed, Some((70, 4))),
            ("build", Outcome::Passed, Some((70, 1))),
            ("preview (another pipeline)", Outcome::Skipped, None),
        ]
    );
    assert_eq!(pull.verdicts.get("kim"), Some(&Verdict::Approved));
    assert_eq!(pull.verdicts.get("sam"), Some(&Verdict::Commented));
    assert_eq!(pull.verdicts.get("dana"), None);
    let comments: Vec<_> = pull
        .line_comments
        .iter()
        .map(|comment| (comment.id, comment.reply_to, comment.line, comment.old_side))
        .collect();
    assert_eq!(
        comments,
        [
            (900, None, Some(31), false),
            (901, Some(900), Some(31), false)
        ]
    );
    assert_eq!(pull.threads[&900].node, "abc1");
    assert_eq!(pull.open_conversations(), 1);
    // GitLab's own notes are left out, and no control character is kept.
    assert_eq!(
        pull.conversation,
        [("sam".to_owned(), vec!["Nice fix \u{b7}[31m".to_owned()])]
    );
}

#[test]
fn each_comment_is_placed_and_they_are_published_together() {
    let host = Fake::default();
    let lines = [
        line(31, false, None),
        line(31, true, None),
        line(30, false, Some(30)),
    ];
    let short = send(&host, &written(Decision::Approve, &lines)).expect("sent");
    assert_eq!(short, None);
    assert_eq!(
        host.told(),
        [
            "POST draft_notes",
            "POST draft_notes",
            "POST draft_notes",
            "POST draft_notes/bulk_publish",
            "POST approve",
        ]
    );
    let bodies: Vec<String> = host.sent().into_iter().map(|(_, body)| body).collect();
    let placed = |new: &str| {
        format!(
            r#""position":{{"base_sha":"ba5e","start_sha":"5747","head_sha":"c0ffee00","position_type":"text","old_path":"src/token.rs","new_path":"src/token.rs",{new}}}}}"#
        )
    };
    assert!(
        bodies[0].ends_with(&placed(r#""new_line":31"#)),
        "{}",
        bodies[0]
    );
    assert!(
        bodies[1].ends_with(&placed(r#""old_line":31"#)),
        "{}",
        bodies[1]
    );
    assert!(
        bodies[2].ends_with(&placed(r#""old_line":30,"new_line":30"#)),
        "{}",
        bodies[2]
    );
    assert_eq!(bodies[3], r#"{"note":"Looks close."}"#);
    assert_eq!(bodies[4], r#"{"sha":"c0ffee00"}"#);
}

#[test]
fn words_alone_are_one_note_and_an_approval_needs_none() {
    let host = Fake::default();
    send(&host, &written(Decision::Comment, &[])).expect("sent");
    assert_eq!(host.told(), ["POST notes"]);
    assert_eq!(host.sent()[0].1, r#"{"body":"Looks close."}"#);

    let host = Fake::default();
    let mut review = written(Decision::Approve, &[]);
    review.draft.summary.clear();
    send(&host, &review).expect("approved");
    assert_eq!(host.told(), ["POST approve"]);
}

#[test]
fn a_request_for_changes_is_checked_to_have_been_recorded() {
    let host = Fake::default();
    let review = written(Decision::RequestChanges, &[]);
    assert_eq!(send(&host, &review).expect("sent"), None);
    assert_eq!(
        host.sent()[0].1,
        r#"{"note":"Looks close.","reviewer_state":"requested_changes"}"#
    );
    let older = Fake {
        old: true,
        ..Fake::default()
    };
    let short = send(&older, &review).expect("sent");
    assert_eq!(
        short.as_deref(),
        Some("Sent, but GitLab did not record a request for changes")
    );
}

#[test]
fn nothing_is_sent_when_it_would_not_be_what_was_chosen() {
    let host = Fake::default();
    let mut stale = written(Decision::Approve, &[line(31, false, None)]);
    stale.commit = "0ld".to_owned();
    assert!(matches!(send(&host, &stale), Err(Error::Moved)));
    assert_eq!(host.sent(), []);

    // Publishing would send comments written elsewhere too.
    let host = Fake {
        waiting: true,
        ..Fake::default()
    };
    let review = written(Decision::Comment, &[line(31, false, None)]);
    let refused = send(&host, &review).unwrap_err().to_string();
    assert!(refused.contains("unsent comments"), "{refused}");
    assert_eq!(host.sent(), []);
}

#[test]
fn a_refused_comment_takes_the_others_back() {
    let host = Fake {
        refuse: Some(("/draft_notes", "line is not part of the change")),
        ..Fake::default()
    };
    let review = written(
        Decision::Comment,
        &[line(31, false, None), line(99, false, None)],
    );
    let refused = send(&host, &review).unwrap_err().to_string();
    assert_eq!(refused, "GitLab: line is not part of the change");
    assert_eq!(
        host.told(),
        [
            "POST draft_notes",
            "POST draft_notes",
            "DELETE draft_notes/1"
        ]
    );
}

#[test]
fn comments_that_are_out_are_never_said_to_be_unsent() {
    let host = Fake {
        refuse: Some(("/approve", "401 Unauthorized")),
        ..Fake::default()
    };
    let short = send(&host, &written(Decision::Approve, &[])).expect("half sent");
    assert_eq!(
        short.as_deref(),
        Some(
            "Your comments were sent, but it was not approved \
             (GitLab: 401 Unauthorized)"
        )
    );
}

#[test]
fn a_conversation_is_answered_and_resolved() {
    let host = Fake::default();
    let source = host.source();
    let pull = read(&host);
    source.forge.reply(&pull, 900, "Right.").expect("replied");
    source
        .forge
        .set_resolved(&pull, "abc1", true)
        .expect("resolved");
    assert_eq!(
        host.sent(),
        [
            (
                "POST projects/acme%2Ftools%2Fweb/merge_requests/7/discussions/abc1/notes"
                    .to_owned(),
                r#"{"body":"Right."}"#.to_owned()
            ),
            (
                "PUT projects/acme%2Ftools%2Fweb/merge_requests/7/discussions/abc1"
                    .to_owned(),
                r#"{"resolved":true}"#.to_owned()
            ),
        ]
    );
    assert!(source.forge.set_resolved(&pull, "../x", true).is_err());
}

#[test]
fn a_failed_job_is_read_and_run_again_where_it_ran() {
    let host = Fake::default();
    let source = host.source();
    let pull = read(&host);
    let log = source.forge.log(&pull, 2).expect("a log");
    assert!(log.contains(&"login page opens".to_owned()), "{log:?}");
    assert!(log.contains(&"ERROR: Job failed: exit code 1".to_owned()));
    source.forge.rerun(&pull, &[70]).expect("asked");
    assert_eq!(host.told(), ["POST projects/5/pipelines/70/retry"]);
}

#[test]
fn merging_says_what_is_missing_and_merges_what_was_read() {
    let host = Fake::default();
    let source = host.source();
    let mut pull = read(&host);
    let gate = source.forge.gate(&pull).expect("a gate");
    assert_eq!(gate.blockers, ["It needs 1 more approval(s)."]);
    assert_eq!(gate.methods, [Method::Merge, Method::Squash]);
    assert!(gate.can_wait && gate.can_delete && !gate.deletes_branch);
    for (status, why) in [
        ("conflict", "It conflicts with main."),
        ("need_rebase", "It has to be rebased onto main first."),
        (
            "discussions_not_resolved",
            "1 conversation(s) are not resolved.",
        ),
        ("something_new", "GitLab's rules block it (o shows which)."),
    ] {
        pull.mergeable = status.to_owned();
        let gate = source.forge.gate(&pull).expect("a gate");
        assert_eq!(gate.blockers, [why], "{status}");
    }
    pull.mergeable = "checking".to_owned();
    let gate = source.forge.gate(&pull).expect("a gate");
    assert!(gate.blockers.is_empty() && gate.warnings.len() == 1);

    source
        .forge
        .merge(&pull, Method::Squash, true)
        .expect("merged");
    source
        .forge
        .merge_when_ready(&pull, Method::Merge)
        .expect("waiting");
    let bodies: Vec<String> = host.sent().into_iter().map(|(_, body)| body).collect();
    assert_eq!(
        bodies,
        [
            r#"{"sha":"c0ffee00","squash":true,"should_remove_source_branch":true}"#,
            r#"{"sha":"c0ffee00","squash":false,"auto_merge":true,"merge_when_pipeline_succeeds":true}"#,
        ]
    );
}

#[test]
fn a_branch_that_moved_on_is_not_merged() {
    let host = Fake {
        refuse: Some(("/merge", "SHA does not match HEAD of source branch")),
        ..Fake::default()
    };
    let pull = read(&host);
    let refused = host.source().forge.merge(&pull, Method::Merge, false);
    assert!(matches!(refused, Err(Error::Changed)));
}

#[test]
fn a_name_that_could_leave_the_project_is_never_asked_for() {
    let host = Fake::default();
    assert!(host.source().forge.load("a/../..", 1).is_err());
    assert!(host.asked().is_empty());
}

/// The change the fake's reply suggests, as it was read.
fn suggested(head: &'static str) -> (Fake, PullRequest, Option<Suggested>) {
    let host = Fake {
        suggests: Some(head),
        ..Fake::default()
    };
    let pull = read(&host);
    let found = pull
        .line_comments
        .iter()
        .find_map(|comment| comment.suggested.clone());
    (host, pull, found)
}

#[test]
fn a_suggestion_is_committed_to_the_merge_requests_branch() {
    let (host, pull, found) = suggested("c0ffee00");
    let Some(Suggested::Change(change)) = found else {
        panic!("{found:?}");
    };
    // One line above the commented one is replaced with it.
    assert_eq!((change.first, change.last), (30, 31));
    host.source()
        .forge
        .apply(&pull, "src/token.rs", &change)
        .expect("applied");
    let (what, body) = host.sent().pop().expect("a commit");
    assert_eq!(what, "PUT projects/5/repository/files/src%2Ftoken.rs");
    let body: serde_json::Value = serde_json::from_str(&body).expect("JSON");
    assert_eq!(body["branch"], "fix-token");
    assert_eq!(body["last_commit_id"], "1a57");
    let engine = base64::engine::general_purpose::STANDARD;
    let made = engine
        .decode(body["content"].as_str().unwrap_or_default())
        .expect("base64");
    let made = String::from_utf8(made).expect("text");
    assert!(made.ends_with("//\nx\n}\n"), "{made}");
    assert_eq!(made.lines().count(), 31);
}

#[test]
fn a_suggestion_written_before_the_newest_commit_is_not_offered() {
    let (_, _, found) = suggested("0ld");
    assert_eq!(found, Some(Suggested::Unfit(fix::OLDER)));
}

#[test]
fn a_decision_is_a_new_file_on_the_merge_requests_branch() {
    let host = Fake::default();
    let pull = read(&host);
    host.source()
        .forge
        .create(
            &pull,
            "docs/decisions/d.md",
            "# D\n",
            "Record a decision: D",
        )
        .expect("recorded");
    let (what, body) = host.sent().pop().expect("a commit");
    assert_eq!(
        what,
        "POST projects/5/repository/files/docs%2Fdecisions%2Fd.md"
    );
    let body: serde_json::Value = serde_json::from_str(&body).expect("JSON");
    assert_eq!(body["branch"], "fix-token");
    assert_eq!(body["content"], "IyBECg==");
    assert!(body.get("last_commit_id").is_none(), "{body}");
}

#[test]
fn a_merge_requests_commits_are_listed_oldest_first_and_read_one_by_one() {
    let source = Fake::default().source();
    let pull = source.forge.load(PROJECT, 7).expect("read");
    let commits = source.forge.commits(&pull).expect("commits");
    let titles: Vec<_> = commits.iter().map(|commit| commit.title.as_str()).collect();
    // A name that cannot be a commit is left out.
    assert_eq!(titles, ["First", "Second"]);
    let files = source.forge.commit_files(&pull, "0a11").expect("files");
    assert_eq!(files.len(), 2);
    assert!(source.forge.commit_files(&pull, "../x").is_err());
}

#[test]
fn a_decision_about_a_changed_file_comes_with_the_merge_request() {
    let host = Fake::default();
    let pull = read(&host);
    // The other record cannot be read, which hides only itself.
    let decisions: Vec<(&str, &str)> = pull
        .earlier
        .iter()
        .map(|one| (one.title.as_str(), one.why.as_str()))
        .collect();
    assert_eq!(decisions, [("Keep tokens short", "So.")]);
    assert_eq!(pull.earlier[0].shared, ["src/token.rs"]);
    // Another merge request rests on this one's branch.
    let stack: Vec<_> = pull
        .stack
        .iter()
        .map(|one| (one.number, one.level, one.current))
        .collect();
    assert_eq!(stack, [(7, 0, true), (8, 1, false)]);
}
