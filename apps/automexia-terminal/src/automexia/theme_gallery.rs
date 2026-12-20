//! Indexed theme metadata and saved selection, using the backend palette model.
use rio_backend::config::{
    colors::{ColorBuilder, Format},
    theme::{AppearanceTheme, Theme, ThemeError},
};
use serde::{Deserialize, Serialize};

pub const MAX_NAME_BYTES: usize = 64;
pub const MAX_LOCAL_THEMES: usize = 128;
pub const MAX_IMPORT_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeSelection {
    pub name: String,
    #[serde(deserialize_with = "deserialize_palette")]
    pub theme: Theme,
}

fn deserialize_palette<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Theme, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    let text = toml::to_string(&value).map_err(serde::de::Error::custom)?;
    Theme::parse_for_gallery(&text).map_err(serde::de::Error::custom)
}

impl ThemeSelection {
    pub fn is_valid(&self) -> bool {
        valid_name(&self.name) && self.theme.to_toml().is_ok()
    }
}

pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= MAX_NAME_BYTES
        && !name.chars().any(|ch| {
            ch.is_control()
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeSource {
    BuiltIn,
    Local,
    Configuration,
    Saved,
}

impl ThemeSource {
    pub fn label(self) -> &'static str {
        match self {
            Self::BuiltIn => "Built-in",
            Self::Local => "Local",
            Self::Configuration => "Configuration",
            Self::Saved => "Saved palette",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ValidationStatus {
    Valid,
    LowContrast,
    Invalid(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ThemeDescriptor {
    pub id: String,
    pub name: String,
    pub description: String,
    pub source: ThemeSource,
    pub appearance: AppearanceTheme,
    pub palette_preview: [[f32; 4]; 6],
    pub validation: ValidationStatus,
    pub theme: Option<Theme>,
}

impl ThemeDescriptor {
    pub fn parsed(
        id: String,
        name: String,
        description: String,
        source: ThemeSource,
        theme: Theme,
    ) -> Self {
        let colors = theme.colors;
        let contrast = text_contrast(&theme);
        Self {
            id,
            name,
            description,
            source,
            appearance: theme.appearance(),
            palette_preview: [
                colors.background.0,
                colors.blue,
                colors.cyan,
                colors.magenta,
                colors.green,
                colors.foreground,
            ],
            validation: if contrast >= 4.5 {
                ValidationStatus::Valid
            } else {
                ValidationStatus::LowContrast
            },
            theme: Some(theme),
        }
    }
    pub fn invalid(id: String, name: String, error: String) -> Self {
        Self {
            id,
            name,
            description: "Could not load this theme".into(),
            source: ThemeSource::Local,
            appearance: AppearanceTheme::Dark,
            palette_preview: [[0.0; 4]; 6],
            validation: ValidationStatus::Invalid(error),
            theme: None,
        }
    }
    pub fn selection(&self) -> Option<ThemeSelection> {
        Some(ThemeSelection {
            name: self.name.clone(),
            theme: self.theme.clone()?,
        })
    }
}

/// Compare painted text, including alpha, against normal and selected surfaces.
pub fn text_contrast(theme: &Theme) -> f32 {
    let c = theme.colors;
    let over = |fg: [f32; 4], bg: [f32; 4]| {
        [
            fg[0] * fg[3] + bg[0] * (1.0 - fg[3]),
            fg[1] * fg[3] + bg[1] * (1.0 - fg[3]),
            fg[2] * fg[3] + bg[2] * (1.0 - fg[3]),
            1.0,
        ]
    };
    let selected = over(c.selection_background, c.background.0);
    automexia_ui_model::contrast_ratio(over(c.foreground, c.background.0), c.background.0)
        .min(automexia_ui_model::contrast_ratio(
            over(c.selection_foreground, selected),
            selected,
        ))
}

pub fn builtins() -> Vec<ThemeDescriptor> {
    const BUILTINS: [(&str, &str, &str, &str); 8] = [
        (
            "aurora-night",
            "Aurora Night",
            "Indigo nights · cyan and violet",
            include_str!("../../../../themes/aurora-night.toml"),
        ),
        (
            "solar-dusk",
            "Solar Dusk",
            "Warm charcoal · amber and rose",
            include_str!("../../../../themes/solar-dusk.toml"),
        ),
        (
            "forest-operator",
            "Forest Operator",
            "Deep evergreen · mint and fern",
            include_str!("../../../../themes/forest-operator.toml"),
        ),
        (
            "arctic-glass",
            "Arctic Glass",
            "Slate blue · frosted silver",
            include_str!("../../../../themes/arctic-glass.toml"),
        ),
        (
            "arctic-day",
            "Arctic Day",
            "Soft daylight · crisp blue ink",
            include_str!("../../../../themes/arctic-day.toml"),
        ),
        (
            "obsidian-mist",
            "Obsidian Mist",
            "True black · soft natural tones",
            include_str!("../../../../themes/obsidian-mist.toml"),
        ),
        (
            "catppuccin-mocha",
            "Catppuccin Mocha",
            "Cozy dark · soothing pastels",
            include_str!("../../../../themes/catppuccin-mocha.toml"),
        ),
        (
            "catppuccin-latte",
            "Catppuccin Latte",
            "Creamy light · rich accents",
            include_str!("../../../../themes/catppuccin-latte.toml"),
        ),
    ];
    BUILTINS
        .into_iter()
        .map(
            |(id, name, description, source)| match Theme::parse_for_gallery(source) {
                Ok(theme) => ThemeDescriptor::parsed(
                    format!("builtin:{id}"),
                    name.into(),
                    description.into(),
                    ThemeSource::BuiltIn,
                    theme,
                ),
                Err(error) => ThemeDescriptor::invalid(
                    format!("builtin:{id}"),
                    name.into(),
                    error.to_string(),
                ),
            },
        )
        .collect()
}

/// The canonical palette keys also drive customization; no second color model.
pub fn editable_colors(theme: &Theme) -> Result<Vec<(String, [u8; 4])>, ThemeError> {
    let value = toml::Value::try_from(theme).map_err(|_| ThemeError::InvalidData)?;
    let colors = value
        .get("colors")
        .and_then(toml::Value::as_table)
        .ok_or(ThemeError::MissingColors)?;
    colors
        .iter()
        .map(|(key, value)| {
            let color = ColorBuilder::from_hex(
                value.as_str().ok_or(ThemeError::InvalidData)?.to_owned(),
                Format::SRGB0_1,
            )
            .map_err(|_| ThemeError::InvalidData)?
            .to_arr()
            .map(|channel| (channel * 255.0).round() as u8);
            Ok((key.clone(), color))
        })
        .collect()
}

pub fn edit_color(theme: &Theme, key: &str, color: [u8; 4]) -> Result<Theme, ThemeError> {
    let mut value = toml::Value::try_from(theme).map_err(|_| ThemeError::InvalidData)?;
    let entry = value
        .get_mut("colors")
        .and_then(|colors| colors.get_mut(key))
        .ok_or(ThemeError::UnknownField)?;
    let [r, g, b, a] = color;
    *entry = toml::Value::String(format!("#{r:02x}{g:02x}{b:02x}{a:02x}"));
    value.try_into().map_err(|_| ThemeError::InvalidData)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_tab_foregrounds_are_legible_on_their_palette() {
        for entry in builtins() {
            let colors = entry.selection().unwrap().theme.colors;
            for foreground in [colors.tabs, colors.tabs_active] {
                assert!(
                    automexia_ui_model::contrast_ratio(foreground, colors.background.0)
                        >= 4.5,
                    "{} supplies an unreadable tab foreground",
                    entry.name
                );
            }
        }
    }
    #[test]
    fn gallery_builtins_are_distinct_valid_and_legible() {
        let themes = builtins();
        assert_eq!(themes.len(), 8);
        assert_eq!(
            themes
                .iter()
                .filter(|t| t.appearance == AppearanceTheme::Light)
                .count(),
            2
        );
        for (index, descriptor) in themes.iter().enumerate() {
            assert_eq!(
                descriptor.validation,
                ValidationStatus::Valid,
                "{}",
                descriptor.name
            );
            let theme = descriptor.theme.as_ref().unwrap();
            assert!(
                automexia_ui_model::contrast_ratio(
                    theme.colors.selection_foreground,
                    theme.colors.selection_background
                ) >= 4.5
            );
            assert!(editable_colors(theme).unwrap().len() >= 30);
            assert!(themes[..index].iter().all(|other| other
                .theme
                .as_ref()
                .unwrap()
                .colors
                .background
                != theme.colors.background));
        }
    }
    #[test]
    fn obsidian_mist_is_true_black_and_deliberately_soft() {
        let descriptor = builtins()
            .into_iter()
            .find(|entry| entry.id == "builtin:obsidian-mist")
            .expect("Obsidian Mist is a built-in theme");
        assert_eq!(descriptor.appearance, AppearanceTheme::Dark);
        let colors = descriptor.theme.unwrap().colors;
        // Pure black lets an OLED panel switch its background pixels off.
        assert_eq!(colors.background.0, [0.0, 0.0, 0.0, 1.0]);
        let on_black = |ink| automexia_ui_model::contrast_ratio(ink, colors.background.0);
        // Comfortable to read, yet well below the glare of white on black.
        assert!((7.0..=11.0).contains(&on_black(colors.foreground)));
        assert!(on_black(colors.dim_foreground.unwrap()) >= 4.5);
        // ANSI black is a surface colour; every other palette ink stays legible
        // without any of them approaching white.
        for (name, ink) in [
            ("red", colors.red),
            ("green", colors.green),
            ("yellow", colors.yellow),
            ("blue", colors.blue),
            ("magenta", colors.magenta),
            ("cyan", colors.cyan),
            ("white", colors.white),
            ("light-black", colors.light_black),
            ("light-red", colors.light_red),
            ("light-green", colors.light_green),
            ("light-yellow", colors.light_yellow),
            ("light-blue", colors.light_blue),
            ("light-magenta", colors.light_magenta),
            ("light-cyan", colors.light_cyan),
            ("light-white", colors.light_white),
        ] {
            let ratio = on_black(ink);
            assert!(
                (4.5..=13.0).contains(&ratio),
                "{name} reads at {ratio:.2}:1 on black"
            );
        }
    }
    #[test]
    fn builtin_cursor_and_pane_focus_lines_stay_visible_on_their_background() {
        // Indicators carry no text, so the 3:1 non-text floor applies to them.
        for entry in builtins() {
            let colors = entry.theme.unwrap().colors;
            for (name, indicator) in [
                ("cursor", colors.cursor),
                ("vi-cursor", colors.vi_cursor),
                ("split-active", colors.split_active),
            ] {
                let ratio =
                    automexia_ui_model::contrast_ratio(indicator, colors.background.0);
                assert!(
                    ratio >= 3.0,
                    "{} {name} reads at {ratio:.2}:1 on its background",
                    entry.name
                );
            }
        }
    }
    fn catppuccin(id: &str) -> ThemeDescriptor {
        builtins()
            .into_iter()
            .find(|entry| entry.id == id)
            .unwrap_or_else(|| panic!("{id} is a built-in theme"))
    }
    /// `#rrggbb` of an opaque palette entry, so palette tests can quote the
    /// published Catppuccin hex values literally.
    fn hex(color: [f32; 4]) -> String {
        let [r, g, b, _] = color.map(|channel| (channel * 255.0).round() as u8);
        format!("#{r:02x}{g:02x}{b:02x}")
    }
    #[test]
    fn catppuccin_mocha_uses_the_official_dark_palette() {
        let descriptor = catppuccin("builtin:catppuccin-mocha");
        assert_eq!(descriptor.appearance, AppearanceTheme::Dark);
        let c = descriptor.theme.unwrap().colors;
        // Base, Text, Surface 1, Rosewater and Lavender, then the published
        // terminal mapping of the accents and their bright companions.
        assert_eq!(hex(c.background.0), "#1e1e2e");
        assert_eq!(hex(c.foreground), "#cdd6f4");
        assert_eq!(hex(c.cursor), "#f5e0dc");
        assert_eq!(hex(c.vi_cursor), "#b4befe");
        for (name, ink, official) in [
            ("black", c.black, "#45475a"),
            ("red", c.red, "#f38ba8"),
            ("green", c.green, "#a6e3a1"),
            ("yellow", c.yellow, "#f9e2af"),
            ("blue", c.blue, "#89b4fa"),
            ("magenta", c.magenta, "#f5c2e7"),
            ("cyan", c.cyan, "#94e2d5"),
            ("white", c.white, "#a6adc8"),
            ("light-red", c.light_red, "#f37799"),
            ("light-green", c.light_green, "#89d88b"),
            ("light-yellow", c.light_yellow, "#ebd391"),
            ("light-blue", c.light_blue, "#74a8fc"),
            ("light-magenta", c.light_magenta, "#f2aede"),
            ("light-cyan", c.light_cyan, "#6bd7ca"),
            ("light-white", c.light_white, "#bac2de"),
        ] {
            assert_eq!(hex(ink), official, "{name}");
        }
        // Bright black is the one deliberate departure: Overlay 2 instead of
        // Surface 2, so dim prompt text clears the readability floor.
        assert_eq!(hex(c.light_black), "#9399b2");
        // The selection is Overlay 2 at 20% over Base, flattened to an opaque color.
        assert_eq!(hex(c.selection_background), "#353749");
    }
    #[test]
    fn catppuccin_latte_uses_the_official_light_palette_with_readable_accents() {
        let descriptor = catppuccin("builtin:catppuccin-latte");
        assert_eq!(descriptor.appearance, AppearanceTheme::Light);
        let c = descriptor.theme.unwrap().colors;
        // Base, Text, Subtext 1 and the accents that already clear the floor
        // keep their official values; the rest are listed in the palette file.
        assert_eq!(hex(c.background.0), "#eff1f5");
        assert_eq!(hex(c.foreground), "#4c4f69");
        assert_eq!(hex(c.dim_foreground.unwrap()), "#5c5f77");
        assert_eq!(hex(c.black), "#5c5f77");
        assert_eq!(hex(c.red), "#d20f39");
        assert_eq!(hex(c.white), "#acb0be");
        assert_eq!(hex(c.light_white), "#bcc0cc");
        assert_eq!(hex(c.selection_background), "#d8dae1");
        assert_eq!(hex(c.split), "#ccd0da");
    }
    #[test]
    fn catppuccin_flavors_keep_every_accent_and_highlight_readable() {
        for id in ["builtin:catppuccin-mocha", "builtin:catppuccin-latte"] {
            let descriptor = catppuccin(id);
            let c = descriptor.theme.unwrap().colors;
            let on = |ink: [f32; 4], surface: [f32; 4]| {
                automexia_ui_model::contrast_ratio(ink, surface)
            };
            // Black and white are surface tones in a terminal palette; every
            // other ink, including bright black used for dim text, must read.
            for (name, ink) in [
                ("red", c.red),
                ("green", c.green),
                ("yellow", c.yellow),
                ("blue", c.blue),
                ("magenta", c.magenta),
                ("cyan", c.cyan),
                ("light-black", c.light_black),
                ("light-red", c.light_red),
                ("light-green", c.light_green),
                ("light-yellow", c.light_yellow),
                ("light-blue", c.light_blue),
                ("light-magenta", c.light_magenta),
                ("light-cyan", c.light_cyan),
                ("dim-foreground", c.dim_foreground.unwrap()),
            ] {
                let ratio = on(ink, c.background.0);
                assert!(
                    ratio >= 4.5,
                    "{} {name} reads at {ratio:.2}:1",
                    descriptor.name
                );
            }
            // Highlights carry text, so each pair clears the same floor.
            for (name, foreground, background) in [
                ("selection", c.selection_foreground, c.selection_background),
                (
                    "search match",
                    c.search_match_foreground,
                    c.search_match_background,
                ),
                (
                    "focused match",
                    c.search_focused_match_foreground,
                    c.search_focused_match_background,
                ),
                ("hint", c.hint_foreground, c.hint_background),
            ] {
                let ratio = on(foreground, background);
                assert!(
                    ratio >= 4.5,
                    "{} {name} reads at {ratio:.2}:1",
                    descriptor.name
                );
            }
        }
    }
    #[test]
    fn gallery_edits_copy_the_palette_and_preserve_exact_alpha() {
        let original = builtins().remove(0).theme.unwrap();
        let edited =
            edit_color(&original, "selection-background", [10, 20, 30, 128]).unwrap();
        assert_ne!(original, edited);
        assert_eq!(edited.colors.foreground, original.colors.foreground);
        assert_eq!(
            edited.colors.selection_background,
            [10.0 / 255.0, 20.0 / 255.0, 30.0 / 255.0, 128.0 / 255.0]
        );
        assert!(edit_color(&original, "unknown", [0; 4]).is_err());
        let transparent =
            edit_color(&original, "foreground", [255, 255, 255, 0]).unwrap();
        assert!(text_contrast(&transparent) < 4.5);
        for invalid in ["", " ", "bad\nname", "\u{202e}spoof"] {
            assert!(!valid_name(invalid));
        }
        assert!(!valid_name(&"a".repeat(MAX_NAME_BYTES + 1)));
    }
}
