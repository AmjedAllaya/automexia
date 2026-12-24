//! Indexed theme metadata and saved selection, using the backend palette model.
use rio_backend::config::{
    builtin_themes::BUILTIN_THEMES,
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

/// The saved palette is read leniently, unlike an import: it sits inside the
/// preferences file, so a color added by a newer version must not make an older
/// one discard every saved setting.
fn deserialize_palette<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Theme, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    if value
        .get("colors")
        .and_then(toml::Value::as_table)
        .is_none()
    {
        return Err(serde::de::Error::custom(ThemeError::MissingColors));
    }
    let text = toml::to_string(&value).map_err(serde::de::Error::custom)?;
    Theme::parse(&text).map_err(serde::de::Error::custom)
}

impl ThemeSelection {
    pub fn is_valid(&self) -> bool {
        valid_name(&self.name) && self.theme.to_toml().is_ok()
    }
}

pub fn valid_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name.len() <= MAX_NAME_BYTES
        && !name.chars().any(automexia_text::is_forbidden)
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
    BUILTIN_THEMES
        .iter()
        .map(|builtin| {
            let id = format!("builtin:{}", builtin.id);
            match Theme::parse_for_gallery(builtin.source) {
                Ok(theme) => ThemeDescriptor::parsed(
                    id,
                    builtin.name.into(),
                    builtin.description.into(),
                    ThemeSource::BuiltIn,
                    theme,
                ),
                Err(error) => {
                    ThemeDescriptor::invalid(id, builtin.name.into(), error.to_string())
                }
            }
        })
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
    fn a_saved_palette_from_a_newer_version_still_loads() {
        let decode = |text: &str| toml::from_str::<ThemeSelection>(text);
        let saved = decode(
            "name = 'Mine'\n[theme.colors]\nred = '#123456'\nsparkle = '#ffffff'\n",
        )
        .unwrap();
        assert_eq!(
            saved.theme.colors.red,
            rio_backend::config::colors::hex_to_color_arr("#123456")
        );
        for damaged in [
            "name = 'Mine'\n[theme]\n",
            "name = 'Mine'\n[theme.colors]\nred = 'none'\n",
        ] {
            assert!(decode(damaged).is_err(), "{damaged}");
        }
    }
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
    fn obsidian_mist() -> rio_backend::config::colors::Colors {
        builtins()
            .into_iter()
            .find(|entry| entry.id == "builtin:obsidian-mist")
            .expect("Obsidian Mist is a built-in theme")
            .theme
            .unwrap()
            .colors
    }
    /// OKLab coordinates of an opaque sRGB color (Ottosson's reference
    /// matrices), the space in which equal distances look equally different.
    fn oklab([red, green, blue, _]: [f32; 4]) -> [f32; 3] {
        let linear = |channel: f32| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        let (r, g, b) = (linear(red), linear(green), linear(blue));
        let l = (0.412_221_47 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
        let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
        let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
        [
            0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
            1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
            0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
        ]
    }
    fn distance(a: [f32; 4], b: [f32; 4]) -> f32 {
        let (a, b) = (oklab(a), oklab(b));
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }
    /// Machado, Oliveira and Fernandes (2009) full-severity simulation of a
    /// color as seen with deuteranopia or protanopia, applied to linear light.
    fn dichromat(color: [f32; 4], matrix: [[f32; 3]; 3]) -> [f32; 4] {
        let linear = |channel: f32| {
            if channel <= 0.04045 {
                channel / 12.92
            } else {
                ((channel + 0.055) / 1.055).powf(2.4)
            }
        };
        let encode = |channel: f32| {
            let channel = channel.clamp(0.0, 1.0);
            if channel <= 0.003_130_8 {
                channel * 12.92
            } else {
                1.055 * channel.powf(1.0 / 2.4) - 0.055
            }
        };
        let rgb = [linear(color[0]), linear(color[1]), linear(color[2])];
        let seen = matrix.map(|row| row[0] * rgb[0] + row[1] * rgb[1] + row[2] * rgb[2]);
        [encode(seen[0]), encode(seen[1]), encode(seen[2]), 1.0]
    }
    const DEUTERANOPIA: [[f32; 3]; 3] = [
        [0.367_322, 0.860_646, -0.227_968],
        [0.280_085, 0.672_501, 0.047_413],
        [-0.011_820, 0.042_940, 0.968_881],
    ];
    const PROTANOPIA: [[f32; 3]; 3] = [
        [0.152_286, 1.052_583, -0.204_868],
        [0.114_503, 0.786_281, 0.099_216],
        [-0.003_882, -0.048_116, 1.051_998],
    ];
    #[test]
    fn obsidian_mist_is_true_black_and_deliberately_soft() {
        let colors = obsidian_mist();
        // Pure black lets an OLED panel switch its background pixels off.
        assert_eq!(colors.background.0, [0.0, 0.0, 0.0, 1.0]);
        let on_black = |ink| automexia_ui_model::contrast_ratio(ink, colors.background.0);
        // Comfortable to read, yet well below the glare of white on black.
        assert!((7.0..=11.0).contains(&on_black(colors.foreground)));
        // Secondary text (tabs, descriptions, dim cells) keeps a clear margin
        // above the 4.5:1 floor, because the chrome lowers it again on raised
        // surfaces.
        assert!(on_black(colors.dim_foreground.unwrap()) >= 6.0);
        assert_eq!(colors.tabs, colors.dim_foreground.unwrap());
        assert_eq!(colors.tabs_active, colors.foreground);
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
                (5.5..=13.0).contains(&ratio),
                "{name} reads at {ratio:.2}:1 on black"
            );
        }
        // Dim prompt text, the dimmest ink, still clears the margin.
        assert!(on_black(colors.light_black) >= 5.5);
    }
    #[test]
    fn obsidian_mist_neutrals_form_one_ordered_family() {
        let c = obsidian_mist();
        let ladder = [
            c.black,
            c.light_black,
            c.dim_foreground.unwrap(),
            c.white,
            c.foreground,
            c.light_white,
        ];
        // Each step is lighter than the one before, so tabs, dim text, plain
        // text and bold text keep a stable order.
        for pair in ladder.windows(2) {
            assert!(oklab(pair[0])[0] < oklab(pair[1])[0], "{pair:?}");
        }
        // The light neutrals share one warm hue and carry almost no color, so
        // borders and dim text derived from them stay neutral.
        let hue = |color| {
            let [_, a, b] = oklab(color);
            b.atan2(a).to_degrees().rem_euclid(360.0)
        };
        let chroma = |color| {
            let [_, a, b] = oklab(color);
            a.hypot(b)
        };
        let family = &ladder[1..];
        for color in family {
            assert!(chroma(*color) <= 0.015, "{color:?}");
            assert!((hue(*color) - hue(c.foreground)).abs() <= 20.0, "{color:?}");
        }
    }
    #[test]
    fn obsidian_mist_accents_stay_apart_for_every_reader() {
        let c = obsidian_mist();
        let sets = [
            (
                "normal",
                [c.red, c.yellow, c.green, c.cyan, c.blue, c.magenta],
            ),
            (
                "bright",
                [
                    c.light_red,
                    c.light_yellow,
                    c.light_green,
                    c.light_cyan,
                    c.light_blue,
                    c.light_magenta,
                ],
            ),
        ];
        // Smallest OKLab distance allowed between any two accents, as seen
        // normally and with deuteranopia or protanopia. The previous palette
        // measured 0.056 / 0.021 / 0.013 for its normal set.
        for (set, inks) in sets {
            for (view, matrix, floor) in [
                ("normal vision", None, 0.065),
                ("deuteranopia", Some(DEUTERANOPIA), 0.03),
                ("protanopia", Some(PROTANOPIA), 0.04),
            ] {
                for (index, a) in inks.iter().enumerate() {
                    for b in &inks[index + 1..] {
                        let (a, b) = match matrix {
                            Some(matrix) => {
                                (dichromat(*a, matrix), dichromat(*b, matrix))
                            }
                            None => (*a, *b),
                        };
                        let gap = distance(a, b);
                        assert!(gap >= floor, "{set} accents, {view}: {gap:.3}");
                    }
                }
            }
        }
        // Red and green also differ in lightness, which is what a reader with
        // red-green color blindness relies on.
        assert!((oklab(c.red)[0] - oklab(c.green)[0]).abs() >= 0.04);
        // Each bright accent is lighter than its normal partner.
        for (normal, bright) in [
            (c.red, c.light_red),
            (c.yellow, c.light_yellow),
            (c.green, c.light_green),
            (c.cyan, c.light_cyan),
            (c.blue, c.light_blue),
            (c.magenta, c.light_magenta),
        ] {
            assert!(oklab(bright)[0] > oklab(normal)[0] + 0.05);
        }
    }
    #[test]
    fn obsidian_mist_tells_selection_search_and_focused_match_apart() {
        let c = obsidian_mist();
        let ratio = automexia_ui_model::contrast_ratio;
        // Each highlight is a separate surface, so a search never reads as a
        // selection, and each is visible against pure black.
        let surfaces = [
            c.selection_background,
            c.search_match_background,
            c.search_focused_match_background,
        ];
        for (index, a) in surfaces.iter().enumerate() {
            assert!(ratio(*a, c.background.0) >= 1.5, "{a:?}");
            for b in &surfaces[index + 1..] {
                assert!(distance(*a, *b) >= 0.07, "{a:?} and {b:?}");
            }
        }
        // The text carried by each highlight is comfortable, not just legal.
        assert!(ratio(c.selection_foreground, c.selection_background) >= 7.0);
        assert!(ratio(c.search_match_foreground, c.search_match_background) >= 7.0);
        assert!(
            ratio(
                c.search_focused_match_foreground,
                c.search_focused_match_background
            ) >= 7.0
        );
        assert!(ratio(c.hint_foreground, c.hint_background) >= 7.0);
        // Pane separators can be seen on black; the focused one is an indicator.
        assert!(ratio(c.split, c.background.0) >= 1.3);
        assert!(ratio(c.split_active, c.background.0) >= 3.0);
        // ANSI black paints visible blocks (status lines, fzf rows) on black.
        assert!(ratio(c.black, c.background.0) >= 1.4);
    }
    #[test]
    fn obsidian_mist_severity_text_reads_on_every_default_highlight_background() {
        use crate::automexia::presentation::{
            output_background, output_foreground, OUTPUT_COLOR_BINDINGS,
        };
        use rio_backend::config::presentation::{HighlightAppearance, HighlightStyle};
        let colors = obsidian_mist();
        // Background mode paints all five severities from their built-in tints.
        let appearance = HighlightAppearance {
            style: HighlightStyle::Background,
            ..HighlightAppearance::default()
        };
        for binding in &OUTPUT_COLOR_BINDINGS {
            let ink = output_foreground(&appearance, &colors, binding.severity)
                .map(|channel| f32::from(channel) / 255.0);
            let tint = output_background(&appearance, &colors, binding.severity)
                .unwrap_or_else(|| panic!("{} has no background", binding.label));
            let alpha = f32::from(tint[3]) / 255.0;
            // The tint is painted over the terminal's pure black.
            let surface = [0, 1, 2].map(|i| f32::from(tint[i]) / 255.0 * alpha);
            let surface = [surface[0], surface[1], surface[2], 1.0];
            let ratio = automexia_ui_model::contrast_ratio(ink, surface);
            assert!(ratio >= 5.5, "{} text reads at {ratio:.2}:1", binding.label);
        }
    }
    fn is_light(colors: &rio_backend::config::colors::Colors) -> bool {
        let [red, green, blue, _] = colors.background.0;
        0.2126 * red + 0.7152 * green + 0.0722 * blue > 0.5
    }
    #[test]
    fn builtin_themes_keep_selection_search_and_focused_match_apart() {
        let ratio = automexia_ui_model::contrast_ratio;
        for entry in builtins() {
            let name = entry.name.clone();
            let c = entry.theme.unwrap().colors;
            // A search match never reads as a selection, and the focused match
            // stands out from both (they used to share one color).
            assert!(
                distance(c.selection_background, c.search_match_background) >= 0.07,
                "{name}: selection and search matches look alike"
            );
            assert!(
                distance(c.search_match_background, c.search_focused_match_background)
                    >= 0.25,
                "{name}: the focused match does not stand out from search matches"
            );
            // Each surface is visible on the canvas and carries readable text.
            for (label, surface) in [
                ("selection", c.selection_background),
                ("search match", c.search_match_background),
            ] {
                let seen = ratio(surface, c.background.0);
                assert!(seen >= 1.2, "{name}: {label} is {seen:.2}:1 on the canvas");
            }
            for (label, text, surface) in [
                ("selection", c.selection_foreground, c.selection_background),
                (
                    "search match",
                    c.search_match_foreground,
                    c.search_match_background,
                ),
            ] {
                let read = ratio(text, surface);
                assert!(read >= 5.0, "{name}: {label} text is {read:.2}:1");
            }
            // Pane separators can be seen against the canvas.
            let split = ratio(c.split, c.background.0);
            assert!(split >= 1.2, "{name}: split lines are {split:.2}:1");
        }
    }
    #[test]
    fn builtin_themes_keep_the_ansi_tone_that_matches_their_canvas_visible() {
        // ANSI black on a dark canvas (or white on a light one) paints status
        // lines and selection rows; it must not vanish into the canvas.
        for entry in builtins() {
            let name = entry.name.clone();
            let c = entry.theme.unwrap().colors;
            let (label, tone, floor) = if is_light(&c) {
                ("white", c.white, 1.35)
            } else {
                ("black", c.black, 1.4)
            };
            let seen = automexia_ui_model::contrast_ratio(tone, c.background.0);
            assert!(seen >= floor, "{name}: ANSI {label} is {seen:.2}:1");
        }
    }
    #[test]
    fn builtin_inks_read_on_every_canvas_and_stay_apart_for_every_reader() {
        for entry in builtins() {
            let name = entry.name.clone();
            let official = entry.id.starts_with("builtin:catppuccin");
            let c = entry.theme.unwrap().colors;
            let normal = [c.red, c.yellow, c.green, c.cyan, c.blue, c.magenta];
            let bright = [
                c.light_red,
                c.light_yellow,
                c.light_green,
                c.light_cyan,
                c.light_blue,
                c.light_magenta,
            ];
            for ink in normal.iter().chain(&bright).chain([&c.light_black]) {
                let read = automexia_ui_model::contrast_ratio(*ink, c.background.0);
                assert!(read >= 4.5, "{name}: an ink reads at {read:.2}:1");
            }
            // The Catppuccin accents are the project's published colors, so
            // they are kept as published rather than re-spaced.
            if official {
                continue;
            }
            for (set, inks) in [("normal", normal), ("bright", bright)] {
                for (view, matrix, floor) in [
                    ("normal vision", None, 0.065),
                    ("deuteranopia", Some(DEUTERANOPIA), 0.03),
                    ("protanopia", Some(PROTANOPIA), 0.035),
                ] {
                    for (index, a) in inks.iter().enumerate() {
                        for b in &inks[index + 1..] {
                            let (a, b) = match matrix {
                                Some(matrix) => {
                                    (dichromat(*a, matrix), dichromat(*b, matrix))
                                }
                                None => (*a, *b),
                            };
                            let gap = distance(a, b);
                            assert!(
                                gap >= floor,
                                "{name} {set} accents, {view}: {gap:.3}"
                            );
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn builtin_status_text_reads_on_its_default_highlight_in_every_theme() {
        use crate::automexia::presentation::{
            ink_on_tint, output_background, output_foreground, OUTPUT_COLOR_BINDINGS,
        };
        use rio_backend::config::presentation::{HighlightAppearance, HighlightStyle};
        let channel = |value: u8| f32::from(value) / 255.0;
        for entry in builtins() {
            let name = entry.name.clone();
            let c = entry.theme.unwrap().colors;
            let canvas = c.background.0;
            let appearance = HighlightAppearance {
                style: HighlightStyle::Background,
                ..HighlightAppearance::default()
            };
            for binding in &OUTPUT_COLOR_BINDINGS {
                let ink = output_foreground(&appearance, &c, binding.severity);
                let tint = output_background(&appearance, &c, binding.severity)
                    .unwrap_or_else(|| panic!("{} has no background", binding.label));
                let alpha = channel(tint[3]);
                let surface = [0, 1, 2]
                    .map(|i| channel(tint[i]) * alpha + canvas[i] * (1.0 - alpha));
                let surface = [surface[0], surface[1], surface[2], 1.0];
                let readable = ink_on_tint(ink, Some(tint), canvas);
                let ratio =
                    automexia_ui_model::contrast_ratio(readable.map(channel), surface);
                assert!(
                    ratio >= 4.55,
                    "{name}: {} text reads at {ratio:.2}:1 on its tint",
                    binding.label
                );
                if !is_light(&c) {
                    // Dark themes already read, so their palette inks are used as is.
                    assert_eq!(readable, ink, "{name}: {} ink changed", binding.label);
                }
            }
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
