//! Agent-neutral events and tool calls.

use serde::{Deserialize, Serialize};

use crate::agent::AgentKind;

/// What happened, independent of the agent that reported it.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EventKind {
    SessionStart,
    UserPrompt,
    /// A tool is about to run. Rules may block it here.
    PreTool,
    /// The agent is about to ask the user for permission.
    PermissionRequest,
    PostTool,
    ToolFailed,
    /// The agent reports that it waits for the user.
    NeedsInput,
    /// A turn ended normally.
    Stop,
    /// A turn ended with an error.
    StopFailure,
    /// The user interrupted a turn. Agents report this instead of a stop.
    Interrupt,
    SessionEnd,
    /// An event Automexia does not act on.
    Other,
}

impl EventKind {
    /// Events whose answer the agent waits for.
    pub const fn expects_decision(self) -> bool {
        matches!(self, EventKind::PreTool | EventKind::PermissionRequest)
    }
}

/// How a tool is treated by policy and risk assessment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ToolClass {
    Shell,
    FileWrite,
    FileRead,
    Mcp,
    Other,
}

/// A tool call an agent wants to make.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolCall {
    pub name: String,
    /// The command text of a shell tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    /// Files a file tool reads or writes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// The plan a planning tool asks the person to approve.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// The input the agent wants back with an approval. It stays in the hook
    /// process and never reaches the host.
    #[serde(skip)]
    pub echo: Option<serde_json::Value>,
}

/// The tool with which Claude Code asks the person to approve its plan.
pub const PLAN_TOOL: &str = "ExitPlanMode";

impl ToolCall {
    /// Whether only the person may approve this, whatever the rules allow.
    pub fn needs_person(&self) -> bool {
        self.name == PLAN_TOOL
    }

    pub fn class(&self) -> ToolClass {
        match self.name.as_str() {
            "Bash" | "PowerShell" | "shell" | "local_shell" => ToolClass::Shell,
            "Edit" | "Write" | "MultiEdit" | "NotebookEdit" | "apply_patch" => {
                ToolClass::FileWrite
            }
            "Read" | "Glob" | "Grep" | "LS" => ToolClass::FileRead,
            name if name.starts_with("mcp__") => ToolClass::Mcp,
            _ => ToolClass::Other,
        }
    }
}

/// One normalized event from an agent.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HookEvent {
    pub agent: AgentKind,
    pub kind: EventKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<ToolCall>,
}

/// What the host tells the agent to do.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", tag = "decision")]
pub enum Outcome {
    Allow,
    Deny {
        reason: String,
    },
    /// Say nothing, so the agent continues with its own behavior.
    Defer,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str) -> ToolCall {
        ToolCall {
            name: name.into(),
            command: None,
            paths: Vec::new(),
            plan: None,
            echo: None,
        }
    }

    #[test]
    fn tools_are_classified_across_agents() {
        assert_eq!(call("Bash").class(), ToolClass::Shell);
        assert_eq!(call("apply_patch").class(), ToolClass::FileWrite);
        assert_eq!(call("Write").class(), ToolClass::FileWrite);
        assert_eq!(call("Read").class(), ToolClass::FileRead);
        assert_eq!(call("mcp__github__create_issue").class(), ToolClass::Mcp);
        assert_eq!(call("WebFetch").class(), ToolClass::Other);
    }

    #[test]
    fn only_gating_events_expect_a_decision() {
        assert!(EventKind::PreTool.expects_decision());
        assert!(EventKind::PermissionRequest.expects_decision());
        assert!(!EventKind::Stop.expects_decision());
    }

    #[test]
    fn unknown_fields_are_rejected_on_the_wire() {
        let bad = r#"{"agent":"codex","kind":"stop","extra":1}"#;
        assert!(serde_json::from_str::<HookEvent>(bad).is_err());
    }
}
