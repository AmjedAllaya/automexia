//! A made-up GitHub for the tests.

use std::sync::Mutex;

use crate::gh::{Error, Host};

/// Answers for the pull request `acme/web#41` and an inbox that holds it, and
/// keeps what was asked.
#[derive(Default)]
pub(crate) struct Fake {
    asked: Mutex<Vec<String>>,
    pub(crate) browsed: Mutex<Vec<String>>,
}

impl Fake {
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

fn search(query: &str) -> String {
    let items = if query.contains("review-requested:@me")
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
    format!(
        r#"{{"total_count":{},"items":[{}]}}"#,
        items.len(),
        items.join(",")
    )
}

fn answer(path: &str) -> Option<String> {
    let text = match path {
        "repos/acme/web/pulls/41" => {
            r#"{"title":"Fix token refresh","body":"Stops the random logouts.\nAPP-12",
            "user":{"login":"dana"},"draft":false,
            "head":{"ref":"fix-token","sha":"a1f9c3e0"},"base":{"ref":"main","sha":"0b"},
            "additions":3,"deletions":1,"changed_files":2,"mergeable_state":"clean"}"#
                .to_owned()
        }
        "repos/acme/web/pulls/41/files" => format!(
            r#"[{{"filename":"docs/login.md","status":"added","additions":2,
            "deletions":0,"patch":"@@ -0,0 +1,2 @@\n+one\n+two"}},
            {{"filename":"src/auth/token.rs","status":"modified","additions":1,
            "deletions":1,"patch":"{PATCH}"}}]"#
        ),
        "repos/acme/web/commits/a1f9c3e0/check-runs" => r#"{"total_count":2,
            "check_runs":[{"name":"build","status":"completed","conclusion":"success"},
            {"name":"tests","status":"in_progress","conclusion":null}]}"#
            .to_owned(),
        "repos/acme/web/commits/a1f9c3e0/status" => {
            r#"{"state":"failure","statuses":[{"context":"lint","state":"failure"}]}"#
                .to_owned()
        }
        "repos/acme/web/pulls/41/reviews" => r#"[
            {"user":{"login":"sam"},"state":"APPROVED"},
            {"user":{"login":"sam"},"state":"COMMENTED"}]"#
            .to_owned(),
        "repos/acme/web/pulls/41/comments" => r#"[{"user":{"login":"sam"},
            "body":"What if fetch fails?","path":"src/auth/token.rs","line":31,
            "original_line":31,"side":"RIGHT"}]"#
            .to_owned(),
        "repos/acme/web/issues/41/comments" => {
            r#"[{"user":{"login":"sam"},"body":"Nice fix \u001b[31m"}]"#.to_owned()
        }
        _ => return None,
    };
    Some(text)
}

impl Host for Fake {
    fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        if let Ok(mut asked) = self.asked.lock() {
            asked.push(path.to_owned());
        }
        if path == "search/issues" {
            let query = fields
                .iter()
                .find(|(name, _)| *name == "q")
                .map_or("", |(_, value)| value);
            return Ok(search(query).into_bytes());
        }
        answer(path)
            .map(String::into_bytes)
            .ok_or_else(|| Error::Refused("Not Found (HTTP 404)".to_owned()))
    }

    fn browse(&self, repository: &str, number: u64) -> Result<(), Error> {
        if let Ok(mut browsed) = self.browsed.lock() {
            browsed.push(format!("{repository}#{number}"));
        }
        Ok(())
    }
}
