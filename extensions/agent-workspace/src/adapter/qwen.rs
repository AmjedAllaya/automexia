use serde_json::Value;

use super::{wire, AdapterError, AgentAdapter, HookRegistration, SettingsLocation};
use crate::agent::AgentKind;
use crate::event::{HookEvent, Outcome, ToolCall, PLAN_TOOL};

/// Qwen Code hooks: `settings.json` in the Claude Code shape, with the same
/// answers. What differs is the tool names, which are mapped to Claude Code's
/// so that one rule file covers both.
#[derive(Clone, Copy, Debug, Default)]
pub struct QwenCodeAdapter;

/// Qwen Code cancels a command hook after a minute unless told otherwise, and
/// a card can wait for most of ten.
const APPROVAL_SECONDS: u32 = 600;

const REGISTRATIONS: [HookRegistration; 8] = [
    HookRegistration::new("SessionStart"),
    HookRegistration::new("UserPromptSubmit"),
    HookRegistration::new("PreToolUse"),
    HookRegistration::new("PermissionRequest").within(APPROVAL_SECONDS),
    HookRegistration::new("Notification").matching("permission_prompt|idle_prompt"),
    HookRegistration::new("Stop"),
    HookRegistration::new("StopFailure"),
    HookRegistration::new("SessionEnd"),
];

impl AgentAdapter for QwenCodeAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::QwenCode
    }

    fn parse(&self, payload: &[u8]) -> Result<HookEvent, AdapterError> {
        wire::parse(AgentKind::QwenCode, payload, qwen_tool)
    }

    fn encode(&self, event: &HookEvent, outcome: &Outcome) -> Vec<u8> {
        wire::encode(event, outcome)
    }

    fn registrations(&self) -> &'static [HookRegistration] {
        &REGISTRATIONS
    }

    fn settings_location(&self) -> SettingsLocation {
        SettingsLocation {
            directory_env: "QWEN_HOME",
            home_directory: ".qwen",
            file: "settings.json",
        }
    }

    fn activation_note(&self) -> &'static str {
        "Restart running Qwen Code sessions to load the hooks."
    }
}

fn qwen_tool(name: &str, input: &Value) -> ToolCall {
    let shared = match name {
        "run_shell_command" => "Bash",
        "write_file" => "Write",
        "edit" => "Edit",
        "notebook_edit" => "NotebookEdit",
        "read_file" => "Read",
        "grep_search" => "Grep",
        "glob" => "Glob",
        "list_directory" => "LS",
        "web_fetch" => "WebFetch",
        "exit_plan_mode" => PLAN_TOOL,
        other => other,
    };
    wire::standard_tool(shared, input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventKind, ToolClass};

    fn parse(json: &str) -> HookEvent {
        QwenCodeAdapter.parse(json.as_bytes()).unwrap()
    }

    #[test]
    fn tools_get_the_names_that_rules_use() {
        for (tool, input, name, class) in [
            (
                "run_shell_command",
                r#"{"command":"npm test"}"#,
                "Bash",
                ToolClass::Shell,
            ),
            (
                "write_file",
                r#"{"file_path":"/w/a","content":"x"}"#,
                "Write",
                ToolClass::FileWrite,
            ),
            (
                "edit",
                r#"{"file_path":"/w/a"}"#,
                "Edit",
                ToolClass::FileWrite,
            ),
            (
                "read_file",
                r#"{"file_path":"/w/a"}"#,
                "Read",
                ToolClass::FileRead,
            ),
            ("mcp__git__push", "{}", "mcp__git__push", ToolClass::Mcp),
        ] {
            let event = parse(&format!(
                r#"{{"hook_event_name":"PermissionRequest","tool_name":"{tool}","tool_input":{input}}}"#
            ));
            let call = event.tool.unwrap();
            assert_eq!((call.name.as_str(), call.class()), (name, class), "{tool}");
        }
    }

    #[test]
    fn a_plan_waits_for_the_person_and_is_approved_with_its_input() {
        let event = parse(
            r##"{"hook_event_name":"PermissionRequest","tool_name":"exit_plan_mode","tool_input":{"plan":"# Plan"}}"##,
        );
        assert!(event.tool.as_ref().unwrap().needs_person());
        let answer: Value =
            serde_json::from_slice(&QwenCodeAdapter.encode(&event, &Outcome::Allow))
                .unwrap();
        assert_eq!(
            answer["hookSpecificOutput"]["decision"]["updatedInput"]["plan"],
            "# Plan"
        );
    }

    #[test]
    fn a_waiting_prompt_and_the_end_of_a_turn_are_read() {
        let waiting = parse(
            r#"{"hook_event_name":"Notification","notification_type":"permission_prompt"}"#,
        );
        assert_eq!(waiting.kind, EventKind::NeedsInput);
        let stop = parse(r#"{"session_id":"q1","cwd":"/w","hook_event_name":"Stop"}"#);
        assert_eq!(stop.kind, EventKind::Stop);
        assert!(QwenCodeAdapter.encode(&stop, &Outcome::Allow).is_empty());
    }

    #[test]
    fn a_card_is_given_time_to_wait() {
        let request = REGISTRATIONS
            .iter()
            .find(|registration| registration.event == "PermissionRequest")
            .unwrap();
        // Under 1000, or Qwen Code would read it as milliseconds.
        assert_eq!(request.timeout_seconds, Some(APPROVAL_SECONDS));
        assert!(
            u64::from(APPROVAL_SECONDS) > crate::hook::MAX_HOOK_WAIT.as_secs()
                && APPROVAL_SECONDS < 1000
        );
    }
}
