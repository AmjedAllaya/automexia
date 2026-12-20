//! Host bindings for the first-party agent workspace extension.
//!
//! The extension lives in its own crate and knows nothing of this application.
//! This file is the whole of what the application says to it: which facts about
//! itself to hand over, where the extension's table of the configuration goes,
//! and the one registration the extension host accepts.
//!
//! The configuration keeps the extension's `[agents]` table as opaque data. The
//! extension reads it with its own strict schema each time a configuration is
//! applied. A table that does not fit leaves the workspace off and is reported
//! once, without failing the rest of the configuration. Panes read the
//! resulting settings from memory.

pub use automexia_agent_workspace::{ID, MANIFEST};

use std::sync::{Mutex, OnceLock};

use automexia_agent_workspace::integration::{
    settings_from_table, settings_to_table, HostFacts, Integration, Settings,
    SettingsHandle, TABLE,
};
use rio_backend::config::product;
use rio_backend::config::{Config, ConfigError};

use crate::automexia::extension_host::Registration;

/// The table of the configuration file called `name`, loaded fresh. Loading the
/// configuration assumes a configuration directory exists.
fn configuration_table(name: &str) -> Result<Option<toml::Table>, String> {
    if product::try_config_dir_path().is_none() {
        return Err("this machine has no configuration directory".to_owned());
    }
    let config = Config::try_load().map_err(|error| match error {
        ConfigError::ErrLoadingConfig(message)
        | ConfigError::ErrLoadingTheme(message) => message,
        ConfigError::PathNotFound => "the configuration file was not found".to_owned(),
    })?;
    Ok(config.extension_tables.get(name).cloned())
}

fn facts() -> HostFacts {
    HostFacts {
        config_home_env: product::CONFIG_HOME_ENV,
        application_id: product::APPLICATION_ID,
        executable_name: product::EXECUTABLE_NAME,
        config_dir: product::try_config_dir_path,
        terminal_width: crate::cli::terminal_width,
        configuration_table,
        present_help: crate::cli::present_help,
    }
}

fn shared_settings() -> &'static SettingsHandle {
    static SETTINGS: OnceLock<SettingsHandle> = OnceLock::new();
    SETTINGS.get_or_init(SettingsHandle::default)
}

/// The settings the extension reads from `config`. A table that does not fit
/// the extension's schema leaves the workspace off; the reason is returned so
/// the caller can report it.
fn settings_of(config: &Config) -> (Settings, Option<String>) {
    match settings_from_table(config.extension_tables.get(TABLE)) {
        Ok(settings) => (settings, None),
        Err(error) => (Settings::default(), Some(error.to_string())),
    }
}

/// Give the extension the configuration that was just applied. Cheap, so it
/// may run whenever a window or a reload applies a configuration. A problem
/// with the extension's table is logged when it first appears or changes, not
/// on every call.
pub fn publish_settings(config: &Config) {
    static REPORTED: Mutex<Option<String>> = Mutex::new(None);
    let (settings, problem) = settings_of(config);
    shared_settings().publish(settings);
    if let Ok(mut reported) = REPORTED.lock() {
        if *reported != problem {
            if let Some(problem) = &problem {
                tracing::warn!("{problem}; the agent workspace stays off");
            }
            *reported = problem;
        }
    }
}

/// The extension's table as the settings screen shows it: what the
/// configuration says, or the defaults when the table is absent or invalid.
pub fn settings_table(config: &Config) -> toml::Table {
    settings_to_table(settings_of(config).0)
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
    use automexia_agent_workspace::integration::ErrorMode;

    fn config(text: &str) -> Config {
        toml::from_str(text).expect("a configuration")
    }

    fn settings(enabled: bool, on_error: ErrorMode) -> SettingsHandle {
        SettingsHandle::new(Settings { enabled, on_error })
    }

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
    fn the_agents_table_of_the_configuration_reaches_the_extension() {
        assert_eq!(
            settings_of(&config("[agents]\nenabled = true\non-error = \"deny\"\n")),
            (
                Settings {
                    enabled: true,
                    on_error: ErrorMode::Deny
                },
                None
            )
        );
        assert_eq!(
            settings_of(&config("")),
            (Settings::default(), None),
            "a default installation is off"
        );
    }

    #[test]
    fn a_malformed_table_leaves_the_workspace_off_without_failing_the_rest() {
        let config = config("[agents]\nsurprise = 1\n[wsl]\nkeep-warm = false\n");
        let (settings, problem) = settings_of(&config);
        assert_eq!(settings, Settings::default());
        assert!(
            problem.is_some_and(|problem| problem.contains("surprise")),
            "the problem names the key"
        );
        assert!(!config.wsl.keep_warm, "the rest of the file still applies");
    }

    #[test]
    fn publishing_replaces_what_panes_see_and_a_bad_table_turns_it_off() {
        publish_settings(&config("[agents]\nenabled = true\n"));
        assert!(shared_settings().get().enabled);
        publish_settings(&config("[agents]\nenabled = 'maybe'\n"));
        assert!(!shared_settings().get().enabled, "invalid means off");
        publish_settings(&config(""));
        assert!(!shared_settings().get().enabled);
    }

    #[test]
    fn the_settings_screen_shows_the_configured_values_or_the_defaults() {
        let shown =
            settings_table(&config("[agents]\nenabled = true\non-error = \"deny\"\n"));
        assert_eq!(shown["enabled"].as_bool(), Some(true));
        assert_eq!(shown["on-error"].as_str(), Some("deny"));
        let defaults = settings_table(&config(""));
        assert_eq!(defaults["enabled"].as_bool(), Some(false));
        assert_eq!(defaults["on-error"].as_str(), Some("defer"));
        let invalid = settings_table(&config("[agents]\nsurprise = 1\n"));
        assert_eq!(invalid["enabled"].as_bool(), Some(false));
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
        let host = host_with(settings(true, ErrorMode::Deny));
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
        let host = host_with(settings(true, ErrorMode::Defer));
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
