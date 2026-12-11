//! Pure matching of a table to a Quick Action's `TableRowBinding`.
//!
//! The caller owns the table (header and cells as text) and the shell. This
//! module only decides whether an action applies to a header and which cell
//! fills which placeholder. Quoting, review, and insertion stay with
//! `expand_for_shell` and the existing review flow, so a table cell is as
//! untrusted as any typed placeholder value.

use std::fmt;

use super::activation::PlaceholderBindings;
use super::model::TableRowBinding;
use super::validation::MAX_PLACEHOLDERS_PER_ACTION;

/// Most columns one action may bind, equal to the placeholders it may declare.
pub const MAX_TABLE_ROW_BINDINGS: usize = MAX_PLACEHOLDERS_PER_ACTION;
/// Most extra header names one action may require.
pub const MAX_TABLE_REQUIRED_COLUMNS: usize = 32;
/// Longest header name an action may bind or require, in UTF-8 bytes.
pub const MAX_TABLE_COLUMN_NAME_BYTES: usize = 128;

/// Names a column the way an action compares it: trimmed, with each run of
/// whitespace collapsed to one space, and without case.
pub fn normalize_column_name(name: &str) -> String {
    let mut normalized = String::with_capacity(name.len());
    for word in name.split_whitespace() {
        if !normalized.is_empty() {
            normalized.push(' ');
        }
        normalized.extend(word.chars().flat_map(char::to_lowercase));
    }
    normalized
}

/// Whether a cell says "no value" the way command-line tools print it. Such a
/// cell binds nothing, so the placeholder falls back to its default or asks,
/// rather than inserting the marker as if it were an argument.
pub fn is_unset_cell(cell: &str) -> bool {
    let cell = cell.trim();
    cell.is_empty()
        || cell == "-"
        || cell == "--"
        || ["<none>", "<unknown>", "<nil>", "n/a"]
            .iter()
            .any(|marker| cell.eq_ignore_ascii_case(marker))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowBindError {
    /// The header has no column with this name.
    MissingColumn(String),
    /// The header repeats this name, so the cell is ambiguous.
    AmbiguousColumn(String),
}

impl fmt::Display for RowBindError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingColumn(name) => {
                write!(formatter, "the table has no {name:?} column")
            }
            Self::AmbiguousColumn(name) => {
                write!(formatter, "the table has more than one {name:?} column")
            }
        }
    }
}

impl std::error::Error for RowBindError {}

pub(super) fn normalized_header<S: AsRef<str>>(header: &[S]) -> Vec<String> {
    header
        .iter()
        .map(|cell| normalize_column_name(cell.as_ref()))
        .collect()
}

fn find_column(header: &[String], name: &str) -> Result<usize, RowBindError> {
    let wanted = normalize_column_name(name);
    let mut found = None;
    for (index, cell) in header.iter().enumerate() {
        if *cell == wanted {
            if found.is_some() {
                return Err(RowBindError::AmbiguousColumn(name.to_owned()));
            }
            found = Some(index);
        }
    }
    found.ok_or_else(|| RowBindError::MissingColumn(name.to_owned()))
}

impl TableRowBinding {
    /// Whether every bound and required column appears exactly once.
    pub fn matches_header<S: AsRef<str>>(&self, header: &[S]) -> bool {
        self.matches_normalized(&normalized_header(header))
    }

    /// `matches_header` for a header already passed through
    /// `normalized_header`, so one header can be checked against many actions.
    pub(super) fn matches_normalized(&self, header: &[String]) -> bool {
        self.first_header_problem(header).is_none()
    }

    fn first_header_problem(&self, header: &[String]) -> Option<RowBindError> {
        self.requires
            .iter()
            .chain(self.bindings.iter().map(|binding| &binding.column))
            .find_map(|name| find_column(header, name).err())
    }

    /// Reads the bound cells of one row. A short row or an unset cell leaves
    /// its placeholder unbound; the action's own default or prompt then
    /// decides, and a required placeholder without a value fails expansion.
    pub fn bind_row<S: AsRef<str>>(
        &self,
        header: &[S],
        row: &[S],
    ) -> Result<PlaceholderBindings, RowBindError> {
        let header = normalized_header(header);
        if let Some(problem) = self.first_header_problem(&header) {
            return Err(problem);
        }
        let mut bindings = PlaceholderBindings::default();
        for binding in &self.bindings {
            let index = find_column(&header, &binding.column)?;
            let Some(cell) = row.get(index) else {
                continue;
            };
            if !is_unset_cell(cell.as_ref()) {
                bindings.insert(binding.placeholder.clone(), cell.as_ref().trim());
            }
        }
        Ok(bindings)
    }
}
