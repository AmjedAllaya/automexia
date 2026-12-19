//! What the last successful scan left out of the catalog.
//!
//! The scanner reads OpenSSH configuration without ever evaluating it, so it
//! skips things a person might expect to see: conditional `Match` blocks,
//! executable directives such as `ProxyCommand`, include cycles and includes
//! that would leave the chosen folder. Each skip comes back as a diagnostic.
//! Without this summary a missing host looks like a bug rather than a decision,
//! so the Hub keeps a small, bounded, redacted version of them for display.

use std::path::Path;

use automexia_devops_ssh::{Diagnostic, InventoryGrant};

use super::runtime::unsafe_format_character;

/// Distinct notes kept for display; further kinds only add to the total.
pub const MAX_SCAN_NOTE_KINDS: usize = 16;
const MAX_NOTE_MESSAGE_CHARS: usize = 160;
const MAX_NOTE_FILE_CHARS: usize = 64;

/// One kind of skipped item in one chosen file, with how often it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanNote {
    /// The chosen file the note belongs to, as a short folder/name label.
    pub file: String,
    /// Fixed scanner wording, with control and bidirectional characters removed.
    pub message: String,
    pub count: usize,
}

/// The notes of the last successful scan. Replaced by the next successful scan
/// and never persisted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanNotes {
    pub notes: Vec<ScanNote>,
    /// Every diagnostic the scan produced, including those of kinds beyond
    /// [`MAX_SCAN_NOTE_KINDS`].
    pub total: usize,
}

impl ScanNotes {
    pub fn is_empty(&self) -> bool {
        self.total == 0
    }

    /// How many diagnostics belong to kinds that were not kept for display.
    pub fn omitted(&self) -> usize {
        self.total
            .saturating_sub(self.notes.iter().map(|note| note.count).sum::<usize>())
    }

    /// Group the scanner's diagnostics by file and wording. Line numbers are
    /// left out on purpose: the scanner reports the line inside whichever file
    /// it was reading, which can be an included file, while the file it names is
    /// the one the person chose, so a line next to that name could mislead.
    pub fn from_diagnostics(
        diagnostics: &[Diagnostic],
        grants: &[InventoryGrant],
    ) -> Self {
        let mut notes: Vec<ScanNote> = Vec::new();
        for diagnostic in diagnostics {
            let file = file_label(&diagnostic.source, grants);
            let message = cleaned(&diagnostic.message, MAX_NOTE_MESSAGE_CHARS);
            if let Some(existing) = notes
                .iter_mut()
                .find(|note| note.file == file && note.message == message)
            {
                existing.count = existing.count.saturating_add(1);
            } else if notes.len() < MAX_SCAN_NOTE_KINDS {
                notes.push(ScanNote {
                    file,
                    message,
                    count: 1,
                });
            }
        }
        Self {
            notes,
            total: diagnostics.len(),
        }
    }
}

/// The folder and name of the chosen file behind a grant label, or the label
/// itself when no grant carries it.
fn file_label(source: &str, grants: &[InventoryGrant]) -> String {
    let path = grants
        .iter()
        .find(|grant| grant.label() == source)
        .and_then(|grant| grant.entries().first());
    match path {
        Some(path) => cleaned(&short_path(path), MAX_NOTE_FILE_CHARS),
        None => cleaned(source, MAX_NOTE_FILE_CHARS),
    }
}

fn short_path(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let parent = path
        .parent()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned());
    match parent {
        Some(parent) if !name.is_empty() => format!("{parent}/{name}"),
        _ if !name.is_empty() => name,
        _ => "selected file".into(),
    }
}

/// Bounded single-line text: control and bidirectional characters become the
/// replacement character, and an over-long value ends in an ellipsis.
fn cleaned(value: &str, maximum_chars: usize) -> String {
    let total = value.chars().count();
    let too_long = total > maximum_chars;
    let keep = if too_long {
        maximum_chars.saturating_sub(3)
    } else {
        total
    };
    let mut output: String = value
        .chars()
        .take(keep)
        .map(|character| {
            if character.is_control() || unsafe_format_character(character) {
                '\u{fffd}'
            } else {
                character
            }
        })
        .collect();
    if too_long {
        output.push_str("...");
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_devops_ssh::GrantKind;

    fn diagnostic(source: &str, line: Option<usize>, message: &str) -> Diagnostic {
        Diagnostic {
            source: source.into(),
            line,
            message: message.into(),
        }
    }

    #[test]
    fn identical_notes_are_counted_once_per_file() {
        let notes = ScanNotes::from_diagnostics(
            &[
                diagnostic("a", Some(3), "conditional Match block excluded"),
                diagnostic("a", Some(9), "conditional Match block excluded"),
                diagnostic("b", Some(3), "conditional Match block excluded"),
                diagnostic("a", None, "include cycle skipped"),
            ],
            &[],
        );
        assert_eq!(notes.total, 4);
        assert_eq!(notes.omitted(), 0);
        assert_eq!(
            notes
                .notes
                .iter()
                .map(|note| (note.file.as_str(), note.message.as_str(), note.count))
                .collect::<Vec<_>>(),
            [
                ("a", "conditional Match block excluded", 2),
                ("b", "conditional Match block excluded", 1),
                ("a", "include cycle skipped", 1),
            ]
        );
        assert!(ScanNotes::from_diagnostics(&[], &[]).is_empty());
    }

    #[test]
    fn kinds_are_bounded_but_never_lost_from_the_total() {
        let diagnostics = (0..MAX_SCAN_NOTE_KINDS + 5)
            .map(|index| diagnostic("a", Some(index), &format!("kind {index}")))
            .chain([diagnostic("a", Some(1), "kind 0")])
            .collect::<Vec<_>>();
        let notes = ScanNotes::from_diagnostics(&diagnostics, &[]);
        assert_eq!(notes.notes.len(), MAX_SCAN_NOTE_KINDS);
        assert_eq!(notes.total, MAX_SCAN_NOTE_KINDS + 6);
        // The repeat of a kept kind is still counted; five new kinds are not kept.
        assert_eq!(notes.notes[0].count, 2);
        assert_eq!(notes.omitted(), 5);
    }

    #[test]
    fn hostile_or_oversized_text_is_made_safe_and_bounded() {
        let long = "x".repeat(500);
        let notes = ScanNotes::from_diagnostics(
            &[
                diagnostic("na\u{202e}me\n", None, "a\u{202e}b\u{061c}c\u{1b}d"),
                diagnostic("a", None, &long),
            ],
            &[],
        );
        assert_eq!(notes.notes[0].file, "na\u{fffd}me\u{fffd}");
        assert_eq!(notes.notes[0].message, "a\u{fffd}b\u{fffd}c\u{fffd}d");
        let message = &notes.notes[1].message;
        assert_eq!(message.chars().count(), MAX_NOTE_MESSAGE_CHARS);
        assert!(message.ends_with("..."));
        let exact = "y".repeat(MAX_NOTE_MESSAGE_CHARS);
        assert_eq!(cleaned(&exact, MAX_NOTE_MESSAGE_CHARS), exact);
    }

    #[test]
    fn a_grant_label_becomes_the_folder_and_name_of_the_chosen_file() {
        let temporary = tempfile::tempdir().unwrap();
        let folder = temporary.path().join(".ssh");
        std::fs::create_dir(&folder).unwrap();
        let config = folder.join("config");
        std::fs::write(&config, "Host a\n").unwrap();
        let grant =
            InventoryGrant::new("selected-1", &folder, [&config], GrantKind::User)
                .unwrap();
        let notes = ScanNotes::from_diagnostics(
            &[
                diagnostic("selected-1", Some(2), "include cycle skipped"),
                diagnostic("selected-9", Some(2), "include cycle skipped"),
            ],
            &[grant],
        );
        assert_eq!(notes.notes[0].file, ".ssh/config");
        // An unknown label is shown as it is, never as a guessed path.
        assert_eq!(notes.notes[1].file, "selected-9");
        // The label never exposes the rest of the path.
        assert!(!notes.notes[0]
            .file
            .contains(temporary.path().to_string_lossy().as_ref()));
    }
}
