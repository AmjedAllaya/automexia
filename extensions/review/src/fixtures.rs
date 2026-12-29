//! A made-up GitHub for the tests.

use std::sync::{Arc, Mutex};

use base64::Engine;

use crate::forge::{Error, Source, Verb};
use crate::gh::Host;
use crate::github::GitHub;

/// Who the made-up GitHub is answering.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum As {
    #[default]
    Dana,
    /// A second account, with its own repository.
    Work,
    /// An account whose sign-in no longer works.
    Expired,
}

/// Answers for the pull request `acme/web#41` and an inbox that holds it, and
/// keeps what was asked.
#[derive(Clone, Default)]
pub(crate) struct Fake {
    who: As,
    asked: Arc<Mutex<Vec<String>>>,
    pub(crate) browsed: Arc<Mutex<Vec<String>>>,
    /// What was sent, as path and body.
    pub(crate) sent: Arc<Mutex<Vec<(String, String)>>>,
    /// Commits pushed after the pull request was first read.
    pub(crate) pushed: Arc<Mutex<bool>>,
    /// The rules stand in the way of merging it.
    pub(crate) blocked: Arc<Mutex<bool>>,
    /// The one conversation is resolved.
    pub(crate) resolved: Arc<Mutex<bool>>,
    /// The reply in that conversation suggests a change.
    pub(crate) suggests: bool,
    /// Other open requests are built under and over #41.
    pub(crate) stacked: bool,
    /// The change adds a weak package, and code scanning found something.
    pub(crate) flawed: bool,
}

/// One account, the only one.
pub(crate) fn source() -> Source {
    Fake::default().source("")
}

impl Fake {
    pub(crate) fn new(who: As) -> Self {
        Self {
            who,
            ..Self::default()
        }
    }

    /// This account as the screen sees it. The clone kept shares what was
    /// asked and browsed.
    pub(crate) fn source(&self, label: &str) -> Source {
        Source {
            label: label.to_owned(),
            host: "github.com".to_owned(),
            forge: Box::new(GitHub(Box::new(self.clone()))),
        }
    }

    pub(crate) fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .map(|asked| asked.clone())
            .unwrap_or_default()
    }
}

const PATCH: &str =
    "@@ -30,3 +30,3 @@\\n fn refresh(id: u32) {\\n-    cached(id)\\n+    fetch(id)?\\n }";

fn found(number: u64, title: &str, repository: &str, updated: &str) -> String {
    format!(
        r#"{{"number":{number},"title":"{title}","user":{{"login":"dana"}},
        "repository_url":"https://api.github.com/repos/{repository}",
        "updated_at":"{updated}","draft":false}}"#
    )
}

/// What the second account is asked to review, and takes part in.
fn work_search(query: &str) -> Vec<String> {
    if query.contains("review-requested:@me") && !query.contains("-review-requested") {
        vec![found(
            5,
            "Ship the report",
            "corp/app",
            "2026-12-23T06:00:00Z",
        )]
    } else if query.contains("involves:@me") && query.contains("is:open") {
        // The first account is asked to review this one.
        vec![found(
            41,
            "Fix token refresh",
            "acme/web",
            "2026-12-22T08:00:00Z",
        )]
    } else {
        Vec::new()
    }
}

/// What a search finds, which is not only open pull requests.
fn matches() -> Vec<String> {
    let merged = found(30, "Fix token expiry", "acme/web", "2026-11-23T08:00:00Z")
        .replace(
            r#""draft":false"#,
            r#""draft":false,"state":"closed","pull_request":{"merged_at":"x"}"#,
        );
    vec![merged]
}

fn search(who: As, query: &str) -> String {
    let items = if who == As::Work {
        work_search(query)
    } else if !query.contains("is:open") {
        matches()
    } else if query.contains("review-requested:@me")
        && !query.contains("-review-requested")
    {
        vec![
            found(7, "Newer request", "acme/web", "2026-12-23T08:00:00Z"),
            found(41, "Fix token refresh", "acme/web", "2026-12-22T08:00:00Z"),
        ]
    } else if query.contains("involves:@me") {
        vec![found(3, "Old talk", "acme/docs", "2026-12-01T08:00:00Z")]
    } else {
        vec![found(
            9,
            "My own change",
            "acme/api",
            "2026-12-23T07:00:00Z",
        )]
    };
    listed(&items)
}

fn listed(items: &[String]) -> String {
    format!(
        r#"{{"total_count":{},"items":[{}]}}"#,
        items.len(),
        items.join(",")
    )
}

/// One open request rests on #41's branch, one stands apart, and #41 goes into
/// the branch of #38, which is not the default one.
const STACKED: &[u8] = br#"{"data":{"repository":{
"defaultBranchRef":{"name":"stable"},"pullRequests":{"nodes":[
{"number":38,"title":"Start the release","headRefName":"main",
"baseRefName":"stable","isCrossRepository":false},
{"number":44,"title":"Log refreshes","headRefName":"log-refresh",
"baseRefName":"fix-token","isCrossRepository":false},
{"number":45,"title":"Other work","headRefName":"other",
"baseRefName":"main","isCrossRepository":false}]}}}}"#;

/// Two decisions on the base branch, one of them about a file of #41, and a
/// file that is not a record.
const DECIDED: &[u8] = br##"{"data":{"repository":{"object":{"entries":[
{"name":"2026-11-02-keep-tokens-short.md","object":{"text":"# Keep tokens short\n\n- Date: 2026-11-02\n- Pull request: acme/web#12\n- Files: src/auth/token.rs\n\nA long token cannot be taken back.\n"}},
{"name":"2026-12-01-one-theme.md","object":{"text":"# One theme\n\n- Date: 2026-12-01\n- Files: src/theme.rs\n\nLess to keep up.\n"}},
{"name":"notes.txt","object":{"text":"# Not a record\n\n- Files: src/auth/token.rs\n"}}
]}}}}"##;

const WAITING: &str = r#"{"workflow_runs":[{"id":900,"name":"Release",
"display_title":"Ship 1.2","head_branch":"main","actor":{"login":"dana"},
"created_at":"2026-12-23T07:00:00Z"}]}"#;

const PENDING: &str = r#"[
{"environment":{"id":7,"name":"production"},"current_user_can_approve":true},
{"environment":{"id":8,"name":"staging"},"current_user_can_approve":false}]"#;

const NOTIFIED: &str = r#"[
{"reason":"approval_requested","repository":{"full_name":"acme/release"}},
{"reason":"mention","repository":{"full_name":"acme/noise"}}]"#;

const REVIEWED: &str = r#"[
{"change_type":"added","name":"left-pad","version":"0.0.1","manifest":"package-lock.json",
"vulnerabilities":[{"severity":"low","advisory_ghsa_id":"GHSA-aaaa","advisory_summary":"Slow"}]},
{"change_type":"added","name":"tokens","version":"1.2.0","manifest":"package-lock.json",
"vulnerabilities":[{"severity":"critical","advisory_ghsa_id":"GHSA-bbbb",
"advisory_summary":"Forged \u001b[31mtokens"}]},
{"change_type":"removed","name":"old","version":"1.0.0",
"vulnerabilities":[{"severity":"high","advisory_summary":"Gone with it"}]}]"#;

/// Line 31 of the file is added by the change, and line 90 is not.
const SCANNED: &str = r#"[
{"number":4,"rule":{"description":"Token is logged","severity":"error",
"security_severity_level":"high"},"tool":{"name":"CodeQL"},
"most_recent_instance":{"location":{"path":"src/auth/token.rs","start_line":31}}},
{"number":2,"rule":{"description":"Old finding","severity":"warning"},
"tool":{"name":"CodeQL"},
"most_recent_instance":{"location":{"path":"src/auth/token.rs","start_line":90}}}]"#;

const ASSIGNED: &[u8] = br#"{"data":{"search":{"pageInfo":{"hasNextPage":false},
"nodes":[{"number":12,"title":"Fix login button","updatedAt":"2026-12-22T09:00:00Z",
"repository":{"nameWithOwner":"acme/web"},"labels":{"nodes":[{"name":"bug"}]}},
{"number":4,"title":"Say how to \u001b[31msign in","updatedAt":"2026-12-01T09:00:00Z",
"repository":{"nameWithOwner":"acme/docs"},"labels":null}]}}}"#;

fn answer(path: &str) -> Option<String> {
    let text = match path {
        "repos/acme/web/issues/12" => {
            r#"{"body":"Nothing happens when it is pressed.\n<!-- template -->"}"#
                .to_owned()
        }
        "repos/acme/web/issues/12/comments" => {
            r#"[{"user":{"login":"sam"},"body":"Happens in every browser."}]"#.to_owned()
        }
        "repos/acme/web/pulls/41" => {
            r#"{"title":"Fix token refresh","body":"Stops the random logouts.\nAPP-12",
            "user":{"login":"dana"},"draft":false,
            "head":{"ref":"fix-token","sha":"a1f9c3e0",
            "repo":{"full_name":"acme/web"}},"base":{"ref":"main","sha":"0b"},
            "additions":3,"deletions":1,"changed_files":2,"mergeable_state":"clean"}"#
                .to_owned()
        }
        "repos/acme/web" => r#"{"allow_squash_merge":true,"allow_merge_commit":true,
            "allow_auto_merge":true,"default_branch":"main"}"#
            .to_owned(),
        "repos/acme/web/rules/branches/main" => r#"[{"type":"pull_request",
            "parameters":{"required_approving_review_count":1}},
            {"type":"required_status_checks","parameters":{
            "required_status_checks":[{"context":"build"}]}}]"#
            .to_owned(),
        "repos/acme/web/pulls/41/files" => format!(
            r#"[{{"filename":"docs/login.md","status":"added","additions":2,
            "deletions":0,"patch":"@@ -0,0 +1,2 @@\n+one\n+two"}},
            {{"filename":"src/auth/token.rs","status":"modified","additions":1,
            "deletions":1,"patch":"{PATCH}"}}]"#
        ),
        "repos/acme/web/commits/a1f9c3e0/check-runs" => r#"{"total_count":3,
            "check_runs":[{"name":"build","status":"completed","conclusion":"success"},
            {"name":"tests","status":"in_progress","conclusion":null},
            {"name":"e2e","status":"completed","conclusion":"failure","id":777,
            "app":{"slug":"github-actions"},
            "details_url":"https://github.com/acme/web/actions/runs/55/job/777",
            "started_at":"2026-12-23T08:00:00Z",
            "completed_at":"2026-12-23T08:02:05Z"}]}"#
            .to_owned(),
        "repos/acme/web/actions/jobs/777/logs" => {
            "2026-12-23T08:01:00.0Z login page opens\n\
             2026-12-23T08:01:59.0Z ##[error]assertion failed: logged in\n"
                .to_owned()
        }
        "repos/acme/web/commits/a1f9c3e0/status" => {
            r#"{"state":"failure","statuses":[{"context":"lint","state":"failure"}]}"#
                .to_owned()
        }
        "repos/acme/web/pulls/41/reviews" => r#"[
            {"user":{"login":"sam"},"state":"APPROVED"},
            {"user":{"login":"sam"},"state":"COMMENTED"}]"#
            .to_owned(),
        "repos/acme/web/pulls/41/comments" => r#"[{"id":900,"user":{"login":"sam"},
            "body":"What if fetch fails?","path":"src/auth/token.rs","line":31,
            "original_line":31,"side":"RIGHT"},
            {"id":901,"in_reply_to_id":900,"user":{"login":"dana"},
            "body":"It returns the error.","path":"src/auth/token.rs","line":31,
            "original_line":31,"side":"RIGHT"}]"#
            .to_owned(),
        "repos/acme/web/pulls/41/commits" => r#"[
            {"sha":"0a11","author":{"login":"dana"},"commit":{
            "message":"Add fetch\n\nSo tokens are fresh.",
            "author":{"name":"Dana","date":"2026-12-22T08:00:00Z"}}},
            {"sha":"a1f9c3e0","author":null,"commit":{"message":"Test \u001b it",
            "author":{"name":"Sam","date":"2026-12-23T07:00:00Z"}}}]"#
            .to_owned(),
        "repos/acme/web/commits/0a11" => format!(
            r#"{{"files":[{{"filename":"src/auth/token.rs","status":"modified",
            "additions":1,"deletions":1,"patch":"{PATCH}"}}]}}"#
        ),
        "repos/acme/web/commits/a1f9c3e0" => r#"{"files":[
            {"filename":"tests/token.rs","status":"added","additions":1,
            "deletions":0,"patch":"@@ -0,0 +1 @@\n+assert!(fresh());"},
            {"filename":"notes.md","status":"added","additions":1,"deletions":0,
            "patch":"@@ -0,0 +1 @@\n+Notes."}]}"#
            .to_owned(),
        "repos/acme/web/contents/src/auth/token.rs" => return Some(kept()),
        "repos/acme/web/issues/41/comments" => {
            r#"[{"user":{"login":"sam"},"body":"Nice fix \u001b[31m"}]"#.to_owned()
        }
        _ => return None,
    };
    Some(text)
}

/// `src/auth/token.rs` as GitHub keeps it, its base64 broken into lines.
fn kept() -> String {
    let filler = "//\n".repeat(29);
    let text = format!("{filler}fn refresh(id: u32) {{\n    fetch(id)?\n}}\n");
    let engine = base64::engine::general_purpose::STANDARD;
    let mut content = engine.encode(text);
    content.insert_str(60, "\\n");
    format!(r#"{{"sha":"b10b","encoding":"base64","content":"{content}"}}"#)
}

/// A refusal as the GitHub CLI would word it.
fn refused(why: &str) -> Error {
    Error::Refused(format!("GitHub: {why}"))
}

impl Host for Fake {
    fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        let query = fields
            .iter()
            .find(|(name, _)| *name == "q")
            .map_or("", |(_, value)| value);
        if let Ok(mut asked) = self.asked.lock() {
            asked.push(match query {
                "" => path.to_owned(),
                query => format!("{path} {query}"),
            });
        }
        if self.who == As::Expired {
            return Err(refused("Bad credentials (HTTP 401)"));
        }
        if path.ends_with("/actions/runs") {
            let runs = if path == "repos/acme/web/actions/runs" {
                WAITING
            } else {
                r#"{"workflow_runs":[]}"#
            };
            return Ok(runs.as_bytes().to_vec());
        }
        if path == "repos/acme/web/actions/runs/900/pending_deployments" {
            return Ok(PENDING.as_bytes().to_vec());
        }
        if path == "notifications" {
            return Ok(NOTIFIED.as_bytes().to_vec());
        }
        if path.contains("/dependency-graph/compare/") {
            let changes = if self.flawed { REVIEWED } else { "[]" };
            return Ok(changes.as_bytes().to_vec());
        }
        if path.ends_with("/code-scanning/alerts") {
            let alerts = if self.flawed { SCANNED } else { "[]" };
            return Ok(alerts.as_bytes().to_vec());
        }
        if path == "search/issues" {
            return Ok(search(self.who, query).into_bytes());
        }
        // A push gives a new commit, and the lines of the change move down.
        let pushed = self.pushed.lock().is_ok_and(|pushed| *pushed);
        let answered = if pushed {
            answer(&path.replace("c0ffee00", "a1f9c3e0")).map(|answer| {
                answer
                    .replace("a1f9c3e0", "c0ffee00")
                    .replace("@@ -30,3 +30,3 @@", "@@ -35,3 +35,3 @@")
            })
        } else {
            answer(path)
        };
        let blocked = self.blocked.lock().is_ok_and(|blocked| *blocked);
        answered
            .map(|answer| {
                if self.suggests {
                    return answer.replace(
                        "It returns the error.",
                        r"```suggestion\n    fetch(id)?;\n```",
                    );
                }
                answer
            })
            .map(|answer| {
                if blocked {
                    answer.replace(
                        r#""mergeable_state":"clean""#,
                        r#""mergeable_state":"blocked""#,
                    )
                } else {
                    answer
                }
            })
            .map(String::into_bytes)
            .ok_or_else(|| refused("Not Found (HTTP 404)"))
    }

    fn send(
        &self,
        verb: Verb,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error> {
        if let Ok(mut sent) = self.sent.lock() {
            let body = String::from_utf8_lossy(body.unwrap_or_default());
            sent.push((format!("{} {path}", verb.name()), body.into_owned()));
        }
        Ok(b"{}".to_vec())
    }

    fn graphql(
        &self,
        query: &str,
        text: &[(&str, &str)],
        _typed: &[(&str, &str)],
    ) -> Result<Vec<u8>, Error> {
        let resolved = self.resolved.lock().is_ok_and(|resolved| *resolved);
        if self.stacked && query.contains("pullRequests(states:OPEN") {
            return Ok(STACKED.to_vec());
        }
        if query.contains("type:ISSUE") {
            return Ok(ASSIGNED.to_vec());
        }
        if query.contains("entries") {
            return Ok(DECIDED.to_vec());
        }
        if query.starts_with("query") {
            return Ok(format!(
                r#"{{"data":{{"repository":{{"pullRequest":{{"reviewThreads":{{
                "nodes":[{{"id":"T1","isResolved":{resolved},
                "comments":{{"nodes":[{{"databaseId":900}}]}}}}]}}}}}}}}}}"#
            )
            .into_bytes());
        }
        let resolving = query.contains("{resolveReviewThread");
        if let Ok(mut resolved) = self.resolved.lock() {
            *resolved = resolving;
        }
        if let Ok(mut sent) = self.sent.lock() {
            let node = text.first().map_or("", |(_, value)| value);
            sent.push((format!("RESOLVE {node} {resolving}"), String::new()));
        }
        Ok(b"{}".to_vec())
    }

    fn merge_when_ready(
        &self,
        repository: &str,
        number: u64,
        method: &str,
        commit: &str,
    ) -> Result<(), Error> {
        if let Ok(mut sent) = self.sent.lock() {
            let what = format!("AUTO {repository}#{number} {method} {commit}");
            sent.push((what, String::new()));
        }
        Ok(())
    }

    fn browse(&self, repository: &str, number: u64) -> Result<(), Error> {
        if let Ok(mut browsed) = self.browsed.lock() {
            browsed.push(format!("{repository}#{number}"));
        }
        Ok(())
    }

    fn browse_issue(&self, repository: &str, number: u64) -> Result<(), Error> {
        if let Ok(mut browsed) = self.browsed.lock() {
            browsed.push(format!("issue {repository}#{number}"));
        }
        Ok(())
    }
}

/// Ordinary files, where the application gives private ones.
pub(crate) fn files() -> crate::suggest::Files {
    crate::suggest::Files {
        ensure_folder: |folder| {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())
        },
        read: |path, _| std::fs::read(path).map_err(|error| error.to_string()),
        write: |path, bytes| {
            std::fs::write(path, bytes).map_err(|error| error.to_string())
        },
    }
}
