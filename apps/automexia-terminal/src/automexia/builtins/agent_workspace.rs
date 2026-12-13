//! Host bindings for the first-party agent workspace extension.
//!
//! The extension lives in its own crate and knows nothing of this application.
//! This file is the whole of what the application says to it: which facts about
//! itself to hand over, where the user's settings go, and the one registration
//! the extension host accepts.
//!
//! Until the extension reads its own settings table, the application copies
//! the `[agents]` section of the configuration into the extension each time a
//! configuration is applied. Panes read that copy from memory.

pub use automexia_agent_workspace::{ID, MANIFEST};

use std::sync::OnceLock;

use automexia_agent_workspace::integration::{
    ErrorMode, HostFacts, Integration, Settings, SettingsHandle,
};
use rio_backend::config::agents::{AgentErrorMode, Agents};
use rio_backend::config::product;

use crate::automexia::extension_host::Registration;

/// Whether the configuration turns the workspace on, or `None` when it cannot
/// be read. Loading the configuration assumes a configuration directory exists.
fn configured_enabled() -> Option<bool> {
    product::try_config_dir_path()
        .and_then(|_| rio_backend::config::Config::try_load().ok())
        .map(|config| config.agents.enabled)
}

fn facts() -> HostFacts {
    HostFacts {
        config_home_env: product::CONFIG_HOME_ENV,
        application_id: product::APPLICATION_ID,
        executable_name: product::EXECUTABLE_NAME,
        config_dir: product::try_config_dir_path,
        terminal_width: crate::cli::terminal_width,
        configured_enabled,
        present_help: crate::cli::present_help,
    }
}

fn settings_from(agents: &Agents) -> Settings {
    Settings {
        enabled: agents.enabled,
        on_error: match agents.on_error {
            AgentErrorMode::Defer => ErrorMode::Defer,
            AgentErrorMode::Deny => ErrorMode::Deny,
        },
    }
}

fn shared_settings() -> &'static SettingsHandle {
    static SETTINGS: OnceLock<SettingsHandle> = OnceLock::new();
    SETTINGS.get_or_init(SettingsHandle::default)
}

/// Give the extension the `[agents]` settings of the configuration that was
/// just applied. Cheap and lock-light, so it may run whenever a window or a
/// reload applies a configuration.
pub fn publish_settings(agents: &Agents) {
    shared_settings().publish(settings_from(agents));
}

/// The extension's offer to the extension host.
pub fn registration() -> Registration {
    registration_with(facts(), shared_settings().clone())
}

fn registration_with(facts: HostFacts, settings: SettingsHandle) -> Registration {
    let integration = Integration::new(facts, settings);
    Registration {
        extension_id: ID,
        environment: Some(integration.environment_provider()),
        command: Some(integration.command_provider()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automexia::extension_host::ExtensionHost;

    fn variable<'a>(environment: &'a [(String, String)], name: &str) -> Option<&'a str> {
        environment
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    fn host_with(settings: SettingsHandle) -> ExtensionHost {
        ExtensionHost::new(vec![registration_with(facts(), settings)])
            .expect("the agent workspace registration is valid")
    }

    #[test]
    fn the_registration_is_accepted_by_the_extension_host() {
        let host = host_with(SettingsHandle::default());
        let names: Vec<_> = host.commands().map(|surface| surface.name).collect();
        assert_eq!(names, ["agent"]);
        let assigned: Vec<_> = host.assigned_variable_names().collect();
        assert_eq!(
            assigned,
            [
                "AUTOMEXIA_AGENT_SPOOL",
                "AUTOMEXIA_AGENT_PANE",
                "AUTOMEXIA_AGENT_ON_ERROR",
                "AUTOMEXIA_AGENT_CLI"
            ]
        );
    }

    #[test]
    fn the_settings_of_the_configuration_reach_the_extension() {
        let handle = SettingsHandle::default();
        assert!(!handle.get().enabled);
        handle.publish(settings_from(&Agents {
            enabled: true,
            on_error: AgentErrorMode::Deny,
        }));
        assert_eq!(
            handle.get(),
            Settings {
                enabled: true,
                on_error: ErrorMode::Deny
            }
        );
        handle.publish(settings_from(&Agents::default()));
        assert_eq!(handle.get(), Settings::default());
    }

    #[test]
    fn a_disabled_workspace_changes_no_pane() {
        let host = host_with(SettingsHandle::default());
        let mut environment = vec![("KEEP".to_owned(), "1".to_owned())];
        host.apply_pane_environment(1, &mut environment, Some("X/p"), true);
        assert_eq!(environment, vec![("KEEP".to_owned(), "1".to_owned())]);
    }

    #[test]
    fn an_enabled_workspace_gives_the_pane_what_an_installed_hook_needs() {
        let handle = SettingsHandle::new(settings_from(&Agents {
            enabled: true,
            on_error: AgentErrorMode::Deny,
        }));
        let host = host_with(handle);
        let mut environment = vec![("KEEP".to_owned(), "1".to_owned())];
        host.apply_pane_environment(5, &mut environment, None, false);
        assert_eq!(variable(&environment, "KEEP"), Some("1"));
        assert_eq!(
            variable(&environment, "AUTOMEXIA_AGENT_ON_ERROR"),
            Some("deny")
        );
        assert!(variable(&environment, "AUTOMEXIA_AGENT_SPOOL").is_some());
        assert!(variable(&environment, "AUTOMEXIA_AGENT_PANE")
            .is_some_and(|pane| pane.ends_with("-5")));
        assert_eq!(
            variable(&environment, "WSLENV"),
            None,
            "WSLENV is a Windows concern"
        );
    }

    #[test]
    fn on_windows_the_pane_also_forwards_the_variables_into_wsl() {
        let handle = SettingsHandle::new(settings_from(&Agents {
            enabled: true,
            on_error: AgentErrorMode::Defer,
        }));
        let host = host_with(handle);
        let mut environment = Vec::new();
        host.apply_pane_environment(2, &mut environment, Some("EXISTING/p"), true);
        let wslenv = variable(&environment, "WSLENV").expect("WSLENV");
        let parts: Vec<_> = wslenv.split(':').collect();
        assert_eq!(parts[0], "EXISTING/p", "the user's entries stay first");
        for expected in [
            "AUTOMEXIA_AGENT_SPOOL/p",
            "AUTOMEXIA_AGENT_CLI/p",
            "AUTOMEXIA_AGENT_PANE",
            "AUTOMEXIA_AGENT_ON_ERROR",
            "AUTOMEXIA_AGENT_DEBUG",
        ] {
            assert!(
                parts.contains(&expected),
                "{expected} missing from {wslenv}"
            );
        }
        assert!(
            !parts.iter().any(|part| part.ends_with("/u")),
            "a /u flag would stop the variable reaching a Windows hook started from WSL"
        );
    }

    #[test]
    fn startup_clears_what_an_outer_pane_left_but_not_the_users_debug_switch() {
        let host = host_with(SettingsHandle::default());
        let names: Vec<_> = host.assigned_variable_names().collect();
        assert!(names.contains(&"AUTOMEXIA_AGENT_SPOOL"));
        assert!(
            !names.contains(&"AUTOMEXIA_AGENT_DEBUG"),
            "the debug switch belongs to the user"
        );
    }
}
