//! Lines of a Claude Code session file.

use serde_json::Value;

use super::{progress_of, time_of, Asked, Builder, Change, Progress, Tokens, Want};

pub(super) fn line(builder: &mut Builder, value: &Value) {
    let kind = value["type"].as_str().unwrap_or_default();
    if let Some(folder) = value["cwd"].as_str() {
        if builder.session.folder.is_empty() {
            builder.session.folder = folder.to_owned();
        }
    }
    if let Some(branch) = value["gitBranch"].as_str() {
        if !branch.is_empty() && branch != "HEAD" {
            builder.session.branch = branch.to_owned();
        }
    }
    match kind {
        "assistant" => assistant(builder, value),
        "user" if builder.want == Want::All => user(builder, value),
        // A name the person gave the session says more than its first prompt.
        "custom-title" => {
            if let Some(title) = value["customTitle"].as_str() {
                builder.session.task = super::kept(title);
                builder.named = true;
            }
        }
        _ => {}
    }
}

fn assistant(builder: &mut Builder, value: &Value) {
    let message = &value["message"];
    let usage = &message["usage"];
    let key = message["id"].as_str().or_else(|| value["uuid"].as_str());
    if let (Some(key), true) = (key, usage.is_object()) {
        let number = |name: &str| usage[name].as_u64().unwrap_or(0);
        let tokens = Tokens {
            fresh: number("input_tokens")
                .saturating_add(number("cache_creation_input_tokens")),
            cached: number("cache_read_input_tokens"),
            output: number("output_tokens"),
        };
        // One message can span several lines; the last one counts it whole.
        if tokens.total() > 0 {
            let at = time_of(&value["timestamp"]).unwrap_or(0);
            builder.session.spent.insert(key.to_owned(), (at, tokens));
        }
    }
    if builder.want != Want::All {
        return;
    }
    let helper = value["isSidechain"].as_bool() == Some(true);
    for block in message["content"].as_array().into_iter().flatten() {
        match block["type"].as_str() {
            Some("text") if !helper => {
                builder.said(block["text"].as_str().unwrap_or_default());
            }
            Some("tool_use") => tool(builder, block, helper),
            _ => {}
        }
    }
}

fn tool(builder: &mut Builder, block: &Value, helper: bool) {
    let call = block["id"].as_str().unwrap_or_default();
    let input = &block["input"];
    let file = |field: &str| input[field].as_str().map(str::to_owned);
    match block["name"].as_str().unwrap_or_default() {
        "Bash" | "PowerShell" => {
            if let Some(command) = input["command"].as_str() {
                builder.run(call, command, None);
            }
        }
        "Edit" | "MultiEdit" | "Write" | "NotebookEdit" => {
            if let Some(path) = file("file_path").or_else(|| file("notebook_path")) {
                let change = vec![(path, Change::Modified)];
                builder.asked.insert(call.to_owned(), Asked::Files(change));
            }
        }
        "TodoWrite" if !helper => {
            builder.session.plan.clear();
            for todo in input["todos"].as_array().into_iter().flatten() {
                builder.step(
                    todo["content"].as_str().unwrap_or_default(),
                    progress_of(todo["status"].as_str().unwrap_or_default()),
                );
            }
        }
        "TaskCreate" if !helper => {
            if let Some(subject) = input["subject"].as_str() {
                let step = Asked::Step(super::kept(subject));
                builder.asked.insert(call.to_owned(), step);
            }
        }
        "TaskUpdate" if !helper => {
            let id = input["taskId"].as_str().unwrap_or_default();
            if let Some(&at) = builder.step_ids.get(id) {
                let status = input["status"].as_str().unwrap_or_default();
                match builder.session.plan.get_mut(at) {
                    // Blanked, not removed, so the other places stay right.
                    Some(step) if status == "deleted" => step.text.clear(),
                    Some(step) if !status.is_empty() => {
                        step.progress = progress_of(status);
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn user(builder: &mut Builder, value: &Value) {
    let content = &value["message"]["content"];
    let typed = value["isMeta"].as_bool() != Some(true)
        && value["isSidechain"].as_bool() != Some(true)
        && value["isCompactSummary"].as_bool() != Some(true);
    if let Some(text) = content.as_str() {
        if typed {
            prompt(builder, text);
        }
        return;
    }
    for block in content.as_array().into_iter().flatten() {
        match block["type"].as_str() {
            Some("text") if typed => {
                prompt(builder, block["text"].as_str().unwrap_or_default());
            }
            Some("tool_result") => {
                let call = block["tool_use_id"].as_str().unwrap_or_default();
                let ok = block["is_error"].as_bool() != Some(true);
                let outcome = &value["toolUseResult"];
                match builder.asked.get_mut(call) {
                    Some(Asked::Files(files)) if outcome["type"] == "create" => {
                        for (_, change) in files {
                            *change = Change::Added;
                        }
                    }
                    Some(Asked::Step(subject)) if ok => {
                        let subject = std::mem::take(subject);
                        if let Some(id) = outcome["task"]["id"].as_str() {
                            let at = builder.session.plan.len();
                            builder.step_ids.insert(id.to_owned(), at);
                        }
                        builder.step(&subject, Progress::Waiting);
                    }
                    _ => {}
                }
                builder.result(call, Some(ok));
            }
            _ => {}
        }
    }
}

/// What the person typed, without what the program wraps around commands.
fn prompt(builder: &mut Builder, text: &str) {
    let text = text.trim();
    let between = |open: &str, close: &str| {
        let after = text.split_once(open)?.1;
        Some(after.split_once(close)?.0.trim())
    };
    if text.starts_with("<command-") {
        if let Some(name) = between("<command-name>", "</command-name>") {
            let rest = between("<command-args>", "</command-args>").unwrap_or_default();
            builder.task(&format!("{name} {rest}"));
        }
        return;
    }
    let wrapper = [
        "<local-command",
        "<system-reminder",
        "<bash-",
        "<task-notification",
        "[Request interrupted",
        "Caveat:",
    ];
    if !wrapper.iter().any(|start| text.starts_with(start)) {
        builder.task(text);
    }
}
