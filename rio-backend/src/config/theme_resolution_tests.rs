use super::*;
use colors::hex_to_color_arr;
use theme::Theme;

fn write_theme(root: &Path, name: &str, red: &str) {
    std::fs::write(
        root.join(name).with_extension("toml"),
        format!("[colors]\nred = '{red}'\n"),
    )
    .unwrap();
}

#[test]
fn omitted_palette_uses_injected_defaults_and_explicit_default_values_survive() {
    let injected = defaults::unified_colors();
    let omitted = Config::decode_with_default_colors("", injected).unwrap();
    assert_eq!(omitted.colors, injected);
    let explicit = Config::decode_with_default_colors(
        "[colors]\nforeground = '#FFFFFF'\n",
        injected,
    )
    .unwrap();
    assert_eq!(explicit.colors.foreground, [1.0; 4]);
    assert_eq!(explicit.colors.red, colors::defaults::red());
    assert_ne!(explicit.colors.red, injected.red);
    let empty = Config::decode_with_default_colors("[colors]\n", injected).unwrap();
    assert_eq!(empty.colors, Colors::default());
    let legacy = Config::decode_with_default_colors("", Colors::default()).unwrap();
    assert_eq!(legacy.colors, Colors::default());
}

#[test]
fn wrapper_preserves_config_fields_and_existing_serialization_policy() {
    let source = "line-height = 1.7\nenv-vars = ['A=b=c']\n[colors]\nred = '#123456'\n";
    let original =
        Config::decode_with_default_colors(source, defaults::unified_colors()).unwrap();
    let mut baseline = toml::from_str::<Config>(source).unwrap();
    // The validated loader additionally records ownership; serialized settings remain identical.
    assert!(original.setting_sources.configured("line-height"));
    assert!(original.setting_sources.configured("env-vars"));
    assert!(original.setting_sources.configured("colors.red"));
    assert!(!baseline.setting_sources.configured("line-height"));
    baseline.setting_sources = original.setting_sources.clone();
    assert_eq!(original, baseline);
    let serialized = original.to_string().unwrap();
    assert!(!serialized.contains("[colors]"));
    assert_eq!(serialized, baseline.to_string().unwrap());
}

#[test]
fn named_theme_retains_precedence_over_explicit_palette() {
    let root = tempfile::tempdir().unwrap();
    write_theme(root.path(), "selected", "#123456");
    let mut config = Config::decode_with_default_colors(
        "theme = 'selected'\n[colors]\nred = '#654321'\n",
        defaults::unified_colors(),
    )
    .unwrap();
    config.resolve_themes(root.path()).unwrap();
    assert_eq!(config.colors.red, hex_to_color_arr("#123456"));
}

#[test]
fn failed_adaptive_pair_cannot_publish_any_new_colors() {
    let root = tempfile::tempdir().unwrap();
    write_theme(root.path(), "base", "#123456");
    write_theme(root.path(), "day", "#234567");
    for (light, dark) in [("day", "missing"), ("missing", "day")] {
        let mut config = Config::decode_with_default_colors(
            &format!(
                "theme = 'base'\n[adaptive-theme]\nlight = '{light}'\ndark = '{dark}'\n"
            ),
            defaults::unified_colors(),
        )
        .unwrap();
        let before = config.clone();
        assert!(config.resolve_themes(root.path()).is_err());
        assert_eq!(config, before);
    }
}

#[test]
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn inactive_platform_missing_theme_is_not_loaded_and_empty_active_clears_base() {
    let root = tempfile::tempdir().unwrap();
    let mut config = Config {
        theme: "missing-base".into(),
        ..Config::default()
    };
    let empty = PlatformConfig {
        theme: Some(String::new()),
        ..Default::default()
    };
    let missing = PlatformConfig {
        theme: Some("missing-inactive".into()),
        ..Default::default()
    };
    config.platform = Platform {
        windows: Some(missing.clone()),
        linux: Some(missing.clone()),
        macos: Some(missing),
    };
    #[cfg(windows)]
    {
        config.platform.windows = Some(empty);
    }
    #[cfg(target_os = "linux")]
    {
        config.platform.linux = Some(empty);
    }
    #[cfg(target_os = "macos")]
    {
        config.platform.macos = Some(empty);
    }
    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    {
        config.resolve_themes(root.path()).unwrap();
        assert!(config.theme.is_empty());
        assert_eq!(config.colors, Colors::default());
    }
}

#[test]
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn strict_file_loader_uses_active_theme_without_merging_environment_twice() {
    let root = tempfile::tempdir().unwrap();
    write_theme(root.path(), "selected", "#123456");
    let config_path = root.path().join("config.toml");
    std::fs::write(&config_path, "theme = 'missing-base'\nenv-vars = ['BASE=value']\n[platform]\nwindows.theme = 'selected'\nlinux.theme = 'selected'\nmacos.theme = 'selected'\nwindows.env-vars = ['PLATFORM=value']\nlinux.env-vars = ['PLATFORM=value']\nmacos.env-vars = ['PLATFORM=value']\n").unwrap();
    let mut config =
        Config::try_load_from_path(&config_path, root.path(), defaults::unified_colors())
            .unwrap();
    assert_eq!(config.theme, "selected");
    assert_eq!(config.colors.red, hex_to_color_arr("#123456"));
    assert_eq!(config.env_vars, ["BASE=value"]);
    config.overwrite_based_on_platform();
    assert_eq!(config.env_vars, ["BASE=value", "PLATFORM=value"]);
}

#[test]
fn strict_loader_rejects_missing_selected_theme_and_malformed_colors() {
    let root = tempfile::tempdir().unwrap();
    let config_path = root.path().join("config.toml");
    std::fs::write(&config_path, "theme = 'missing-selected'\n").unwrap();
    assert!(matches!(
        Config::try_load_from_path(&config_path, root.path(), defaults::unified_colors()),
        Err(ConfigError::ErrLoadingTheme(_))
    ));
    for content in [
        "[colors]\nred = '#12345x'\n",
        "[colors]\nred = 12\n",
        "[colors]\nred = '#123456'\nred = '#654321'\n",
    ] {
        std::fs::write(&config_path, content).unwrap();
        assert!(matches!(
            Config::try_load_from_path(
                &config_path,
                root.path(),
                defaults::unified_colors()
            ),
            Err(ConfigError::ErrLoadingConfig(_))
        ));
    }
}

#[test]
fn explicit_palette_bypasses_default_selection_and_invalid_env_never_calls_selector() {
    let explicit = Config::decode_with_palette_defaults(
        "[colors]\nforeground = '#FFFFFF'\n",
        |_| panic!("explicit palette must not select defaults"),
    )
    .unwrap();
    assert_eq!(explicit.colors, Colors::default());
    assert!(Config::decode_with_palette_defaults(
        "env-vars = ['missing-separator']\n",
        |_| panic!("invalid candidate must not reach default selection")
    )
    .is_err());
}

fn builtin_colors(id: &str) -> Colors {
    Theme::parse(builtin_themes::find(id).unwrap().source)
        .unwrap()
        .colors
}

#[test]
fn every_built_in_theme_resolves_by_name_without_a_themes_directory() {
    // An empty configuration root, as on a fresh install.
    let root = tempfile::tempdir().unwrap();
    let absent = root.path().join("themes");
    for builtin in builtin_themes::BUILTIN_THEMES {
        let mut config = Config::decode_with_default_colors(
            &format!("theme = '{}'\n", builtin.id),
            defaults::unified_colors(),
        )
        .unwrap();
        config.resolve_themes(&absent).unwrap();
        assert_eq!(config.theme, builtin.id);
        assert_eq!(config.colors, builtin_colors(builtin.id), "{}", builtin.id);
    }
}

#[test]
fn adaptive_pair_resolves_built_in_themes_and_strict_loader_accepts_them() {
    let root = tempfile::tempdir().unwrap();
    let config_path = root.path().join("config.toml");
    std::fs::write(
        &config_path,
        "theme = 'obsidian-mist'\n[adaptive-theme]\nlight = 'catppuccin-latte'\ndark = 'catppuccin-mocha'\n",
    )
    .unwrap();
    let config =
        Config::try_load_from_path(&config_path, root.path(), defaults::unified_colors())
            .unwrap();
    assert_eq!(config.colors, builtin_colors("obsidian-mist"));
    let adaptive = config.adaptive_colors.unwrap();
    assert_eq!(adaptive.light, Some(builtin_colors("catppuccin-latte")));
    assert_eq!(adaptive.dark, Some(builtin_colors("catppuccin-mocha")));
}

#[test]
fn a_user_theme_file_overrides_the_built_in_theme_of_the_same_name() {
    let root = tempfile::tempdir().unwrap();
    write_theme(root.path(), "catppuccin-mocha", "#123456");
    let mut config = Config::decode_with_default_colors(
        "theme = 'catppuccin-mocha'\n",
        defaults::unified_colors(),
    )
    .unwrap();
    config.resolve_themes(root.path()).unwrap();
    assert_eq!(config.colors.red, hex_to_color_arr("#123456"));
    assert_ne!(config.colors.red, builtin_colors("catppuccin-mocha").red);

    // A broken copy is reported, not silently replaced by the bundled one.
    std::fs::write(
        root.path().join("catppuccin-mocha.toml"),
        "[colors]\nred = 1\n",
    )
    .unwrap();
    let before = config.clone();
    assert!(matches!(
        config.resolve_themes(root.path()),
        Err(ConfigError::ErrLoadingTheme(_))
    ));
    assert_eq!(config, before);
}

#[test]
fn near_miss_names_do_not_resolve_to_built_in_themes() {
    let root = tempfile::tempdir().unwrap();
    for name in ["Catppuccin-Mocha", "catppuccin-mocha ", "catppuccin"] {
        let mut config = Config::decode_with_default_colors(
            &format!("theme = '{name}'\n"),
            defaults::unified_colors(),
        )
        .unwrap();
        assert!(config.resolve_themes(root.path()).is_err(), "{name}");
    }
}

fn start_with(config: &str, themes: &[(&str, &str)]) -> (Config, Option<ConfigError>) {
    let root = tempfile::tempdir().unwrap();
    let config_path = root.path().join("config.toml");
    std::fs::write(&config_path, config).unwrap();
    for (name, red) in themes {
        write_theme(root.path(), name, red);
    }
    Config::try_load_from_path_tolerating_theme_errors(&config_path, root.path(), |_| {
        Ok(defaults::unified_colors())
    })
    .unwrap()
}

fn theme_problem(problem: Option<ConfigError>) -> String {
    match problem {
        Some(ConfigError::ErrLoadingTheme(message)) => message,
        other => panic!("expected a theme problem, got {other:?}"),
    }
}

const SETTINGS: &str = "line-height = 1.7\nenv-vars = ['BASE=value']\n";

fn assert_settings_kept(config: &Config) {
    assert_eq!(config.line_height, 1.7);
    assert_eq!(config.env_vars, ["BASE=value"]);
}

#[test]
fn an_unusable_theme_costs_its_colors_and_nothing_else_at_startup() {
    for theme in ["solr-dusk", "broken"] {
        let root = tempfile::tempdir().unwrap();
        let config_path = root.path().join("config.toml");
        std::fs::write(&config_path, format!("{SETTINGS}theme = '{theme}'\n")).unwrap();
        std::fs::write(root.path().join("broken.toml"), "[colors]\nred = 'no'\n")
            .unwrap();
        // The strict loader still refuses, so a reload keeps the running config.
        assert!(matches!(
            Config::try_load_from_path(
                &config_path,
                root.path(),
                defaults::unified_colors()
            ),
            Err(ConfigError::ErrLoadingTheme(_))
        ));
        let (config, problem) = Config::try_load_from_path_tolerating_theme_errors(
            &config_path,
            root.path(),
            |_| Ok(defaults::unified_colors()),
        )
        .unwrap();
        assert_settings_kept(&config);
        assert_eq!(config.colors, defaults::unified_colors());
        let message = theme_problem(problem);
        assert!(message.contains(&format!("Theme \"{theme}\"")), "{message}");
        assert!(message.ends_with("The rest of your configuration is applied."));
    }
}

#[test]
fn a_typo_in_the_color_table_does_not_discard_the_configuration_at_startup() {
    let (config, problem) = start_with(
        &format!("{SETTINGS}theme = 'obsidian-mist'\n[colors]\nred = '#12345x'\n"),
        &[],
    );
    assert_settings_kept(&config);
    // The named theme still loads; only the unreadable table is skipped.
    assert_eq!(config.colors, builtin_colors("obsidian-mist"));
    let message = theme_problem(problem);
    assert!(
        message.contains("colors in config.toml were skipped"),
        "{message}"
    );
    assert!(!config.setting_sources.configured("colors.red"));
}

#[test]
fn each_half_of_an_adaptive_pair_survives_the_other_one_failing() {
    let (config, problem) = start_with(
        "theme = 'mine'\n[adaptive-theme]\nlight = 'gone'\ndark = 'catppuccin-mocha'\n",
        &[("mine", "#123456")],
    );
    let adaptive = config.adaptive_colors.unwrap();
    assert_eq!(adaptive.dark, Some(builtin_colors("catppuccin-mocha")));
    // The failed half shows the configured theme, not an unrelated palette.
    assert_eq!(adaptive.light, Some(config.colors));
    assert_eq!(config.colors.red, hex_to_color_arr("#123456"));
    assert!(theme_problem(problem).contains("Theme \"gone\" was not found"));

    let (_, problem) =
        start_with("[adaptive-theme]\nlight = 'gone'\ndark = 'lost'\n", &[]);
    let message = theme_problem(problem);
    assert!(message.contains("\"gone\"") && message.contains("\"lost\""));
}

#[test]
fn a_usable_configuration_reports_nothing_at_startup() {
    let (config, problem) = start_with(
        &format!("{SETTINGS}theme = 'mine'\n"),
        &[("mine", "#123456")],
    );
    assert!(problem.is_none());
    assert_settings_kept(&config);
    assert_eq!(config.colors.red, hex_to_color_arr("#123456"));
}

#[test]
fn errors_outside_the_color_tables_still_fail_the_load() {
    let root = tempfile::tempdir().unwrap();
    let config_path = root.path().join("config.toml");
    for content in [
        "line-height = 'tall'\n[colors]\nred = '#12345x'\n",
        "line-height = = 1\n",
        "env-vars = ['missing-separator']\n",
    ] {
        std::fs::write(&config_path, content).unwrap();
        assert!(matches!(
            Config::try_load_from_path_tolerating_theme_errors(
                &config_path,
                root.path(),
                |_| Ok(defaults::unified_colors()),
            ),
            Err(ConfigError::ErrLoadingConfig(_))
        ));
    }
    assert!(matches!(
        Config::try_load_from_path_tolerating_theme_errors(
            &root.path().join("absent.toml"),
            root.path(),
            |_| Ok(defaults::unified_colors()),
        ),
        Err(ConfigError::PathNotFound)
    ));
}

#[test]
fn a_light_color_table_in_the_configuration_is_completed_from_a_light_palette() {
    let config = Config::decode_with_default_colors(
        "[colors]\nbackground = '#ffffff'\nforeground = '#202020'\n\
         [adaptive_colors.light]\nbackground = '#fafafa'\n\
         [adaptive_colors.dark]\nbackground = '#000000'\n",
        defaults::unified_colors(),
    )
    .unwrap();
    let base = builtin_colors("arctic-day");
    assert_eq!(config.colors.tabs_active, base.tabs_active);
    assert_eq!(config.colors.foreground, hex_to_color_arr("#202020"));
    assert!(config.setting_sources.configured("colors.foreground"));
    assert!(!config.setting_sources.configured("colors.tabs-active"));
    let adaptive = config.adaptive_colors.unwrap();
    assert_eq!(adaptive.light.unwrap().tabs_active, base.tabs_active);
    assert_eq!(
        adaptive.dark.unwrap().tabs_active,
        Colors::default().tabs_active
    );
}
