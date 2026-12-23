//! What Azure DevOps is asked, and what is made of its answers.

use serde::Deserialize;
use serde_json::{json, Value};

use super::fixtures::{Fake, HEAD, ME};
use crate::forge::{Error, Forge, Verb};
use crate::inbox::Group;
use crate::merge::{Merged, Method};
use crate::pull::{Outcome, Verdict};
use crate::submit::{Anchor, Decision, Draft, Remark, Review};

const PULL: &str = "Web%20Shop/_apis/git/repositories/api/pullRequests/41";
const REPOSITORY: &str = "Web Shop/api";

/// What turns auto-complete on, and nothing else: it must not complete now.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TurnedOn {
    auto_complete_set_by: Value,
    completion_options: Value,
}

fn review(decision: Decision, summary: &str, lines: &[(u64, bool)]) -> Review {
    let remarks = lines
        .iter()
        .map(|(line, old_side)| Remark {
            from: None,
            on: Anchor {
                path: "src/auth.rs".to_owned(),
                renamed_from: None,
                line: *line,
                old_side: *old_side,
                old_line: None,
                text: "+    retry();".to_owned(),
            },
            body: format!("about line {line}"),
        })
        .collect();
    Review {
        decision,
        commit: HEAD.to_owned(),
        draft: Draft {
            summary: summary.to_owned(),
            remarks,
        },
    }
}

#[test]
fn what_waits_for_you_comes_from_both_lists() {
    let found = Fake::default().forge().inbox().expect("listed");
    let listed: Vec<_> = found
        .items
        .iter()
        .map(|item| (item.group, item.reference()))
        .collect();
    assert_eq!(
        listed,
        [
            (Group::ReviewRequested, "Web Shop/api!41".to_owned()),
            // It has a vote already.
            (Group::Involved, "Web Shop/api!42".to_owned()),
            (Group::Yours, "Web Shop/api!9".to_owned()),
        ]
    );
    assert_eq!(found.items[0].author, "Dana");
    assert!(found.items[0].updated > 0);
}

#[test]
fn a_search_looks_at_titles_where_it_was_told_to() {
    let fake = Fake::default();
    let found = fake.forge().search("TOKEN is:merged").expect("found");
    let numbers: Vec<_> = found.items.iter().map(|item| item.number).collect();
    assert_eq!(numbers, [41]);
    assert!(fake
        .state()
        .asked
        .iter()
        .any(|asked| asked.contains("searchCriteria.status=completed")));

    let fake = Fake::default();
    fake.forge().search("repo:Web/api tidy").expect("found");
    let asked = fake.state().asked.clone();
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(asked[1].starts_with("Web/_apis/git/repositories/api/pullrequests?"));
    let fake = Fake::default();
    for hostile in ["repo:../x", "project:..", "project:a/b"] {
        assert!(fake.forge().search(hostile).is_err(), "{hostile}");
    }
    // Only who is signed in was asked, never what was typed.
    assert!(fake
        .state()
        .asked
        .iter()
        .all(|asked| asked.starts_with("_apis/connectionData")));
}

#[test]
fn a_pull_request_is_read_with_changes_worked_out_from_both_versions() {
    let fake = Fake::default();
    let pull = fake.forge().load(REPOSITORY, 41).expect("read");
    assert_eq!(pull.reference(), "Web Shop/api!41");
    let stack: Vec<_> = pull
        .stack
        .iter()
        .map(|one| (one.number, one.level, one.current))
        .collect();
    assert_eq!(stack, [(41, 0, true), (44, 1, false)]);
    assert_eq!(
        (pull.head.as_str(), pull.base.as_str()),
        ("fix-token", "main")
    );
    assert_eq!((pull.commit.as_str(), pull.changed), (HEAD, 5));
    let files: Vec<_> = pull
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.additions, file.deletions))
        .collect();
    assert_eq!(
        files,
        [
            ("src/auth.rs", 1, 1),
            ("src/session.rs", 0, 0),
            ("logo.png", 0, 0),
            ("src/old.rs", 0, 1),
            ("docs/auth.md", 1, 0),
        ]
    );
    assert_eq!(
        pull.files[0].patch.as_deref(),
        Some("@@ -1,3 +1,3 @@\n fn refresh() {\n-    logout();\n+    retry();\n }\n")
    );
    // Binary, so nothing to show; renamed alone, so nothing changed in it.
    assert_eq!(pull.files[2].patch, None);
    assert_eq!(pull.files[1].patch, None);
    assert_eq!(pull.files[1].previous.as_deref(), Some("src/sessions.rs"));
    let checks: Vec<_> = pull
        .checks
        .iter()
        .map(|check| (check.name.as_str(), check.outcome, check.job))
        .collect();
    assert_eq!(
        checks,
        [
            ("CI", Outcome::Failed, Some((900, 900))),
            ("scan/secrets", Outcome::Passed, None),
        ]
    );
    // A team's vote is its members', which are listed themselves.
    assert_eq!(pull.verdicts.len(), 1);
    assert_eq!(pull.verdicts.get("Sam"), Some(&Verdict::Approved));
    assert_eq!(pull.line_comments.len(), 2);
    assert_eq!(
        pull.line_comments[1].reply_to,
        Some(pull.line_comments[0].id)
    );
    assert_eq!(pull.open_conversations(), 1);
    assert_eq!(pull.conversation[0].1, ["Looks close."]);
    assert_eq!(pull.conversation.len(), 1);
    // The versions compared are those of the newest push.
    assert!(!fake
        .state()
        .asked
        .iter()
        .any(|asked| asked.contains("version=000000")));
}

#[test]
fn a_review_is_a_thread_for_each_comment_and_then_a_vote() {
    let fake = Fake::default();
    let sent = review(Decision::Approve, "Good.", &[(2, false), (2, true)]);
    let short = fake.forge().review(REPOSITORY, 41, &sent).expect("sent");
    assert_eq!(short, None);
    let sent = fake.sent();
    assert_eq!(sent.len(), 4);
    let (verb, path, body) = &sent[0];
    assert_eq!(
        (*verb, path.as_str()),
        (Verb::Post, &*format!("{PULL}/threads"))
    );
    assert_eq!(body["threadContext"]["filePath"], "/src/auth.rs");
    assert_eq!(body["threadContext"]["rightFileStart"]["line"], 2);
    // One past the last letter of the line, without its sign.
    assert_eq!(body["threadContext"]["rightFileEnd"]["offset"], 13);
    assert!(body["threadContext"].get("leftFileStart").is_none());
    assert_eq!(body["pullRequestThreadContext"]["changeTrackingId"], 1);
    assert_eq!(sent[1].2["threadContext"]["leftFileStart"]["line"], 2);
    // Words with an approval are not left open.
    assert_eq!(sent[2].2["status"], 4);
    assert_eq!(
        sent[3],
        (
            Verb::Put,
            format!("{PULL}/reviewers/{ME}"),
            json!({"id": ME, "vote": 10}),
        )
    );
}

#[test]
fn a_review_of_older_commits_or_a_refused_comment_leaves_nothing_behind() {
    let fake = Fake::default();
    fake.state().head = Some("fff999".to_owned());
    let sent = review(Decision::Approve, "Good.", &[]);
    let refused = fake.forge().review(REPOSITORY, 41, &sent);
    assert!(matches!(refused, Err(Error::Moved)));
    assert!(fake.sent().is_empty());

    let fake = Fake::default();
    fake.state().refuse = Some(("/threads", 1));
    let sent = review(Decision::RequestChanges, "No.", &[(2, false), (3, false)]);
    assert!(fake.forge().review(REPOSITORY, 41, &sent).is_err());
    let sent = fake.sent();
    // The one that was taken is deleted again, and no vote is cast.
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1].0, Verb::Delete);
    assert_eq!(sent[1].1, format!("{PULL}/threads/101/comments/1"));

    let fake = Fake::default();
    fake.state().refuse = Some(("/reviewers/00000000-0000-0000-0000-00000000000d", 0));
    let sent = review(Decision::RequestChanges, "No.", &[]);
    let short = fake.forge().review(REPOSITORY, 41, &sent).expect("sent");
    assert!(short.expect("a warning").contains("your vote was not"));
}

#[test]
fn a_conversation_is_answered_and_resolved() {
    let fake = Fake::default();
    let forge = fake.forge();
    let pull = forge.load(REPOSITORY, 41).expect("read");
    let started = pull.line_comments[0].id;
    forge.reply(&pull, started, "Thanks.").expect("sent");
    let node = pull.threads[&started].node.clone();
    forge.set_resolved(&pull, &node, true).expect("resolved");
    let sent = fake.sent();
    assert_eq!(sent[0].1, format!("{PULL}/threads/7/comments"));
    assert_eq!(sent[0].2["parentCommentId"], 1);
    assert_eq!(
        sent[1],
        (
            Verb::Patch,
            format!("{PULL}/threads/7"),
            json!({"status": 2}),
        )
    );
    assert!(forge.set_resolved(&pull, "../7", true).is_err());
}

#[test]
fn the_gate_says_what_the_policies_still_ask_for() {
    let fake = Fake::default();
    let forge = fake.forge();
    let pull = forge.load(REPOSITORY, 41).expect("read");
    let gate = forge.gate(&pull).expect("asked");
    assert_eq!(gate.methods, [Method::Squash, Method::Merge]);
    assert_eq!(
        gate.blockers,
        ["CI has not succeeded.", "It needs more approvals."]
    );
    assert!(gate.can_wait && gate.can_delete && !gate.deletes_branch);
}

#[test]
fn completing_names_the_commit_that_was_read() {
    let fake = Fake::default();
    let forge = fake.forge();
    let pull = forge.load(REPOSITORY, 41).expect("read");
    fake.state().head = Some("fff999".to_owned());
    let refused = forge.merge(&pull, Method::Squash, true);
    assert!(matches!(refused, Err(Error::Changed)));
    assert!(fake.sent().is_empty());

    fake.state().head = None;
    let done = forge.merge(&pull, Method::Squash, true).expect("completed");
    assert_eq!(done, Merged::Done);
    assert_eq!(
        fake.sent()[0],
        (
            Verb::Patch,
            PULL.to_owned(),
            json!({
                "status": "completed",
                "lastMergeSourceCommit": {"commitId": HEAD},
                "completionOptions": {
                    "mergeStrategy": "squash",
                    "deleteSourceBranch": true,
                },
            }),
        )
    );

    let fake = Fake::default();
    let forge = fake.forge();
    let pull = forge.load(REPOSITORY, 41).expect("read");
    forge
        .merge_when_ready(&pull, Method::Merge)
        .expect("turned on");
    let turned: TurnedOn =
        serde_json::from_value(fake.sent()[0].2.clone()).expect("these fields");
    assert_eq!(turned.auto_complete_set_by, json!({"id": ME}));
    assert_eq!(
        turned.completion_options,
        json!({"mergeStrategy": "noFastForward", "deleteSourceBranch": false})
    );
}

#[test]
fn a_failed_build_shows_its_log_and_can_be_queued_again() {
    let fake = Fake::default();
    let forge = fake.forge();
    let pull = forge.load(REPOSITORY, 41).expect("read");
    let log = forge.log(&pull, 900).expect("a log");
    assert_eq!(log, ["Starting: tests", "error: 1 test failed"]);
    forge.rerun(&pull, &[900]).expect("queued");
    assert_eq!(
        fake.sent()[0].1,
        "Web%20Shop/_apis/policy/evaluations/00000000-0000-0000-0000-0000000000e1"
    );
    assert!(forge.rerun(&pull, &[1]).is_err());
}

#[test]
fn a_page_in_place_of_an_answer_means_the_sign_in_was_not_taken() {
    let page: Result<Vec<u8>, Error> =
        super::parse(b"\n<!DOCTYPE html>", "your pull requests");
    assert!(matches!(page, Err(Error::SignedOut(_))));
    let fake = Fake::default();
    let forge = fake.forge();
    assert_eq!(
        forge.address(REPOSITORY, 41).expect("an address"),
        "https://dev.azure.com/acme/Web%20Shop/_git/api/pullrequest/41"
    );
    assert!(forge.address("a/b/c", 1).is_err());
    assert!(forge.load("Web Shop/..", 1).is_err());
    assert!(fake.state().asked.is_empty());
}
