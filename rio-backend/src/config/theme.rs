use crate::config::colors::{ColorBuilder, Colors, Format};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// The bundled palette that completes a light theme which leaves colors out.
const LIGHT_BASE_THEME: &str = "arctic-day";

/// Colors with no fixed default: when left out they follow another color.
const DERIVED_COLOR_KEYS: [&str; 10] = [
    "dim-black",
    "dim-blue",
    "dim-cyan",
    "dim-foreground",
    "dim-green",
    "dim-magenta",
    "dim-red",
    "dim-white",
    "dim-yellow",
    "light-foreground",
];

/// Whether `key` names a color of the `[colors]` table.
pub(crate) fn is_color_key(key: &str) -> bool {
    DERIVED_COLOR_KEYS.contains(&key)
        || toml::Value::try_from(Colors::default())
            .is_ok_and(|colors| colors.get(key).is_some())
}

/// Rec. 709 brightness above one half is a light canvas, the rule programs are
/// told through `CSI ? 996 n`.
fn is_light(red: f64, green: f64, blue: f64) -> bool {
    0.2126 * red + 0.7152 * green + 0.0722 * blue > 0.5
}

fn light_base() -> &'static toml::Table {
    static BASE: OnceLock<toml::Table> = OnceLock::new();
    BASE.get_or_init(|| {
        super::builtin_themes::find(LIGHT_BASE_THEME)
            .and_then(|theme| theme.source.parse::<toml::Table>().ok())
            .and_then(|mut document| match document.remove("colors") {
                Some(toml::Value::Table(colors)) => Some(colors),
                _ => None,
            })
            .unwrap_or_default()
    })
}

/// Fill the colors a light palette leaves out from a light palette. The
/// established defaults are dark, so on a light background they would paint
/// white tab titles and near-white text. Dark palettes keep those defaults.
/// A missing or unreadable background is left for the decoder to handle.
pub(crate) fn complete_light_palette(colors: &mut toml::Value) {
    let Some(colors) = colors.as_table_mut() else {
        return;
    };
    let light = colors
        .get("background")
        .and_then(toml::Value::as_str)
        .and_then(|hex| ColorBuilder::from_hex(hex.to_owned(), Format::SRGB0_1).ok())
        .is_some_and(|color| is_light(color.red, color.green, color.blue));
    if !light {
        return;
    }
    for (key, value) in light_base() {
        if !DERIVED_COLOR_KEYS.contains(&key.as_str()) && !colors.contains_key(key) {
            colors.insert(key.clone(), value.clone());
        }
    }
}

#[derive(Default, Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct AdaptiveColors {
    #[serde(default = "Option::default", skip_serializing)]
    pub dark: Option<Colors>,
    #[serde(default = "Option::default", skip_serializing)]
    pub light: Option<Colors>,
}

#[derive(Default, Debug, Serialize, Deserialize, PartialEq, Clone)]
pub struct AdaptiveTheme {
    pub dark: String,
    pub light: String,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq)]
pub struct Theme {
    #[serde(default = "Colors::default")]
    pub colors: Colors,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeError {
    TooLarge,
    InvalidData,
    MissingColors,
    UnknownField,
}

impl std::fmt::Display for ThemeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::TooLarge => "Theme exceeds the file size limit.",
            Self::InvalidData => "Theme contains invalid TOML or color values.",
            Self::MissingColors => "Theme needs a [colors] table.",
            Self::UnknownField => "Theme contains an unknown color or section.",
        })
    }
}

impl std::error::Error for ThemeError {}

impl Theme {
    /// Pure counterpart of the existing named-theme loader. Colors a palette
    /// leaves out take the established defaults, or a light palette's colors on
    /// a light background. Unknown fields are ignored.
    pub fn parse(text: &str) -> Result<Self, ThemeError> {
        if text.len() as u64 > super::product::MAX_THEME_FILE_BYTES {
            return Err(ThemeError::TooLarge);
        }
        let mut document: toml::Value =
            toml::from_str(text).map_err(|_| ThemeError::InvalidData)?;
        if let Some(colors) = document.get_mut("colors") {
            complete_light_palette(colors);
        }
        document.try_into().map_err(|_| ThemeError::InvalidData)
    }

    /// Gallery imports must be actual palette documents, not a configuration
    /// file silently interpreted as a default palette. Decode the same Theme
    /// and Colors types; this only checks the document's accepted field names.
    pub fn parse_for_gallery(text: &str) -> Result<Self, ThemeError> {
        if text.len() as u64 > super::product::MAX_THEME_FILE_BYTES {
            return Err(ThemeError::TooLarge);
        }
        let mut value: toml::Value =
            toml::from_str(text).map_err(|_| ThemeError::InvalidData)?;
        let root = value.as_table().ok_or(ThemeError::InvalidData)?;
        if root.keys().any(|key| key != "colors") {
            return Err(ThemeError::UnknownField);
        }
        let colors = root
            .get("colors")
            .and_then(toml::Value::as_table)
            .ok_or(ThemeError::MissingColors)?;
        if colors.keys().any(|key| !is_color_key(key)) {
            return Err(ThemeError::UnknownField);
        }
        if let Some(colors) = value.get_mut("colors") {
            complete_light_palette(colors);
        }
        value.try_into().map_err(|_| ThemeError::InvalidData)
    }

    /// Canonical existing `[colors]` TOML, including explicitly configured alpha.
    pub fn to_toml(&self) -> Result<String, ThemeError> {
        toml::to_string(self).map_err(|_| ThemeError::InvalidData)
    }

    pub fn appearance(&self) -> AppearanceTheme {
        let [r, g, b, _] = self.colors.background.0;
        if is_light(r.into(), g.into(), b.into()) {
            AppearanceTheme::Light
        } else {
            AppearanceTheme::Dark
        }
    }
}

#[cfg(test)]
mod gallery_tests {
    use super::*;

    #[test]
    fn appearance_agrees_with_the_color_scheme_programs_are_told() {
        use crate::ansi::color_scheme::ColorScheme;
        // A theme is light or dark to the user (this gallery) and to programs
        // (`CSI ? 996 n`) by one rule. Sweep greys and the primaries.
        let mut samples: Vec<[f32; 3]> = (0..=20)
            .map(|step| {
                let level = step as f32 / 20.0;
                [level, level, level]
            })
            .collect();
        samples.extend([
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.98, 0.97, 0.94],
            [0.06, 0.07, 0.11],
        ]);
        for [r, g, b] in samples {
            let mut theme =
                Theme::parse_for_gallery("[colors]\nbackground = '#000000'\n").unwrap();
            theme.colors.background.0 = [r, g, b, 1.0];
            let scheme = ColorScheme::from_srgb([r, g, b]);
            let expected = match scheme {
                ColorScheme::Light => AppearanceTheme::Light,
                ColorScheme::Dark => AppearanceTheme::Dark,
            };
            assert_eq!(theme.appearance(), expected, "background {r} {g} {b}");
        }
    }

    #[test]
    fn gallery_reuses_partial_palette_defaults_and_canonical_hex_roundtrip() {
        let source = "[colors]\nbackground = '#101820'\nforeground = '#dfebf7'\nselection-background = '#abcdef80'\ndim-blue = '#123456'\n";
        let theme = Theme::parse_for_gallery(source).unwrap();
        assert_eq!(theme, Theme::parse(source).unwrap());
        let encoded = theme.to_toml().unwrap();
        assert!(encoded.contains("selection-background = \"#abcdef80\""));
        assert!(encoded.contains("dim-blue = \"#123456\""));
        assert!(!encoded.contains("dim-red"));
        assert_eq!(Theme::parse(&encoded).unwrap(), theme);
        assert_eq!(Theme::parse_for_gallery(&encoded).unwrap(), theme);
        assert_eq!(theme.appearance(), AppearanceTheme::Dark);
        assert_eq!(
            Theme::parse("[colors]\nbackground='#f6f8fc'")
                .unwrap()
                .appearance(),
            AppearanceTheme::Light
        );
    }

    #[test]
    fn gallery_rejects_invalid_documents_without_changing_legacy_loading() {
        for source in [
            "",
            "[fonts]\nsize=12",
            "[colors]\nforegound='#ffffff'",
            "[colors]\nforeground='not a color'",
        ] {
            assert!(Theme::parse_for_gallery(source).is_err());
        }
        assert!(Theme::parse("[legacy-metadata]\nauthor='Example'").is_ok());
        assert_eq!(
            Theme::parse(
                &" ".repeat(super::super::product::MAX_THEME_FILE_BYTES as usize + 1)
            ),
            Err(ThemeError::TooLarge)
        );
        let mut theme = Theme::default();
        theme.colors.red[0] = f32::NAN;
        assert_eq!(theme.to_toml(), Err(ThemeError::InvalidData));
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppearanceTheme {
    Dark,
    Light,
}

impl AppearanceTheme {
    #[cfg(feature = "rio-window")]
    pub fn to_window_theme(self) -> rio_window::window::Theme {
        match self {
            AppearanceTheme::Dark => rio_window::window::Theme::Dark,
            AppearanceTheme::Light => rio_window::window::Theme::Light,
        }
    }

    #[cfg(feature = "rio-window")]
    pub fn from_window_theme(theme: rio_window::window::Theme) -> Self {
        match theme {
            rio_window::window::Theme::Light => AppearanceTheme::Light,
            rio_window::window::Theme::Dark => AppearanceTheme::Dark,
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            AppearanceTheme::Dark => AppearanceTheme::Light,
            AppearanceTheme::Light => AppearanceTheme::Dark,
        }
    }
}
