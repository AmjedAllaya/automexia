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

const REGISTRATIONS: [HookRegistration; 9] = [
    HookRegistration::new("SessionStart"),
    HookRegistration::new("UserPromptSubmit"),
    HookRegistration::new("PreToolUse"),
    HookRegistration::new("PermissionRequest"),
    HookRegistration::new("Notification").matching(NEEDS_INPUT_MATCHER),
    HookRegistration::new("Stop"),
    HookRegistration::new("StopFailure"),
    // A turn the user interrupts ends with this event, not with `Stop`.
    HookRegistration::new("Interrupt"),
    HookRegistration::new("SessionEnd"),
];

/// The notification types that mean the agent waits for the user; the same
/// list [`wire::NEEDS_INPUT_NOTIFICATIONS`] reads, as one expression.
const NEEDS_INPUT_MATCHER: &str =
    "permission_prompt|idle_prompt|elicitation_dialog|elicitation_url_dialog|agent_needs_input";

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
    fn an_interrupt_ends_the_turn() {
        let event = parse(
            r#"{"session_id":"s1","cwd":"/w","hook_event_name":"Interrupt","source":"user"}"#,
        );
        assert_eq!(event.kind, EventKind::Interrupt);
        assert_eq!(event.session_id.as_deref(), Some("s1"));
        assert!(event.tool.is_none());
        assert!(ClaudeCodeAdapter.encode(&event, &Outcome::Allow).is_empty());
    }

    #[test]
    fn every_notification_that_asks_for_the_user_is_read_and_registered() {
        for kind in wire::NEEDS_INPUT_NOTIFICATIONS {
            let event = parse(&format!(
                r#"{{"hook_event_name":"Notification","notification_type":"{kind}"}}"#
            ));
            assert_eq!(event.kind, EventKind::NeedsInput, "{kind}");
        }
        for kind in ["auth_success", "agent_completed", "plugin_notification"] {
            let event = parse(&format!(
                r#"{{"hook_event_name":"Notification","notification_type":"{kind}"}}"#
            ));
            assert_eq!(event.kind, EventKind::Other, "{kind}");
        }
        // The matcher Claude Code filters with names exactly those types.
        assert_eq!(
            NEEDS_INPUT_MATCHER,
            wire::NEEDS_INPUT_NOTIFICATIONS.join("|")
        );
    }

    #[test]
    fn a_turn_that_can_end_is_always_reported() {
        let events: Vec<_> = REGISTRATIONS.iter().map(|r| r.event).collect();
        for needed in ["Stop", "StopFailure", "Interrupt", "SessionEnd"] {
            assert!(events.contains(&needed), "{needed} is not registered");
        }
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
