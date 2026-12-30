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
//!
//! Like every first-party extension, the workspace is listed in the extension
//! catalog and has an on/off switch there (the install markers in
//! `automexia/state.rs`). The person's explicit choice wins; with none,
//! `[agents] enabled` decides, so a configuration written before the switch
//! existed keeps working. The switch is read when a configuration is applied
//! and when the switch changes, never when a pane is created.

pub use automexia_agent_workspace::{ID, MANIFEST};

use std::sync::{Mutex, OnceLock};

pub use automexia_agent_workspace::handoff::{command_report, FinishedCommand};
pub(crate) use automexia_agent_workspace::integration::TABLE;
use automexia_agent_workspace::integration::{
    settings_from_table, settings_to_table, HostFacts, Integration, Settings,
    SettingsHandle,
};
use rio_backend::config::product;
use rio_backend::config::{Config, ConfigError};

use crate::automexia::extension_host::Registration;
use crate::automexia::state;

/// The table of the configuration file called `name`, loaded fresh. Loading the
/// configuration assumes a configuration directory exists.
fn configuration_table(name: &str) -> Result<Option<toml::Table>, String> {
    if product::try_config_dir_path().is_none() {
        return Err("this machine has no configuration directory".to_owned());
    }
    let config = match Config::try_load_settings() {
        Ok(config) => config,
        // No configuration file means no table: the defaults apply, as they do
        // when the application itself starts without one.
        Err(ConfigError::PathNotFound) => return Ok(None),
        Err(
            ConfigError::ErrLoadingConfig(message)
            | ConfigError::ErrLoadingTheme(message),
        ) => return Err(message),
    };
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
        extension_switch,
        present_help: crate::cli::present_help,
    }
}

/// The person's explicit choice in the extension list, if they made one.
fn extension_switch() -> Option<bool> {
    state::explicit_choice(&MANIFEST)
}

fn shared_settings() -> &'static SettingsHandle {
    static SETTINGS: OnceLock<SettingsHandle> = OnceLock::new();
    SETTINGS.get_or_init(SettingsHandle::default)
}

/// Why the extension would not use `table` as its `[agents]` table, if it would
/// not.
pub(crate) fn table_problem(table: &toml::Table) -> Option<String> {
    settings_from_table(Some(table))
        .err()
        .map(|error| error.to_string())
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

/// What the configuration said when it was last applied, and whether the
/// extension's table was readable. Kept so a change of the switch can be
/// applied without reading the configuration again.
static APPLIED: Mutex<Option<(Settings, bool)>> = Mutex::new(None);

/// The settings panes should see. A table that could not be read leaves the
/// workspace off whatever the switch says; otherwise the person's explicit
/// choice wins over the configuration.
fn effective(configured: Settings, readable: bool, switch: Option<bool>) -> Settings {
    if readable {
        configured.with_switch(switch)
    } else {
        configured
    }
}

/// Apply `config` and `switch` to `handle`. Returns what the configuration said
/// and whether the extension's table was readable.
fn publish_into(
    handle: &SettingsHandle,
    config: &Config,
    switch: Option<bool>,
) -> (Settings, bool) {
    static REPORTED: Mutex<Option<String>> = Mutex::new(None);
    let (settings, problem) = settings_of(config);
    let readable = problem.is_none();
    handle.publish(effective(settings, readable, switch));
    if let Ok(mut reported) = REPORTED.lock() {
        if *reported != problem {
            if let Some(problem) = &problem {
                tracing::warn!("{problem}; the agent workspace stays off");
            }
            *reported = problem;
        }
    }
    (settings, readable)
}

/// Give the extension the configuration that was just applied. Cheap, so it
/// may run whenever a window or a reload applies a configuration. It reads the
/// person's choice from the extension list once, here, so panes never touch a
/// file. A problem with the extension's table is logged when it first appears
/// or changes, not on every call.
pub fn publish_settings(config: &Config) {
    let applied = publish_into(shared_settings(), config, extension_switch());
    if let Ok(mut last) = APPLIED.lock() {
        *last = Some(applied);
    }
}

/// The person turned the extension on or off in the extension list: panes
/// created from now on follow the new choice. Does nothing before the first
/// configuration has been applied, because that application reads the choice
/// too.
pub fn refresh() {
    let applied = APPLIED.lock().ok().and_then(|applied| *applied);
    if let Some((configured, readable)) = applied {
        shared_settings().publish(effective(configured, readable, extension_switch()));
    }
}

/// Whether the configuration turns the workspace on for someone who never used
/// the switch, so the extension list can show it as on. Reads the
/// configuration, so it belongs on a worker thread.
pub fn enabled_by_configuration() -> bool {
    extension_switch().is_none()
        && facts()
            .configured_settings()
            .is_ok_and(|settings| settings.enabled)
}

/// The extension's table as the settings screen shows it: what the
/// configuration says, or the defaults when the table is absent or invalid.
pub fn settings_table(config: &Config) -> toml::Table {
    settings_to_table(settings_of(config).0)
}

/// The one instance of the extension this application holds.
fn shared_integration() -> &'static Integration {
    static INTEGRATION: OnceLock<Integration> = OnceLock::new();
    INTEGRATION.get_or_init(|| Integration::new(facts(), shared_settings().clone()))
}

/// Whether an agent reported that it works in the pane `route_id`.
pub fn runs_agent(route_id: usize) -> bool {
    shared_integration().agent_in_pane(route_id).is_some()
}

/// The extension's offer to the extension host.
pub fn registration() -> Registration {
    registration_of(shared_integration().clone())
}

#[cfg(test)]
fn registration_with(facts: HostFacts, settings: SettingsHandle) -> Registration {
    registration_of(Integration::new(facts, settings))
}

fn registration_of(integration: Integration) -> Registration {
    Registration {
        extension_id: ID,
        environment: Some(integration.environment_provider()),
        command: Some(integration.command_provider()),
        decisions: Some(integration.decision_provider()),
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
        SettingsHandle::new(Settings {
            enabled,
            on_error,
            ..Settings::default()
        })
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
                "AUTOMEXIA_AGENT_CHECKPOINTS",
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
                    on_error: ErrorMode::Deny,
                    checkpoints: true,
                    cards: true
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
        let handle = SettingsHandle::default();
        publish_into(&handle, &config("[agents]\nenabled = true\n"), None);
        assert!(handle.get().enabled);
        publish_into(&handle, &config("[agents]\nenabled = 'maybe'\n"), None);
        assert!(!handle.get().enabled, "invalid means off");
        publish_into(&handle, &config(""), None);
        assert!(!handle.get().enabled);
    }

    #[test]
    fn the_extension_list_switch_wins_and_the_configuration_decides_without_one() {
        let handle = SettingsHandle::default();
        let enabled = config("[agents]\nenabled = true\non-error = \"deny\"\n");
        let absent = config("");

        publish_into(&handle, &enabled, None);
        assert!(handle.get().enabled, "an older configuration keeps working");
        publish_into(&handle, &enabled, Some(false));
        assert!(
            !handle.get().enabled,
            "turned off in the list beats the file"
        );
        assert_eq!(handle.get().on_error, ErrorMode::Deny, "on-error is kept");

        publish_into(&handle, &absent, None);
        assert!(!handle.get().enabled, "a default installation is off");
        publish_into(&handle, &absent, Some(true));
        assert!(
            handle.get().enabled,
            "turned on in the list needs no file edit"
        );
    }

    #[test]
    fn a_table_that_cannot_be_read_stays_off_even_when_the_list_says_on() {
        let handle = SettingsHandle::default();
        let (configured, readable) =
            publish_into(&handle, &config("[agents]\nsurprise = 1\n"), Some(true));
        assert!(!readable);
        assert_eq!(configured, Settings::default());
        assert!(!handle.get().enabled);
        assert_eq!(
            effective(configured, readable, Some(true)),
            Settings::default()
        );
    }

    #[test]
    fn following_the_list_again_needs_only_what_the_last_configuration_said() {
        let on = Settings {
            enabled: true,
            on_error: ErrorMode::Defer,
            ..Settings::default()
        };
        assert_eq!(effective(on, true, None), on);
        assert!(!effective(on, true, Some(false)).enabled);
        assert!(effective(Settings::default(), true, Some(true)).enabled);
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
            "AUTOMEXIA_AGENT_CHECKPOINTS",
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
