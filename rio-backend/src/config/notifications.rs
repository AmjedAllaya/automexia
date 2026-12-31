use serde::{Deserialize, Serialize};

/// Desktop notification policy.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Notifications {
    /// Let programs raise desktop notifications through terminal output
    /// (OSC 9 and OSC 777). They are shown only while the window that
    /// received the output is unfocused.
    #[serde(default = "default_from_output", rename = "from-output")]
    pub from_output: bool,
    /// Mark a pane nobody is looking at, and notify about an unfocused
    /// window, when a shell-integrated command that ran for a while ends.
    #[serde(default = "default_command_finished", rename = "command-finished")]
    pub command_finished: bool,
    /// How long a command must run for its end to count, in seconds.
    #[serde(
        default = "default_command_seconds",
        rename = "command-finished-after-seconds"
    )]
    pub command_finished_after_seconds: u64,
}

impl Notifications {
    /// Whether a command that took `elapsed_ms` is worth an alert.
    pub fn alerts_for_command(&self, elapsed_ms: u64) -> bool {
        let after_ms = self
            .command_finished_after_seconds
            .max(1)
            .saturating_mul(1000);
        self.command_finished && elapsed_ms >= after_ms
    }
}

impl Default for Notifications {
    fn default() -> Self {
        Notifications {
            from_output: default_from_output(),
            command_finished: default_command_finished(),
            command_finished_after_seconds: default_command_seconds(),
        }
    }
}

fn default_from_output() -> bool {
    true
}

fn default_command_finished() -> bool {
    true
}

fn default_command_seconds() -> u64 {
    30
}

/// Whether a notification requested by terminal output may reach the desktop.
///
/// Output may only notify about a window the user is not looking at. A window
/// that no longer exists (`None`) receives nothing.
pub fn admits_output_notification(
    policy: &Notifications,
    window_focused: Option<bool>,
) -> bool {
    policy.from_output && window_focused == Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_notifications_reach_only_unfocused_windows_when_enabled() {
        let enabled = Notifications::default();
        assert!(enabled.from_output);
        assert!(admits_output_notification(&enabled, Some(false)));
        assert!(!admits_output_notification(&enabled, Some(true)));
        assert!(!admits_output_notification(&enabled, None));

        let disabled = Notifications {
            from_output: false,
            ..Notifications::default()
        };
        for focus in [Some(false), Some(true), None] {
            assert!(!admits_output_notification(&disabled, focus));
        }
    }

    #[test]
    fn only_commands_that_ran_long_enough_raise_an_alert() {
        let default = Notifications::default();
        assert!(!default.alerts_for_command(29_999));
        assert!(default.alerts_for_command(30_000));
        let parsed: Notifications =
            toml::from_str("command-finished-after-seconds = 5").unwrap();
        assert!(parsed.alerts_for_command(5_000));
        // Zero cannot turn every command into an alert, and a huge value
        // cannot overflow.
        for (seconds, alerts) in [(0, false), (u64::MAX, false)] {
            let policy = Notifications {
                command_finished_after_seconds: seconds,
                ..Notifications::default()
            };
            assert_eq!(policy.alerts_for_command(999), alerts);
        }
        let off: Notifications = toml::from_str("command-finished = false").unwrap();
        assert!(!off.alerts_for_command(u64::MAX));
    }

    #[test]
    fn table_parses_defaults_and_rejects_unknown_keys() {
        let parsed: Notifications = toml::from_str("").unwrap();
        assert_eq!(parsed, Notifications::default());
        let parsed: Notifications = toml::from_str("from-output = false").unwrap();
        assert!(!parsed.from_output);
        assert!(toml::from_str::<Notifications>("from_output = false").is_err());
    }
}
