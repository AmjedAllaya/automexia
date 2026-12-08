use serde::{Deserialize, Serialize};

/// AI coding agent workspace policy.
///
/// Off by default. When enabled, every terminal Automexia starts after that
/// point learns where to find the agent workspace, so the hooks of a supported
/// agent can report to it. Nothing is installed into an agent's own settings
/// until the user runs `automexia agent hooks install`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Agents {
    /// Make new panes known to the agent workspace.
    #[serde(default)]
    pub enabled: bool,
    /// What an agent's hook does when Automexia cannot be asked.
    #[serde(default, rename = "on-error")]
    pub on_error: AgentErrorMode,
}

/// Behavior of a hook whose question Automexia cannot answer.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum AgentErrorMode {
    /// Say nothing, so the agent shows its own prompt. The safe default.
    #[default]
    Defer,
    /// Block the call. Every gated tool call then needs a running host.
    Deny,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workspace_is_off_and_defers_by_default() {
        let agents = Agents::default();
        assert!(!agents.enabled);
        assert_eq!(agents.on_error, AgentErrorMode::Defer);
        let parsed: Agents = toml::from_str("").unwrap();
        assert_eq!(parsed, agents);
    }

    #[test]
    fn keys_are_kebab_case_and_unknown_keys_are_rejected() {
        let parsed: Agents =
            toml::from_str("enabled = true\non-error = \"deny\"").unwrap();
        assert!(parsed.enabled);
        assert_eq!(parsed.on_error, AgentErrorMode::Deny);
        assert!(toml::from_str::<Agents>("on_error = \"deny\"").is_err());
        assert!(toml::from_str::<Agents>("on-error = \"allow\"").is_err());
        assert!(toml::from_str::<Agents>("surprise = 1").is_err());
    }
}
