//! Lines of a Codex session file, in the shapes its versions have written.

use serde_json::Value;

use super::{progress_of, time_of, Asked, Builder, Change, Limit, Limits, Tokens, Want};

pub(super) fn line(builder: &mut Builder, value: &Value) {
    let payload = &value["payload"];
    let at = time_of(&value["timestamp"]).unwrap_or(0);
    match value["type"].as_str().unwrap_or_default() {
        // A fork repeats its parent's; the first one is this session.
        "session_meta" if !builder.met => meta(builder, payload),
        "response_item" if builder.want == Want::All => item(builder, payload),
        "event_msg" => event(builder, payload, at),
        _ => {}
    }
}

fn meta(builder: &mut Builder, payload: &Value) {
    builder.met = true;
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    if let Some(id) = payload["id"]
        .as_str()
        .or_else(|| payload["session_id"].as_str())
    {
        builder.session.id = id.to_owned();
    }
    builder.session.folder = text(&payload["cwd"]);
    builder.session.branch = text(&payload["git"]["branch"]);
    builder.session.helper |= payload["thread_source"] == "subagent"
        || payload["source"].get("subagent").is_some();
}

fn event(builder: &mut Builder, payload: &Value, at: u64) {
    let kind = payload["type"].as_str().unwrap_or_default();
    if kind == "token_count" {
        tokens(builder, &payload["info"]["total_token_usage"], at);
        limits(builder, &payload["rate_limits"], at);
        return;
    }
    if builder.want != Want::All {
        return;
    }
    let call = payload["call_id"].as_str().unwrap_or_default();
    match kind {
        "user_message" => prompt(builder, payload["message"].as_str()),
        "agent_message" => {
            builder.said(payload["message"].as_str().unwrap_or_default());
        }
        "item_completed" => completed(builder, &payload["item"]),
        "exec_command_end" => {
            let ok = payload["exit_code"].as_i64().map(|code| code == 0);
            command(builder, call, &shown(&payload["command"]), ok);
        }
        "patch_apply_end" => {
            builder.forget_run(call);
            builder.asked.remove(call);
            if payload["success"].as_bool() != Some(false) {
                changes(builder, &payload["changes"]);
            }
        }
        _ => {}
    }
}

/// The finished items newer versions write.
fn completed(builder: &mut Builder, item: &Value) {
    let call = item["id"].as_str().unwrap_or_default();
    match item["type"].as_str().unwrap_or_default() {
        "UserMessage" => prompt(builder, Some(&joined(&item["content"]))),
        "AgentMessage" => builder.said(&joined(&item["content"])),
        "CommandExecution" => {
            let ok = item["exit_code"]
                .as_i64()
                .map(|code| code == 0)
                .or_else(|| (item["status"] == "failed").then_some(false));
            command(builder, call, &shown(&item["command"]), ok);
        }
        "FileChange" => {
            builder.forget_run(call);
            builder.asked.remove(call);
            if item["status"] != "failed" && item["status"] != "declined" {
                changes(builder, &item["changes"]);
            }
        }
        _ => {}
    }
}

/// The calls and results the model exchanged, which every version writes.
fn item(builder: &mut Builder, payload: &Value) {
    let call = payload["call_id"].as_str().unwrap_or_default();
    match payload["type"].as_str().unwrap_or_default() {
        "function_call" => {
            let arguments = payload["arguments"].as_str().unwrap_or_default();
            let Ok(arguments) = serde_json::from_str::<Value>(arguments) else {
                return;
            };
            match payload["name"].as_str().unwrap_or_default() {
                "exec_command" | "shell" | "shell_command" | "container.exec" => {
                    let text = arguments["cmd"]
                        .as_str()
                        .map_or_else(|| shown(&arguments["command"]), str::to_owned);
                    command(builder, call, &text, None);
                }
                "update_plan" => {
                    builder.session.plan.clear();
                    for step in arguments["plan"].as_array().into_iter().flatten() {
                        builder.step(
                            step["step"].as_str().unwrap_or_default(),
                            progress_of(step["status"].as_str().unwrap_or_default()),
                        );
                    }
                }
                _ => {}
            }
        }
        "local_shell_call" => {
            command(builder, call, &shown(&payload["action"]["command"]), None);
        }
        "custom_tool_call" if payload["name"] == "apply_patch" => {
            let patch = payload["input"].as_str().unwrap_or_default();
            builder
                .asked
                .insert(call.to_owned(), Asked::Files(patched(patch)));
        }
        "function_call_output" | "custom_tool_call_output" => {
            builder.result(call, outcome(&payload["output"]));
        }
        "message" if payload["role"] == "assistant" => {
            builder.said(&joined(&payload["content"]));
        }
        _ => {}
    }
}

/// Record a command, or the files it changes when it applies a patch.
fn command(builder: &mut Builder, call: &str, text: &str, ok: Option<bool>) {
    if text.trim_start().starts_with("apply_patch") {
        // The finished item repeats the command; the files come from elsewhere.
        if ok.is_none() {
            builder
                .asked
                .insert(call.to_owned(), Asked::Files(patched(text)));
        }
    } else if !text.is_empty() {
        builder.run(call, text, ok);
    }
}

/// The paths a patch names.
fn patched(patch: &str) -> Vec<(String, Change)> {
    let mut files: Vec<(String, Change)> = Vec::new();
    for line in patch.lines() {
        let named = |start: &str| line.strip_prefix(start).map(str::trim);
        if let Some(path) = named("*** Add File: ") {
            files.push((path.to_owned(), Change::Added));
        } else if let Some(path) = named("*** Update File: ") {
            files.push((path.to_owned(), Change::Modified));
        } else if let Some(path) = named("*** Delete File: ") {
            files.push((path.to_owned(), Change::Deleted));
        } else if let Some(path) = named("*** Move to: ") {
            if let Some(last) = files.last_mut() {
                last.1 = Change::Deleted;
            }
            files.push((path.to_owned(), Change::Added));
        }
        if files.len() >= super::MAX_FILES {
            break;
        }
    }
    files
}

fn changes(builder: &mut Builder, changes: &Value) {
    for (path, change) in changes.as_object().into_iter().flatten() {
        if let Some(moved) = change["move_path"].as_str() {
            builder.file(path, Change::Deleted);
            builder.file(moved, Change::Added);
            continue;
        }
        let change = match change["type"].as_str() {
            Some("add") => Change::Added,
            Some("delete") => Change::Deleted,
            _ => Change::Modified,
        };
        builder.file(path, change);
    }
}

/// A command as a person would have typed it, without the shell around it.
fn shown(command: &Value) -> String {
    if let Some(text) = command.as_str() {
        return text.to_owned();
    }
    let words: Vec<&str> = command
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let script = words.get(1).is_some_and(|flag| {
        *flag == "-lc" || *flag == "-c" || flag.eq_ignore_ascii_case("-command")
    });
    let from = if script && words.len() > 2 { 2 } else { 0 };
    words[from..].join(" ")
}

/// Whether a result says the call worked, if it says.
fn outcome(output: &Value) -> Option<bool> {
    if let Some(success) = output["success"].as_bool() {
        return Some(success);
    }
    let text = output.as_str()?;
    if let Ok(wrapped) = serde_json::from_str::<Value>(text) {
        if let Some(code) = wrapped["metadata"]["exit_code"].as_i64() {
            return Some(code == 0);
        }
    }
    let code = ["Process exited with code ", "Exit code: "]
        .iter()
        .find_map(|start| {
            text.lines()
                .take(8)
                .find_map(|line| line.strip_prefix(start))
        })?;
    code.trim().parse::<i64>().ok().map(|code| code == 0)
}

fn joined(content: &Value) -> String {
    content
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|part| part["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The request, without the context an editor extension puts before it.
fn prompt(builder: &mut Builder, text: Option<&str>) {
    let Some(text) = text else {
        return;
    };
    let request = text
        .split_once("## My request for Codex:")
        .map_or(text, |(_, request)| request);
    builder.task(request);
}

/// The file keeps running totals; record what each count added.
fn tokens(builder: &mut Builder, total: &Value, at: u64) {
    if !total.is_object() {
        return;
    }
    let number = |name: &str| total[name].as_u64().unwrap_or(0);
    let cached = number("cached_input_tokens");
    let now = Tokens {
        fresh: number("input_tokens").saturating_sub(cached),
        cached,
        output: number("output_tokens"),
    };
    let before = builder.counted;
    builder.counted = now;
    // A total that shrank has started again from nothing.
    let base = if now.total() < before.total() {
        Tokens::default()
    } else {
        before
    };
    let added = Tokens {
        fresh: now.fresh.saturating_sub(base.fresh),
        cached: now.cached.saturating_sub(base.cached),
        output: now.output.saturating_sub(base.output),
    };
    if added.total() > 0 {
        let key = format!("{}/{}", builder.session.id, builder.session.spent.len());
        builder.session.spent.insert(key, (at, added));
    }
}

fn limits(builder: &mut Builder, limits: &Value, at: u64) {
    let windows: Vec<Limit> = ["primary", "secondary"]
        .iter()
        .filter_map(|name| {
            let window = &limits[*name];
            let resets_ms = window["resets_at"]
                .as_u64()
                .map(|seconds| seconds.saturating_mul(1000))
                .or_else(|| {
                    let seconds = window["resets_in_seconds"].as_u64()?;
                    Some(at.saturating_add(seconds.saturating_mul(1000)))
                });
            Some(Limit {
                used_percent: window["used_percent"].as_f64()?,
                window_minutes: window["window_minutes"].as_u64().unwrap_or(0),
                resets_ms,
            })
        })
        .collect();
    if !windows.is_empty() {
        builder.session.limits = Some(Limits {
            seen_ms: at,
            windows,
        });
    }
}
