//! Colour scheme reports: `CSI ? 996 n` queries, `CSI ? 997 ; Ps n` replies and
//! DEC private mode 2031 notifications.
//!
//! A program that draws with a light or dark palette asks the terminal which
//! one suits its background. The terminal reports its own scheme and, while
//! mode 2031 is set, reports again whenever the scheme changes. The scheme is
//! owned by the host (it knows the palette in effect); this module only holds
//! the vocabulary and the classification, so every host answers the same way.

/// Whether the terminal's default background is light or dark.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
pub enum ColorScheme {
    /// Light text on a dark background.
    Dark,
    /// Dark text on a light background.
    Light,
}

/// Perceived brightness above which the background counts as light.
const LIGHT_ABOVE: f32 = 0.5;

impl ColorScheme {
    /// Classify a background colour given as sRGB channels in `0.0..=1.0`.
    ///
    /// The scheme is light when the Rec. 709 weighted brightness of the channels
    /// exceeds one half. This is the same rule Automexia's theme gallery uses for
    /// a theme's light or dark appearance, so a theme is described the same way
    /// to the user and to the programs that ask.
    ///
    /// Channels are clamped, and a non-finite channel counts as 0.0, so any
    /// input yields a scheme.
    pub fn from_srgb(rgb: [f32; 3]) -> Self {
        let channel = |value: f32| {
            if value.is_finite() {
                value.clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let brightness = 0.2126 * channel(rgb[0])
            + 0.7152 * channel(rgb[1])
            + 0.0722 * channel(rgb[2]);
        if brightness > LIGHT_ABOVE {
            Self::Light
        } else {
            Self::Dark
        }
    }

    /// The `CSI ? 997 ; Ps n` report for this scheme: `1` is dark, `2` is light.
    pub const fn report(self) -> &'static str {
        match self {
            Self::Dark => "\x1b[?997;1n",
            Self::Light => "\x1b[?997;2n",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn report_uses_the_documented_parameters() {
        assert_eq!(ColorScheme::Dark.report(), "\x1b[?997;1n");
        assert_eq!(ColorScheme::Light.report(), "\x1b[?997;2n");
    }

    #[test]
    fn extremes_and_typical_themes_classify_as_expected() {
        assert_eq!(ColorScheme::from_srgb([0.0, 0.0, 0.0]), ColorScheme::Dark);
        assert_eq!(ColorScheme::from_srgb([1.0, 1.0, 1.0]), ColorScheme::Light);
        // A near-black editor background and a paper-white one.
        assert_eq!(
            ColorScheme::from_srgb([0.11, 0.12, 0.15]),
            ColorScheme::Dark
        );
        assert_eq!(
            ColorScheme::from_srgb([0.98, 0.97, 0.94]),
            ColorScheme::Light
        );
    }

    #[test]
    fn the_boundary_is_exactly_one_half_and_exclusive() {
        // Exactly one half is dark, matching the theme gallery's rule.
        assert_eq!(ColorScheme::from_srgb([0.5, 0.5, 0.5]), ColorScheme::Dark);
        assert_eq!(
            ColorScheme::from_srgb([0.51, 0.51, 0.51]),
            ColorScheme::Light
        );
        assert_eq!(
            ColorScheme::from_srgb([0.49, 0.49, 0.49]),
            ColorScheme::Dark
        );
    }

    #[test]
    fn saturated_colours_use_luminance_not_the_largest_channel() {
        // Pure blue is a full channel but dark to the eye.
        assert_eq!(ColorScheme::from_srgb([0.0, 0.0, 1.0]), ColorScheme::Dark);
        // Pure green carries most of the luminance.
        assert_eq!(ColorScheme::from_srgb([0.0, 1.0, 0.0]), ColorScheme::Light);
    }

    #[test]
    fn out_of_range_and_non_finite_channels_still_give_a_scheme() {
        assert_eq!(ColorScheme::from_srgb([2.0, 2.0, 2.0]), ColorScheme::Light);
        assert_eq!(
            ColorScheme::from_srgb([-1.0, -1.0, -1.0]),
            ColorScheme::Dark
        );
        assert_eq!(
            ColorScheme::from_srgb([f32::NAN, f32::INFINITY, f32::NEG_INFINITY]),
            ColorScheme::Dark
        );
    }
}
