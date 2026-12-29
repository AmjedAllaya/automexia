//! Session files in the shapes the two programs write, with invented content.

use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use super::*;

const AT: &str = "2026-12-23T12:00:00.000Z";

fn write(root: &Path, path: &str, lines: &[Value]) -> Found {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(&path, text).unwrap();
    Found {
        path,
        modified_ms: 1,
        helper: false,
    }
}

fn session(agent: AgentKind, lines: &[Value]) -> Session {
    let root = tempfile::tempdir().unwrap();
    let found = write(root.path(), "rollout-test-abcd1234.jsonl", lines);
    read(agent, &found, Want::All).unwrap()
}

fn claude_user(content: Value) -> Value {
    json!({"type": "user", "cwd": "/work/app", "gitBranch": "topic", "timestamp": AT,
           "message": {"role": "user", "content": content}})
}

fn claude_said(id: &str, block: Value) -> Value {
    json!({"type": "assistant", "cwd": "/work/app", "timestamp": AT,
           "message": {"id": id, "role": "assistant", "content": [block],
                       "usage": {"input_tokens": 100, "cache_creation_input_tokens": 10,
                                 "cache_read_input_tokens": 1000, "output_tokens": 7}}})
}

fn claude_call(id: &str, call: &str, name: &str, input: Value) -> Value {
    claude_said(
        id,
        json!({"type": "tool_use", "id": call, "name": name, "input": input}),
    )
}

fn claude_result(call: &str, error: bool, detail: Value) -> Value {
    json!({"type": "user", "toolUseResult": detail, "message": {"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": call, "content": "", "is_error": error}]}})
}

fn run_of(text: &str, ok: Option<bool>) -> Run {
    Run {
        text: text.to_owned(),
        ok,
    }
}

#[test]
fn a_claude_code_session_tells_what_was_asked_and_done() {
    let found = session(
        AgentKind::ClaudeCode,
        &[
            json!({"type": "user", "isMeta": true, "cwd": "/work/app",
                   "message": {"role": "user", "content": "not typed"}}),
            claude_user(json!("<local-command-stdout>noise</local-command-stdout>")),
            claude_user(json!("Fix the sign-in page.")),
            claude_call("m1", "t1", "Bash", json!({"command": "cargo test"})),
            claude_result("t1", true, json!("Error: Exit code 101")),
            claude_call(
                "m2",
                "t2",
                "Edit",
                json!({"file_path": "/work/app/src/a.rs"}),
            ),
            claude_result("t2", false, json!({})),
            claude_call(
                "m3",
                "t3",
                "Write",
                json!({"file_path": "/work/app/new.rs"}),
            ),
            claude_result("t3", false, json!({"type": "create"})),
            // Refused, so the file did not change.
            claude_call("m4", "t4", "Edit", json!({"file_path": "/work/app/no.rs"})),
            claude_result("t4", true, json!("refused")),
            claude_call(
                "m5",
                "t5",
                "TaskCreate",
                json!({"subject": "Write the test"}),
            ),
            claude_result("t5", false, json!({"task": {"id": "1"}})),
            claude_call("m6", "t6", "TaskCreate", json!({"subject": "Drop this"})),
            claude_result("t6", false, json!({"task": {"id": "2"}})),
            claude_call(
                "m7",
                "t7",
                "TaskUpdate",
                json!({"taskId": "1", "status": "completed"}),
            ),
            claude_call(
                "m8",
                "t8",
                "TaskUpdate",
                json!({"taskId": "2", "status": "deleted"}),
            ),
            claude_said("m9", json!({"type": "text", "text": "Done."})),
            // The same message on a second line counts once.
            claude_said("m9", json!({"type": "text", "text": "Done."})),
        ],
    );
    assert_eq!(found.task, "Fix the sign-in page.");
    assert_eq!(
        (found.folder.as_str(), found.branch.as_str()),
        ("/work/app", "topic")
    );
    assert_eq!(found.last_said, "Done.");
    assert_eq!(found.runs, [run_of("cargo test", Some(false))]);
    let files: Vec<_> = found.files.into_iter().collect();
    assert_eq!(
        files,
        [
            ("/work/app/new.rs".to_owned(), Change::Added),
            ("/work/app/src/a.rs".to_owned(), Change::Modified),
        ]
    );
    assert_eq!(
        found.plan,
        [Step {
            text: "Write the test".to_owned(),
            progress: Progress::Done
        }]
    );
    let messages = 9;
    assert_eq!(found.spent.len(), messages, "one entry for each message id");
}

#[test]
fn a_command_or_a_given_name_can_be_the_task() {
    let command = claude_user(json!(
        "<command-name>/review</command-name><command-args>the parser</command-args>"
    ));
    let found = session(AgentKind::ClaudeCode, std::slice::from_ref(&command));
    assert_eq!(found.task, "/review the parser");

    let named = json!({"type": "custom-title", "customTitle": "Parser cleanup"});
    let found = session(AgentKind::ClaudeCode, &[command, named]);
    assert_eq!(found.task, "Parser cleanup");

    let todos = claude_call(
        "m1",
        "t1",
        "TodoWrite",
        json!({"todos": [{"content": "Read it", "status": "in_progress"},
                         {"content": "Change it", "status": "pending"}]}),
    );
    let found = session(AgentKind::ClaudeCode, &[todos]);
    let progress: Vec<Progress> = found.plan.iter().map(|step| step.progress).collect();
    assert_eq!(progress, [Progress::Working, Progress::Waiting]);
}

fn codex_line(kind: &str, payload: Value) -> Value {
    json!({"timestamp": AT, "type": kind, "payload": payload})
}

fn codex_meta(extra: Value) -> Value {
    let mut payload =
        json!({"id": "01a2-77", "cwd": "/work/app", "git": {"branch": "topic"}});
    for (key, value) in extra.as_object().unwrap() {
        payload[key] = value.clone();
    }
    codex_line("session_meta", payload)
}

fn codex_count(input: u64, cached: u64, output: u64, used: f64) -> Value {
    codex_line(
        "event_msg",
        json!({"type": "token_count",
               "info": {"total_token_usage": {"input_tokens": input,
                        "cached_input_tokens": cached, "output_tokens": output}},
               "rate_limits": {"primary": {"used_percent": used, "window_minutes": 300,
                               "resets_in_seconds": 60}, "secondary": null}}),
    )
}

#[test]
fn a_current_codex_session_is_read_from_its_finished_items() {
    let item = |item: Value| {
        codex_line("event_msg", json!({"type": "item_completed", "item": item}))
    };
    let call = |id: &str, name: &str, arguments: Value| {
        codex_line(
            "response_item",
            json!({"type": "function_call", "call_id": id, "name": name,
                   "arguments": arguments.to_string()}),
        )
    };
    let found = session(
        AgentKind::Codex,
        &[
            codex_meta(json!({})),
            item(json!({"type": "UserMessage", "content": [{"type": "text",
                "text": "# Context from my IDE setup:\nfile.rs\n## My request for Codex:\nAdd a note."}]})),
            call("c1", "exec_command", json!({"cmd": "make"})),
            item(json!({"type": "CommandExecution", "id": "c1",
                        "command": ["/bin/bash", "-lc", "make"], "exit_code": 2})),
            call(
                "c2",
                "exec_command",
                json!({"cmd": "apply_patch <<'P'\n*** Add File: note.txt\nP"}),
            ),
            item(
                json!({"type": "FileChange", "id": "c2", "status": "completed", "changes": {
                "/work/app/note.txt": {"type": "add"},
                "/work/app/old.txt": {"type": "update", "move_path": "/work/app/moved.txt"}}}),
            ),
            call(
                "c3",
                "update_plan",
                json!({"plan": [{"step": "Write it", "status": "completed"}]}),
            ),
            item(
                json!({"type": "AgentMessage", "content": [{"type": "Text", "text": "Added."}]}),
            ),
            codex_count(1200, 200, 80, 10.0),
            codex_count(2400, 400, 160, 42.0),
            // A repeated count adds nothing.
            codex_count(2400, 400, 160, 42.0),
        ],
    );
    assert_eq!(found.id, "01a2-77");
    assert_eq!(found.task, "Add a note.");
    assert_eq!(found.last_said, "Added.");
    assert_eq!(found.runs, [run_of("make", Some(false))]);
    let files: Vec<&str> = found.files.keys().map(String::as_str).collect();
    assert_eq!(
        files,
        [
            "/work/app/moved.txt",
            "/work/app/note.txt",
            "/work/app/old.txt"
        ]
    );
    assert_eq!(found.files["/work/app/old.txt"], Change::Deleted);
    assert_eq!(found.plan.len(), 1);
    assert_eq!(
        found.tokens(),
        Tokens {
            fresh: 2000,
            cached: 400,
            output: 160
        }
    );
    let limits = found.limits.unwrap();
    assert_eq!(limits.windows.len(), 1);
    assert_eq!(limits.windows[0].used_percent, 42.0);
    assert_eq!(limits.windows[0].resets_ms, Some(limits.seen_ms + 60_000));
}

#[test]
fn an_older_codex_session_is_read_from_its_calls_and_results() {
    let response = |payload: Value| codex_line("response_item", payload);
    let event = |payload: Value| codex_line("event_msg", payload);
    let shell = |id: &str, script: &str| {
        let arguments = json!({"command": ["bash", "-lc", script]}).to_string();
        response(
            json!({"type": "function_call", "call_id": id, "name": "shell",
                        "arguments": arguments}),
        )
    };
    let output = |id: &str, text: &str| {
        response(json!({"type": "function_call_output", "call_id": id, "output": text}))
    };
    let patch = |id: &str, path: &str| {
        response(
            json!({"type": "custom_tool_call", "call_id": id, "name": "apply_patch",
                        "input": format!("*** Begin Patch\n*** Delete File: {path}\n")}),
        )
    };
    let found = session(
        AgentKind::Codex,
        &[
            codex_meta(json!({"thread_source": "subagent"})),
            // A fork copies its parent's description after its own.
            codex_line("session_meta", json!({"id": "parent", "cwd": "/elsewhere"})),
            event(json!({"type": "user_message", "message": "Tidy up."})),
            shell("c1", "ls"),
            output("c1", r#"{"output":"","metadata":{"exit_code":0}}"#),
            shell("c2", "false"),
            output("c2", "Exit code: 1\nWall time: 0 seconds"),
            shell("c3", "sleep 100"),
            patch("p1", "kept.txt"),
            output("p1", "Exit code: 1\n"),
            patch("p2", "gone.txt"),
            output("p2", "Exit code: 0\n"),
            patch("p3", "never-answered.txt"),
            event(
                json!({"type": "patch_apply_end", "call_id": "p4", "success": true,
                         "changes": {"made.txt": {"type": "add"}}}),
            ),
            event(json!({"type": "agent_message", "message": "Tidied."})),
            codex_count(500, 0, 10, 1.0),
            // A total that shrank started again.
            codex_count(100, 0, 5, 1.0),
        ],
    );
    assert!(found.helper);
    assert_eq!(
        (found.id.as_str(), found.folder.as_str()),
        ("01a2-77", "/work/app")
    );
    assert_eq!(
        found.runs,
        [
            run_of("ls", Some(true)),
            run_of("false", Some(false)),
            run_of("sleep 100", None),
        ]
    );
    let files: Vec<&str> = found.files.keys().map(String::as_str).collect();
    assert_eq!(files, ["gone.txt", "made.txt"]);
    assert_eq!(found.last_said, "Tidied.");
    assert_eq!(found.tokens().fresh, 600);
}

#[test]
fn what_is_kept_is_bounded_and_damage_is_passed_over() {
    let root = tempfile::tempdir().unwrap();
    let mut text = String::new();
    text.push_str("not json\n");
    let long = "x".repeat(MAX_LINE_BYTES);
    text.push_str(&format!("{}\n", claude_user(json!(long))));
    for number in 0..MAX_RUNS + 5 {
        let id = format!("t{number}");
        let call = claude_call(
            &id,
            &id,
            "Bash",
            json!({"command": format!("echo {number}")}),
        );
        text.push_str(&format!("{call}\n"));
    }
    // The result of a command that has left the list is ignored.
    text.push_str(&format!("{}\n", claude_result("t0", true, json!(""))));
    text.push_str(&format!("{}\n", claude_result("t204", false, json!(""))));
    let task = "é".repeat(MAX_TEXT_BYTES);
    text.push_str(&claude_user(json!(task)).to_string());
    let path = root.path().join("s.jsonl");
    fs::write(&path, text).unwrap();
    let found = Found {
        path,
        modified_ms: 1,
        helper: false,
    };
    let session = read(AgentKind::ClaudeCode, &found, Want::All).unwrap();
    assert_eq!(session.runs.len(), MAX_RUNS);
    assert_eq!(session.earlier_runs, 5);
    assert_eq!(session.runs[0], run_of("echo 5", None));
    assert_eq!(session.runs[MAX_RUNS - 1], run_of("echo 204", Some(true)));
    assert_eq!(session.task.len(), MAX_TEXT_BYTES);
}

#[test]
fn sessions_are_found_where_each_program_puts_them() {
    let root = tempfile::tempdir().unwrap();
    let line = [json!({"type": "session_meta", "payload": {"cwd": "/work/app"}})];
    write(root.path(), "sessions/2026/12/23/rollout-a.jsonl", &line);
    write(root.path(), "archived_sessions/rollout-b.jsonl", &line);
    write(root.path(), "sessions/2026/12/23/notes.jsonl", &line);
    write(root.path(), "projects/-work-app/one.jsonl", &line);
    write(
        root.path(),
        "projects/-work-app/one/subagents/agent-x.jsonl",
        &line,
    );
    write(root.path(), "projects/-work-app/sessions-index.json", &line);
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.path(), root.path().join("projects/loop")).unwrap();

    let names = |agent| {
        let mut names: Vec<(String, bool)> = find(agent, root.path())
            .into_iter()
            .map(|found| {
                let name = found
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                (name, found.helper)
            })
            .collect();
        names.sort();
        names
    };
    let pair = |name: &str, helper| (name.to_owned(), helper);
    assert_eq!(
        names(AgentKind::Codex),
        [
            pair("rollout-a.jsonl", false),
            pair("rollout-b.jsonl", false)
        ]
    );
    assert_eq!(
        names(AgentKind::ClaudeCode),
        [pair("agent-x.jsonl", true), pair("one.jsonl", false)]
    );
    assert!(find(AgentKind::Codex, &root.path().join("missing")).is_empty());

    let found = &find(AgentKind::Codex, root.path())[0];
    assert_eq!(
        folder_of(AgentKind::Codex, found).as_deref(),
        Some("/work/app")
    );
}

#[test]
fn the_pages_show_no_control_characters_and_offer_only_plain_ids() {
    let mut found = session(
        AgentKind::Codex,
        &[
            codex_meta(
                json!({"id": "01a2-77; rm -rf x\u{1b}[2J", "cwd": "/work/\u{202e}app"}),
            ),
            codex_line(
                "event_msg",
                json!({"type": "user_message", "message": "Do\u{1b}]0;title\u{7} it"}),
            ),
        ],
    );
    found.runs = vec![run_of("echo \u{1b}[31mred", None)];
    found
        .files
        .insert("/work/\u{202e}app/a\rb".to_owned(), Change::Added);
    let page = report::page(&found, 1_000, 80);
    let list = report::list(std::slice::from_ref(&found), 1_000, 80);
    for text in [&page, &list] {
        let hidden = text
            .chars()
            .any(|c| (c.is_control() && c != '\n') || c == '\u{202e}');
        assert!(!hidden, "{text:?}");
    }
    assert!(!page.contains("resume"), "{page}");
}

#[test]
fn usage_counts_each_message_once_and_by_its_time() {
    const HOUR: u64 = 60 * 60 * 1000;
    let said = |id: &str| claude_said(id, json!({"type": "text", "text": "ok"}));
    let mut old = said("old");
    old["timestamp"] = json!("2026-12-20T12:00:00.000Z");
    let first = session(AgentKind::ClaudeCode, &[said("m1"), old]);
    // A resumed session copies earlier messages into its own file.
    let second = session(AgentKind::ClaudeCode, &[said("m1"), said("m2")]);
    let codex = session(
        AgentKind::Codex,
        &[codex_meta(json!({})), codex_count(1200, 200, 80, 42.0)],
    );
    let mut spending = Spending::default();
    for found in [&first, &second, &codex] {
        spending.add(found);
    }
    let now = crate::export::parse_time(AT).unwrap() + HOUR;
    let day = spending.since(AgentKind::ClaudeCode, now - 24 * HOUR);
    assert_eq!(day.total(), 2 * 1117);
    let week = spending.since(AgentKind::ClaudeCode, now - 7 * 24 * HOUR);
    assert_eq!(week.total(), 3 * 1117);

    let agents = [(AgentKind::ClaudeCode, 2), (AgentKind::Codex, 1)];
    let text = report::usage(&spending, &agents, now - HOUR);
    assert!(text.contains("type /usage in it"), "{text}");
    assert!(
        text.contains("5-hour window     42% used, starts again in 1 min"),
        "{text}"
    );
    let later = report::usage(&spending, &agents, now);
    assert!(later.contains("recorded 1 h ago"), "{later}");
    assert!(later.contains("has started again since"), "{later}");
}

#[test]
fn spending_is_read_without_the_rest() {
    let root = tempfile::tempdir().unwrap();
    let found = write(
        root.path(),
        "rollout-s.jsonl",
        &[
            codex_meta(json!({})),
            codex_line(
                "event_msg",
                json!({"type": "user_message", "message": "hello"}),
            ),
            codex_count(10, 0, 1, 1.0),
        ],
    );
    let session = read(AgentKind::Codex, &found, Want::Spending).unwrap();
    assert_eq!(session.task, "");
    assert_eq!(session.id, "01a2-77");
    assert_eq!(session.tokens().total(), 11);
}

#[test]
fn counts_are_short_at_every_size() {
    let counts = [
        0,
        999,
        1_000,
        2_640,
        40_000,
        999_999,
        1_250_000,
        3_000_000_000,
    ];
    let shown: Vec<String> = counts.into_iter().map(report::count).collect();
    assert_eq!(
        shown,
        ["0", "999", "1.0k", "2.6k", "40k", "999k", "1.2M", "3.0B"]
    );
}
