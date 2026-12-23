use super::*;
use crate::config::colors::hex_to_color_arr;

fn write(root: &Path, name: &str, text: &str) {
    let path = root.join(format!("{name}.toml"));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

fn palette(red: &str) -> String {
    format!("[colors]\nred = '{red}'\n")
}

fn error(root: &Path, name: &str) -> String {
    load(root, name).unwrap_err().to_string()
}

#[test]
fn dots_are_part_of_a_theme_name_and_a_toml_suffix_is_accepted() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "solar", &palette("#111111"));
    write(root.path(), "solar.v2", &palette("#222222"));
    write(root.path(), "team/dark", &palette("#333333"));
    for (name, red) in [
        ("solar", "#111111"),
        ("solar.toml", "#111111"),
        ("solar.v2", "#222222"),
        ("solar.v2.TOML", "#222222"),
        ("team/dark", "#333333"),
    ] {
        let theme = load(root.path(), name).unwrap();
        assert_eq!(theme.colors.red, hex_to_color_arr(red), "{name}");
    }
    // A built-in name written with the suffix is the built-in theme.
    assert_eq!(
        load(root.path(), "obsidian-mist.toml").unwrap(),
        load(root.path(), "obsidian-mist").unwrap()
    );
}

#[test]
fn a_missing_theme_names_itself_and_the_built_in_choices() {
    let root = tempfile::tempdir().unwrap();
    for name in ["solr-dusk", "", "Obsidian-Mist"] {
        let message = error(root.path(), name);
        assert!(message.contains(&format!("Theme \"{name}\" was not found")));
        for builtin in builtin_themes::BUILTIN_THEMES {
            assert!(message.contains(builtin.id), "{message}");
        }
    }
    let hostile = "x\u{202e}\u{7}".repeat(100);
    let message = error(root.path(), &hostile);
    assert!(!message.contains('\u{202e}') && !message.contains('\u{7}'));
    assert!(message.len() < 600, "{}", message.len());
}

#[test]
fn a_broken_theme_says_which_line_and_color_without_quoting_it() {
    let root = tempfile::tempdir().unwrap();
    for (name, text, expected) in [
        (
            "short",
            "[colors]\nbackground = '#000000'\nred = '#ff00'\n",
            "Theme \"short\", line 3: `red` must be a color such as",
        ),
        (
            "number",
            "[colors]\n\"selection-background\" = 987654\n",
            "Theme \"number\", line 2: `selection-background` must be a color",
        ),
        (
            "syntax",
            "[colors]\nred '#123456'\n",
            "Theme \"syntax\", line 2: ",
        ),
        (
            "twice",
            "[colors]\nred = '#123456'\nred = '#654321'\n",
            "Theme \"twice\", line 3: duplicate key",
        ),
    ] {
        write(root.path(), name, text);
        let message = error(root.path(), name);
        assert!(message.starts_with(expected), "{message}");
        for value in ["#ff00", "987654", "#654321"] {
            assert!(!message.contains(value), "{message}");
        }
    }
}

#[test]
fn a_file_in_the_themes_folder_is_never_replaced_by_the_built_in_theme() {
    let root = tempfile::tempdir().unwrap();
    // A directory where the file belongs, standing in for any unreadable entry.
    std::fs::create_dir(root.path().join("aurora-night.toml")).unwrap();
    let message = error(root.path(), "aurora-night");
    assert!(message.starts_with("Theme \"aurora-night\": "), "{message}");
}

#[cfg(unix)]
#[test]
fn a_linked_theme_loads_and_a_dangling_link_is_reported() {
    let root = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    write(elsewhere.path(), "shared", &palette("#123456"));
    let link = root.path().join("aurora-night.toml");
    std::os::unix::fs::symlink(elsewhere.path().join("shared.toml"), &link).unwrap();
    let theme = load(root.path(), "aurora-night").unwrap();
    assert_eq!(theme.colors.red, hex_to_color_arr("#123456"));

    std::fs::remove_file(elsewhere.path().join("shared.toml")).unwrap();
    assert!(error(root.path(), "aurora-night").contains("could not open"));
}

#[test]
fn a_light_theme_that_leaves_colors_out_stays_readable() {
    let root = tempfile::tempdir().unwrap();
    write(
        root.path(),
        "paper",
        "[colors]\nbackground = '#fdfdfd'\nforeground = '#1a1a1a'\nred = '#aa0000'\n",
    );
    let colors = load(root.path(), "paper").unwrap().colors;
    let base = load(root.path(), "arctic-day").unwrap().colors;
    // What the file says wins.
    assert_eq!(colors.foreground, hex_to_color_arr("#1a1a1a"));
    assert_eq!(colors.red, hex_to_color_arr("#aa0000"));
    // What it leaves out comes from a light palette, not from white-on-white.
    for (name, filled, expected) in [
        ("tabs-active", colors.tabs_active, base.tabs_active),
        ("tabs", colors.tabs, base.tabs),
        ("white", colors.white, base.white),
        ("cursor", colors.cursor, base.cursor),
        (
            "selection-background",
            colors.selection_background,
            base.selection_background,
        ),
        ("light-white", colors.light_white, base.light_white),
    ] {
        assert_eq!(filled, expected, "{name}");
    }
    // Derived colors keep following their own theme.
    assert_eq!(colors.dim_red, None);
    assert_eq!(colors.light_foreground, None);
}

#[test]
fn a_dark_theme_keeps_the_established_defaults() {
    let root = tempfile::tempdir().unwrap();
    write(root.path(), "night", "[colors]\nbackground = '#101010'\n");
    let colors = load(root.path(), "night").unwrap().colors;
    let defaults = crate::config::colors::Colors::default();
    assert_eq!(colors.tabs_active, defaults.tabs_active);
    assert_eq!(colors.cursor, defaults.cursor);
}
