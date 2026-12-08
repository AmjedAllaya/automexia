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
}

impl Default for Notifications {
    fn default() -> Self {
        Notifications {
            from_output: default_from_output(),
        }
    }
}

fn default_from_output() -> bool {
    true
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

        let disabled = Notifications { from_output: false };
        for focus in [Some(false), Some(true), None] {
            assert!(!admits_output_notification(&disabled, focus));
        }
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
