//! The hosts of the person's own SSH settings, read for the list.
//!
//! Only `~/.ssh/config` and what it includes from that folder, and only when the
//! person runs the command. The reader never evaluates anything, and nothing is
//! copied: `ssh` gets the name and reads the same file itself.
use automexia_devops_ssh::{
    scan_inventory, ConnectionRecord, GrantKind, InventoryError, InventoryGrant,
    InventoryLimits,
};
use std::{io, path::Path};

/// What happened to the settings, for a list that should not look complete when
/// it is not.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reading {
    /// Read, or there are none.
    Whole,
    /// Some included files were left unread.
    Partly,
    Refused(String),
}

impl Reading {
    pub(super) fn note(&self) -> Option<String> {
        match self {
            Self::Whole => None,
            Self::Partly => Some(
                "Not listed: hosts in files that your SSH settings include from outside ~/.ssh or through a link. They open by their full name.".to_owned(),
            ),
            Self::Refused(reason) => Some(format!(
                "The hosts in your SSH settings are not listed: {reason}"
            )),
        }
    }
}

pub(super) fn read(home: Option<&Path>) -> (Vec<ConnectionRecord>, Reading) {
    let Some(home) = home else {
        return (Vec::new(), Reading::Whole);
    };
    match scan(home) {
        Ok(None) => (Vec::new(), Reading::Whole),
        Ok(Some((records, whole))) => {
            let reading = if whole {
                Reading::Whole
            } else {
                Reading::Partly
            };
            (records, reading)
        }
        Err(InventoryError::Source {
            line: Some(line),
            message,
            ..
        }) => (
            Vec::new(),
            Reading::Refused(format!("line {line}: {message}")),
        ),
        Err(InventoryError::Source { message, .. }) => {
            (Vec::new(), Reading::Refused(message))
        }
        Err(error) => (Vec::new(), Reading::Refused(error.to_string())),
    }
}

fn scan(home: &Path) -> Result<Option<(Vec<ConnectionRecord>, bool)>, InventoryError> {
    let unreadable = |error: io::Error| {
        InventoryError::Grant(format!(
            "the file could not be opened ({:?})",
            error.kind()
        ))
    };
    // Settings kept elsewhere and linked from here are read where they are.
    let entry = match home.join(".ssh").join("config").canonicalize() {
        Ok(entry) => entry,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(unreadable(error)),
    };
    let Some(folder) = entry.parent() else {
        return Ok(None);
    };
    let grant = InventoryGrant::new("ssh-settings", folder, [&entry], GrantKind::User)?;
    let outcome = scan_inventory(&[grant], InventoryLimits::default(), 1)?;
    let whole = !outcome
        .diagnostics
        .iter()
        .any(automexia_devops_ssh::Diagnostic::is_unread_include);
    let records = outcome
        .snapshot
        .records
        .into_iter()
        .filter(|record| opens_by_name(&record.alias))
        .collect();
    Ok(Some((records, whole)))
}

/// Whether `ssh` finds this host by its name alone, whatever shell a printed
/// command is pasted into. `ssh` reads a user before `@`, so a name with one is
/// never looked up as it is written.
fn opens_by_name(alias: &str) -> bool {
    alias
        .chars()
        .all(|character| character.is_alphanumeric() || "-_./+".contains(character))
}

#[cfg(test)]
mod tests;
