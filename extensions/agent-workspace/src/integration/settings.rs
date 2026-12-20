//! The settings the extension runs with.
//!
//! The application owns where settings come from and publishes them here. A
//! pane reads the latest published value from memory; nothing on that path
//! touches a file.

use std::sync::{Arc, RwLock};

use crate::hook::ErrorMode;

/// The user's choices for the workspace.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Settings {
    /// Whether new panes report to the workspace. Off until the user says so.
    pub enabled: bool,
    /// What a hook does when Automexia cannot be asked: leave the decision to
    /// the agent's own prompt, or refuse the tool call.
    pub on_error: ErrorMode,
}

impl Settings {
    /// These settings with the person's explicit extension switch applied.
    ///
    /// Turning the extension on or off from the extension list is a deliberate
    /// choice, so it wins over `enabled` in the configuration. With no choice
    /// (`None`), the configuration decides, which keeps every configuration
    /// written before the extension had a switch working as it did. The switch
    /// never changes `on_error`.
    #[must_use]
    pub fn with_switch(self, switch: Option<bool>) -> Self {
        Self {
            enabled: switch.unwrap_or(self.enabled),
            ..self
        }
    }
}

/// A shared, cheaply readable copy of the current [`Settings`].
///
/// Clones see the same value, so the application can keep one clone to publish
/// into while the extension keeps another to read from.
#[derive(Clone, Debug, Default)]
pub struct SettingsHandle {
    current: Arc<RwLock<Settings>>,
}

impl SettingsHandle {
    pub fn new(settings: Settings) -> Self {
        Self {
            current: Arc::new(RwLock::new(settings)),
        }
    }

    /// The latest published settings. If another thread panicked while
    /// publishing, the safe answer is the default: the workspace stays off.
    pub fn get(&self) -> Settings {
        self.current
            .read()
            .map_or_else(|_| Settings::default(), |settings| *settings)
    }

    /// Replace the settings every clone sees.
    pub fn publish(&self, settings: Settings) {
        if let Ok(mut current) = self.current.write() {
            *current = settings;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_default_installation_is_off_and_defers() {
        let settings = Settings::default();
        assert!(!settings.enabled);
        assert_eq!(settings.on_error, ErrorMode::Defer);
    }

    #[test]
    fn an_explicit_switch_wins_and_no_switch_leaves_the_configuration_alone() {
        let configured_on = Settings {
            enabled: true,
            on_error: ErrorMode::Deny,
        };
        let configured_off = Settings {
            enabled: false,
            on_error: ErrorMode::Deny,
        };
        assert_eq!(configured_on.with_switch(None), configured_on);
        assert_eq!(configured_off.with_switch(None), configured_off);
        assert_eq!(
            configured_on.with_switch(Some(false)),
            Settings {
                enabled: false,
                on_error: ErrorMode::Deny
            },
            "turning it off in the extension list beats `enabled = true`"
        );
        assert_eq!(
            configured_off.with_switch(Some(true)),
            Settings {
                enabled: true,
                on_error: ErrorMode::Deny
            },
            "turning it on keeps the configured `on-error`"
        );
    }

    #[test]
    fn a_published_value_is_seen_by_every_clone() {
        let reader = SettingsHandle::default();
        let writer = reader.clone();
        assert!(!reader.get().enabled);
        writer.publish(Settings {
            enabled: true,
            on_error: ErrorMode::Deny,
        });
        assert_eq!(
            reader.get(),
            Settings {
                enabled: true,
                on_error: ErrorMode::Deny
            }
        );
    }

    #[test]
    fn a_poisoned_lock_leaves_the_workspace_off() {
        let handle = SettingsHandle::new(Settings {
            enabled: true,
            on_error: ErrorMode::Defer,
        });
        let poisoner = handle.clone();
        let _ = std::thread::spawn(move || {
            let _guard = poisoner.current.write().unwrap();
            panic!("poison the lock");
        })
        .join();
        assert_eq!(handle.get(), Settings::default());
        handle.publish(Settings {
            enabled: true,
            on_error: ErrorMode::Deny,
        });
        assert_eq!(handle.get(), Settings::default(), "never half-updated");
    }
}
