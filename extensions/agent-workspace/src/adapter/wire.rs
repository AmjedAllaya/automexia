//! Parsing and encoding shared by agents whose hooks use the same JSON shape.

use serde_json::{json, Value};

use super::AdapterError;
use crate::agent::AgentKind;
use crate::event::{EventKind, HookEvent, Outcome, ToolCall, PLAN_TOOL};
use crate::{MAX_COMMAND_BYTES, MAX_FIELD_BYTES, MAX_MESSAGE_BYTES, MAX_PLAN_BYTES};

const MAX_PATHS: usize = 32;

/// Notification types that mean the agent waits for the user. Claude Code
/// sends many others (sign-in results, quota messages, plugin notices); those
/// are not a reason to ask for attention.
pub(super) const NEEDS_INPUT_NOTIFICATIONS: [&str; 5] = [
    "permission_prompt",
    "idle_prompt",
    "elicitation_dialog",
    "elicitation_url_dialog",
    "agent_needs_input",
];
const MAX_REASON_CHARS: usize = 500;

/// Parse a payload into the fields every agent shares.
pub(super) fn parse(
    agent: AgentKind,
    payload: &[u8],
    extract_tool: impl Fn(&str, &Value) -> ToolCall,
) -> Result<HookEvent, AdapterError> {
    if payload.len() > MAX_MESSAGE_BYTES {
        return Err(AdapterError::TooLarge);
    }
    let value: Value =
        serde_json::from_slice(payload).map_err(|_| AdapterError::NotJson)?;
    let object = value.as_object().ok_or(AdapterError::NotJson)?;
    let name = object
        .get("hook_event_name")
        .and_then(Value::as_str)
        .ok_or(AdapterError::MissingEventName)?;
    let kind = match name {
        "SessionStart" => EventKind::SessionStart,
        "UserPromptSubmit" => EventKind::UserPrompt,
        "PreToolUse" => EventKind::PreTool,
        "PermissionRequest" => EventKind::PermissionRequest,
        "PostToolUse" => EventKind::PostTool,
        "PostToolUseFailure" => EventKind::ToolFailed,
        "Stop" => EventKind::Stop,
        "StopFailure" => EventKind::StopFailure,
        "Interrupt" => EventKind::Interrupt,
        "SessionEnd" => EventKind::SessionEnd,
        "Notification" => match object.get("notification_type").and_then(Value::as_str) {
            Some(notification) if NEEDS_INPUT_NOTIFICATIONS.contains(&notification) => {
                EventKind::NeedsInput
            }
            _ => EventKind::Other,
        },
        _ => EventKind::Other,
    };
    let tool = matches!(
        kind,
        EventKind::PreTool
            | EventKind::PermissionRequest
            | EventKind::PostTool
            | EventKind::ToolFailed
    )
    .then(|| {
        let tool_name = object.get("tool_name").and_then(Value::as_str)?;
        let input = object.get("tool_input").unwrap_or(&Value::Null);
        let mut call = extract_tool(tool_name, input);
        // An adapter may have given the tool the name the rules use.
        call.name = bounded(&call.name, 128);
        Some(call)
    })
    .flatten();
    Ok(HookEvent {
        agent,
        kind,
        session_id: text(object.get("session_id"), 256),
        cwd: text(object.get("cwd"), MAX_FIELD_BYTES),
        tool,
    })
}

/// The files a patch in the `*** Begin Patch` format names.
pub(super) fn patch_paths(patch: &str) -> Vec<String> {
    let mut paths = Vec::new();
    for line in patch.lines() {
        let target = [
            "*** Add File: ",
            "*** Update File: ",
            "*** Delete File: ",
            "*** Move to: ",
        ]
        .iter()
        .find_map(|prefix| line.strip_prefix(prefix));
        if let Some(path) = target.map(str::trim).filter(|path| !path.is_empty()) {
            if paths.len() < MAX_PATHS {
                paths.push(bounded(path, MAX_FIELD_BYTES));
            }
        }
    }
    paths
}

/// Tool fields in the Claude Code shape: `command` for shells, and the usual
/// path keys for file tools.
pub(super) fn standard_tool(name: &str, input: &Value) -> ToolCall {
    let command = input
        .get("command")
        .and_then(Value::as_str)
        .map(|command| truncate_over(command, MAX_COMMAND_BYTES));
    let mut paths = Vec::new();
    for key in ["file_path", "path", "notebook_path"] {
        if let Some(path) = text(input.get(key), MAX_FIELD_BYTES) {
            if paths.len() < MAX_PATHS {
                paths.push(path);
            }
        }
    }
    let planning = name == PLAN_TOOL;
    ToolCall {
        name: name.to_owned(),
        command,
        paths,
        plan: planning
            .then(|| text(input.get("plan"), MAX_PLAN_BYTES))
            .flatten(),
        echo: (planning && input.is_object()).then(|| input.clone()),
    }
}

/// Encode an answer. Only the two gating events carry one.
pub(super) fn encode(event: &HookEvent, outcome: &Outcome) -> Vec<u8> {
    let output = match (event.kind, outcome) {
        (EventKind::PermissionRequest, Outcome::Allow) => {
            let mut decision = json!({ "behavior": "allow" });
            // A plan is only approved when its input comes back with the answer.
            if let Some(input) = event.tool.as_ref().and_then(|t| t.echo.as_ref()) {
                decision["updatedInput"] = input.clone();
            }
            Some(json!({
                "hookSpecificOutput": {
                    "hookEventName": "PermissionRequest",
                    "decision": decision
                }
            }))
        }
        (EventKind::PermissionRequest, Outcome::Deny { reason }) => Some(json!({
            "hookSpecificOutput": {
                "hookEventName": "PermissionRequest",
                "decision": { "behavior": "deny", "message": reason_text(reason) }
            }
        })),
        // PreToolUse is only used to block. Approving is left to the
        // permission request so that the agent keeps its own safeguards.
        (EventKind::PreTool, Outcome::Deny { reason }) => Some(json!({
            "hookSpecificOutput": {
                "hookEventName": "PreToolUse",
                "permissionDecision": "deny",
                "permissionDecisionReason": reason_text(reason)
            }
        })),
        _ => None,
    };
    output.map_or_else(Vec::new, |value| value.to_string().into_bytes())
}

pub(super) fn reason_text(reason: &str) -> String {
    let cleaned: String = reason
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_REASON_CHARS)
        .collect();
    if cleaned.is_empty() {
        "Blocked by Automexia.".to_owned()
    } else {
        cleaned
    }
}

fn text(value: Option<&Value>, limit: usize) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(|s| bounded(s, limit))
}

/// At most `limit` bytes, cut on a character boundary.
pub(super) fn bounded(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

/// Keep a command whole when it fits; otherwise keep just enough to be over
/// the limit, which makes the command reader refuse to auto-allow it.
fn truncate_over(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit + 1;
    while !text.is_char_boundary(end) {
        end += 1;
    }
    text[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_commands_stay_over_the_limit_when_cut() {
        let long = "é".repeat(MAX_COMMAND_BYTES);
        let kept = truncate_over(&long, MAX_COMMAND_BYTES);
        assert!(kept.len() > MAX_COMMAND_BYTES);
        assert!(kept.len() <= MAX_COMMAND_BYTES + 4);
        assert_eq!(truncate_over("short", MAX_COMMAND_BYTES), "short");
    }

    #[test]
    fn bounded_text_never_splits_a_character() {
        assert_eq!(bounded("aé", 2), "a");
        assert_eq!(bounded("abc", 8), "abc");
    }

    #[test]
    fn reasons_are_single_line_and_never_empty() {
        assert_eq!(reason_text("no\nway\u{1b}[31m"), "noway[31m");
        assert_eq!(reason_text("\n"), "Blocked by Automexia.");
    }

    #[test]
    fn a_plan_is_shown_and_approved_with_its_own_input() {
        let payload = br##"{"hook_event_name":"PermissionRequest","tool_name":"ExitPlanMode","tool_input":{"plan":"# Plan\n1. Do it","planFilePath":"/p.md"}}"##;
        let event = parse(AgentKind::ClaudeCode, payload, standard_tool).unwrap();
        let tool = event.tool.as_ref().unwrap();
        assert_eq!(tool.plan.as_deref(), Some("# Plan\n1. Do it"));
        // What is echoed stays in the hook process.
        let sent = serde_json::to_string(&event).unwrap();
        assert!(!sent.contains("planFilePath"), "{sent}");

        let answer: Value =
            serde_json::from_slice(&encode(&event, &Outcome::Allow)).unwrap();
        let decision = &answer["hookSpecificOutput"]["decision"];
        assert_eq!(decision["behavior"], "allow");
        assert_eq!(decision["updatedInput"]["plan"], "# Plan\n1. Do it");
        assert_eq!(decision["updatedInput"]["planFilePath"], "/p.md");
    }

    #[test]
    fn only_a_plan_is_given_its_input_back() {
        let payload = br#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"ls","plan":"x"}}"#;
        let event = parse(AgentKind::ClaudeCode, payload, standard_tool).unwrap();
        assert_eq!(event.tool.as_ref().unwrap().plan, None);
        let answer: Value =
            serde_json::from_slice(&encode(&event, &Outcome::Allow)).unwrap();
        assert_eq!(
            answer["hookSpecificOutput"]["decision"],
            serde_json::json!({ "behavior": "allow" })
        );
    }
}
