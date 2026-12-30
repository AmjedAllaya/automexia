//! One adapter per agent. An adapter knows the agent's hook wire format and
//! nothing else: it turns a hook payload into a [`HookEvent`] and an
//! [`Outcome`] back into the answer the agent expects.
//!
//! Formats here were checked against the vendors' hook documentation in
//! December 2026. They change quickly, so every field is read defensively: an
//! unexpected shape yields an error, and the hook process then stays silent so
//! the agent continues with its own prompts.

mod claude;
mod codex;
mod copilot;
mod qwen;
mod wire;

use std::fmt;

pub use claude::ClaudeCodeAdapter;
pub use codex::CodexAdapter;
pub use copilot::CopilotAdapter;
pub use qwen::QwenCodeAdapter;

use crate::agent::AgentKind;
use crate::event::{HookEvent, Outcome};

/// A hook event to register with an agent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct HookRegistration {
    /// The agent's own name for the event, such as `PreToolUse`.
    pub event: &'static str,
    /// Regular expression over the tool name or notification type, or `None`
    /// to see every occurrence.
    pub matcher: Option<&'static str>,
    /// Seconds the agent gives the hook before it cancels it, or `None` to
    /// keep the agent's own default. Set for events whose default is too short
    /// for a command that starts a shell first.
    pub timeout_seconds: Option<u32>,
}

impl HookRegistration {
    /// A hook for every occurrence of `event`, with the agent's own timeout.
    pub const fn new(event: &'static str) -> Self {
        Self {
            event,
            matcher: None,
            timeout_seconds: None,
        }
    }

    /// Only the occurrences whose tool name or notification type matches.
    pub const fn matching(self, matcher: &'static str) -> Self {
        Self {
            matcher: Some(matcher),
            ..self
        }
    }

    /// Give the hook `seconds` before the agent cancels it.
    pub const fn within(self, seconds: u32) -> Self {
        Self {
            timeout_seconds: Some(seconds),
            ..self
        }
    }
}

/// How an agent's hook file lists the hooks of one event.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HookLayout {
    /// Matcher groups, each with its own list of handlers.
    Grouped,
    /// The handlers themselves, in a file that states its format version.
    Flat { version: u32 },
}

/// Where an agent keeps the user-level file that holds its hooks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettingsLocation {
    /// The environment variable with which the agent's own directory is moved.
    pub directory_env: &'static str,
    /// The agent's directory under the user's home when that variable is unset.
    pub home_directory: &'static str,
    /// The hook file inside that directory.
    pub file: &'static str,
}

/// The agent-specific side of the hook protocol.
pub trait AgentAdapter: Send + Sync {
    fn kind(&self) -> AgentKind;

    /// Read the JSON an agent writes to a hook's standard input.
    fn parse(&self, payload: &[u8]) -> Result<HookEvent, AdapterError>;

    /// The bytes to write to standard output for `outcome`. Empty means "no
    /// opinion": the agent continues as if no hook existed.
    fn encode(&self, event: &HookEvent, outcome: &Outcome) -> Vec<u8>;

    /// The events Automexia needs this agent to report.
    fn registrations(&self) -> &'static [HookRegistration];

    /// The agent's user-level hook file.
    fn settings_location(&self) -> SettingsLocation;

    /// How that file lists hooks.
    fn layout(&self) -> HookLayout {
        HookLayout::Grouped
    }

    /// What the user must still do, after the hooks are written, for the agent
    /// to run them.
    fn activation_note(&self) -> &'static str;
}

/// The adapter for `kind`.
pub fn adapter_for(kind: AgentKind) -> &'static dyn AgentAdapter {
    match kind {
        AgentKind::ClaudeCode => &ClaudeCodeAdapter,
        AgentKind::Codex => &CodexAdapter,
        AgentKind::QwenCode => &QwenCodeAdapter,
        AgentKind::Copilot => &CopilotAdapter,
    }
}

/// A hook payload could not be understood.
#[derive(Debug, Eq, PartialEq)]
pub enum AdapterError {
    TooLarge,
    NotJson,
    MissingEventName,
}

impl fmt::Display for AdapterError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            AdapterError::TooLarge => "hook payload is larger than the allowed size",
            AdapterError::NotJson => "hook payload is not a JSON object",
            AdapterError::MissingEventName => "hook payload has no hook_event_name",
        })
    }
}

impl std::error::Error for AdapterError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_agent_names_a_distinct_settings_file_and_a_next_step() {
        let mut seen = Vec::new();
        for kind in AgentKind::ALL {
            let adapter = adapter_for(kind);
            assert_eq!(adapter.kind(), kind);
            let location = adapter.settings_location();
            assert!(!location.directory_env.is_empty());
            assert!(location.home_directory.starts_with('.'));
            assert!(location.file.ends_with(".json"));
            assert!(!adapter.activation_note().is_empty());
            assert!(
                !seen.contains(&(location.home_directory, location.file)),
                "two agents would share one file"
            );
            seen.push((location.home_directory, location.file));
        }
    }
}
