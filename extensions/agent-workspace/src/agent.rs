//! Which agent runs in a pane, and what it is doing.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// An AI coding agent Automexia knows how to observe.
#[derive(
    Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize,
)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub enum AgentKind {
    ClaudeCode,
    Codex,
    QwenCode,
    Copilot,
}

/// Launchers that run an agent distributed as a script package.
const LAUNCHERS: [&str; 7] = ["node", "nodejs", "bun", "deno", "npx", "bunx", "pnpm"];
const MAX_ARGS_SCANNED: usize = 8;

impl AgentKind {
    pub const ALL: [AgentKind; 4] = [
        AgentKind::ClaudeCode,
        AgentKind::Codex,
        AgentKind::QwenCode,
        AgentKind::Copilot,
    ];

    /// Stable identifier used in files, flags and the audit log.
    pub const fn id(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "claude-code",
            AgentKind::Codex => "codex",
            AgentKind::QwenCode => "qwen-code",
            AgentKind::Copilot => "copilot",
        }
    }

    pub const fn display_name(self) -> &'static str {
        match self {
            AgentKind::ClaudeCode => "Claude Code",
            AgentKind::Codex => "Codex",
            AgentKind::QwenCode => "Qwen Code",
            AgentKind::Copilot => "GitHub Copilot CLI",
        }
    }

    /// Parse a stable identifier or the common short command name.
    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "claude-code" | "claude" => Some(AgentKind::ClaudeCode),
            "codex" | "codex-cli" => Some(AgentKind::Codex),
            "qwen-code" | "qwen" => Some(AgentKind::QwenCode),
            "copilot" | "copilot-cli" => Some(AgentKind::Copilot),
            _ => None,
        }
    }

    /// Recognize an agent from the program and arguments of a process.
    ///
    /// This is a hint, not proof: a program that is merely named like an agent
    /// is reported, and a renamed agent is not. Hook events confirm it.
    pub fn detect(argv: &[&str]) -> Option<Self> {
        let program = executable_name(argv.first()?);
        if let Some(kind) = Self::from_id(&program) {
            return Some(kind);
        }
        if !LAUNCHERS.contains(&program.as_str()) {
            return None;
        }
        argv.iter()
            .skip(1)
            .take(MAX_ARGS_SCANNED)
            .filter(|arg| !arg.starts_with('-'))
            .find_map(|arg| {
                let normalized = arg.to_ascii_lowercase().replace('\\', "/");
                if normalized.contains("@anthropic-ai/claude-code") {
                    Some(AgentKind::ClaudeCode)
                } else if normalized.contains("@openai/codex") {
                    Some(AgentKind::Codex)
                } else if normalized.contains("@qwen-code/qwen-code") {
                    Some(AgentKind::QwenCode)
                } else if normalized.contains("@github/copilot") {
                    Some(AgentKind::Copilot)
                } else {
                    Self::from_id(&executable_name(arg))
                }
            })
    }
}

impl fmt::Display for AgentKind {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.id())
    }
}

impl FromStr for AgentKind {
    type Err = UnknownAgent;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::from_id(value).ok_or(UnknownAgent)
    }
}

/// The text names no supported agent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UnknownAgent;

impl fmt::Display for UnknownAgent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(
            "unknown agent; supported agents are claude-code, codex, qwen-code and copilot",
        )
    }
}

impl std::error::Error for UnknownAgent {}

/// Lower-cased program name without directories or a launcher extension.
pub(crate) fn executable_name(path: &str) -> String {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let lower = base.to_ascii_lowercase();
    for extension in [".exe", ".cmd", ".bat", ".ps1", ".js", ".mjs", ".cjs"] {
        if let Some(stripped) = lower.strip_suffix(extension) {
            return stripped.to_owned();
        }
    }
    lower
}

/// What an agent is doing right now.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentState {
    /// The agent is recognized but sends no events, so its state is not known.
    #[default]
    Unknown,
    /// A session started and no prompt has been given yet, or the user
    /// interrupted the turn and the agent waits for the next prompt.
    Idle,
    /// The agent is running a turn or a tool.
    Working,
    /// The agent needs the user: an approval or an answer.
    WaitingForUser,
    /// The last turn or the session ended normally.
    Finished,
    /// The last turn ended with an error.
    Failed,
}

impl AgentState {
    pub const fn label(self) -> &'static str {
        match self {
            AgentState::Unknown => "no status",
            AgentState::Idle => "idle",
            AgentState::Working => "working",
            AgentState::WaitingForUser => "waiting for you",
            AgentState::Finished => "finished",
            AgentState::Failed => "failed",
        }
    }

    /// States that deserve the user's eyes before the others.
    pub const fn needs_attention(self) -> bool {
        matches!(self, AgentState::WaitingForUser | AgentState::Failed)
    }
}

/// Opaque identity of one pane within one running Automexia instance.
///
/// The application mints it as `<instance>-<route>`; this crate only checks its
/// shape, so it can be used safely as a file name.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub struct PaneId(String);

impl PaneId {
    pub const MAX_LEN: usize = 64;

    pub fn new(value: impl Into<String>) -> Result<Self, InvalidPaneId> {
        let value = value.into();
        let valid = !value.is_empty()
            && value.len() <= Self::MAX_LEN
            && value.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
            })
            && value != "."
            && value != "..";
        if valid {
            Ok(Self(value))
        } else {
            Err(InvalidPaneId)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The part before the first `-`, which names the Automexia instance.
    pub fn instance(&self) -> &str {
        self.0
            .split_once('-')
            .map_or(self.0.as_str(), |(head, _)| head)
    }
}

impl fmt::Display for PaneId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl FromStr for PaneId {
    type Err = InvalidPaneId;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(value)
    }
}

impl<'de> Deserialize<'de> for PaneId {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        Self::new(value).map_err(serde::de::Error::custom)
    }
}

/// A pane id was empty, too long, or held characters unsafe in a file name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidPaneId;

impl fmt::Display for InvalidPaneId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "pane id must be 1 to {} characters of letters, digits, '-', '_' or '.'",
            PaneId::MAX_LEN
        )
    }
}

impl std::error::Error for InvalidPaneId {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_agents_by_program_name_on_every_platform() {
        assert_eq!(AgentKind::detect(&["claude"]), Some(AgentKind::ClaudeCode));
        assert_eq!(
            AgentKind::detect(&["C:\\Tools\\Claude.EXE", "--resume"]),
            Some(AgentKind::ClaudeCode)
        );
        assert_eq!(
            AgentKind::detect(&["/usr/bin/codex", "exec"]),
            Some(AgentKind::Codex)
        );
        assert_eq!(AgentKind::detect(&["codex.cmd"]), Some(AgentKind::Codex));
    }

    #[test]
    fn detects_agents_started_through_a_script_launcher() {
        assert_eq!(
            AgentKind::detect(&[
                "node",
                "/usr/lib/node_modules/@anthropic-ai/claude-code/cli.js"
            ]),
            Some(AgentKind::ClaudeCode)
        );
        assert_eq!(
            AgentKind::detect(&["npx", "-y", "@openai/codex", "--help"]),
            Some(AgentKind::Codex)
        );
        assert_eq!(AgentKind::detect(&["node", "server.js"]), None);
    }

    #[test]
    fn ignores_unrelated_programs_and_empty_input() {
        assert_eq!(AgentKind::detect(&[]), None);
        assert_eq!(AgentKind::detect(&["bash", "-lc", "claude"]), None);
        assert_eq!(AgentKind::detect(&["vim", "claude.md"]), None);
    }

    #[test]
    fn identifiers_round_trip() {
        for kind in AgentKind::ALL {
            assert_eq!(kind.id().parse::<AgentKind>(), Ok(kind));
        }
        assert_eq!("Claude".parse::<AgentKind>(), Ok(AgentKind::ClaudeCode));
        assert!("gemini".parse::<AgentKind>().is_err());
    }

    #[test]
    fn pane_ids_are_safe_file_names() {
        assert!(PaneId::new("a1b2c3-12").is_ok());
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "a b",
            "../x",
            "é",
            &"x".repeat(65),
        ] {
            assert!(PaneId::new(bad).is_err(), "{bad:?} should be rejected");
        }
        assert_eq!(PaneId::new("abc-7").unwrap().instance(), "abc");
        let parsed: Result<PaneId, _> = serde_json::from_str("\"a/b\"");
        assert!(parsed.is_err());
    }

    #[test]
    fn attention_states_are_explicit() {
        assert!(AgentState::WaitingForUser.needs_attention());
        assert!(AgentState::Failed.needs_attention());
        assert!(!AgentState::Working.needs_attention());
    }
}
