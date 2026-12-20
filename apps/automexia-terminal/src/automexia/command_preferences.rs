//! The explicit-command preferences file, `amx.toml`: one owner for its format.
//!
//! The file sits beside `config.toml` and is read only when an explicit command
//! that uses it runs (`amx edit`, `amx cd`). It is not loaded at terminal
//! startup, is never written by Automexia, and does not replace `config.toml`.
//! Each command takes only its own keys from the same strict, bounded reader, so
//! a file that is invalid for one command is invalid for every command and
//! nothing is silently ignored.
use super::{editor::Editor, private_fs};
use serde::Deserialize;
use std::{collections::BTreeMap, path::Path};

/// The strict regular-file limit, in bytes.
pub(crate) const MAX_BYTES: usize = 16 * 1024;
const VERSION: u32 = 1;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    version: u32,
    #[serde(default)]
    editor: Option<Editor>,
    #[serde(default)]
    places: BTreeMap<String, String>,
}

/// What the file says. A missing file says nothing: every field is its default.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct CommandPreferences {
    /// `editor`, when the file names one.
    pub editor: Option<Editor>,
    /// The `[places]` table exactly as written; `places` validates the entries.
    pub places: BTreeMap<String, String>,
}

/// The file is unusable. It carries no file content, so it is safe to report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Invalid;

/// Read `amx.toml` from the user configuration directory `root`. A missing file
/// is not an error. A link, a directory, an oversized or non-UTF-8 file, an
/// unknown key or version, and a malformed value all are.
pub(crate) fn load(root: &Path) -> Result<CommandPreferences, Invalid> {
    let Some(bytes) =
        private_fs::read_bounded_untrusted_regular(&root.join("amx.toml"), MAX_BYTES)
            .map_err(|_| Invalid)?
    else {
        return Ok(CommandPreferences::default());
    };
    let text = std::str::from_utf8(&bytes).map_err(|_| Invalid)?;
    let file: File = toml::from_str(text).map_err(|_| Invalid)?;
    if file.version != VERSION {
        return Err(Invalid);
    }
    Ok(CommandPreferences {
        editor: file.editor,
        places: file.places,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(root: &Path, text: &str) {
        std::fs::write(root.join("amx.toml"), text).unwrap();
    }

    #[test]
    fn a_missing_file_says_nothing() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(load(root.path()), Ok(CommandPreferences::default()));
    }

    #[test]
    fn editor_and_places_are_each_optional() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), "version = 1\n");
        assert_eq!(load(root.path()), Ok(CommandPreferences::default()));
        write(root.path(), "version = 1\neditor = 'vscode-insiders'\n");
        assert_eq!(
            load(root.path()).unwrap().editor,
            Some(Editor::VscodeInsiders)
        );
        write(
            root.path(),
            "version = 1\n[places]\nwork = '~/src/work'\nnotes = '~/notes'\n",
        );
        let preferences = load(root.path()).unwrap();
        assert_eq!(preferences.editor, None);
        assert_eq!(
            preferences.places.get("work").map(String::as_str),
            Some("~/src/work")
        );
        assert_eq!(preferences.places.len(), 2);
        write(
            root.path(),
            "version = 1\neditor = 'disabled'\n[places]\nwork = '~/w'\n",
        );
        let preferences = load(root.path()).unwrap();
        assert_eq!(preferences.editor, Some(Editor::Disabled));
        assert_eq!(preferences.places.len(), 1);
    }

    #[test]
    fn unknown_keys_versions_and_malformed_values_are_invalid() {
        let root = tempfile::tempdir().unwrap();
        for text in [
            "",
            "editor = 'vscode'",
            "version = 2\n",
            "version = 1\nversion = 1\n",
            "version = 1\neditor = 'sh'\n",
            "version = 1\nextra = 'private fixture'\n",
            "version = 1\n[places]\nwork = 5\n",
            "version = 1\n[places.work]\npath = '~/w'\n",
            "version = 1\nplaces = 'not a table'\n",
            "version = 1\n[places]\nwork = '~/a'\nwork = '~/b'\n",
        ] {
            write(root.path(), text);
            assert_eq!(load(root.path()), Err(Invalid), "{text:?}");
        }
    }

    #[test]
    fn the_file_is_bounded_regular_and_utf8() {
        let root = tempfile::tempdir().unwrap();
        let base = "version = 1\n#";
        for size in [MAX_BYTES - 1, MAX_BYTES, MAX_BYTES + 1] {
            let text = format!("{base}{}", "x".repeat(size - base.len()));
            write(root.path(), &text);
            assert_eq!(load(root.path()).is_ok(), size <= MAX_BYTES, "{size}");
            assert_eq!(
                std::fs::read(root.path().join("amx.toml")).unwrap(),
                text.as_bytes()
            );
        }
        std::fs::write(root.path().join("amx.toml"), [0xff, 0xfe]).unwrap();
        assert_eq!(load(root.path()), Err(Invalid));
        std::fs::remove_file(root.path().join("amx.toml")).unwrap();
        std::fs::create_dir(root.path().join("amx.toml")).unwrap();
        assert_eq!(load(root.path()), Err(Invalid));
    }

    #[test]
    #[cfg(unix)]
    fn a_linked_file_is_not_loaded() {
        let root = tempfile::tempdir().unwrap();
        let source = root.path().join("fixture.toml");
        std::fs::write(&source, "version = 1\n").unwrap();
        std::os::unix::fs::symlink(&source, root.path().join("amx.toml")).unwrap();
        assert_eq!(load(root.path()), Err(Invalid));
    }
}
