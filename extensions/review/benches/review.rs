//! What the screen does between an answer from GitHub and the next frame.

use std::hint::black_box;

use automexia_git_screen::screen::keys::Key;
use automexia_review::azure::{self, AzureDevOps};
use automexia_review::commits::Commit;
use automexia_review::fix;
use automexia_review::forge::{Error, Forge, Verb};
use automexia_review::gitlab::{Api, GitLab};
use automexia_review::inbox::State;
use automexia_review::pull::{ChangedFile, PullRequest};
use automexia_review::screen::content;
use automexia_review::screen::model::{Mode, Model};
use automexia_review::screen::view::render;
use criterion::{criterion_group, criterion_main, Criterion};

fn pull(lines: usize) -> PullRequest {
    let mut patch = format!("@@ -0,0 +1,{lines} @@");
    for index in 0..lines {
        patch.push_str(&format!("\n+let value_{index} = {index};"));
    }
    let file = ChangedFile {
        path: "src/values.rs".to_owned(),
        previous: None,
        added: true,
        removed: false,
        additions: lines as u64,
        deletions: 0,
        patch: Some(patch),
    };
    PullRequest {
        kind: Default::default(),
        ci_project: None,
        alerts: Default::default(),
        earlier: Vec::new(),
        stack: Vec::new(),
        repository: "acme/web".to_owned(),
        number: 1,
        title: "Add values".to_owned(),
        author: "dana".to_owned(),
        draft: false,
        head: "values".to_owned(),
        base: "main".to_owned(),
        commit: "a1f9c3e0".to_owned(),
        state: State::Open,
        mergeable: "clean".to_owned(),
        branch_here: true,
        home: None,
        description: vec!["A long paragraph. ".repeat(200)],
        additions: lines as u64,
        deletions: 0,
        changed: 1,
        files: vec![file],
        checks: Vec::new(),
        verdicts: Default::default(),
        line_comments: Vec::new(),
        threads: Default::default(),
        conversation: Vec::new(),
    }
}

/// A GitLab with a merge request of 100 files and 100 conversations.
struct Large {
    request: Vec<u8>,
    diffs: Vec<u8>,
    discussions: Vec<u8>,
}

impl Large {
    fn new() -> Self {
        let request = br#"{"title":"Add values","source_branch":"values",
            "target_branch":"main","sha":"a1f9c3e0","state":"opened"}"#;
        let diffs: Vec<String> = (0..100)
            .map(|index| {
                let lines = "+let value = 1;\\n".repeat(50);
                format!(
                    r#"{{"old_path":"src/{index}.rs","new_path":"src/{index}.rs",
                    "new_file":true,"diff":"@@ -0,0 +1,50 @@\\n{lines}"}}"#
                )
            })
            .collect();
        let discussions: Vec<String> = (0..100)
            .map(|index| {
                format!(
                    r#"{{"id":"d{index}","notes":[{{"id":{index},
                    "body":"A remark worth reading.","resolvable":true,
                    "author":{{"username":"sam"}},
                    "position":{{"new_path":"src/{index}.rs","new_line":3}}}}]}}"#
                )
            })
            .collect();
        Self {
            request: request.to_vec(),
            diffs: format!("[{}]", diffs.join(",")).into_bytes(),
            discussions: format!("[{}]", discussions.join(",")).into_bytes(),
        }
    }
}

impl Api for &'static Large {
    fn get(&self, path: &str, _: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        match path.rsplit('/').next() {
            Some("diffs") => Ok(self.diffs.clone()),
            Some("discussions") => Ok(self.discussions.clone()),
            Some("reviewers") => Ok(b"[]".to_vec()),
            Some("approvals") => Ok(b"{}".to_vec()),
            _ => Ok(self.request.clone()),
        }
    }

    fn send(&self, _: Verb, _: &str, _: Option<&[u8]>) -> Result<Vec<u8>, Error> {
        Ok(b"{}".to_vec())
    }

    fn browse(&self, _: &str, _: u64) -> Result<(), Error> {
        Ok(())
    }

    fn browse_issue(&self, _: &str, _: u64) -> Result<(), Error> {
        Ok(())
    }
}

fn read_merge_request(criterion: &mut Criterion) {
    let large: &'static Large = Box::leak(Box::new(Large::new()));
    let gitlab = GitLab {
        api: Box::new(large),
        user: "dana".to_owned(),
    };
    criterion.bench_function("read_merge_request_100_files", |bencher| {
        bencher.iter(|| {
            gitlab
                .load(black_box("acme/web"), 7)
                .map(|pull| pull.files.len())
        });
    });
}

/// An Azure DevOps with a pull request of 100 files, each of 500 lines with a
/// few of them changed, whose versions have to be compared.
struct Azure {
    pull: Vec<u8>,
    changes: Vec<u8>,
    before: Vec<u8>,
    after: Vec<u8>,
}

impl Azure {
    fn new() -> Self {
        let file = |changed: bool| {
            let lines: String = (0..500)
                .map(|line| match changed && line % 100 == 50 {
                    true => format!("    let changed_{line} = {line};\n"),
                    false => format!("    let value_{line} = {line};\n"),
                })
                .collect();
            json(&serde_json::json!({ "content": lines }))
        };
        let changes: Vec<_> = (0..100)
            .map(|number| {
                serde_json::json!({
                    "changeTrackingId": number,
                    "changeType": "edit",
                    "item": {"path": format!("/src/file_{number}.rs")},
                })
            })
            .collect();
        Self {
            pull: json(&serde_json::json!({
                "title": "Change values",
                "status": "active",
                "sourceRefName": "refs/heads/values",
                "targetRefName": "refs/heads/main",
                "lastMergeSourceCommit": {"commitId": "a1f9c3e0"},
                "repository": {"project": {"id": "0a"}},
            })),
            changes: json(&serde_json::json!({ "changeEntries": changes })),
            before: file(false),
            after: file(true),
        }
    }
}

fn json(value: &serde_json::Value) -> Vec<u8> {
    value.to_string().into_bytes()
}

impl azure::Api for Azure {
    fn get(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<u8>, Error> {
        Ok(if path.ends_with("/items") {
            match query.iter().any(|(_, value)| *value == "0b0b") {
                true => self.before.clone(),
                false => self.after.clone(),
            }
        } else if path.ends_with("/changes") {
            self.changes.clone()
        } else if path.ends_with("/iterations") {
            br#"{"value":[{"id":1,"commonRefCommit":{"commitId":"0b0b"}}]}"#.to_vec()
        } else if path.ends_with("/pullRequests/1") {
            self.pull.clone()
        } else {
            br#"{"value":[]}"#.to_vec()
        })
    }

    fn send(
        &self,
        _: Verb,
        _: &str,
        _: &[(&str, &str)],
        _: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error> {
        Ok(Vec::new())
    }
}

fn read_azure_pull_request(criterion: &mut Criterion) {
    let forge = AzureDevOps::new(Box::new(Azure::new()), "acme".to_owned(), |_| Ok(()));
    let read = forge.load("web/api", 1).expect("read");
    assert_eq!((read.files.len(), read.additions), (100, 500));
    criterion.bench_function("read_azure_pull_request_100_files", |bencher| {
        bencher.iter(|| forge.load(black_box("web/api"), 1));
    });
}

/// A long comment with one suggestion, and the file it changes.
fn suggestion(criterion: &mut Criterion) {
    let body = format!(
        "{}```suggestion\n{}```\n",
        "Some words about the line.\n".repeat(1_000),
        "    let value = compute();\n".repeat(100),
    );
    criterion.bench_function("read_suggestion_in_a_long_comment", |bencher| {
        bencher
            .iter(|| fix::suggested(black_box(&body), "src/a.rs", Some((9, 9)), false));
    });
    let content = "    let value = compute();\n".repeat(40_000);
    let change = fix::Change {
        first: 20_000,
        last: 20_010,
        lines: vec!["    let value = other();".to_owned(); 100],
    };
    criterion.bench_function("replace_lines_in_a_1_mb_file", |bencher| {
        bencher.iter(|| fix::replaced(black_box(content.as_bytes()), &change));
    });
}

fn review(criterion: &mut Criterion) {
    let long = pull(5_000);
    criterion.bench_function("lay_out_change_of_5000_lines", |bencher| {
        bencher.iter(|| {
            content::change(
                black_box(&long),
                &long.files[0],
                None,
                &Default::default(),
                119,
            )
        });
    });

    criterion.bench_function("look_for_keys_in_5000_added_lines", |bencher| {
        bencher
            .iter(|| automexia_review::alerts::Alerts::in_files(black_box(&long.files)));
    });

    let record = "# Keep it\n\n- Date: 2026-12-23\n- Files: src/none.rs, src/auth/token.rs\n\nWhy.\n";
    let records = vec![("docs/decisions/x.md".to_owned(), record.to_owned()); 30];
    criterion.bench_function("match_30_decisions", |bencher| {
        bencher.iter(|| {
            automexia_review::decision::matching(black_box(&records), &long.files)
        });
    });

    let open: Vec<_> = (1..=100)
        .map(|number| automexia_review::stack::Open {
            number,
            title: format!("Change number {number}"),
            head: format!("topic-{number}"),
            base: format!("topic-{}", number - 1),
            here: true,
        })
        .collect();
    criterion.bench_function("stack_of_100_open_requests", |bencher| {
        bencher.iter(|| {
            automexia_review::stack::around(black_box(&open), &open[49], "main")
        });
    });

    let mut stepping = Model::default();
    stepping.show_pull(long.clone());
    let commits = (0..100).map(|number| Commit {
        sha: format!("{number:040x}"),
        title: format!("Change number {number}"),
        author: "dana".to_owned(),
        when: 1_798_000_000,
    });
    stepping.show_commits(commits.collect(), true);
    criterion.bench_function("draw_100_commits", |bencher| {
        bencher.iter(|| render(black_box(&mut stepping), 120, 40, 1_798_100_000));
    });

    let mut tried = Model::default();
    tried.can_try = true;
    tried.show_pull(long.clone());
    for key in [
        Key::Char('t'),
        Key::Paste("cargo test".to_owned()),
        Key::Enter,
    ] {
        tried.key(&key);
    }
    tried.key(&Key::Char('y'));
    let output = &mut tried.trial.as_mut().expect("a trial").output;
    for number in 0..automexia_review::trial::MAX_LINES {
        output.push(format!("test case_{number} ... ok"));
    }
    criterion.bench_function("draw_trial_output_of_5000_lines", |bencher| {
        bencher.iter(|| render(black_box(&mut tried), 120, 40, 0));
    });

    let mut assigned = Model::default();
    let issue = automexia_review::issues::Issue {
        repository: "acme/web".to_owned(),
        number: 12,
        title: "Fix the login button".to_owned(),
        ..Default::default()
    };
    let said = vec!["Some words about what happens when it is pressed.".to_owned(); 20];
    assigned.show_issue(
        issue,
        automexia_review::issues::Discussion {
            description: said.clone(),
            comments: vec![("dana".to_owned(), said); 100],
        },
    );
    criterion.bench_function("draw_issue_with_100_comments", |bencher| {
        bencher.iter(|| render(black_box(&mut assigned), 120, 40, 0));
    });

    let mut deploying = Model::default();
    let deployment = automexia_review::deployments::Deployment {
        kind: Default::default(),
        repository: "acme/web".to_owned(),
        what: "Release: Ship the newest version".to_owned(),
        environment: "production".to_owned(),
        from: "main".to_owned(),
        by: "dana".to_owned(),
        since: 1_798_000_000,
        handle: automexia_review::deployments::Handle::GitHub {
            run: 1,
            environment: 2,
        },
        account: 0,
        label: String::new(),
    };
    deploying.show_deployments(automexia_review::deployments::Waiting {
        deployments: vec![deployment; 100],
        looked: 10,
        problems: Vec::new(),
    });
    criterion.bench_function("draw_100_waiting_deployments", |bencher| {
        bencher.iter(|| render(black_box(&mut deploying), 120, 40, 1_798_100_000));
    });

    let mut searched = Model::default();
    searched.beside.hits = vec![
        automexia_review::search::Hit {
            place: automexia_review::search::Place::Commit,
            key: "c0ffee0".to_owned(),
            title: "Refresh the token before it ends".to_owned(),
            about: "c0ffee0 · dana · 2026-12-23".to_owned(),
        };
        30
    ];
    searched.query = Some("token".to_owned());
    criterion.bench_function("draw_30_search_hits", |bencher| {
        bencher.iter(|| render(black_box(&mut searched), 120, 40, 0));
    });

    let mut model = Model::default();
    model.show_pull(long.clone());
    for (name, mode) in [("draw_brief", Mode::Brief), ("draw_change", Mode::Reading)] {
        model.mode = mode;
        criterion.bench_function(name, |bencher| {
            bencher.iter(|| render(black_box(&mut model), 120, 40, 0));
        });
    }
}

criterion_group!(
    benches,
    suggestion,
    review,
    read_merge_request,
    read_azure_pull_request
);
criterion_main!(benches);
