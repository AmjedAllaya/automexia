//! Read-only examination of one configuration file.
//!
//! `automexia config check` uses this. It loads a file the way the application
//! does, and also names the settings written in it that nothing reads, such as
//! a misspelt key, which loading silently passes over. Nothing here writes,
//! migrates or publishes a configuration.

use std::path::Path;

use super::{colors::Colors, product, read_bounded_utf8, Config, ConfigError};

/// Most unread settings reported. A file with more has a larger problem.
pub const MAX_UNREAD: usize = 64;
/// Most settings examined, so that a very large file is still quick to check.
const MAX_EXAMINED: usize = 1024;
/// Deeper than any setting the application reads.
const MAX_DEPTH: usize = 8;

/// What a check found in a configuration file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Findings {
    /// Why the application would not load the file, if it would not.
    pub error: Option<String>,
    /// Settings written in the file that nothing reads, as dotted names.
    pub unread: Vec<String>,
    /// The file's tables that optional extensions own, for those to check.
    pub extensions: toml::Table,
}

/// Examine the file at `path`. Named themes are looked up in `theme_root`, as
/// when the application loads its configuration. `extension_tables` are the
/// top-level tables that optional extensions own; what is in them is for their
/// owners to check.
pub fn check(path: &Path, theme_root: &Path, extension_tables: &[&str]) -> Findings {
    let content =
        match read_bounded_utf8(path, product::MAX_CONFIG_FILE_BYTES, "configuration") {
            Ok(content) => content,
            Err(error) => {
                return Findings {
                    error: Some(error),
                    ..Findings::default()
                }
            }
        };
    let error = Config::decode_with_default_colors(&content, Colors::default())
        .and_then(|mut config| config.resolve_themes(theme_root))
        .err()
        .map(|error| describe(error, theme_root));
    // A file that is not TOML has no settings to name; `error` already says why.
    let mut document = toml::from_str::<toml::Table>(&content).unwrap_or_default();
    let mut extensions = toml::Table::new();
    for name in extension_tables {
        // Only a table can belong to an extension.
        if document.get(*name).is_some_and(toml::Value::is_table) {
            if let Some(table) = document.remove(*name) {
                extensions.insert((*name).to_owned(), table);
            }
        }
    }
    Findings {
        error,
        unread: unread_settings(&document),
        extensions,
    }
}

fn describe(error: ConfigError, theme_root: &Path) -> String {
    match error {
        ConfigError::ErrLoadingConfig(message) => message,
        ConfigError::ErrLoadingTheme(message) => format!(
            "a configured theme could not be loaded from {}: {message}",
            theme_root.display()
        ),
        ConfigError::PathNotFound => "configuration file not found".to_owned(),
    }
}

fn unread_settings(document: &toml::Table) -> Vec<String> {
    let mut walk = Walk::default();
    for (key, value) in document {
        walk.setting(key, value);
    }
    walk.unread
}

#[derive(Default)]
struct Walk {
    path: Vec<String>,
    examined: usize,
    unread: Vec<String>,
}

impl Walk {
    /// Report `key` when nothing reads it, and otherwise look inside its table.
    /// Entries of lists are not examined.
    fn setting(&mut self, key: &str, value: &toml::Value) {
        if self.examined >= MAX_EXAMINED || self.unread.len() >= MAX_UNREAD {
            return;
        }
        self.examined += 1;
        self.path.push(key.to_owned());
        if is_unread(&self.path) {
            self.unread.push(self.path.join("."));
        } else if let toml::Value::Table(table) = value {
            if self.path.len() < MAX_DEPTH {
                for (key, value) in table {
                    self.setting(key, value);
                }
            }
        }
        self.path.pop();
    }
}

/// Whether nothing reads the setting at `path`. The loader rejects at least one
/// of these unlikely values for every setting it does read, and accepts all of
/// them where it does not look. This follows the real schema, including its
/// aliases, so there is no second list of names to keep in step with it.
fn is_unread(path: &[String]) -> bool {
    [
        toml::Value::String("automexia-probe".to_owned()),
        toml::Value::Integer(-1),
        toml::Value::Array(vec![toml::Value::Array(Vec::new())]),
    ]
    .into_iter()
    .all(|probe| loads_alone(path, probe))
}

/// Whether a configuration that only sets `path` to `value` loads.
fn loads_alone(path: &[String], value: toml::Value) -> bool {
    let document = path.iter().rev().fold(value, |value, key| {
        toml::Value::Table(toml::Table::from_iter([(key.clone(), value)]))
    });
    toml::to_string(&document).is_ok_and(|content| {
        Config::decode_with_default_colors(&content, Colors::default()).is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn findings(content: &str) -> Findings {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, content).unwrap();
        check(&path, &directory.path().join("themes"), &["agents"])
    }

    fn unread(content: &str) -> Vec<String> {
        let found = findings(content);
        assert_eq!(found.error, None, "{content}");
        found.unread
    }

    #[test]
    fn an_empty_file_has_nothing_to_report() {
        assert_eq!(findings(""), Findings::default());
    }

    #[test]
    fn settings_that_are_read_are_not_reported() {
        let content = r##"
confirm-before-quit = false
line-height = 1.5
theme = ""
env-vars = ["EXAMPLE=1"]
margin = [4.0]

[window]
width = 900
opacity = 0.5
blur = true

[colors]
foreground = "#ffffff"

[platform.linux.window]
width = 800

[platform.windows.shell]
program = "pwsh"

[presentation.tags]
enabled = false

[[bindings.keys]]
key = "q"
action = "Quit"

[agents]
enabled = true
"##;
        assert_eq!(unread(content), Vec::<String>::new());
    }

    #[test]
    fn a_misspelt_key_is_named_at_any_depth() {
        let content = r##"
confirm-before-quitt = false

[window]
opactiy = 0.5
width = 900

[colors]
forground = "#ffffff"

[platform.linux.window]
widht = 800
"##;
        assert_eq!(
            unread(content),
            [
                "colors.forground",
                "confirm-before-quitt",
                "platform.linux.window.widht",
                "window.opactiy",
            ]
        );
    }

    #[test]
    fn an_unknown_table_is_named_once_and_not_looked_into() {
        assert_eq!(
            unread("[windw]\nwidth = 1\nheight = 2\n"),
            ["windw".to_owned()]
        );
    }

    #[test]
    fn an_extension_table_is_left_to_its_owner() {
        let found = findings("[agents]\nanything = 1\n");
        assert_eq!(found.error, None);
        assert_eq!(found.unread, Vec::<String>::new());
        assert_eq!(found.extensions["agents"]["anything"].as_integer(), Some(1));
        // Only a table can belong to an extension.
        assert_eq!(unread("agents = 1\n"), ["agents".to_owned()]);
    }

    #[test]
    fn a_wrong_type_is_an_error_and_not_an_unread_setting() {
        let found = findings("[window]\nwidth = \"wide\"\n");
        assert!(found.error.is_some(), "{found:?}");
        assert_eq!(found.unread, Vec::<String>::new());
    }

    #[test]
    fn a_file_that_is_not_toml_is_an_error() {
        let found = findings("[window\n");
        assert!(found.error.unwrap().contains("TOML"));
        assert!(found.unread.is_empty());
    }

    #[test]
    fn a_table_that_rejects_unknown_keys_reports_them_as_the_error() {
        let found = findings("[wsl]\nkeep-wram = true\n");
        assert!(found.error.unwrap().contains("keep-wram"));
    }

    #[test]
    fn a_missing_theme_is_an_error() {
        let found = findings("theme = \"no-such-theme-fixture\"\n");
        let error = found.error.unwrap();
        assert!(error.starts_with("a configured theme"), "{error}");
    }

    #[test]
    fn a_theme_of_the_configuration_directory_is_found() {
        let directory = tempfile::tempdir().unwrap();
        let themes = directory.path().join("themes");
        fs::create_dir(&themes).unwrap();
        fs::write(
            themes.join("fixture.toml"),
            "[colors]\nbackground = \"#000000\"\n",
        )
        .unwrap();
        let path = directory.path().join("config.toml");
        fs::write(&path, "theme = \"fixture\"\n").unwrap();
        assert_eq!(check(&path, &themes, &[]), Findings::default());
    }

    #[test]
    fn a_missing_file_and_an_oversized_file_are_errors() {
        let directory = tempfile::tempdir().unwrap();
        let missing = check(&directory.path().join("none.toml"), directory.path(), &[]);
        assert!(missing.error.unwrap().contains("could not open"));
        let large = directory.path().join("large.toml");
        fs::File::create(&large)
            .unwrap()
            .set_len(product::MAX_CONFIG_FILE_BYTES + 1)
            .unwrap();
        let found = check(&large, directory.path(), &[]);
        assert!(found.error.unwrap().contains("maximum size"));
    }

    #[test]
    fn the_number_of_reported_settings_is_bounded() {
        let content: String = (0..MAX_UNREAD + 10)
            .map(|index| format!("unknown-{index:03} = 1\n"))
            .collect();
        assert_eq!(unread(&content).len(), MAX_UNREAD);
    }

    fn repository_file(name: &str) -> String {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(name);
        fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
    }

    fn maximal() -> toml::Table {
        toml::from_str(&repository_file(
            "tests/fixtures/config-roundtrip/maximal.toml",
        ))
        .unwrap()
    }

    /// Dotted names of every value that is not a table.
    fn leaves(table: &toml::Table, prefix: &str, names: &mut Vec<String>) {
        for (key, value) in table {
            let name = format!("{prefix}{key}");
            match value {
                toml::Value::Table(inner) => leaves(inner, &format!("{name}."), names),
                _ => names.push(name),
            }
        }
    }

    #[test]
    fn the_maximal_fixture_loads_and_every_setting_in_it_is_read() {
        let found = findings(&repository_file(
            "tests/fixtures/config-roundtrip/maximal.toml",
        ));
        assert_eq!(found.error, None);
        assert_eq!(found.unread, Vec::<String>::new());
        assert!(found.extensions.contains_key("agents"));
    }

    /// A setting added to the reference belongs in the fixture too, so that the
    /// upgrade gate carries it from one release to the next.
    #[test]
    fn the_maximal_fixture_sets_every_documented_example_setting() {
        let mut fixture = Vec::new();
        leaves(&maximal(), "", &mut fixture);
        let reference = repository_file("docs/CONFIGURATION.md");
        let mut examples = 0;
        for block in reference.split("\n```toml\n").skip(1) {
            let block = block.split("\n```").next().unwrap();
            let example: toml::Table =
                toml::from_str(block).unwrap_or_else(|error| panic!("{error}\n{block}"));
            let mut documented = Vec::new();
            leaves(&example, "", &mut documented);
            for name in documented {
                assert!(
                    fixture.contains(&name),
                    "add `{name}` to tests/fixtures/config-roundtrip/maximal.toml"
                );
            }
            examples += 1;
        }
        assert!(examples >= 10, "found only {examples} examples");
    }

    /// Without this the fixture could quietly stop testing anything. Defaults
    /// differ by operating system, so it is checked on one.
    #[cfg(target_os = "linux")]
    #[test]
    fn no_setting_of_the_maximal_fixture_only_repeats_the_default() {
        fn decoded(document: &toml::Table) -> Option<Config> {
            let content = toml::to_string(document).unwrap();
            let mut config =
                Config::decode_with_default_colors(&content, Colors::default()).ok()?;
            // Records which settings were written, which is not their value.
            config.setting_sources = Default::default();
            Some(config)
        }
        fn without(table: &toml::Table, path: &[&str]) -> toml::Table {
            let mut table = table.clone();
            match path {
                [key] => {
                    table.remove(*key);
                }
                [key, rest @ ..] => {
                    let inner = table[*key].as_table().unwrap().clone();
                    table.insert(
                        (*key).to_owned(),
                        toml::Value::Table(without(&inner, rest)),
                    );
                }
                [] => {}
            }
            table
        }
        let fixture = maximal();
        let complete = decoded(&fixture).unwrap();
        let mut names = Vec::new();
        leaves(&fixture, "", &mut names);
        let repeated: Vec<_> = names
            .iter()
            // Only macOS has the first, so here it changes nothing. The second
            // follows `output-highlighting` when it is left out.
            .filter(|name| {
                !matches!(
                    name.as_str(),
                    "platform.macos.renderer.backend"
                        | "presentation.kubernetes-highlighting"
                )
            })
            .filter(|name| {
                let path: Vec<&str> = name.split('.').collect();
                // Removing a required setting stops the file loading, which
                // also shows that it counts.
                decoded(&without(&fixture, &path)).as_ref() == Some(&complete)
            })
            .collect();
        assert!(repeated.is_empty(), "defaults repeated: {repeated:?}");
    }
}
