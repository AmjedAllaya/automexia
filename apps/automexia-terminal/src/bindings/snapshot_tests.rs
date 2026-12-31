//! Recorded shortcut routing tables.
//!
//! Each snapshot lists what a key or mouse button does, per platform table, in
//! the order the terminal tries them. They exist so that code can be moved and
//! split without changing what any key does. A difference is a change in
//! behaviour: read it, and accept it only when the change is intended.

use std::fmt::Write as _;

use automexia_keybindings::{
    bundled_profile, compile_with_options, CompileOptions, PlatformFamily, ProfileId,
};
use rio_backend::config::bindings::KeyBinding as ConfigKeyBinding;
use rio_backend::config::navigation::NavigationMode;
use rio_backend::config::Config;

use super::*;

const PLATFORMS: [(&str, PlatformFamily); 3] = [
    ("linux_bsd", PlatformFamily::LinuxBsd),
    ("macos", PlatformFamily::Macos),
    ("windows", PlatformFamily::Windows),
];

/// The values these tables depend on, set rather than taken from the build
/// host's defaults.
fn config(tabs_and_splits: bool, alt_without_sequences: bool) -> Config {
    let mut config = Config::default();
    config.navigation.mode = if tabs_and_splits {
        NavigationMode::Tab
    } else {
        NavigationMode::Plain
    };
    config.navigation.use_split = tabs_and_splits;
    config.keyboard.disable_ctlseqs_alt = alt_without_sequences;
    // The default hint's mouse modifier is Super on a Mac build and Alt elsewhere.
    for rule in &mut config.hints.rules {
        rule.mouse.mods = vec!["Alt".to_string()];
    }
    config
}

fn row<T: std::fmt::Debug>(binding: &Binding<T>) -> String {
    format!(
        "{:?} {:?} -> {:?} [when {:?}, unless {:?}]",
        binding.mods, binding.trigger, binding.action, binding.mode, binding.notmode
    )
}

fn table(config: &Config, platform: PlatformFamily) -> Vec<String> {
    default_key_bindings_for_platform(config, platform)
        .iter()
        .map(row)
        .collect()
}

/// Rows of `from` that `other` does not have, keeping their order.
fn only_in(from: &[String], other: &[String]) -> String {
    let mut rest = other.to_vec();
    let mut text = String::new();
    for row in from {
        match rest.iter().position(|candidate| candidate == row) {
            Some(index) => {
                rest.remove(index);
            }
            None => writeln!(text, "  {row}").unwrap(),
        }
    }
    text
}

fn difference(base: &[String], changed: &[String]) -> String {
    format!(
        "removed:\n{}added:\n{}",
        only_in(base, changed),
        only_in(changed, base)
    )
}

#[test]
fn default_keys_of_every_platform() {
    for (name, platform) in PLATFORMS {
        let rows = table(&config(true, false), platform);
        insta::assert_snapshot!(format!("keys_{name}"), rows.join("\n"));
    }
}

#[test]
fn settings_that_change_the_default_keys() {
    let mut text = String::new();
    for (name, platform) in PLATFORMS {
        let base = table(&config(true, false), platform);
        for (label, changed) in [
            ("without tabs or splits", config(false, false)),
            ("alt without control sequences", config(true, true)),
        ] {
            let changed = table(&changed, platform);
            writeln!(text, "== {name}, {label}").unwrap();
            text.push_str(&difference(&base, &changed));
        }
    }
    insta::assert_snapshot!(text);
}

#[test]
fn keys_from_the_configuration_file_change_the_table() {
    let key =
        |key: &str, with: &str, action: &str, esc: &str, mode: &str| ConfigKeyBinding {
            key: key.into(),
            with: with.into(),
            action: action.into(),
            esc: esc.into(),
            mode: mode.into(),
        };
    let mut changed_config = config(true, false);
    changed_config.bindings.keys = vec![
        // Replace a default, switch one off, add one, send bytes, limit a mode.
        key("c", "control | shift", "paste", "", ""),
        key("v", "control | shift", "receivechar", "", ""),
        key("y", "alt", "copy", "", ""),
        key("u", "alt", "", "\u{1b}[99~", ""),
        key("home", "shift", "scrolltotop", "", "~vi"),
        // Unknown names are left out.
        key("z", "alt", "no-such-action", "", ""),
        key("no-such-key", "", "copy", "", ""),
    ];
    let mut text = String::new();
    for (name, platform) in PLATFORMS {
        let base = table(&config(true, false), platform);
        writeln!(text, "== {name}").unwrap();
        text.push_str(&difference(&base, &table(&changed_config, platform)));
    }
    insta::assert_snapshot!(text);
}

#[test]
fn default_mouse_buttons() {
    let rows: Vec<String> = default_mouse_bindings().iter().map(row).collect();
    insta::assert_snapshot!(rows.join("\n"));
}

#[test]
fn ghostty_compatibility_tables() {
    for (name, platform) in PLATFORMS {
        let text = match bundled_profile(ProfileId::Ghostty13, platform) {
            Ok(specs) => {
                let report =
                    compile_with_options(&specs, CompileOptions { strict: true });
                let mut text = String::new();
                writeln!(text, "diagnostics: {}", report.diagnostics.len()).unwrap();
                let registry = report.registry.expect("the bundled profile compiles");
                for binding in registry.bindings() {
                    writeln!(
                        text,
                        "{} -> {} [{:?} {:?} {:?}]",
                        binding.trigger_label(),
                        binding.action_label(),
                        binding.table,
                        binding.scope,
                        binding.predicate
                    )
                    .unwrap();
                }
                text
            }
            Err(error) => format!("unavailable: {error}"),
        };
        insta::assert_snapshot!(format!("ghostty_{name}"), text);
    }
}
