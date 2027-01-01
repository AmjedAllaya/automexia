//! The file that remembers which actions are used most and which are pinned.
//!
//! It lives beside the saved actions but apart from them, so using an action never
//! changes what is saved, and losing this file costs nothing but the order of the
//! list. It is private to the person and says nothing about commands or values.
//! Only the Quick Actions worker reads and writes it.

use std::{
    fs::{self, TryLockError},
    path::{Path, PathBuf},
    time::SystemTime,
};

use automexia_command_productivity::actions::{
    ActionUsage, UsageChange, UsageError, MAX_ACTION_USAGE_BYTES,
};

use crate::automexia::private_fs::{
    atomic_write_private, open_private_lock, read_bounded_regular, WriteLock,
};

pub const USAGE_FILE_NAME: &str = "usage.json";
const USAGE_LOCK_NAME: &str = ".usage.lock";
const USAGE_STAGING_PREFIX: &str = ".usage-stage-";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UsageSaveError {
    /// Another window is writing. Trying again in a moment works.
    Busy,
    /// It cannot be written here. What was used counts until the app closes.
    Unavailable,
}

/// What tells one version of the file from another without reading it.
type Stamp = Option<(SystemTime, u64)>;

pub(super) struct UsageStore {
    root: PathBuf,
    /// The version of the file that was read last, or `None` before that.
    seen: Option<Stamp>,
}

impl UsageStore {
    pub(super) fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            seen: None,
        }
    }

    /// What the file says, when it changed since it was last read: another window
    /// may have written it. A file that cannot be read counts as empty.
    pub(super) fn changed(&mut self) -> Option<ActionUsage> {
        let stamp = self.stamp();
        if self.seen == Some(stamp) {
            return None;
        }
        self.seen = Some(stamp);
        Some(self.read().unwrap_or_default())
    }

    /// Adds `changes` to what the file says now, which keeps what other windows
    /// wrote, and returns the result.
    pub(super) fn save(
        &mut self,
        changes: &[UsageChange],
        now_ms: u64,
        is_saved: impl Fn(&str) -> bool,
    ) -> Result<ActionUsage, UsageSaveError> {
        let lock = open_private_lock(&self.root.join(USAGE_LOCK_NAME))
            .map_err(|_| UsageSaveError::Unavailable)?;
        let _lock = WriteLock::try_acquire(lock).map_err(|error| match error {
            TryLockError::WouldBlock => UsageSaveError::Busy,
            TryLockError::Error(_) => UsageSaveError::Unavailable,
        })?;
        let mut usage = match self.read() {
            Ok(usage) => usage,
            // What a later version wrote is not this version's to replace.
            Err(UsageError::NewerVersion) => return Err(UsageSaveError::Unavailable),
            Err(UsageError::Malformed | UsageError::TooLarge) => ActionUsage::default(),
        };
        for change in changes {
            usage.apply(change);
        }
        usage.tidy(now_ms, is_saved);
        let bytes = usage.to_json().map_err(|_| UsageSaveError::Unavailable)?;
        atomic_write_private(
            &self.root,
            &self.path(),
            &bytes,
            MAX_ACTION_USAGE_BYTES,
            USAGE_STAGING_PREFIX,
        )
        .map_err(|_| UsageSaveError::Unavailable)?;
        self.seen = Some(self.stamp());
        Ok(usage)
    }

    fn path(&self) -> PathBuf {
        self.root.join(USAGE_FILE_NAME)
    }

    fn read(&self) -> Result<ActionUsage, UsageError> {
        match read_bounded_regular(&self.path(), MAX_ACTION_USAGE_BYTES) {
            Ok(Some(bytes)) => ActionUsage::parse(&bytes),
            Ok(None) => Ok(ActionUsage::default()),
            Err(_) => Err(UsageError::Malformed),
        }
    }

    fn stamp(&self) -> Stamp {
        let metadata = fs::symlink_metadata(self.path()).ok()?;
        Some((metadata.modified().ok()?, metadata.len()))
    }
}
