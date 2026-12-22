//! Themes bundled with Automexia. This table is the single owner of the
//! built-in theme set: the Theme Gallery lists it, and `theme`,
//! `adaptive-theme` and profile `theme` names resolve against it when the
//! configuration root has no `themes/<name>.toml` of the same name.

/// One bundled palette. `id` is the name used in configuration files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuiltinTheme {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub source: &'static str,
}

/// Every file in the repository's `themes/` directory, in gallery order.
pub const BUILTIN_THEMES: [BuiltinTheme; 8] = [
    BuiltinTheme {
        id: "aurora-night",
        name: "Aurora Night",
        description: "Indigo nights · cyan and violet",
        source: include_str!("../../../themes/aurora-night.toml"),
    },
    BuiltinTheme {
        id: "solar-dusk",
        name: "Solar Dusk",
        description: "Warm charcoal · amber and rose",
        source: include_str!("../../../themes/solar-dusk.toml"),
    },
    BuiltinTheme {
        id: "forest-operator",
        name: "Forest Operator",
        description: "Deep evergreen · mint and fern",
        source: include_str!("../../../themes/forest-operator.toml"),
    },
    BuiltinTheme {
        id: "arctic-glass",
        name: "Arctic Glass",
        description: "Slate blue · frosted silver",
        source: include_str!("../../../themes/arctic-glass.toml"),
    },
    BuiltinTheme {
        id: "arctic-day",
        name: "Arctic Day",
        description: "Soft daylight · crisp blue ink",
        source: include_str!("../../../themes/arctic-day.toml"),
    },
    BuiltinTheme {
        id: "obsidian-mist",
        name: "Obsidian Mist",
        description: "True black · soft natural tones",
        source: include_str!("../../../themes/obsidian-mist.toml"),
    },
    BuiltinTheme {
        id: "catppuccin-mocha",
        name: "Catppuccin Mocha",
        description: "Cozy dark · soothing pastels",
        source: include_str!("../../../themes/catppuccin-mocha.toml"),
    },
    BuiltinTheme {
        id: "catppuccin-latte",
        name: "Catppuccin Latte",
        description: "Creamy light · rich accents",
        source: include_str!("../../../themes/catppuccin-latte.toml"),
    },
];

/// The bundled theme with this configuration name, compared exactly.
pub fn find(id: &str) -> Option<&'static BuiltinTheme> {
    BUILTIN_THEMES.iter().find(|theme| theme.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::theme::Theme;
    use std::collections::BTreeSet;

    #[test]
    fn every_bundled_theme_file_is_registered_once_and_parses() {
        let directory =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../themes");
        let on_disk: BTreeSet<String> = std::fs::read_dir(&directory)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
            .map(|path| path.file_stem().unwrap().to_string_lossy().into_owned())
            .collect();
        let registered: BTreeSet<String> = BUILTIN_THEMES
            .iter()
            .map(|theme| theme.id.to_owned())
            .collect();
        assert_eq!(registered.len(), BUILTIN_THEMES.len(), "duplicate theme id");
        // A theme file added to themes/ without a table entry never reaches
        // the gallery or configuration; fail here instead of shipping it unseen.
        assert_eq!(on_disk, registered);
        for theme in BUILTIN_THEMES {
            let path = directory.join(theme.id).with_extension("toml");
            assert_eq!(std::fs::read_to_string(path).unwrap(), theme.source);
            Theme::parse_for_gallery(theme.source).unwrap();
            assert!(!theme.name.trim().is_empty());
        }
    }

    #[test]
    fn every_bundled_theme_states_every_color_with_a_fixed_default() {
        // Colors left out of a theme take defaults (dark) or a light palette's
        // values; a bundled theme never relies on either.
        let defaults = toml::Value::try_from(crate::config::colors::Colors::default())
            .unwrap();
        for builtin in BUILTIN_THEMES {
            let document: toml::Table = toml::from_str(builtin.source).unwrap();
            let colors = document["colors"].as_table().unwrap();
            for key in defaults.as_table().unwrap().keys() {
                assert!(colors.contains_key(key), "{} omits {key}", builtin.id);
            }
        }
    }

    #[test]
    fn lookup_is_exact() {
        assert_eq!(find("obsidian-mist").unwrap().name, "Obsidian Mist");
        for name in [
            "",
            "Obsidian-Mist",
            "obsidian-mist.toml",
            "../obsidian-mist",
        ] {
            assert!(find(name).is_none(), "{name}");
        }
    }
}
