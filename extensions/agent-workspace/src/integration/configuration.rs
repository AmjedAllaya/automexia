//! The extension's table of the configuration file.
//!
//! The settings live in `[agents]`. The application keeps that table as
//! opaque data and hands it over; this module owns its schema. The schema is
//! strict, so a misspelt key is reported instead of silently ignored, and a
//! table that does not fit leaves the workspace off rather than failing the
//! whole configuration.

use std::fmt;

use serde::{Deserialize, Serialize};

use super::settings::Settings;
use crate::hook::ErrorMode;

/// The name of the table in the configuration file.
pub const TABLE: &str = "agents";

/// Why the `[agents]` table could not be read. The text names the problem so a
/// person can fix the file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConfigurationError(String);

impl fmt::Display for ConfigurationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "the [{TABLE}] table is not valid: {}", self.0)
    }
}

impl std::error::Error for ConfigurationError {}

/// `[agents]` as it is written in the file.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
struct Table {
    /// Make new panes known to the agent workspace.
    #[serde(default)]
    enabled: bool,
    /// What an agent's hook does when Automexia cannot be asked.
    #[serde(default)]
    on_error: ErrorMode,
    /// Save a copy of the project's files before each prompt.
    #[serde(default = "on")]
    checkpoints: bool,
    /// Show waiting approvals as cards in the Automexia window.
    #[serde(default = "on")]
    cards: bool,
}

/// `checkpoints` and `cards` are on when the file does not say.
fn on() -> bool {
    true
}

/// The settings `table` describes. An absent table is the default: off, and a
/// hook that defers to the agent's own prompt.
pub fn settings_from_table(
    table: Option<&toml::Table>,
) -> Result<Settings, ConfigurationError> {
    let Some(table) = table else {
        return Ok(Settings::default());
    };
    let parsed: Table = toml::Value::Table(table.clone()).try_into().map_err(
        |error: toml::de::Error| ConfigurationError(error.message().to_owned()),
    )?;
    Ok(Settings {
        enabled: parsed.enabled,
        on_error: parsed.on_error,
        checkpoints: parsed.checkpoints,
        cards: parsed.cards,
    })
}

/// `settings` as the table a configuration file would hold, for a screen that
/// shows or edits it.
pub fn settings_to_table(settings: Settings) -> toml::Table {
    let table = Table {
        enabled: settings.enabled,
        on_error: settings.on_error,
        checkpoints: settings.checkpoints,
        cards: settings.cards,
    };
    match toml::Value::try_from(table) {
        Ok(toml::Value::Table(table)) => table,
        _ => toml::Table::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table(text: &str) -> toml::Table {
        text.parse().unwrap()
    }

    fn parse(text: &str) -> Result<Settings, ConfigurationError> {
        settings_from_table(Some(&table(text)))
    }

    #[test]
    fn the_workspace_is_off_and_defers_by_default() {
        let absent = settings_from_table(None).unwrap();
        assert!(!absent.enabled);
        assert_eq!(absent.on_error, ErrorMode::Defer);
        assert!(absent.checkpoints, "on once the workspace is on");
        assert_eq!(parse("").unwrap(), absent, "an empty table is the default");
    }

    #[test]
    fn keys_are_kebab_case_and_mean_what_they_always_meant() {
        let settings = parse("enabled = true\non-error = \"deny\"").unwrap();
        assert!(settings.enabled);
        assert_eq!(settings.on_error, ErrorMode::Deny);
        assert_eq!(
            parse("on-error = \"defer\"").unwrap().on_error,
            ErrorMode::Defer
        );
        assert!(!parse("checkpoints = false").unwrap().checkpoints);
        assert!(settings.cards, "cards are on once the workspace is on");
        assert!(!parse("cards = false").unwrap().cards);
    }

    #[test]
    fn a_misspelt_or_unknown_key_is_reported_not_ignored() {
        for text in [
            "on_error = \"deny\"",
            "surprise = 1",
            "enabled = true\nextra = 'x'",
        ] {
            let error = parse(text).unwrap_err();
            assert!(
                error
                    .to_string()
                    .starts_with("the [agents] table is not valid:"),
                "{text}: {error}"
            );
        }
        assert!(parse("on-error = \"allow\"").is_err(), "unknown mode");
        assert!(parse("enabled = 'yes'").is_err(), "wrong type");
        assert!(parse("enabled = 1").is_err(), "a number is not a boolean");
    }

    #[test]
    fn an_invalid_table_names_the_offending_key() {
        let error = parse("surprise = 1").unwrap_err().to_string();
        assert!(error.contains("surprise"), "{error}");
    }

    #[test]
    fn the_table_round_trips_for_a_screen_that_shows_it() {
        for settings in [
            Settings::default(),
            Settings {
                enabled: true,
                on_error: ErrorMode::Deny,
                checkpoints: false,
                cards: false,
            },
        ] {
            let table = settings_to_table(settings);
            assert!(table.contains_key("enabled") && table.contains_key("on-error"));
            assert_eq!(settings_from_table(Some(&table)).unwrap(), settings);
        }
    }
}
