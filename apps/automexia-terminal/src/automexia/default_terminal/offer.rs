//! When to ask a person to make Automexia their default terminal (ADR 0134).
//!
//! The answer is remembered in Automexia's own folder. A question that cannot be
//! remembered is never asked, so that it cannot come back at every start.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::automexia::private_fs::{self, WriteLock};

const FOLDER: &str = "default-terminal";
const FILE: &str = "question.json";
const LOCK: &str = "question.lock";
const MAX_BYTES: usize = 1024;

const DAY: u64 = 24 * 60 * 60;
/// A question that was shown and left unanswered may return after this long.
const AFTER_SHOWN: u64 = DAY;
/// "Ask later" waits this long.
const AFTER_LATER: u64 = 7 * DAY;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Record {
    /// The person decided: never ask again.
    never: bool,
    /// Do not ask before this moment, in seconds since 1970.
    not_before: u64,
}

impl Record {
    fn due(self, now: u64) -> bool {
        // A clock that was set far ahead and back must not silence the question
        // for years.
        !self.never && (now >= self.not_before || self.not_before > now + AFTER_LATER)
    }
}

/// The folder that holds what Automexia remembers about the default terminal.
pub(super) fn folder() -> io::Result<PathBuf> {
    let data = rio_backend::config::product::try_config_dir_path()
        .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    folder_in(&data)
}

pub(super) fn folder_in(data: &Path) -> io::Result<PathBuf> {
    std::fs::create_dir_all(data)?;
    let folder = std::fs::canonicalize(data)?.join(FOLDER);
    private_fs::ensure_private_child_directory(&folder).map_err(refused)?;
    Ok(folder)
}

pub(super) fn refused(error: private_fs::PrivateFsError) -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        format!(
            "Automexia's private folder could not be used ({:?}).",
            error.code()
        ),
    )
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or(Duration::ZERO)
        .as_secs()
}

/// Read, change and write the record while no other Automexia does.
fn change<T>(folder: &Path, edit: impl FnOnce(&mut Record) -> T) -> io::Result<T> {
    let lock = private_fs::open_private_lock(&folder.join(LOCK)).map_err(refused)?;
    let _lock = WriteLock::try_acquire(lock)
        .map_err(|_| io::Error::from(io::ErrorKind::WouldBlock))?;
    let path = folder.join(FILE);
    // A record that cannot be read means nothing was decided yet; writing it
    // again replaces it.
    let mut record = private_fs::read_bounded_regular(&path, MAX_BYTES)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok())
        .unwrap_or_default();
    let before = record;
    let result = edit(&mut record);
    if record != before {
        let bytes = serde_json::to_vec(&record)?;
        private_fs::atomic_write_private(folder, &path, &bytes, MAX_BYTES, ".ask-")
            .map_err(refused)?;
    }
    Ok(result)
}

/// Whether to show the question now. When it says yes, it has already noted
/// that the question was shown, so another window or start does not ask too.
fn claim_at(folder: &Path, now: u64) -> io::Result<bool> {
    change(folder, |record| {
        let due = record.due(now);
        if due {
            record.not_before = now + AFTER_SHOWN;
        }
        due
    })
}

fn later_at(folder: &Path, now: u64) -> io::Result<()> {
    change(folder, |record| record.not_before = now + AFTER_LATER)
}

fn never_in(folder: &Path) -> io::Result<()> {
    change(folder, |record| record.never = true)
}

/// Take the turn to ask, when one is due. Reads and writes a file, so it
/// belongs on a worker thread, as do [`later`] and [`never`].
pub fn claim() -> bool {
    folder()
        .and_then(|folder| claim_at(&folder, now()))
        .unwrap_or_else(|error| {
            tracing::debug!("the default terminal question is not asked: {error}");
            false
        })
}

/// The person chose "Ask later".
pub fn later() {
    if let Err(error) = folder().and_then(|folder| later_at(&folder, now())) {
        tracing::warn!("could not note the answer about the default terminal: {error}");
    }
}

/// The person decided, either way, so never ask again.
pub fn never() {
    if let Err(error) = folder().and_then(|folder| never_in(&folder)) {
        tracing::warn!("could not note the answer about the default terminal: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let folder = folder_in(&root.path().join("config")).unwrap();
        (root, folder)
    }

    #[test]
    fn asks_once_and_then_waits_a_day_for_an_unanswered_question() {
        let (_root, folder) = fresh();
        let now = 1_000 * DAY;
        assert!(claim_at(&folder, now).unwrap());
        assert!(!claim_at(&folder, now).unwrap());
        assert!(!claim_at(&folder, now + DAY - 1).unwrap());
        assert!(claim_at(&folder, now + DAY).unwrap());
    }

    #[test]
    fn ask_later_waits_a_week() {
        let (_root, folder) = fresh();
        let now = 1_000 * DAY;
        assert!(claim_at(&folder, now).unwrap());
        later_at(&folder, now).unwrap();
        assert!(!claim_at(&folder, now + 7 * DAY - 1).unwrap());
        assert!(claim_at(&folder, now + 7 * DAY).unwrap());
    }

    #[test]
    fn a_decision_is_kept_for_good() {
        let (_root, folder) = fresh();
        never_in(&folder).unwrap();
        assert!(!claim_at(&folder, u64::MAX / 2).unwrap());
        // "Ask later" from an older window does not undo it.
        later_at(&folder, 0).unwrap();
        assert!(!claim_at(&folder, u64::MAX / 2).unwrap());
    }

    #[test]
    fn a_clock_set_back_does_not_silence_the_question() {
        let (_root, folder) = fresh();
        later_at(&folder, 10_000 * DAY).unwrap();
        assert!(claim_at(&folder, 1_000 * DAY).unwrap());
    }

    #[test]
    fn a_damaged_record_is_replaced() {
        let (_root, folder) = fresh();
        never_in(&folder).unwrap();
        std::fs::write(folder.join(FILE), b"{not json").unwrap();
        assert!(claim_at(&folder, 1_000 * DAY).unwrap());
        assert!(!claim_at(&folder, 1_000 * DAY).unwrap());
    }

    #[test]
    fn does_not_ask_when_the_answer_cannot_be_kept() {
        let (_root, folder) = fresh();
        // A folder in the record's place cannot be replaced.
        std::fs::create_dir(folder.join(FILE)).unwrap();
        assert!(claim_at(&folder, 1_000 * DAY).is_err());
    }

    #[test]
    fn does_not_ask_while_another_copy_is_writing() {
        let (_root, folder) = fresh();
        let lock = private_fs::open_private_lock(&folder.join(LOCK)).unwrap();
        let held = WriteLock::try_acquire(lock).unwrap();
        assert_eq!(
            claim_at(&folder, 1_000 * DAY).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        drop(held);
        assert!(claim_at(&folder, 1_000 * DAY).unwrap());
    }
}
