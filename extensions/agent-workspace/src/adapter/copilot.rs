use serde_json::{json, Value};

use super::{
    wire, AdapterError, AgentAdapter, HookLayout, HookRegistration, SettingsLocation,
};
use crate::agent::AgentKind;
use crate::event::{EventKind, HookEvent, Outcome, ToolCall};

/// GitHub Copilot CLI hooks: a file of its own under `~/.copilot/hooks`.
///
/// The events are registered under their `PascalCase` names, which makes
/// Copilot send the same fields and tool names as Claude Code. The answers are
/// its own. It asks `PermissionRequest` before its own allow rules, so a call
/// the person already allowed there can still reach a card.
#[derive(Clone, Copy, Debug, Default)]
pub struct CopilotAdapter;

/// Copilot cancels a hook after thirty seconds unless told otherwise, and a
/// card can wait for most of ten minutes.
const APPROVAL_SECONDS: u32 = 600;

const REGISTRATIONS: [HookRegistration; 7] = [
    HookRegistration::new("SessionStart"),
    HookRegistration::new("UserPromptSubmit"),
    HookRegistration::new("PreToolUse"),
    HookRegistration::new("PermissionRequest").within(APPROVAL_SECONDS),
    HookRegistration::new("Notification")
        .matching("permission_prompt|elicitation_dialog"),
    HookRegistration::new("Stop"),
    HookRegistration::new("SessionEnd"),
];

impl AgentAdapter for CopilotAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::Copilot
    }

    fn parse(&self, payload: &[u8]) -> Result<HookEvent, AdapterError> {
        wire::parse(AgentKind::Copilot, payload, copilot_tool)
    }

    fn encode(&self, event: &HookEvent, outcome: &Outcome) -> Vec<u8> {
        let output = match (event.kind, outcome) {
            (EventKind::PermissionRequest, Outcome::Allow) => {
                Some(json!({ "behavior": "allow" }))
            }
            (EventKind::PermissionRequest, Outcome::Deny { reason }) => Some(json!({
                "behavior": "deny",
                "message": wire::reason_text(reason)
            })),
            // As for the others, this event is only used to block.
            (EventKind::PreTool, Outcome::Deny { reason }) => Some(json!({
                "permissionDecision": "deny",
                "permissionDecisionReason": wire::reason_text(reason)
            })),
            _ => None,
        };
        output.map_or_else(Vec::new, |value| value.to_string().into_bytes())
    }

    fn registrations(&self) -> &'static [HookRegistration] {
        &REGISTRATIONS
    }

    fn settings_location(&self) -> SettingsLocation {
        SettingsLocation {
            directory_env: "COPILOT_HOME",
            home_directory: ".copilot",
            file: "hooks/automexia.json",
        }
    }

    fn layout(&self) -> HookLayout {
        HookLayout::Flat { version: 1 }
    }

    fn activation_note(&self) -> &'static str {
        "Restart running Copilot CLI sessions to load the hooks."
    }
}

/// An edit can arrive as a patch in one string instead of named fields.
fn copilot_tool(name: &str, input: &Value) -> ToolCall {
    let mut call = wire::standard_tool(name, input);
    if let Some(patch) = input.as_str().filter(|_| name == "Edit") {
        call.paths = wire::patch_paths(patch);
    }
    call
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(json: &str) -> HookEvent {
        CopilotAdapter.parse(json.as_bytes()).unwrap()
    }

    #[test]
    fn reads_commands_files_and_patches() {
        let shell = parse(
            r#"{"hook_event_name":"PermissionRequest","session_id":"g1","cwd":"/w","tool_name":"Bash","tool_input":{"command":"make"}}"#,
        );
        assert_eq!(shell.kind, EventKind::PermissionRequest);
        assert_eq!(shell.tool.unwrap().command.as_deref(), Some("make"));
        let create = parse(
            r#"{"hook_event_name":"PreToolUse","tool_name":"Write","tool_input":{"path":"/w/a.rs","file_text":"x"}}"#,
        );
        assert_eq!(create.tool.unwrap().paths, vec!["/w/a.rs"]);
        let patch = parse(
            r#"{"hook_event_name":"PreToolUse","tool_name":"Edit","tool_input":"*** Begin Patch\n*** Update File: src/a.rs\n*** End Patch"}"#,
        );
        assert_eq!(patch.tool.unwrap().paths, vec!["src/a.rs"]);
    }

    #[test]
    fn answers_in_copilot_s_own_shape() {
        let request = parse(
            r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"ls"}}"#,
        );
        let answer = |event: &HookEvent, outcome: &Outcome| -> Value {
            serde_json::from_slice(&CopilotAdapter.encode(event, outcome)).unwrap()
        };
        let deny = Outcome::Deny {
            reason: "no\nway".into(),
        };
        assert_eq!(
            answer(&request, &Outcome::Allow),
            json!({ "behavior": "allow" })
        );
        assert_eq!(
            answer(&request, &deny),
            json!({ "behavior": "deny", "message": "noway" })
        );
        assert!(CopilotAdapter.encode(&request, &Outcome::Defer).is_empty());
        let before = parse(
            r#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"ls"}}"#,
        );
        assert_eq!(
            answer(&before, &deny),
            json!({ "permissionDecision": "deny", "permissionDecisionReason": "noway" })
        );
        assert!(CopilotAdapter.encode(&before, &Outcome::Allow).is_empty());
    }

    #[test]
    fn a_waiting_prompt_is_read() {
        let event = parse(
            r#"{"hook_event_name":"Notification","notification_type":"elicitation_dialog","message":"?"}"#,
        );
        assert_eq!(event.kind, EventKind::NeedsInput);
        let idle = parse(
            r#"{"hook_event_name":"Notification","notification_type":"shell_completed"}"#,
        );
        assert_eq!(idle.kind, EventKind::Other);
    }
}
