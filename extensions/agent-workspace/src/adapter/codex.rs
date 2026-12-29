use serde_json::Value;

use super::{wire, AdapterError, AgentAdapter, HookRegistration, SettingsLocation};
use crate::agent::AgentKind;
use crate::event::{HookEvent, Outcome, ToolCall};

/// Codex hooks: `hooks.json` or `[hooks]` in `config.toml`.
///
/// Codex follows the Claude Code shape. Differences that matter here: it does
/// not support `ask` in `PreToolUse`, it requires the user to review and trust
/// a hook once, and its `apply_patch` tool carries a patch in
/// `tool_input.command` instead of a file path.
#[derive(Clone, Copy, Debug, Default)]
pub struct CodexAdapter;

/// Codex gives `SessionEnd` and `Interrupt` one second unless told otherwise,
/// and allows at most three. A hook that starts PowerShell first needs them.
const SHORT_EVENT_SECONDS: u32 = 3;

const REGISTRATIONS: [HookRegistration; 7] = [
    HookRegistration::new("SessionStart"),
    HookRegistration::new("UserPromptSubmit"),
    HookRegistration::new("PreToolUse"),
    HookRegistration::new("PermissionRequest"),
    HookRegistration::new("Stop"),
    // A turn the user interrupts ends with this event, not with `Stop`.
    HookRegistration::new("Interrupt").within(SHORT_EVENT_SECONDS),
    HookRegistration::new("SessionEnd").within(SHORT_EVENT_SECONDS),
];

const MAX_PATCH_PATHS: usize = 32;

impl AgentAdapter for CodexAdapter {
    fn kind(&self) -> AgentKind {
        AgentKind::Codex
    }

    fn parse(&self, payload: &[u8]) -> Result<HookEvent, AdapterError> {
        wire::parse(AgentKind::Codex, payload, codex_tool)
    }

    fn encode(&self, event: &HookEvent, outcome: &Outcome) -> Vec<u8> {
        wire::encode(event, outcome)
    }

    fn registrations(&self) -> &'static [HookRegistration] {
        &REGISTRATIONS
    }

    fn settings_location(&self) -> SettingsLocation {
        SettingsLocation {
            directory_env: "CODEX_HOME",
            home_directory: ".codex",
            file: "hooks.json",
        }
    }

    fn activation_note(&self) -> &'static str {
        "Codex asks you to review new hooks before it runs them: start Codex and run /hooks to trust them."
    }
}

fn codex_tool(name: &str, input: &Value) -> ToolCall {
    if name != "apply_patch" {
        return wire::standard_tool(name, input);
    }
    // The patch text is not a command to run. Keep only the files it names.
    let patch = input
        .get("command")
        .and_then(Value::as_str)
        .unwrap_or_default();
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
            if paths.len() < MAX_PATCH_PATHS {
                paths.push(wire::bounded(path, crate::MAX_FIELD_BYTES));
            }
        }
    }
    ToolCall {
        name: name.to_owned(),
        command: None,
        paths,
        plan: None,
        echo: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::EventKind;

    #[test]
    fn reads_bash_like_claude_code() {
        let event = CodexAdapter
            .parse(br#"{"session_id":"c1","turn_id":"t1","model":"m","cwd":"/w","hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"make","description":"build"}}"#)
            .unwrap();
        assert_eq!(event.agent, AgentKind::Codex);
        assert_eq!(event.kind, EventKind::PermissionRequest);
        assert_eq!(event.tool.unwrap().command.as_deref(), Some("make"));
    }

    #[test]
    fn reads_the_files_an_apply_patch_names() {
        let payload = serde_json::json!({
            "hook_event_name": "PreToolUse",
            "tool_name": "apply_patch",
            "tool_input": { "command": "*** Begin Patch\n*** Update File: src/a.rs\n@@\n-x\n+y\n*** Add File: docs/b.md\n+hi\n*** Delete File: old.txt\n*** End Patch" }
        });
        let event = CodexAdapter.parse(payload.to_string().as_bytes()).unwrap();
        let tool = event.tool.unwrap();
        assert_eq!(tool.command, None);
        assert_eq!(tool.paths, vec!["src/a.rs", "docs/b.md", "old.txt"]);
    }

    #[test]
    fn answers_like_the_shared_wire_format() {
        let event = CodexAdapter
            .parse(br#"{"hook_event_name":"PermissionRequest","tool_name":"Bash","tool_input":{"command":"ls"}}"#)
            .unwrap();
        let deny: serde_json::Value = serde_json::from_slice(&CodexAdapter.encode(
            &event,
            &Outcome::Deny {
                reason: "Blocked by repository policy.".into(),
            },
        ))
        .unwrap();
        assert_eq!(deny["hookSpecificOutput"]["decision"]["behavior"], "deny");
        assert_eq!(
            deny["hookSpecificOutput"]["decision"]["message"],
            "Blocked by repository policy."
        );
        assert!(CodexAdapter.encode(&event, &Outcome::Defer).is_empty());
    }

    #[test]
    fn an_interrupt_ends_the_turn() {
        let event = CodexAdapter
            .parse(br#"{"session_id":"c1","turn_id":"t1","cwd":"/w","hook_event_name":"Interrupt"}"#)
            .unwrap();
        assert_eq!(event.kind, EventKind::Interrupt);
        assert_eq!(event.session_id.as_deref(), Some("c1"));
    }

    #[test]
    fn short_events_ask_for_the_longest_timeout_codex_allows() {
        // Codex gives these two one second by default and three at most.
        for registration in CodexAdapter.registrations() {
            let short = matches!(registration.event, "Interrupt" | "SessionEnd");
            assert_eq!(
                registration.timeout_seconds,
                short.then_some(3),
                "{}",
                registration.event
            );
        }
    }

    #[test]
    fn registers_only_events_codex_documents() {
        let events: Vec<_> = CodexAdapter
            .registrations()
            .iter()
            .map(|r| r.event)
            .collect();
        assert!(events.contains(&"PermissionRequest") && events.contains(&"PreToolUse"));
        assert!(!events.contains(&"Notification") && !events.contains(&"StopFailure"));
    }
}
