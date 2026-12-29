//! Recorded settings behaviour: which settings exist, what each change stores,
//! and what the preferences file looks like afterwards.
//!
//! They exist so that the settings code can be moved and split without changing
//! any of that. A difference is a change in behaviour: read it, and accept it
//! only when the change is intended.
//!
//! The recorded values are those of a Linux build with no extension installed,
//! which is how CI runs the workspace tests. Other systems have different
//! defaults, so these tests are compiled for Linux only. What differs with the
//! enabled features is left out, so any set of features gives the same result.

#![cfg(target_os = "linux")]

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use automexia_ui_model::information_bar::{preset_recipe, role_id, STANDARD_ROLES};
use automexia_ui_model::settings::{SettingDescriptor, SettingKind};

use super::*;
use crate::automexia::preferences::{load_from_root, write_to_root};

/// Sound needs a build feature on Linux, so whether it can be changed differs.
const NEEDS_A_FEATURE: &str = "general.audio_bell";

/// Rows that only show a value from config.toml. Their text follows the fields
/// of the configuration types, some of which exist only with a feature.
fn shows_configuration(id: &str) -> bool {
    id.starts_with("configuration.")
}

/// Every setting that any page of the settings window can show.
fn every_setting(base: &Config, preferences: &UserPreferences) -> Vec<SettingDescriptor> {
    // The application passes the colors in effect, not the configured ones.
    let palette = &preferences.apply_to(base).colors;
    let mut pages = vec![
        full_catalog_with_palette(1, base, preferences, &[], palette).unwrap(),
        table_settings_catalog(1, base, preferences, palette).unwrap(),
        font_settings_catalog(1, base, preferences, palette).unwrap(),
        timestamp_settings_catalog(1, base, preferences, palette).unwrap(),
    ];

    let snapshot = slot_page_snapshot_with_config(
        preferences,
        &preferences.apply_to(base),
        base,
        &[],
    );
    let mut slots: Vec<String> = preset_recipe(Default::default())
        .slots
        .iter()
        .map(|slot| slot.id.clone())
        .collect();
    slots.extend(STANDARD_ROLES.iter().map(|role| role_id(*role).to_owned()));
    for slot in slots {
        if let Ok(page) = slot_page_catalog(1, &snapshot, &slot) {
            pages.push(page);
        }
    }

    // The window control page depends on the chosen style.
    let selector = pages[0]
        .entries()
        .iter()
        .find(|row| row.id.as_str() == WINDOW_CONTROLS)
        .cloned();
    if let Some(SettingKind::Choice { options }) = selector.map(|row| row.kind) {
        for option in options {
            let probe = format!("window-controls.{}.probe", option.value);
            if let Ok(page) =
                window_controls::catalog(1, base, preferences, palette, &probe)
            {
                pages.push(page);
            }
        }
    }

    let mut seen = BTreeSet::new();
    pages
        .iter()
        .flat_map(|page| page.entries())
        .filter(|row| seen.insert(row.id.as_str().to_owned()))
        .cloned()
        .collect()
}

fn value_text(value: &SettingValue) -> String {
    match value {
        SettingValue::Boolean(value) => value.to_string(),
        SettingValue::Choice(value) => value.clone(),
        SettingValue::Text(value) => format!("{value:?}"),
        SettingValue::Number(value) => {
            format!("{}", (value * 1000.0).round() / 1000.0)
        }
        SettingValue::Color([r, g, b, a]) => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
        SettingValue::Action => "action".into(),
    }
}

fn kind_text(kind: &SettingKind) -> String {
    match kind {
        SettingKind::Choice { options } => format!(
            "choice({})",
            options
                .iter()
                .map(|option| option.value.as_str())
                .collect::<Vec<_>>()
                .join("|")
        ),
        other => format!("{other:?}").to_ascii_lowercase(),
    }
}

/// The changes to try on one setting.
fn changes(row: &SettingDescriptor) -> Vec<Change> {
    let set = |value| Change::Set(value);
    match (&row.kind, &row.value) {
        (SettingKind::Boolean, SettingValue::Boolean(current)) => {
            vec![set(SettingValue::Boolean(!current))]
        }
        (SettingKind::Choice { options }, current) => options
            .iter()
            .filter(|option| !matches!(current, SettingValue::Choice(value) if *value == option.value))
            .map(|option| set(SettingValue::Choice(option.value.clone())))
            .collect(),
        (
            SettingKind::Number { min, max, step }
            | SettingKind::ContinuousNumber { min, max, step },
            SettingValue::Number(current),
        ) => {
            let next = if current + step <= *max {
                current + step
            } else {
                (current - step).max(*min)
            };
            vec![set(SettingValue::Number(next))]
        }
        (SettingKind::Color { alpha }, _) => {
            let alpha = if *alpha { 0x44 } else { 0xff };
            vec![set(SettingValue::Color([0x11, 0x22, 0x33, alpha]))]
        }
        (SettingKind::Text { .. }, _) => ["Example", "12", "#112233", "Cascadia Mono"]
            .into_iter()
            .map(|text| set(SettingValue::Text(text.into())))
            .collect(),
        (SettingKind::Action, _) => vec![Change::Activate],
        (kind, value) => panic!("{}: {kind:?} holds {value:?}", row.id.as_str()),
    }
}

fn apply(
    base: &Config,
    preferences: &UserPreferences,
    id: &str,
    change: Change,
) -> Result<UserPreferences, SettingsError> {
    let edit = Edit {
        revision: 1,
        id: settings::SettingId::new(id)?,
        change,
    };
    let palette = preferences.apply_to(base).colors;
    apply_edit_with_palette(1, base, preferences, &[], &edit, &palette)
}

/// The preferences file that saving `preferences` into an empty folder writes.
fn saved(preferences: &UserPreferences) -> (String, String) {
    let root = tempfile::tempdir().unwrap();
    write_to_root(root.path(), preferences).unwrap();
    let mut files = BTreeMap::new();
    collect(root.path(), root.path(), &mut files);
    let names = files.keys().cloned().collect::<Vec<_>>().join(", ");
    let text = files
        .into_iter()
        .find(|(name, _)| name.ends_with(".toml"))
        .map(|(_, text)| text)
        .expect("a preferences file was written");
    (names, text)
}

fn collect(root: &Path, directory: &Path, found: &mut BTreeMap<String, String>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(root, &path, found);
        } else {
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            found.insert(name, fs::read_to_string(&path).unwrap());
        }
    }
}

/// A long value shortened to its start and a checksum of all of it, so that a
/// change anywhere in it still shows.
fn short(line: &str) -> String {
    const LIMIT: usize = 120;
    if line.len() <= LIMIT {
        return line.to_owned();
    }
    // FNV-1a: stable across builds, unlike the standard library's hasher.
    let checksum = line.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    let start: String = line.chars().take(80).collect();
    format!(
        "{start}... ({} bytes, checksum {checksum:016x})",
        line.len()
    )
}

/// `table.key = value` for every value in the file.
fn flattened(text: &str) -> BTreeSet<String> {
    fn walk(prefix: &str, value: &toml::Value, found: &mut BTreeSet<String>) {
        match value {
            toml::Value::Table(table) => {
                for (key, value) in table {
                    let name = if prefix.is_empty() {
                        key.clone()
                    } else {
                        format!("{prefix}.{key}")
                    };
                    walk(&name, value, found);
                }
            }
            other => {
                found.insert(format!("{prefix} = {other}"));
            }
        }
    }
    let mut found = BTreeSet::new();
    walk("", &toml::Value::Table(text.parse().unwrap()), &mut found);
    found
}

/// `preferences` without the values that are worked out from others and never
/// saved: a custom tag recipe carries a copy of the tag styles.
fn stored_part(preferences: &UserPreferences) -> UserPreferences {
    let mut preferences = preferences.clone();
    if let Some(recipe) = &mut preferences.visual.information_bar.custom_recipe {
        recipe.styles = Default::default();
    }
    preferences
}

#[test]
fn the_settings_that_exist() {
    let base = Config::default();
    let mut text = String::new();
    for row in every_setting(&base, &UserPreferences::default()) {
        let available = if row.id.as_str() == NEEDS_A_FEATURE {
            "depends on the build".into()
        } else {
            match row.availability.reason() {
                Some(reason) => format!("unavailable: {reason}"),
                None => "available".into(),
            }
        };
        writeln!(
            text,
            "{} [{:?}, {:?}, {:?}] {} default={} ({available})",
            row.id.as_str(),
            row.section,
            row.owner,
            row.scope,
            kind_text(&row.kind),
            if shows_configuration(row.id.as_str()) {
                "from config.toml".into()
            } else {
                value_text(&row.default)
            },
        )
        .unwrap();
    }
    insta::assert_snapshot!(text);
}

#[test]
fn what_each_change_stores_reads_back_and_resets() {
    let base = Config::default();
    let untouched = UserPreferences::default();
    let original = flattened(&saved(&untouched).1);
    let mut text = String::new();
    for row in every_setting(&base, &untouched) {
        let id = row.id.as_str();
        if id == NEEDS_A_FEATURE {
            continue;
        }
        if shows_configuration(id) {
            let change = changes(&row).swap_remove(0);
            assert!(
                apply(&base, &untouched, id, change).is_err(),
                "{id} became editable"
            );
            writeln!(text, "{id}: shown only").unwrap();
            continue;
        }
        let mut accepted_text = false;
        for change in changes(&row) {
            // One accepted text is enough to show how a text setting is stored.
            if accepted_text {
                break;
            }
            let asked = match &change {
                Change::Set(value) => value_text(value),
                Change::Activate => "activate".into(),
                Change::Reset => "reset".into(),
            };
            let changed = match apply(&base, &untouched, id, change) {
                Ok(changed) => changed,
                Err(error) => {
                    writeln!(text, "{id} <- {asked}: refused ({error:?})").unwrap();
                    continue;
                }
            };
            accepted_text = matches!(row.kind, SettingKind::Text { .. });

            let file = flattened(&saved(&changed).1);
            writeln!(text, "{id} <- {asked}").unwrap();
            for line in original.difference(&file) {
                writeln!(text, "  - {}", short(line)).unwrap();
            }
            for line in file.difference(&original) {
                writeln!(text, "  + {}", short(line)).unwrap();
            }

            match every_setting(&base, &changed)
                .iter()
                .find(|after| after.id.as_str() == id)
            {
                Some(after)
                    if !matches!(row.kind, SettingKind::Action)
                        && value_text(&after.value) != asked =>
                {
                    writeln!(text, "  reads back as {}", value_text(&after.value))
                        .unwrap()
                }
                Some(_) => {}
                None => writeln!(text, "  no longer shown").unwrap(),
            }

            match apply(&base, &changed, id, Change::Reset) {
                Ok(reset) if reset == untouched => {}
                Ok(reset) => {
                    let file = flattened(&saved(&reset).1);
                    writeln!(text, "  reset leaves:").unwrap();
                    for line in file.difference(&original) {
                        writeln!(text, "    + {}", short(line)).unwrap();
                    }
                }
                Err(error) => {
                    writeln!(text, "  reset refused ({error:?})").unwrap();
                }
            }
        }
    }
    insta::assert_snapshot!(text);
}

#[test]
fn the_preferences_file_with_many_settings_changed() {
    let base = Config::default();
    let mut preferences = UserPreferences::default();
    for row in every_setting(&base, &preferences) {
        if row.id.as_str() == NEEDS_A_FEATURE {
            continue;
        }
        for change in changes(&row) {
            // Later changes build on earlier ones; some are no longer allowed.
            if let Ok(changed) = apply(&base, &preferences, row.id.as_str(), change) {
                preferences = changed;
                break;
            }
        }
    }
    let (names, text) = saved(&preferences);

    let root = tempfile::tempdir().unwrap();
    write_to_root(root.path(), &preferences).unwrap();
    let loaded = load_from_root(root.path());
    assert_eq!(loaded.warning, None);
    assert!(
        stored_part(&loaded.preferences) == stored_part(&preferences),
        "loading the saved file gives different preferences"
    );
    write_to_root(root.path(), &loaded.preferences).unwrap();
    let mut files = BTreeMap::new();
    collect(root.path(), root.path(), &mut files);
    let second_names = files.keys().cloned().collect::<Vec<_>>().join(", ");
    for (name, saved_again) in &files {
        if name.ends_with(".toml") {
            assert_eq!(*saved_again, text, "{name} changed on the second save");
        }
    }

    insta::assert_snapshot!(format!(
        "files after one save: {names}\nfiles after two saves: {second_names}\n\n{text}"
    ));
}
