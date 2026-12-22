//! Bounded vertical space between commands. Missing fields add nothing.
//!
//! Space is counted in whole terminal lines because every grid renderer places
//! rows on one cell height. `line-height` adjusts the lines themselves.
use serde::{Deserialize, Serialize};

/// Blank lines for one gap, small enough that a prompt cannot fill a pane.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpacingLines(u8);

impl SpacingLines {
    pub const MAX: u8 = 4;

    pub fn new(lines: u8) -> Option<Self> {
        (lines <= Self::MAX).then_some(Self(lines))
    }

    pub fn get(self) -> u8 {
        self.0
    }
}

impl Serialize for SpacingLines {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(self.0)
    }
}

impl<'de> Deserialize<'de> for SpacingLines {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        u8::try_from(i64::deserialize(d)?)
            .ok()
            .and_then(Self::new)
            .ok_or_else(|| {
                serde::de::Error::custom(format_args!(
                    "spacing must be 0 to {} lines",
                    Self::MAX
                ))
            })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields, rename_all = "kebab-case")]
pub struct CommandSpacing {
    /// Above each prompt, between it and the previous command.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub between_commands: Option<SpacingLines>,
    /// Between the information bar and the path and input lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub below_information_bar: Option<SpacingLines>,
    /// Between a command's output and its completion time and result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub above_timestamp: Option<SpacingLines>,
}

impl CommandSpacing {
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }

    pub fn overlay(self, base: &mut Self) {
        if self.between_commands.is_some() {
            base.between_commands = self.between_commands;
        }
        if self.below_information_bar.is_some() {
            base.below_information_bar = self.below_information_bar;
        }
        if self.above_timestamp.is_some() {
            base.above_timestamp = self.above_timestamp;
        }
    }

    pub fn between_commands(self) -> usize {
        Self::lines(self.between_commands)
    }

    pub fn below_information_bar(self) -> usize {
        Self::lines(self.below_information_bar)
    }

    pub fn above_timestamp(self) -> usize {
        Self::lines(self.above_timestamp)
    }

    /// Whether no gap would add a display line.
    pub fn is_zero(self) -> bool {
        self.between_commands() == 0
            && self.below_information_bar() == 0
            && self.above_timestamp() == 0
    }

    fn lines(value: Option<SpacingLines>) -> usize {
        value.map_or(0, |lines| usize::from(lines.get()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_spacing_defaults_to_no_added_lines_and_writes_nothing() {
        let spacing = CommandSpacing::default();
        assert!(spacing.is_empty() && spacing.is_zero());
        assert_eq!(toml::to_string(&spacing).unwrap(), "");
    }

    #[test]
    fn command_spacing_round_trips_every_bounded_value() {
        for lines in 0..=SpacingLines::MAX {
            let source = format!(
                "between-commands = {lines}\nbelow-information-bar = {lines}\nabove-timestamp = {lines}\n"
            );
            let parsed: CommandSpacing = toml::from_str(&source).unwrap();
            assert_eq!(parsed.between_commands(), usize::from(lines));
            assert_eq!(parsed.below_information_bar(), usize::from(lines));
            assert_eq!(parsed.above_timestamp(), usize::from(lines));
            assert_eq!(parsed.is_zero(), lines == 0);
            assert_eq!(toml::to_string(&parsed).unwrap(), source);
        }
    }

    #[test]
    fn command_spacing_rejects_out_of_range_fractional_and_unknown_input() {
        for source in [
            "between-commands = 5",
            "between-commands = -1",
            "between-commands = 256",
            "between-commands = 1.5",
            "between-commands = '1'",
            "between-command = 1",
        ] {
            assert!(
                toml::from_str::<CommandSpacing>(source).is_err(),
                "{source} must be rejected"
            );
        }
    }

    #[test]
    fn command_spacing_overlay_keeps_unset_configured_values() {
        let mut base: CommandSpacing =
            toml::from_str("between-commands = 2\nabove-timestamp = 1").unwrap();
        let choice: CommandSpacing =
            toml::from_str("between-commands = 0\nbelow-information-bar = 3").unwrap();
        choice.overlay(&mut base);
        assert_eq!(base.between_commands(), 0);
        assert_eq!(base.below_information_bar(), 3);
        assert_eq!(base.above_timestamp(), 1);
    }
}
