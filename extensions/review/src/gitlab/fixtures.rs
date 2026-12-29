//! A GitLab that answers from memory and records what it was asked and told.

use std::sync::{Arc, Mutex};

use base64::Engine;

use super::{Api, GitLab};
use crate::forge::{Error, Source, Verb};

/// The merge request the tests read.
pub(crate) const PROJECT: &str = "acme/tools/web";
const PATH: &str = "projects/acme%2Ftools%2Fweb/merge_requests/7";

#[derive(Clone, Default)]
pub(crate) struct Fake {
    pub(crate) asked: Arc<Mutex<Vec<String>>>,
    /// What was sent, as `VERB path` and its body.
    pub(crate) sent: Arc<Mutex<Vec<(String, String)>>>,
    /// An unsent comment was written elsewhere.
    pub(crate) waiting: bool,
    /// Leaves out a request for changes, as older GitLabs do.
    pub(crate) old: bool,
    /// Refuses the request that ends so, the second time when it comes twice.
    pub(crate) refuse: Option<(&'static str, &'static str)>,
    pub(crate) drafts: Arc<Mutex<u64>>,
    /// The reply suggests a change, written for the newest commit or not.
    pub(crate) suggests: Option<&'static str>,
}

impl Fake {
    pub(crate) fn source(&self) -> Source {
        Source {
            label: String::new(),
            host: "gitlab.com".to_owned(),
            forge: Box::new(GitLab {
                api: Box::new(self.clone()),
                user: "dana".to_owned(),
            }),
        }
    }

    pub(crate) fn asked(&self) -> Vec<String> {
        self.asked
            .lock()
            .map(|asked| asked.clone())
            .unwrap_or_default()
    }

    pub(crate) fn sent(&self) -> Vec<(String, String)> {
        self.sent
            .lock()
            .map(|sent| sent.clone())
            .unwrap_or_default()
    }

    /// The paths sent to, without what every one of them starts with.
    pub(crate) fn told(&self) -> Vec<String> {
        self.sent()
            .into_iter()
            .map(|(line, _)| line.replace(&format!("{PATH}/"), ""))
            .collect()
    }
}

fn listed(number: u64, author: &str, updated: &str) -> String {
    format!(
        r#"{{"iid":{number},"title":"Change {number}","draft":false,
        "state":"opened","author":{{"username":"{author}"}},
        "updated_at":"{updated}","references":{{"full":"{PROJECT}!{number}"}}}}"#
    )
}

/// What each of the lists holds.
fn list(fields: &[(&str, &str)]) -> String {
    let scope = fields
        .iter()
        .find(|(name, _)| *name == "scope")
        .map_or("", |(_, value)| value);
    let mine = fields.iter().any(|(name, _)| *name == "reviewer_username");
    let items = match scope {
        "all" if mine => vec![
            listed(7, "sam", "2026-12-23T06:00:00.000Z"),
            listed(9, "dana", "2026-12-22T06:00:00.000Z"),
        ],
        "created_by_me" => vec![listed(9, "dana", "2026-12-22T06:00:00.000Z")],
        "assigned_to_me" => vec![
            listed(7, "sam", "2026-12-23T06:00:00.000Z"),
            listed(3, "kim", "2026-12-21T06:00:00.000Z"),
        ],
        _ => Vec::new(),
    };
    format!("[{}]", items.join(","))
}

const REQUEST: &str = r#"{"title":"Fix token refresh",
"description":"Stops the random logouts.","author":{"username":"sam"},
"draft":false,"source_branch":"fix-token","target_branch":"main",
"sha":"c0ffee00","state":"opened","detailed_merge_status":"not_approved",
"source_project_id":5,"target_project_id":5,"changes_count":"2",
"diff_refs":{"base_sha":"ba5e","head_sha":"c0ffee00","start_sha":"5747"},
"head_pipeline":{"id":70,"project_id":5,"status":"running"},
"force_remove_source_branch":false}"#;

const DIFFS: &str = r#"[
{"old_path":"docs/old.md","new_path":"docs/new.md","diff":"",
 "renamed_file":true},
{"old_path":"src/token.rs","new_path":"src/token.rs",
 "diff":"@@ -30,3 +30,3 @@\n fn refresh(id: u32) {\n-    cached(id)\n+    fetch(id)?\n }\n"}
]"#;

const DISCUSSIONS: &str = r#"[
{"id":"abc1","notes":[
 {"id":900,"body":"Why not cached?","author":{"username":"sam"},
  "resolvable":true,"resolved":false,
  "position":{"position_type":"text","new_path":"src/token.rs",
   "old_path":"src/token.rs","new_line":31,"old_line":null}},
 {"id":901,"body":"It was stale.","author":{"username":"dana"},
  "resolvable":true,"resolved":false}]},
{"id":"sys1","notes":[{"id":902,"body":"added 1 commit","system":true}]},
{"id":"gen1","individual_note":true,"notes":[
 {"id":903,"body":"Nice fix \u001b[31m","author":{"username":"sam"}}]}
]"#;

const JOBS: &str = r#"[
{"id":1,"name":"build","status":"success","duration":61.4},
{"id":2,"name":"e2e","status":"failed","duration":125.2},
{"id":4,"name":"lint","status":"failed","duration":9.0,"allow_failure":true}
]"#;

const TRACE: &str = "section_start:1:test\r\u{1b}[0KRunning tests\n\
login page opens\nsection_end:2:test\r\u{1b}[0K\nERROR: Job failed: exit code 1\n";

const BLOCKED: &str = r#"[{"id":55,"ref":"main","status":"blocked",
"created_at":"2026-12-23T08:00:00.000Z","environment":{"name":"live"},
"user":{"username":"kim"},"deployable":{"name":"publish"}}]"#;

const ISSUES: &str = r#"[{"iid":5,"title":"Shorten the token",
"updated_at":"2026-12-22T12:00:00.000Z","labels":["security"],
"references":{"full":"acme/tools/web#5"}},
{"iid":6,"title":"Not a project","updated_at":"2026-12-22T12:00:00.000Z",
"references":{"full":"--web#6"}}]"#;

fn answer(path: &str, asked_for_changes: bool) -> Option<String> {
    let request = path.strip_prefix(PATH);
    let text = match request {
        Some("") => REQUEST,
        Some("/diffs") => DIFFS,
        Some("/discussions") => DISCUSSIONS,
        Some("/commits") => {
            r#"[{"id":"c0ffee00","title":"Second","author_name":"Sam",
                "created_at":"2026-12-23T07:00:00.000Z"},
                {"id":"--exec","title":"Not a commit"},
                {"id":"0a11","title":"First","author_name":"Sam",
                "created_at":"2026-12-22T07:00:00.000Z"}]"#
        }
        Some("/approvals") => {
            r#"{"approved_by":[{"user":{"username":"kim"}}],"approvals_left":1}"#
        }
        Some("/reviewers") if asked_for_changes => {
            r#"[{"user":{"username":"dana"},"state":"requested_changes"}]"#
        }
        Some("/reviewers") => {
            r#"[{"user":{"username":"sam"},"state":"reviewed"},
                {"user":{"username":"dana"},"state":"unreviewed"}]"#
        }
        Some(_) => return None,
        None => match path {
            "projects/5/pipelines/70/jobs" => JOBS,
            "projects/5/pipelines/70/bridges" => {
                r#"[{"id":3,"name":"preview","status":"manual"}]"#
            }
            "projects/5/jobs/2/trace" => TRACE,
            "projects/acme%2Ftools%2Fweb/repository/commits/0a11/diff" => DIFFS,
            "projects/acme%2Ftools%2Fweb/merge_requests" => {
                r#"[{"iid":8,"title":"Log refreshes","source_branch":"log-refresh",
                "target_branch":"fix-token","source_project_id":5,
                "target_project_id":5}]"#
            }
            "projects/acme%2Ftools%2Fweb" => {
                r#"{"squash_option":"default_off","default_branch":"main"}"#
            }
            _ => return None,
        },
    };
    Some(text.to_owned())
}

/// The discussions with a suggestion in them, written when `head` was newest.
fn suggesting(head: &str) -> String {
    DISCUSSIONS
        .replace(
            r#""new_line":31,"old_line":null"#,
            &format!(r#""new_line":31,"old_line":null,"head_sha":"{head}""#),
        )
        .replace("It was stale.", r"```suggestion:-1+0\nx\n```")
}

/// `src/token.rs`, whose lines 30 to 32 the change touches.
fn kept() -> String {
    let filler = "//\n".repeat(29);
    let text = format!("{filler}fn refresh(id: u32) {{\n    fetch(id)?\n}}\n");
    let engine = base64::engine::general_purpose::STANDARD;
    let content = engine.encode(text);
    format!(r#"{{"encoding":"base64","content":"{content}","last_commit_id":"1a57"}}"#)
}

fn refused(why: &str) -> Error {
    Error::Refused(format!("GitLab: {why}"))
}

impl Api for Fake {
    fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        if let Ok(mut asked) = self.asked.lock() {
            let fields: Vec<String> = fields
                .iter()
                .map(|(name, value)| format!("{name}={value}"))
                .collect();
            asked.push(format!("{path} {}", fields.join(" ")).trim_end().to_owned());
        }
        if path.ends_with("/repository/files/src%2Ftoken.rs") {
            return Ok(kept().into_bytes());
        }
        if path.ends_with("/repository/tree") {
            let listed =
                r#"[{"name":"2026-10-01-old.md"},{"name":"2026-11-02-short.md"}]"#;
            return Ok(listed.as_bytes().to_vec());
        }
        if path.ends_with("decisions%2F2026-11-02-short.md/raw") {
            let text = "# Keep tokens short\n\n- Files: src/token.rs and 2 more\n\nSo.\n";
            return Ok(text.as_bytes().to_vec());
        }
        if let (true, Some(head)) = (path.ends_with("/discussions"), self.suggests) {
            return Ok(suggesting(head).into_bytes());
        }
        if path.ends_with("/deployments") {
            let blocked = if path == "projects/acme%2Ftools%2Fweb/deployments" {
                BLOCKED
            } else {
                "[]"
            };
            return Ok(blocked.as_bytes().to_vec());
        }
        if path == "issues" {
            return Ok(ISSUES.as_bytes().to_vec());
        }
        if path.ends_with("acme%2Ftools%2Fweb/issues/5") {
            return Ok(br#"{"description":"The token is kept too long."}"#.to_vec());
        }
        if path.ends_with("acme%2Ftools%2Fweb/issues/5/notes") {
            let notes = r#"[{"author":{"username":"kim"},"body":"changed the title",
                "system":true},{"author":{"username":"kim"},"body":"An hour is enough."}]"#;
            return Ok(notes.as_bytes().to_vec());
        }
        if path == "merge_requests" {
            return Ok(list(fields).into_bytes());
        }
        if path.ends_with("/draft_notes") {
            let waiting = if self.waiting { r#"[{"id":1}]"# } else { "[]" };
            return Ok(waiting.as_bytes().to_vec());
        }
        let published = !self.old
            && self.sent().iter().any(|(line, body)| {
                line.ends_with("bulk_publish") && body.contains("requested_changes")
            });
        answer(path, published)
            .map(String::into_bytes)
            .ok_or_else(|| refused("404 Not Found"))
    }

    fn send(
        &self,
        verb: Verb,
        path: &str,
        body: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error> {
        let line = format!("{} {path}", verb.name());
        let times = self
            .sent()
            .iter()
            .filter(|(sent, _)| sent.ends_with(path))
            .count();
        if let Ok(mut sent) = self.sent.lock() {
            let body = String::from_utf8_lossy(body.unwrap_or_default());
            sent.push((line.clone(), body.into_owned()));
        }
        if let Some((ending, why)) = self.refuse {
            // The first comment is taken before the refusal.
            let first_draft = path.ends_with("/draft_notes") && times == 0;
            if path.ends_with(ending) && !first_draft {
                return Err(refused(why));
            }
        }
        if path.ends_with("/draft_notes") {
            let mut drafts = self.drafts.lock().map_err(|_| Error::TooSlow)?;
            *drafts += 1;
            return Ok(format!(r#"{{"id":{}}}"#, *drafts).into_bytes());
        }
        Ok(b"{}".to_vec())
    }

    fn browse(&self, repository: &str, number: u64) -> Result<(), Error> {
        if let Ok(mut sent) = self.sent.lock() {
            sent.push((format!("BROWSE {repository}!{number}"), String::new()));
        }
        Ok(())
    }

    fn browse_issue(&self, repository: &str, number: u64) -> Result<(), Error> {
        if let Ok(mut sent) = self.sent.lock() {
            sent.push((format!("BROWSE {repository}#{number}"), String::new()));
        }
        Ok(())
    }
}
