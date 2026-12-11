use super::{wire, AdapterError, AgentAdapter, HookRegistration, SettingsLocation};
use crate::agent::AgentKind;
use crate::event::{HookEvent, Outcome};

/// Claude Code hooks: `settings.json`, event, matcher group, handlers.
///
/// Documented in the Claude Code hooks reference. `PermissionRequest` answers
/// with `hookSpecificOutput.decision.behavior`; `PreToolUse` answers with
/// `permissionDecision`. A hook that prints nothing and exits 0 leaves the
/// normal prompt in place.
#[derive(Clone, Copy, Debug, Default)]
pub struct ClaudeCodeAdapter;

const REGISTRATIONS: [HookRegistration; 8] = [
    HookRegistration {
        event: "SessionStart",
        matcher: None,
    },
    HookRegistration {
        event: "UserPromptSubmit",
        matcher: None,
    },
    HookRegistration {
        event: "PreToolUse",
        matcher: None,
    },
    HookRegistration {
        event: "PermissionRequest",
        matcher: None,
    },
    HookRegistration {
        event: "Notification",
        matcher: Some("permission_prompt|idle_prompt"),
    },
    HookRegistration {
        event: "Stop",
        matcher: None,
    },
    HookRegistration {
        event: "StopFailure",
        matcher: None,
    },
    HookRegistration {
        event: "SessionEnd",
        matcher: None,
    },
];

impl AgentAdapter for ClaudeCodeAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::ClaudeCode
    }

    fn parse(&self, payload: &[u8]) -> Result<HookEvent, AdapterError> {
        wire::parse(AgentKind::ClaudeCode, payload, wire::standard_tool)
    }

    fn encode(&self, event: &HookEvent, outcome: &Outcome) -> Vec<u8> {
        wire::encode(event, outcome)
    }

    fn registrations(&self) -> &'static [HookRegistration] {
        &REGISTRATIONS
    }

    fn settings_location(&self) -> SettingsLocation {
        SettingsLocation {
            directory_env: "CLAUDE_CONFIG_DIR",
            home_directory: ".claude",
            file: "settings.json",
        }
    }

    fn activation_note(&self) -> &'static str {
        "Restart running Claude Code sessions to load the hooks."
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventKind;

    fn parse(json: &str) -> HookEvent {
        ClaudeCodeAdapter.parse(json.as_bytes()).unwrap()
    }

    #[test]
    fn reads_a_bash_permission_request() {
        let event = parse(
            r#"{"session_id":"s1","transcript_path":"/t","cwd":"/work","permission_mode":"default",
                "hook_event_name":"PermissionRequest","tool_name":"Bash",
                "tool_input":{"command":"npm test","description":"Run tests"}}"#,
        );
        assert_eq!(event.kind, EventKind::PermissionRequest);
        assert_eq!(event.session_id.as_deref(), Some("s1"));
        assert_eq!(event.cwd.as_deref(), Some("/work"));
        let tool = event.tool.unwrap();
        assert_eq!(
            (tool.name.as_str(), tool.command.as_deref()),
            ("Bash", Some("npm test"))
        );
    }

    #[test]
    fn reads_file_tools_and_notifications() {
        let write = parse(
            r#"{"hook_event_name":"PreToolUse","tool_name":"Write","tool_input":{"file_path":"/w/a.rs","content":"x"}}"#,
        );
        assert_eq!(write.tool.unwrap().paths, vec!["/w/a.rs"]);
        let idle = parse(
            r#"{"hook_event_name":"Notification","notification_type":"idle_prompt","message":"waiting"}"#,
        );
        assert_eq!(idle.kind, EventKind::NeedsInput);
        let auth = parse(
            r#"{"hook_event_name":"Notification","notification_type":"auth_success"}"#,
        );
        assert_eq!(auth.kind, EventKind::Other);
        assert!(parse(r#"{"hook_event_name":"PostToolUseFailure","tool_name":"Bash","tool_input":{}}"#).kind == EventKind::ToolFailed);
        assert_eq!(
            parse(r#"{"hook_event_name":"StopFailure","error":"rate_limit"}"#).kind,
            EventKind::StopFailure
        );
        assert_eq!(
            parse(r#"{"hook_event_name":"SubagentStop"}"#).kind,
            EventKind::Other
        );
    }

    #[test]
    fn rejects_payloads_that_are_not_hook_events() {
        for bad in ["", "[]", "{}", "not json", r#"{"hook_event_name":5}"#] {
            assert!(ClaudeCodeAdapter.parse(bad.as_bytes()).is_err(), "{bad:?}");
        }
        let huge = vec![b' '; crate::MAX_MESSAGE_BYTES + 1];
        assert_eq!(ClaudeCodeAdapter.parse(&huge), Err(AdapterError::TooLarge));
    }

    #[test]
    fn answers_permission_requests_in_the_documented_shape() {
        let event = parse(
            r#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"ls"}}"#,
        );
        let allow: serde_json::Value =
            serde_json::from_slice(&ClaudeCodeAdapter.encode(&event, &Outcome::Allow))
                .unwrap();
        assert_eq!(
            allow,
            serde_json::json!({"hookSpecificOutput":{"hookEventName":"PermissionRequest","decision":{"behavior":"allow"}}})
        );
        let deny: serde_json::Value = serde_json::from_slice(&ClaudeCodeAdapter.encode(
            &event,
            &Outcome::Deny {
                reason: "no".into(),
            },
        ))
        .unwrap();
        assert_eq!(deny["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert_eq!(deny["hookSpecificOutput"]["decision"]["message"], "no");
        assert!(ClaudeCodeAdapter.encode(&event, &Outcome::Defer).is_empty());
    }

    #[test]
    fn pre_tool_use_can_only_block() {
        let event = parse(
            r#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"ls"}}"#,
        );
        let deny: serde_json::Value = serde_json::from_slice(&ClaudeCodeAdapter.encode(
            &event,
            &Outcome::Deny {
                reason: "blocked".into(),
            },
        ))
        .unwrap();
        assert_eq!(deny["hookSpecificOutput"]["permissionDecision"], "deny");
        assert_eq!(
            deny["hookSpecificOutput"]["permissionDecisionReason"],
            "blocked"
        );
        assert!(ClaudeCodeAdapter.encode(&event, &Outcome::Allow).is_empty());
        let stop = parse(r#"{"hook_event_name":"Stop"}"#);
        assert!(ClaudeCodeAdapter
            .encode(&stop, &Outcome::Deny { reason: "x".into() })
            .is_empty());
    }
}
