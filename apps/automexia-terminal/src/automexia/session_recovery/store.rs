use super::{Checkpoint, Snapshot, MAX_BYTES};
use crate::automexia::private_fs::{self, WriteLock};
use automexia_extension_runtime::{BoundedWorker, RefreshSubmission};
use std::{
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StoreError {
    Invalid,
    Version,
    Busy,
    Io,
    Worker,
    Timeout,
    Protection,
    Capture,
}
impl From<private_fs::PrivateFsError> for StoreError {
    fn from(_: private_fs::PrivateFsError) -> Self {
        Self::Io
    }
}

pub enum StoreOutcome {
    Loaded {
        checkpoint: Checkpoint,
        restore: Snapshot,
        recovered: bool,
        /// A saved file could not be understood and was renamed.
        set_aside: bool,
    },
    Prepared {
        snapshot: Snapshot,
        missing_folders: usize,
    },
    Saved {
        retired: bool,
    },
}
enum Operation {
    Load,
    Save {
        checkpoint: Checkpoint,
        retire: bool,
    },
    Prepare(Snapshot),
}
struct Request {
    operation: Operation,
}
trait CloneIntoCheckpoint {
    fn checkpoint(&self) -> Checkpoint;
}
impl CloneIntoCheckpoint for Snapshot {
    fn checkpoint(&self) -> Checkpoint {
        self.clone().into()
    }
}
impl CloneIntoCheckpoint for Checkpoint {
    fn checkpoint(&self) -> Checkpoint {
        self.clone()
    }
}

/// Cheap identity of the checkpoint file this owner last wrote. The directory
/// lock excludes other Automexia writers, so an unchanged stamp is enough to
/// trust that the file still holds the bytes behind `Store::digest`.
#[derive(Clone, Copy, PartialEq, Eq)]
struct FileStamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
}
impl FileStamp {
    fn of(path: &Path) -> Option<Self> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        metadata.is_file().then(|| Self {
            len: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

struct Store {
    directory: PathBuf,
    _lock: WriteLock,
    protection: std::cell::RefCell<super::protection::Protection>,
    digest: std::cell::Cell<Option<[u8; 32]>>,
    /// Stamp of `workspace.json` immediately after the write behind `digest`.
    written: std::cell::Cell<Option<FileStamp>>,
}
fn cleanup_staged(directory: &Path) -> Result<(), StoreError> {
    // The lifetime lock excludes live writers. Only reserved, private regular
    // staging files are ours; cap startup work even in a hostile directory.
    for entry in std::fs::read_dir(directory)
        .map_err(|_| StoreError::Io)?
        .take(128)
    {
        let entry = entry.map_err(|_| StoreError::Io)?;
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|n| n.starts_with(".session-staged-"))
        {
            continue;
        }
        let path = entry.path();
        if private_fs::inspect_private_file(&path).is_ok() {
            std::fs::remove_file(path).map_err(|_| StoreError::Io)?;
        }
    }
    Ok(())
}
impl Store {
    fn open(root: &Path) -> Result<Self, StoreError> {
        private_fs::inspect_directory(root)?;
        let state = root.join("state");
        private_fs::ensure_private_child_directory(&state)?;
        let directory = state.join("session-v1");
        private_fs::ensure_private_child_directory(&directory)?;
        let file = private_fs::open_private_lock(&directory.join("owner.lock"))?;
        let lock = WriteLock::try_acquire(file).map_err(|_| StoreError::Busy)?;
        cleanup_staged(&directory)?;
        Ok(Self {
            directory,
            _lock: lock,
            protection: std::cell::RefCell::new(super::protection::Protection::new(root)),
            digest: std::cell::Cell::new(None),
            written: std::cell::Cell::new(None),
        })
    }
    fn read(&self, name: &str) -> Result<Option<Checkpoint>, StoreError> {
        private_fs::validate_private_child_directory(&self.directory)?;
        private_fs::read_bounded_regular(&self.directory.join(name), MAX_BYTES)?
            .map(|bytes| {
                self.protection
                    .borrow_mut()
                    .open(&bytes)
                    .and_then(|plain| Checkpoint::decode(&plain))
            })
            .transpose()
    }
    fn load(&self) -> Result<(Checkpoint, bool), StoreError> {
        match self.read("workspace.json") {
            Ok(Some(snapshot)) => Ok((snapshot, false)),
            Err(error @ (StoreError::Version | StoreError::Protection)) => Err(error),
            primary => match self.read("previous.json") {
                Ok(Some(snapshot)) => Ok((snapshot, true)),
                Ok(None) if matches!(primary, Ok(None)) => {
                    Ok((Snapshot::default().into(), false))
                }
                Err(error @ (StoreError::Version | StoreError::Protection)) => Err(error),
                _ => Err(StoreError::Invalid),
            },
        }
    }
    /// Promote before starting a new workspace. Ordinary periodic saves never
    /// replace this manual candidate. A trivial visit cannot displace real work.
    fn begin(&self) -> Result<(Checkpoint, Snapshot, bool), StoreError> {
        let (current, recovered) = self.load()?;
        let archived = self.read("restore.json")?;
        let promote = !current.incomplete_restore
            && !current.snapshot.windows.is_empty()
            && archived
                .as_ref()
                .is_none_or(|old| !old.noteworthy() || current.noteworthy());
        let restore = if promote {
            if archived.as_ref() != Some(&current) {
                self.write("restore.json", &current.encode()?)?;
            }
            current.snapshot.clone()
        } else {
            archived.map(|c| c.snapshot).unwrap_or_default()
        };
        Ok((current, restore, recovered))
    }
    fn write(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let encrypted = self.protection.borrow_mut().seal(bytes)?;
        private_fs::atomic_write_private(
            &self.directory,
            &self.directory.join(name),
            &encrypted,
            MAX_BYTES,
            ".session-staged-",
        )
        .map_err(Into::into)
    }
    /// Renames each saved file that opens but cannot be understood, so one
    /// damaged file does not end recovery on every later start. Newer versions
    /// and files that cannot be decrypted are left in place.
    fn set_aside_unreadable(&self) -> Result<bool, StoreError> {
        let mut found = false;
        for name in ["workspace.json", "previous.json", "restore.json"] {
            if matches!(self.read(name), Err(StoreError::Invalid)) {
                let kept = self.directory.join(format!("{name}.unreadable"));
                std::fs::rename(self.directory.join(name), kept)
                    .map_err(|_| StoreError::Io)?;
                found = true;
            }
        }
        Ok(found)
    }
    fn retire_previous(&self) -> Result<(), StoreError> {
        // Tombstones first prevent an interrupted deletion from resurrecting an
        // obsolete candidate. Never enumerate or delete another owner's files.
        let empty = Checkpoint::from(Snapshot::default()).encode()?;
        for name in ["restore.json", "previous.json"] {
            self.write(name, &empty)?;
            let path = self.directory.join(name);
            private_fs::inspect_private_file(&path)?;
            std::fs::remove_file(path).map_err(|_| StoreError::Io)?;
        }
        Ok(())
    }

    fn save(&self, snapshot: &impl CloneIntoCheckpoint) -> Result<(), StoreError> {
        let mut snapshot = snapshot.checkpoint();
        let budget = (4_000_000 / snapshot.snapshot.session_count().max(1))
            .min(rio_backend::crosswords::archive::MAX_CELLS);
        for session in snapshot
            .snapshot
            .windows
            .iter_mut()
            .flat_map(|w| &mut w.tabs)
            .flat_map(|t| &mut t.nodes)
            .filter_map(|n| match n {
                super::Node::Pane { sessions, .. } => Some(sessions),
                _ => None,
            })
            .flatten()
        {
            if let Some(source) = session.source.take() {
                session.history =
                    Some(Arc::new(source.capture(budget).ok_or(StoreError::Capture)?));
            }
        }
        let candidate = zeroize::Zeroizing::new(snapshot.encode()?);
        use sha2::Digest;
        let digest: [u8; 32] = sha2::Sha256::digest(candidate.as_slice()).into();
        // Foreign or non-regular backup storage is refused before any shortcut.
        match std::fs::symlink_metadata(self.directory.join("previous.json")) {
            Ok(_) => {
                private_fs::inspect_private_file(&self.directory.join("previous.json"))?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(StoreError::Io),
        }
        // An unchanged checkpoint over the file this owner wrote needs neither
        // the read, decrypt, inflate and parse of the previous file nor any
        // write. The stamp keeps the shortcut honest: a file that was removed,
        // replaced or resized since our write falls through to the full path.
        if self.digest.get() == Some(digest)
            && self.written.get().is_some()
            && self.written.get() == FileStamp::of(&self.directory.join("workspace.json"))
        {
            return Ok(());
        }
        let (previous, recovered) = self.load()?;
        if !recovered && self.digest.get() == Some(digest) {
            return Ok(());
        }
        if snapshot.snapshot.windows.is_empty() {
            // A successful clean decision is authoritative even if backup
            // replacement fails or the process dies immediately afterwards.
            self.digest.set(None);
            self.written.set(None);
            self.write("workspace.json", &candidate)?;
            return self.write("previous.json", &candidate);
        }
        if previous.snapshot.windows.is_empty() {
            self.write("previous.json", &candidate)?;
        } else {
            self.write("previous.json", &previous.encode()?)?;
        }
        self.digest.set(None);
        self.written.set(None);
        self.write("workspace.json", &candidate)?;
        self.digest.set(Some(digest));
        self.written
            .set(FileStamp::of(&self.directory.join("workspace.json")));
        Ok(())
    }
}

/// One disk owner and one admitted operation. A newer checkpoint replaces the
/// pending checkpoint in memory. One explicit restore may wait behind those
/// writes; it never creates another worker or admits duplicate restore requests.
pub struct RecoveryService {
    worker: BoundedWorker<Request>,
    completed: mpsc::Receiver<Result<StoreOutcome, StoreError>>,
    pending: bool,
    pending_save: bool,
    deadline: Option<Instant>,
    failed: bool,
    latest: Option<Checkpoint>,
    prepare_after_save: Option<Snapshot>,
    retire_pending: bool,
}
impl RecoveryService {
    pub fn new(root: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let (sender, completed) = mpsc::sync_channel(1);
        let store = Mutex::new(None::<Store>);
        let worker =
            BoundedWorker::new("session-recovery", 1, move |request: Request| {
                let result = (|| {
                    let mut owner = store.lock().map_err(|_| StoreError::Worker)?;
                    match request.operation {
                        Operation::Load => {
                            if owner.is_none() {
                                *owner = Some(Store::open(&root)?);
                            }
                            let store = owner.as_ref().ok_or(StoreError::Worker)?;
                            let mut set_aside = false;
                            let (checkpoint, restore, recovered) = match store.begin() {
                                Err(StoreError::Invalid) => {
                                    set_aside = store.set_aside_unreadable()?;
                                    store.begin()?
                                }
                                loaded => loaded?,
                            };
                            Ok(StoreOutcome::Loaded {
                                checkpoint,
                                restore,
                                recovered,
                                set_aside,
                            })
                        }
                        Operation::Save { checkpoint, retire } => {
                            let store = owner.as_ref().ok_or(StoreError::Worker)?;
                            store.save(&checkpoint)?;
                            if retire {
                                store.retire_previous()?;
                            }
                            Ok(StoreOutcome::Saved { retired: retire })
                        }
                        Operation::Prepare(mut snapshot) => {
                            if !snapshot.validate() {
                                return Err(StoreError::Invalid);
                            }
                            let mut missing_folders = 0;
                            for session in snapshot
                                .windows
                                .iter_mut()
                                .flat_map(|w| &mut w.tabs)
                                .flat_map(|t| &mut t.nodes)
                                .filter_map(|node| match node {
                                    super::Node::Pane { sessions, .. } => Some(sessions),
                                    _ => None,
                                })
                                .flatten()
                            {
                                // Guest paths are never probed through a network share
                                // or a process. WSL receives a typed --cd only after consent.
                                if !matches!(session.profile, super::Profile::Wsl { .. })
                                    && session
                                        .cwd
                                        .as_deref()
                                        .is_some_and(|cwd| !Path::new(cwd).is_dir())
                                {
                                    session.cwd = None;
                                    missing_folders += 1;
                                }
                            }
                            Ok(StoreOutcome::Prepared {
                                snapshot,
                                missing_folders,
                            })
                        }
                    }
                })();
                if sender.try_send(result).is_ok() {
                    wake();
                }
            });
        Self {
            worker,
            completed,
            pending: false,
            pending_save: false,
            deadline: None,
            failed: false,
            latest: None,
            prepare_after_save: None,
            retire_pending: false,
        }
    }
    fn submit(&mut self, operation: Operation) -> bool {
        if self.failed || self.pending {
            return false;
        }
        let saving = matches!(operation, Operation::Save { .. });
        if self.worker.try_submit(Request { operation }) != RefreshSubmission::Queued {
            self.failed = true;
            self.prepare_after_save = None;
            return false;
        }
        self.pending = true;
        self.pending_save = saving;
        self.deadline = Some(Instant::now() + Duration::from_secs(5));
        true
    }
    pub fn load(&mut self) -> bool {
        self.submit(Operation::Load)
    }
    pub fn prepare(&mut self, snapshot: Snapshot) -> bool {
        if self.failed || self.retire_pending || self.prepare_after_save.is_some() {
            return false;
        }
        if self.pending {
            if !self.pending_save {
                return false;
            }
            self.prepare_after_save = Some(snapshot);
            return true;
        }
        self.submit(Operation::Prepare(snapshot))
    }
    pub fn save(&mut self, snapshot: impl Into<Checkpoint>) {
        let snapshot = snapshot.into();
        if self.failed {
            return;
        }
        if self.pending {
            self.latest = Some(snapshot);
        } else {
            self.submit(Operation::Save {
                checkpoint: snapshot,
                retire: self.retire_pending,
            });
        }
    }
    pub fn save_and_retire(&mut self, snapshot: Checkpoint) {
        self.retire_pending = true;
        self.save(snapshot);
    }
    pub fn retiring(&self) -> bool {
        self.retire_pending
    }
    pub fn take(&mut self, now: Instant) -> Option<Result<StoreOutcome, StoreError>> {
        if self.failed {
            return None;
        }
        if let Ok(result) = self.completed.try_recv() {
            self.pending = false;
            self.pending_save = false;
            self.deadline = None;
            if result.as_ref().is_err_and(|e| *e != StoreError::Capture) {
                self.failed = true;
                self.latest = None;
                self.prepare_after_save = None;
            } else {
                if matches!(result, Ok(StoreOutcome::Saved { retired: true })) {
                    self.retire_pending = false;
                }
                // A busy terminal is transient. Keep the retirement intent and
                // continue with the newest capture; never consume on failure.
                if let Some(snapshot) = self.latest.take() {
                    self.submit(Operation::Save {
                        checkpoint: snapshot,
                        retire: self.retire_pending,
                    });
                } else if let Some(snapshot) = self.prepare_after_save.take() {
                    self.submit(Operation::Prepare(snapshot));
                }
            }
            return Some(result);
        }
        if self.deadline.is_some_and(|time| now >= time) {
            self.failed = true;
            self.latest = None;
            self.prepare_after_save = None;
            self.deadline = None;
            self.worker.request_shutdown();
            return Some(Err(StoreError::Timeout));
        }
        None
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }
    pub fn shutdown(&mut self, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        while self.pending && !self.failed && Instant::now() < until {
            let _ = self.take(Instant::now());
            if self.pending {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        self.worker
            .shutdown_timeout(until.saturating_duration_since(Instant::now()))
    }
}
impl Drop for RecoveryService {
    fn drop(&mut self) {
        self.worker.request_shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abandoned_staging_cleanup_never_deletes_unrelated_files_or_directories() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        store.write(".session-staged-fixture", b"unused").unwrap();
        store.write("unrelated.json", b"keep").unwrap();
        std::fs::create_dir(store.directory.join(".session-staged-directory")).unwrap();
        let directory = store.directory.clone();
        drop(store);
        let _store = Store::open(root.path()).unwrap();
        assert!(!directory.join(".session-staged-fixture").exists());
        assert!(directory.join("unrelated.json").exists());
        assert!(directory.join(".session-staged-directory").is_dir());
    }
    #[test]
    fn an_unreadable_checkpoint_is_set_aside_instead_of_ending_recovery() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        // A newer format keeps its file; only one that cannot be understood moves.
        store.write("workspace.json", br#"{"version":9}"#).unwrap();
        assert!(matches!(store.begin(), Err(StoreError::Version)));
        assert!(!store.set_aside_unreadable().unwrap());
        store
            .write("workspace.json", br#"{"version":2,"unknown":true}"#)
            .unwrap();
        let path = store.directory.join("workspace.json");
        let damaged = std::fs::read(&path).unwrap();
        drop(store);
        let mut service = RecoveryService::new(root.path().into(), Arc::new(|| {}));
        assert!(service.load());
        assert!(matches!(
            completion(&mut service),
            Ok(StoreOutcome::Loaded {
                set_aside: true,
                ..
            })
        ));
        assert!(service.shutdown(Duration::from_secs(3)));
        drop(service);
        let kept = path.with_file_name("workspace.json.unreadable");
        assert_eq!(std::fs::read(kept).unwrap(), damaged);
        let store = Store::open(root.path()).unwrap();
        let snapshot = super::super::tests::fixture();
        store.save(&snapshot).unwrap();
        assert_eq!(store.load().unwrap().0.snapshot, snapshot);
    }
    #[test]
    fn successful_recovery_retires_only_consumed_versions_after_latest_save() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        let old = super::super::tests::fixture();
        store.save(&old).unwrap();
        store.begin().unwrap();
        assert!(store.read("restore.json").unwrap().is_some());
        let mut latest = old.clone();
        latest.windows[0].width = 1200;
        store.save(&latest).unwrap();
        store.retire_previous().unwrap();
        assert_eq!(store.load().unwrap().0.snapshot, latest);
        assert!(!store.directory.join("restore.json").exists());
        assert!(!store.directory.join("previous.json").exists());
        assert!(store.directory.join("owner.lock").exists());
    }
    #[test]
    fn disk_checkpoint_is_protected_and_legacy_topology_migrates() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        let mut saved = super::super::tests::fixture();
        saved.windows[0].tabs[0].title = Some("RECOVERY_FIXTURE_SENTINEL".into());
        // Exercise the same no-follow private writer used by old releases.
        private_fs::atomic_write_private(
            &store.directory,
            &store.directory.join("workspace.json"),
            &saved.encode().unwrap(),
            MAX_BYTES,
            ".fixture-",
        )
        .unwrap();
        assert_eq!(store.load().unwrap().0.snapshot, saved);
        store.save(&saved).unwrap();
        let bytes = std::fs::read(store.directory.join("workspace.json")).unwrap();
        assert!(!bytes
            .windows(b"RECOVERY_FIXTURE_SENTINEL".len())
            .any(|w| w == b"RECOVERY_FIXTURE_SENTINEL"));
        assert_eq!(store.load().unwrap().0.snapshot, saved);
    }
    #[test]
    fn unchanged_checkpoints_do_not_reencrypt_or_rewrite_files() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        let snapshot = super::super::tests::fixture();
        store.save(&snapshot).unwrap();
        let before = std::fs::read(store.directory.join("workspace.json")).unwrap();
        store.save(&snapshot).unwrap();
        assert_eq!(
            std::fs::read(store.directory.join("workspace.json")).unwrap(),
            before
        );
    }

    #[test]
    fn unchanged_checkpoint_skips_reloading_the_previous_file() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        let snapshot = super::super::tests::fixture();
        store.save(&snapshot).unwrap();
        let path = store.directory.join("workspace.json");
        let original = std::fs::metadata(&path).unwrap();
        // Same length and modification time but unreadable content: only a
        // save that never reloads the file can leave it exactly as it is.
        let tampered = vec![0xA5; original.len() as usize];
        std::fs::write(&path, &tampered).unwrap();
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(original.modified().unwrap())
            .unwrap();
        store.save(&snapshot).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), tampered);
    }
    #[test]
    fn replaced_or_removed_checkpoint_files_are_rewritten_by_an_unchanged_save() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        let snapshot = super::super::tests::fixture();
        store.save(&snapshot).unwrap();
        let path = store.directory.join("workspace.json");
        std::fs::write(&path, b"damaged").unwrap();
        store.save(&snapshot).unwrap();
        assert_eq!(
            store.load().unwrap(),
            (Checkpoint::from(snapshot.clone()), false)
        );
        std::fs::remove_file(&path).unwrap();
        store.save(&snapshot).unwrap();
        assert_eq!(store.load().unwrap(), (Checkpoint::from(snapshot), false));
    }
    #[test]
    fn failed_capture_without_a_followup_never_consumes_retry_data() {
        let root = tempfile::tempdir().unwrap();
        let original = super::super::tests::fixture();
        {
            let store = Store::open(root.path()).unwrap();
            store.save(&original).unwrap();
        }
        let mut service = RecoveryService::new(root.path().into(), Arc::new(|| {}));
        assert!(service.load());
        assert!(completion(&mut service).is_ok());
        let mut failed = original.clone();
        if let super::super::Node::Pane { sessions, .. } =
            &mut failed.windows[0].tabs[0].nodes[0]
        {
            sessions[0].source = Some(super::super::HistorySource::unavailable());
        }
        service.save_and_retire(failed.into());
        assert!(matches!(completion(&mut service), Err(StoreError::Capture)));
        assert!(service.retiring());
        assert!(service.shutdown(Duration::from_secs(3)));
        drop(service);
        let store = Store::open(root.path()).unwrap();
        assert_eq!(store.read("restore.json").unwrap(), Some(original.into()));
    }
    #[test]
    fn manual_candidate_survives_quiet_startup_and_current_checkpoints() {
        let root = tempfile::tempdir().unwrap();
        let mut important = super::super::tests::fixture();
        let second = important.windows[0].tabs[0].clone();
        important.windows[0].tabs.push(second);
        {
            let store = Store::open(root.path()).unwrap();
            store.save(&important).unwrap();
        }
        let mut service = RecoveryService::new(root.path().into(), Arc::new(|| {}));
        assert!(service.load());
        assert!(completion(&mut service).is_ok());
        service.save(super::super::tests::fixture());
        assert!(service.shutdown(Duration::from_secs(3)));
        drop(service);
        let store = Store::open(root.path()).unwrap();
        assert_eq!(store.read("restore.json").unwrap(), Some(important.into()));
    }
    #[test]
    fn failed_partial_restore_never_replaces_retry_candidate_on_restart() {
        let root = tempfile::tempdir().unwrap();
        let original = super::super::tests::fixture();
        {
            let store = Store::open(root.path()).unwrap();
            store.save(&original).unwrap();
            store.begin().unwrap();
            let mut partial: Checkpoint = original.clone().into();
            partial.snapshot.windows[0].width = 1200;
            partial.significant_activity = true;
            partial.incomplete_restore = true;
            store.save(&partial).unwrap();
        }
        let store = Store::open(root.path()).unwrap();
        let (checkpoint, retry, _) = store.begin().unwrap();
        assert!(checkpoint.incomplete_restore);
        assert_eq!(retry, original);
    }
    #[test]
    fn exclusive_owner_and_restart_preserve_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        assert!(matches!(Store::open(root.path()), Err(StoreError::Busy)));
        let snapshot = super::super::tests::fixture();
        store.save(&snapshot).unwrap();
        drop(store);
        assert_eq!(
            Store::open(root.path()).unwrap().load().unwrap().0.snapshot,
            snapshot
        );
    }
    #[test]
    fn corrupted_primary_recovers_previous_but_future_schema_is_preserved() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        let snapshot = super::super::tests::fixture();
        store.save(&snapshot).unwrap();
        store.save(&snapshot).unwrap();
        store.write("workspace.json", b"interrupted").unwrap();
        assert_eq!(store.load().unwrap(), (snapshot.clone().into(), true));
        store
            .write("workspace.json", br#"{"version":999}"#)
            .unwrap();
        assert_eq!(store.load(), Err(StoreError::Version));
        assert_eq!(store.save(&snapshot), Err(StoreError::Version));
    }
    #[test]
    fn start_clean_does_not_resurrect_backup() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        store.save(&super::super::tests::fixture()).unwrap();
        store.save(&Snapshot::default()).unwrap();
        assert_eq!(store.load().unwrap().0.snapshot, Snapshot::default());
        store.write("workspace.json", b"bad").unwrap();
        assert_eq!(store.load().unwrap().0.snapshot, Snapshot::default());
    }
    fn completion(service: &mut RecoveryService) -> Result<StoreOutcome, StoreError> {
        let until = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(result) = service.take(Instant::now()) {
                return result;
            }
            assert!(
                Instant::now() < until,
                "recovery worker did not publish completion"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    #[test]
    fn manual_restore_waits_for_admitted_and_coalesced_saves_without_replay() {
        let root = tempfile::tempdir().unwrap();
        let mut service = RecoveryService::new(root.path().into(), Arc::new(|| {}));
        assert!(service.load());
        assert!(completion(&mut service).is_ok());
        let mut first = super::super::tests::fixture();
        first.windows[0].width = 400;
        service.save(first.clone());
        let mut latest = first.clone();
        latest.windows[0].width = 600;
        service.save(latest.clone());
        let mut restored = first;
        restored.windows[0].width = 900;
        assert!(
            service.prepare(restored.clone()),
            "an admitted save must not lose the explicit restore request"
        );
        assert!(
            !service.prepare(restored.clone()),
            "duplicate requests must not queue"
        );
        assert!(matches!(
            completion(&mut service),
            Ok(StoreOutcome::Saved { .. })
        ));
        assert!(matches!(
            completion(&mut service),
            Ok(StoreOutcome::Saved { .. })
        ));
        assert!(
            !service.prepare(restored.clone()),
            "an active prepare must not queue again"
        );
        let StoreOutcome::Prepared { snapshot, .. } = completion(&mut service).unwrap()
        else {
            panic!("restore did not follow the admitted writes");
        };
        assert_eq!(snapshot.windows[0].width, restored.windows[0].width);
        assert!(service.take(Instant::now()).is_none());
        assert!(service.shutdown(Duration::from_secs(3)));
        drop(service);
        assert_eq!(
            Store::open(root.path()).unwrap().load().unwrap().0.snapshot,
            latest
        );
    }

    #[test]
    fn queued_restore_fails_closed_on_write_failure_and_during_load_or_retirement() {
        let root = tempfile::tempdir().unwrap();
        let mut service = RecoveryService::new(root.path().into(), Arc::new(|| {}));
        let snapshot = super::super::tests::fixture();
        assert!(service.load());
        assert!(!service.prepare(snapshot.clone()));
        assert!(completion(&mut service).is_ok());
        service.save_and_retire(snapshot.clone().into());
        assert!(!service.prepare(snapshot.clone()));
        assert!(matches!(
            completion(&mut service),
            Ok(StoreOutcome::Saved { retired: true })
        ));
        let mut invalid = snapshot.clone();
        invalid.version = 0;
        service.save(invalid);
        assert!(service.prepare(snapshot.clone()));
        assert!(matches!(completion(&mut service), Err(StoreError::Invalid)));
        assert!(service.prepare_after_save.is_none());
        assert!(!service.prepare(snapshot));
        assert!(service.take(Instant::now()).is_none());
        assert!(service.shutdown(Duration::from_secs(3)));
    }

    #[test]
    fn worker_coalesces_checkpoints_and_preserves_the_latest_on_shutdown() {
        let root = tempfile::tempdir().unwrap();
        let mut service = RecoveryService::new(root.path().into(), Arc::new(|| {}));
        assert!(service.load());
        assert!(matches!(
            completion(&mut service),
            Ok(StoreOutcome::Loaded { .. })
        ));
        // A macOS dock reopen reuses the same lifetime lock, never competes
        // with itself or creates a second disk owner.
        assert!(service.load());
        assert!(matches!(
            completion(&mut service),
            Ok(StoreOutcome::Loaded { .. })
        ));
        let mut snapshot = super::super::tests::fixture();
        for width in 400..600 {
            snapshot.windows[0].width = width;
            service.save(snapshot.clone());
        }
        assert!(service.shutdown(Duration::from_secs(3)));
        drop(service);
        assert_eq!(
            Store::open(root.path()).unwrap().load().unwrap().0.snapshot,
            snapshot
        );
    }
    #[test]
    fn capture_failure_keeps_candidate_until_a_queued_checkpoint_succeeds() {
        let root = tempfile::tempdir().unwrap();
        let original = super::super::tests::fixture();
        {
            let store = Store::open(root.path()).unwrap();
            store.save(&original).unwrap();
        }
        let mut service = RecoveryService::new(root.path().into(), Arc::new(|| {}));
        assert!(service.load());
        assert!(completion(&mut service).is_ok());
        let mut failed = original.clone();
        if let super::super::Node::Pane { sessions, .. } =
            &mut failed.windows[0].tabs[0].nodes[0]
        {
            sessions[0].source = Some(super::super::HistorySource::unavailable());
        }
        service.save_and_retire(failed.into());
        let mut latest = original.clone();
        latest.windows[0].width = 1200;
        service.save(latest.clone());
        assert!(matches!(completion(&mut service), Err(StoreError::Capture)));
        assert!(service.shutdown(Duration::from_secs(3)));
        drop(service);
        let store = Store::open(root.path()).unwrap();
        assert_eq!(store.load().unwrap().0.snapshot, latest);
        assert!(!store.directory.join("restore.json").exists());
        assert!(!store.directory.join("previous.json").exists());
    }
    #[test]
    fn restore_preparation_drops_missing_local_cwd_without_probing_guest_paths() {
        let root = tempfile::tempdir().unwrap();
        let mut service = RecoveryService::new(root.path().into(), Arc::new(|| {}));
        assert!(service.load());
        assert!(completion(&mut service).is_ok());
        let mut snapshot = super::super::tests::fixture();
        if let super::super::Node::Pane { sessions, .. } =
            &mut snapshot.windows[0].tabs[0].nodes[0]
        {
            sessions[0].cwd =
                Some(root.path().join("deleted-folder").to_str().unwrap().into());
            sessions.push(super::super::Session {
                history: None,
                source: None,
                profile: super::super::Profile::Wsl {
                    distribution: Some("Example".into()),
                },
                cwd: Some("/unavailable/guest/folder".into()),
                disconnected: false,
            });
        }
        assert!(service.prepare(snapshot));
        let StoreOutcome::Prepared {
            snapshot,
            missing_folders,
        } = completion(&mut service).unwrap()
        else {
            panic!("wrong operation")
        };
        assert_eq!(missing_folders, 1);
        let super::super::Node::Pane { sessions, .. } =
            &snapshot.windows[0].tabs[0].nodes[0]
        else {
            panic!("wrong topology")
        };
        assert_eq!(sessions[0].cwd, None);
        assert_eq!(
            sessions[1].cwd.as_deref(),
            Some("/unavailable/guest/folder")
        );
    }
    #[test]
    fn oversized_or_nonregular_storage_never_replaces_the_checkpoint() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::open(root.path()).unwrap();
        let snapshot = super::super::tests::fixture();
        store.save(&snapshot).unwrap();
        std::fs::remove_file(store.directory.join("previous.json")).unwrap();
        std::fs::create_dir(store.directory.join("previous.json")).unwrap();
        assert!(store.save(&snapshot).is_err());
        assert_eq!(store.read("workspace.json").unwrap(), Some(snapshot.into()));
        assert!(store
            .write("workspace.json", &vec![0; MAX_BYTES + 1])
            .is_err());
    }
}
