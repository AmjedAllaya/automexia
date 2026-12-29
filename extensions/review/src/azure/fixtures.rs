//! An Azure DevOps that answers from memory, for the tests.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{json, Value};

use super::{Api, AzureDevOps};
use crate::forge::{Error, Source, Verb};

pub(crate) const ME: &str = "00000000-0000-0000-0000-00000000000d";
pub(crate) const HEAD: &str = "abc123";
const BASE: &str = "def456";
const PROJECT: &str = "00000000-0000-0000-0000-0000000000aa";
const PULL: &str = "Web%20Shop/_apis/git/repositories/api/pullRequests/41";

/// A change that was asked for: how, where and with what.
pub(crate) type Sent = (Verb, String, Value);

#[derive(Default)]
pub(crate) struct State {
    pub(crate) asked: Vec<String>,
    pub(crate) sent: Vec<Sent>,
    /// The newest commit, when it is no longer the one first answered.
    pub(crate) head: Option<String>,
    /// Refuse the change whose path ends like this, once that many were taken.
    pub(crate) refuse: Option<(&'static str, usize)>,
    pub(crate) completed: bool,
    /// What the policies say, when not the ones below.
    pub(crate) policies: Option<Value>,
}

#[derive(Clone, Default)]
pub(crate) struct Fake(pub(crate) Arc<Mutex<State>>);

impl Fake {
    pub(crate) fn state(&self) -> MutexGuard<'_, State> {
        // A test that failed while holding it has already failed.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn sent(&self) -> Vec<Sent> {
        self.state().sent.clone()
    }

    pub(crate) fn forge(&self) -> AzureDevOps {
        AzureDevOps::new(Box::new(self.clone()), "acme".to_owned(), |_| Ok(()))
    }

    pub(crate) fn source(&self) -> Source {
        Source {
            label: String::new(),
            host: "dev.azure.com/acme".to_owned(),
            forge: Box::new(self.forge()),
        }
    }
}

fn who(id: &str, name: &str) -> Value {
    json!({"id": id, "displayName": name})
}

fn listed(number: u64, title: &str, author: (&str, &str), vote: i64) -> Value {
    json!({
        "pullRequestId": number,
        "title": title,
        "status": "active",
        "creationDate": "2026-12-22T10:00:00.1234567Z",
        "createdBy": who(author.0, author.1),
        "repository": {"name": "api", "project": {"name": "Web Shop"}},
        "reviewers": [{"id": ME, "vote": vote}],
    })
}

fn info(state: &State) -> Value {
    json!({
        "pullRequestId": 41,
        "title": "Fix token refresh",
        "description": "Stops the random logouts.",
        "createdBy": who("a1", "Dana"),
        "status": if state.completed { "completed" } else { "active" },
        "sourceRefName": "refs/heads/fix-token",
        "targetRefName": "refs/heads/main",
        "mergeStatus": "succeeded",
        "lastMergeSourceCommit": {"commitId": state.head.as_deref().unwrap_or(HEAD)},
        "lastMergeTargetCommit": {"commitId": BASE},
        "reviewers": [
            {"displayName": "Sam", "vote": 10},
            {"displayName": "Ana", "vote": 0},
            {"displayName": "[Web Shop]\\Team", "vote": 10, "isContainer": true},
        ],
        "repository": {"name": "api", "project": {"id": PROJECT, "name": "Web Shop"}},
    })
}

fn changes() -> Value {
    let change = |number: u64, kind: &str, path: &str| {
        json!({
            "changeTrackingId": number,
            "changeType": kind,
            "item": {"path": path},
        })
    };
    let mut renamed = change(3, "edit, rename", "/src/session.rs");
    renamed["originalPath"] = json!("/src/sessions.rs");
    json!({"changeEntries": [
        change(1, "edit", "/src/auth.rs"),
        change(2, "add", "/docs/auth.md"),
        renamed,
        change(4, "delete", "/src/old.rs"),
        change(5, "edit", "/logo.png"),
        {"changeType": "edit", "item": {"path": "/src", "isFolder": true}},
    ]})
}

/// A file as of a commit, or nothing when there is no such file then.
fn item(path: &str, commit: &str) -> Option<Value> {
    let content = match (path, commit == BASE) {
        ("/src/auth.rs", true) => "fn refresh() {\n    logout();\n}\n",
        ("/src/auth.rs", false) => "fn refresh() {\n    retry();\n}\n",
        ("/docs/auth.md", false) => "# Sign-in\n",
        ("/src/sessions.rs", true) | ("/src/session.rs", false) => "struct S;\n",
        ("/src/old.rs", true) => "gone\n",
        ("/logo.png", _) => {
            return Some(json!({"content": "x", "contentMetadata": {"isBinary": true}}))
        }
        _ => return None,
    };
    Some(json!({"content": content}))
}

fn threads() -> Value {
    let comment = |id: u64, name: &str, content: &str| {
        json!({
            "id": id,
            "author": {"displayName": name},
            "content": content,
            "commentType": "text",
        })
    };
    json!({"value": [
        {
            "id": 7,
            "status": "active",
            "threadContext": {
                "filePath": "/src/auth.rs",
                "rightFileStart": {"line": 2, "offset": 1},
            },
            "comments": [
                comment(1, "Sam", "Why retry?"),
                comment(2, "Dana", "The token expires."),
            ],
        },
        {"id": 8, "comments": [comment(1, "Sam", "Looks close.")]},
        {
            "id": 9,
            "comments": [{"id": 1, "content": "Sam voted 10", "commentType": "system"}],
        },
    ]})
}

fn policy(kind: &str, status: &str, settings: Value) -> Value {
    json!({
        "evaluationId": "00000000-0000-0000-0000-0000000000e1",
        "status": status,
        "configuration": {
            "isBlocking": true,
            "isEnabled": true,
            "type": {"displayName": kind},
            "settings": settings,
        },
    })
}

fn policies() -> Value {
    let mut build = policy("Build", "rejected", json!({"displayName": "CI"}));
    build["context"] = json!({"buildId": 900});
    json!({"value": [
        build,
        policy("Minimum number of reviewers", "running", json!({})),
        policy(
            "Require a merge strategy",
            "approved",
            json!({"allowSquash": true, "allowNoFastForward": true, "allowRebase": false}),
        ),
    ]})
}

impl Api for Fake {
    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        let asked: String = query
            .iter()
            .map(|(name, value)| format!("&{name}={value}"))
            .collect();
        let mut state = self.state();
        state
            .asked
            .push(format!("{path}?{}", asked.trim_start_matches('&')));
        let value = |name: &str| {
            let found = query.iter().find(|(key, _)| *key == name);
            found.map_or("", |(_, value)| *value)
        };
        let answer = if path == "_apis/connectionData" {
            json!({"authenticatedUser": {"id": ME}})
        } else if path == "Web%20Shop/_apis/git/repositories/api/pullrequests" {
            json!({"value": [{
                "pullRequestId": 44,
                "title": "Log refreshes",
                "sourceRefName": "refs/heads/log-refresh",
                "targetRefName": "refs/heads/fix-token",
            }]})
        } else if path.ends_with("pullrequests") {
            if value("searchCriteria.creatorId") == ME {
                json!({"value": [listed(9, "My own change", (ME, "Me"), 0)]})
            } else {
                json!({"value": [
                    listed(41, "Fix token refresh", ("a1", "Dana"), 0),
                    listed(42, "Tidy the logs", ("a1", "Dana"), 10),
                    listed(9, "My own change", (ME, "Me"), 0),
                ]})
            }
        } else if path == PULL {
            info(&state)
        } else if path == format!("{PULL}/iterations") {
            json!({"value": [
                {"id": 1, "commonRefCommit": {"commitId": "000000"}},
                {"id": 2, "commonRefCommit": {"commitId": BASE}},
            ]})
        } else if path == format!("{PULL}/iterations/2/changes") {
            changes()
        } else if path.ends_with("/items") {
            item(value("path"), value("versionDescriptor.version"))
                .ok_or_else(|| Error::Refused("Azure DevOps: no file".to_owned()))?
        } else if path == format!("{PULL}/threads") {
            threads()
        } else if path == format!("{PULL}/statuses") {
            let status = |id: u64, state: &str| {
                json!({
                    "id": id,
                    "state": state,
                    "context": {"genre": "scan", "name": "secrets"},
                })
            };
            json!({"value": [status(1, "failed"), status(2, "succeeded")]})
        } else if path.ends_with("/policy/evaluations") {
            state.policies.clone().unwrap_or_else(policies)
        } else if path == "Web%20Shop/_apis/pipelines/approvals" {
            json!({"count": 2, "value": [
                {"id": "0a1b-2c3d", "status": "pending",
                 "createdOn": "2026-12-23T06:00:00.1234567Z",
                 "instructions": "Check the basket first.\nThen say yes.",
                 "pipeline": {"name": "Shop", "owner": {"name": "20261223.1"}}},
                {"id": "0e4f", "status": "approved",
                 "createdOn": "2026-12-22T06:00:00Z"},
            ]})
        } else if path == "_apis/wit/workitems" {
            json!({"value": [{"id": 31, "fields": {
                "System.TeamProject": "Web Shop",
                "System.Title": "Keep the basket",
                "System.ChangedDate": "2026-12-22T11:00:00.5Z",
                "System.Tags": "shop; basket",
            }}]})
        } else if path == "_apis/wit/workitems/31" {
            let description = "<div>It empties.</div><div>Every night.</div>";
            json!({"id": 31, "fields": {"System.Description": description}})
        } else if path == "Web%20Shop/_apis/wit/workItems/31/comments" {
            json!({"comments": [{
                "text": "<p>Seen twice.</p>",
                "createdBy": {"displayName": "Sam Lee"},
            }]})
        } else if path == "Web%20Shop/_apis/git/repositories/api" {
            json!({"defaultBranch": "refs/heads/main"})
        } else if path.ends_with("/builds/900/timeline") {
            json!({"records": [
                {"type": "Job", "result": "failed", "order": 1, "log": {"id": 3}},
                {"type": "Task", "result": "succeeded", "order": 1, "log": {"id": 4}},
                {"type": "Task", "result": "failed", "order": 2, "log": {"id": 5}},
            ]})
        } else if path.ends_with("/builds/900/logs/5") {
            json!({"value": [
                "2026-12-22T10:00:00.1Z ##[section]Starting: tests",
                "2026-12-22T10:00:01.1Z ##[error]1 test failed",
            ]})
        } else {
            return Err(Error::Refused(format!("Azure DevOps: no {path}")));
        };
        Ok(answer.to_string().into_bytes())
    }

    fn send(
        &self,
        verb: Verb,
        path: &str,
        _query: &[(&str, &str)],
        body: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error> {
        // A question that is asked with a body changes nothing.
        if path == "_apis/wit/wiql" {
            return Ok(json!({"workItems": [{"id": 31}]}).to_string().into_bytes());
        }
        let mut state = self.state();
        // One that is not JSON is recorded as nothing, which no test expects.
        let body: Value = body
            .and_then(|body| serde_json::from_slice(body).ok())
            .unwrap_or_default();
        if let Some((ending, after)) = state.refuse {
            let taken = state
                .sent
                .iter()
                .filter(|(_, path, _)| path.ends_with(ending))
                .count();
            if path.ends_with(ending) && taken >= after {
                return Err(Error::Refused("Azure DevOps: refused".to_owned()));
            }
        }
        if body.get("status").and_then(Value::as_str) == Some("completed") {
            state.completed = true;
        }
        state.sent.push((verb, path.to_owned(), body));
        let number = 100 + state.sent.len();
        Ok(json!({"id": number}).to_string().into_bytes())
    }
}
