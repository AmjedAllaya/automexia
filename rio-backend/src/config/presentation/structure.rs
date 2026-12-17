//! Switches for Automexia's output structure engine.
//!
//! The engine only recolors and emphasizes text that a program printed with the
//! terminal's default colors. It never changes the terminal's text, so copy,
//! search and scrollback keep the original bytes. Every switch defaults to on;
//! turn the master switch (`presentation.output-structure`) off to restore the
//! previous plain output, or turn off one family below.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct StructureAppearance {
    /// Headings, `Label:` keys, list items, bullets, action verbs, subjects
    /// and confirmation prompts.
    pub headings: bool,
    /// Numbers, sizes, durations, versions, paths, URLs, addresses,
    /// identifiers, timestamps, quoted text and flags.
    pub values: bool,
    /// Level words and glyphs: error, warning, success, info, debug.
    pub status: bool,
    /// Added, removed and hunk lines of a unified diff.
    pub diffs: bool,
    /// Draw headings, action verbs and status words in a heavier weight.
    pub emphasis: bool,
    /// Show zero counts quietly so non-zero counts stand out.
    pub dim_zero: bool,
    /// Mark a prompt for a password, passphrase, code or account name with an
    /// icon after the prompt. The icon is drawn over an empty cell and never
    /// changes the terminal's text. Needs `headings`.
    pub icons: bool,
}

impl Default for StructureAppearance {
    fn default() -> Self {
        Self {
            headings: true,
            values: true,
            status: true,
            diffs: true,
            emphasis: true,
            dim_zero: true,
            icons: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_enable_every_family() {
        let appearance = StructureAppearance::default();
        assert!(
            appearance.headings
                && appearance.values
                && appearance.status
                && appearance.diffs
                && appearance.emphasis
                && appearance.dim_zero
                && appearance.icons
        );
    }

    #[test]
    fn partial_config_keeps_other_defaults_and_round_trips() {
        let parsed: StructureAppearance =
            toml::from_str("values = false\nemphasis = false\nicons = false\n").unwrap();
        assert!(!parsed.values && !parsed.emphasis && !parsed.icons);
        assert!(parsed.headings && parsed.status && parsed.diffs && parsed.dim_zero);
        let encoded = toml::to_string(&parsed).unwrap();
        assert!(encoded.contains("dim-zero = true"));
        assert!(encoded.contains("icons = false"));
        assert_eq!(
            toml::from_str::<StructureAppearance>(&encoded).unwrap(),
            parsed
        );
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert!(toml::from_str::<StructureAppearance>("rainbow = true\n").is_err());
    }
}
