use std::{
    collections::{BTreeMap, VecDeque},
    fmt,
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, Weak},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use automexia_connectivity::connections::{
    AuthState, ConnectionProfileV1, DirectOpenSshPreparation, EnvironmentRisk,
    ProviderCapsule, ProviderKind,
};
use automexia_devops_ssh::{
    scan_inventory_cancellable, ConnectionMetadata, ConnectionRecord, GrantKind,
    IdentityHint, InventoryError, InventoryGrant, InventoryLimits, MetadataDocument,
    MetadataLoadOrigin, MetadataLoadResult, MetadataStore, ScanCancellation, SourceKind,
    MAX_SOURCE_FILES,
};
use automexia_extension_runtime::CompletionWake;
use automexia_ui_model::connection_hub::{
    project_connection_catalog, ConnectionCatalogEntry, ConnectionCatalogQuery,
    ConnectionSummary, HubCatalogSource,
};

use super::direct_openssh::{
    prepare_inventory_direct_openssh, stable_profile_id, InventoryPreparationError,
};
use super::library::{
    ConnectionLibraryDocument, ConnectionLibraryStore, HubPreferences, LibraryLoadOrigin,
};

mod library_worker;
use super::receipts::{
    ManagedReceiptDocument, ManagedReceiptLoadOrigin, ManagedReceiptPersistenceState,
    ManagedReceiptRecord, ManagedReceiptSink, ManagedReceiptStore, MAX_MANAGED_RECEIPTS,
};
use super::scan_notes::ScanNotes;
use super::{ProviderProductError, ProviderProductSnapshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformFamily {
    Windows,
    MacOs,
    Linux,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetupGuidance {
    pub message: &'static str,
    pub candidate_locations: &'static [&'static str],
    pub requires_explicit_scan: bool,
    pub opens_network_connections: bool,
    pub launches_processes: bool,
}

pub fn platform_setup_guidance(platform: PlatformFamily) -> SetupGuidance {
    let candidate_locations = match platform {
        PlatformFamily::Windows => &[
            "%USERPROFILE%\\.ssh\\config",
            "%PROGRAMDATA%\\ssh\\ssh_config",
        ][..],
        PlatformFamily::MacOs => &["~/.ssh/config", "/etc/ssh/ssh_config"][..],
        PlatformFamily::Linux => &["~/.ssh/config", "/etc/ssh/ssh_config"][..],
    };
    SetupGuidance {
        message: "Choose exact OpenSSH configuration files to scan locally. No connection, login, or command will run.",
        candidate_locations,
        requires_explicit_scan: true,
        opens_network_connections: false,
        launches_processes: false,
    }
}

/// The folder where OpenSSH keeps a person's own configuration, offered only as
/// the starting folder of the explicit file chooser. It is never scanned: the
/// person still chooses and reviews every file. Returns `None` when there is no
/// home folder or no `.ssh` folder inside it, so the chooser keeps its normal
/// starting folder on machines without OpenSSH set up.
pub fn openssh_file_chooser_folder() -> Option<std::path::PathBuf> {
    openssh_file_chooser_folder_in(dirs::home_dir())
}

fn openssh_file_chooser_folder_in(
    home: Option<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    home.map(|home| home.join(".ssh"))
        .filter(|folder| folder.is_dir())
}

const SELECTION_DIAGNOSTIC: &str = "ssh-inventory-selection-rejected";
const REFRESH_DIAGNOSTIC: &str = "ssh-inventory-refresh-failed";
const WORKER_BUSY_DIAGNOSTIC: &str = "connection-worker-busy";
const WORK_QUEUE_CAPACITY: usize = 2;
const STORE_DIAGNOSTIC: &str = "connection-private-store-unavailable";
const METADATA_DIAGNOSTIC: &str = "connection-metadata-write-failed";
const RECEIPT_STORE_DIAGNOSTIC: &str = "connection-receipt-store-unavailable";
const CATALOG_DIAGNOSTIC: &str = "connection-catalog-limit-or-invalid-data";
const MAX_REVIEW_PATH_DISPLAY_BYTES: usize = 1_024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubStoreState {
    Initializing,
    Ready,
    Recovered,
    Unavailable { diagnostic_code: &'static str },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HubRuntimeErrorCode {
    WorkerUnavailable,
    WorkerBusy,
    RequestIdExhausted,
    StoreUnavailable,
    InvalidSelection,
    StaleReview,
    UnknownConnection,
    InvalidMetadata,
    StaleMetadata,
    ConnectionNotReady,
    UnsupportedConnectionRoute,
    InvalidConnection,
    StaleReconnect,
    NoReviewedFiles,
}

impl HubRuntimeErrorCode {
    pub const fn diagnostic_code(self) -> &'static str {
        match self {
            Self::WorkerUnavailable => "connection-worker-unavailable",
            Self::WorkerBusy => WORKER_BUSY_DIAGNOSTIC,
            Self::RequestIdExhausted => "connection-request-generation-exhausted",
            Self::StoreUnavailable => "connection-private-store-unavailable",
            Self::InvalidSelection => "connection-selection-invalid",
            Self::StaleReview => "connection-selection-review-stale",
            Self::UnknownConnection => "connection-record-unavailable",
            Self::InvalidMetadata => "connection-metadata-invalid",
            Self::StaleMetadata => "connection-metadata-review-stale",
            Self::ConnectionNotReady => "connection-review-not-ready",
            Self::UnsupportedConnectionRoute => "connection-route-not-supported",
            Self::InvalidConnection => "connection-review-invalid",
            Self::StaleReconnect => "connection-reconnect-stale",
            Self::NoReviewedFiles => "connection-no-reviewed-files",
        }
    }
}

impl fmt::Display for HubRuntimeErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.diagnostic_code())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewedGrantFile {
    pub display_path: String,
    pub kind: GrantKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GrantReviewState {
    None,
    Reviewing {
        request: u64,
    },
    Ready {
        request: u64,
        files: Arc<Vec<ReviewedGrantFile>>,
    },
    Error {
        request: u64,
        diagnostic_code: &'static str,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubMetadataValues {
    pub favorite: bool,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MetadataChangeReview {
    pub connection_id: String,
    pub expected_revision: u64,
    pub before: HubMetadataValues,
    pub after: HubMetadataValues,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubMetadataChangeState {
    Idle,
    Applying {
        request: u64,
    },
    Applied {
        request: u64,
        revision: u64,
    },
    Conflict {
        request: u64,
        current_revision: u64,
    },
    Error {
        request: u64,
        diagnostic_code: &'static str,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HubLibrarySnapshot {
    pub revision: u64,
    pub profile_count: usize,
    pub recipe_count: usize,
    pub workspace_count: usize,
    pub preferences: HubPreferences,
    pub recovered: bool,
    pub migration_preview: bool,
    pub document: Arc<ConnectionLibraryDocument>,
}

impl HubLibrarySnapshot {
    fn from_document(
        document: &ConnectionLibraryDocument,
        recovered: bool,
        migration_preview: bool,
    ) -> Self {
        Self {
            revision: document.revision,
            profile_count: document.profiles.profiles.len(),
            recipe_count: document.recipes.recipes.len(),
            workspace_count: document.workspaces.workspaces.len(),
            preferences: document.preferences.clone(),
            recovered,
            migration_preview,
            document: Arc::new(document.clone()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubRuntimeSnapshot {
    pub state: HubRuntimeState,
    pub catalog: Arc<Vec<ConnectionCatalogEntry>>,
    pub grant_review: GrantReviewState,
    pub metadata_change: HubMetadataChangeState,
    pub library_change: HubMetadataChangeState,
    pub metadata_revision: u64,
    pub store_state: HubStoreState,
    pub receipt_store_state: HubStoreState,
    pub receipt_count: usize,
    pub library: HubLibrarySnapshot,
    pub providers: ProviderProductSnapshot,
    /// How many reviewed files "scan again" would read; zero when none were
    /// confirmed and scanned successfully in this run.
    pub rescan_file_count: usize,
    /// What the last successful scan skipped or left out, such as conditional
    /// `Match` blocks and executable directives. Empty before any scan.
    pub scan_notes: Arc<ScanNotes>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubRuntimeState {
    Initializing,
    InitialSetup,
    Loading {
        request: u64,
    },
    Ready {
        generation: u64,
    },
    Stale {
        generation: u64,
        diagnostic_code: &'static str,
        failed_request: u64,
    },
    Error {
        diagnostic_code: &'static str,
        failed_request: u64,
    },
    Shutdown,
}

enum Startup {
    Preloaded {
        metadata_store: MetadataStore,
        metadata: MetadataLoadResult,
    },
    Root(PathBuf),
}

enum Work {
    Initialize(Startup),
    ReviewFiles {
        paths: Vec<PathBuf>,
        kind: GrantKind,
    },
    Scan {
        grants: Vec<InventoryGrant>,
        cancellation: ScanCancellation,
    },
    ApplyMetadata(MetadataChangeReview),
    ApplyLibrary {
        expected_revision: u64,
        edit: Box<super::library::LibraryEdit>,
    },
    FlushReceipts,
    ReloadSaved,
    RecordUse(library_worker::ConnectionUse),
    #[cfg(test)]
    TestBarrier {
        started: mpsc::Sender<()>,
        release: Arc<(Mutex<bool>, Condvar)>,
    },
}

struct WorkRequest {
    request: u64,
    work: Work,
    wake: Option<CompletionWake>,
}

struct WorkerStores {
    metadata: MetadataStore,
    library: Option<ConnectionLibraryStore>,
    receipts: Option<ManagedReceiptStore>,
}

struct RuntimeData {
    requested: u64,
    completed: u64,
    successful_generation: u64,
    initialized: bool,
    shutdown: bool,
    active_cancellation: Option<ScanCancellation>,
    /// A reload of the saved connections is already on its way.
    reload_queued: bool,
    state: HubRuntimeState,
    catalog: Arc<Vec<ConnectionCatalogEntry>>,
    records: Arc<Vec<ConnectionRecord>>,
    metadata: MetadataDocument,
    grant_review: GrantReviewState,
    reviewed_grants: Option<(u64, Vec<InventoryGrant>)>,
    /// The exact files the person last confirmed that then scanned
    /// successfully. They live in memory only: a new confirmed scan replaces
    /// them and they are gone when the app exits, so "scan again" never reads a
    /// file the person did not choose in this run.
    rescan_grants: Option<Vec<InventoryGrant>>,
    /// Replaced by each successful scan and kept when a scan fails, like the
    /// catalog they explain. Never persisted.
    scan_notes: Arc<ScanNotes>,
    metadata_change: HubMetadataChangeState,
    library_change: HubMetadataChangeState,
    store_state: HubStoreState,
    receipt_store_state: HubStoreState,
    receipt_records: Arc<Vec<ManagedReceiptRecord>>,
    pending_receipts: VecDeque<ManagedReceiptRecord>,
    library: HubLibrarySnapshot,
    providers: ProviderProductSnapshot,
}

struct RuntimeInner {
    data: Mutex<RuntimeData>,
    settled: Condvar,
    sender: Mutex<Option<mpsc::SyncSender<WorkRequest>>>,
    handle: Mutex<Option<JoinHandle<()>>>,
}

impl Drop for RuntimeInner {
    fn drop(&mut self) {
        let cancellation = {
            let mut data = lock(&self.data);
            data.shutdown = true;
            data.active_cancellation.take()
        };
        if let Some(cancellation) = cancellation {
            cancellation.cancel();
        }
        lock(&self.sender).take();
        if let Some(handle) = lock(&self.handle).take() {
            if handle.thread().id() != thread::current().id() {
                let _ = handle.join();
            }
        }
    }
}

#[derive(Clone)]
pub struct ConnectionHubRuntime {
    inner: Arc<RuntimeInner>,
}

impl ConnectionHubRuntime {
    pub fn open(metadata_store: MetadataStore) -> Result<Self, InventoryError> {
        let metadata = metadata_store.load_with_recovery()?;
        Self::spawn(
            Startup::Preloaded {
                metadata_store,
                metadata,
            },
            0,
        )
        .and_then(|runtime| {
            if runtime.wait_for_settled(Duration::from_secs(5)) {
                Ok(runtime)
            } else {
                Err(InventoryError::Persistence(
                    "connection inventory worker initialization timed out".into(),
                ))
            }
        })
    }

    pub fn open_at_root(root: impl AsRef<Path>) -> Self {
        Self::spawn(Startup::Root(root.as_ref().to_path_buf()), 1)
            .unwrap_or_else(|_| Self::disabled())
    }

    pub fn open_default() -> Self {
        Self::open_at_root(rio_backend::config::config_dir_path())
    }

    fn spawn(
        startup: Startup,
        initialization_request: u64,
    ) -> Result<Self, InventoryError> {
        let (sender, receiver) = mpsc::sync_channel(WORK_QUEUE_CAPACITY);
        let inner = Arc::new(RuntimeInner {
            data: Mutex::new(RuntimeData {
                requested: initialization_request,
                completed: 0,
                successful_generation: 0,
                initialized: false,
                shutdown: false,
                active_cancellation: None,
                reload_queued: false,
                state: HubRuntimeState::Initializing,
                catalog: Arc::new(Vec::new()),
                records: Arc::new(Vec::new()),
                metadata: MetadataDocument::default(),
                grant_review: GrantReviewState::None,
                reviewed_grants: None,
                rescan_grants: None,
                scan_notes: Arc::new(ScanNotes::default()),
                metadata_change: HubMetadataChangeState::Idle,
                library_change: HubMetadataChangeState::Idle,
                store_state: HubStoreState::Initializing,
                receipt_store_state: HubStoreState::Initializing,
                receipt_records: Arc::new(Vec::new()),
                pending_receipts: VecDeque::with_capacity(MAX_MANAGED_RECEIPTS),
                library: HubLibrarySnapshot::default(),
                providers: ProviderProductSnapshot::default(),
            }),
            settled: Condvar::new(),
            sender: Mutex::new(Some(sender.clone())),
            handle: Mutex::new(None),
        });
        let weak = Arc::downgrade(&inner);
        let handle = thread::Builder::new()
            .name("automexia-connection-inventory".into())
            .spawn(move || worker_loop(weak, receiver))
            .map_err(|_| {
                InventoryError::Persistence(
                    "connection inventory worker could not start".into(),
                )
            })?;
        *lock(&inner.handle) = Some(handle);
        sender
            .send(WorkRequest {
                request: initialization_request,
                work: Work::Initialize(startup),
                wake: None,
            })
            .map_err(|_| {
                InventoryError::Persistence(
                    "connection inventory worker could not initialize".into(),
                )
            })?;
        Ok(Self { inner })
    }

    fn disabled() -> Self {
        Self {
            inner: Arc::new(RuntimeInner {
                data: Mutex::new(RuntimeData {
                    requested: 1,
                    completed: 1,
                    successful_generation: 0,
                    initialized: true,
                    shutdown: false,
                    active_cancellation: None,
                    reload_queued: false,
                    state: HubRuntimeState::Error {
                        diagnostic_code: STORE_DIAGNOSTIC,
                        failed_request: 1,
                    },
                    catalog: Arc::new(Vec::new()),
                    records: Arc::new(Vec::new()),
                    metadata: MetadataDocument::default(),
                    grant_review: GrantReviewState::None,
                    reviewed_grants: None,
                    rescan_grants: None,
                    scan_notes: Arc::new(ScanNotes::default()),
                    metadata_change: HubMetadataChangeState::Idle,
                    library_change: HubMetadataChangeState::Idle,
                    store_state: HubStoreState::Unavailable {
                        diagnostic_code: STORE_DIAGNOSTIC,
                    },
                    receipt_store_state: HubStoreState::Unavailable {
                        diagnostic_code: RECEIPT_STORE_DIAGNOSTIC,
                    },
                    receipt_records: Arc::new(Vec::new()),
                    pending_receipts: VecDeque::with_capacity(MAX_MANAGED_RECEIPTS),
                    library: HubLibrarySnapshot::default(),
                    providers: ProviderProductSnapshot::default(),
                }),
                settled: Condvar::new(),
                sender: Mutex::new(None),
                handle: Mutex::new(None),
            }),
        }
    }

    #[cfg(test)]
    fn enqueue(&self, request: WorkRequest) -> Result<(), HubRuntimeErrorCode> {
        let sender = lock(&self.inner.sender)
            .as_ref()
            .cloned()
            .ok_or(HubRuntimeErrorCode::WorkerUnavailable)?;
        sender.try_send(request).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => HubRuntimeErrorCode::WorkerBusy,
            mpsc::TrySendError::Disconnected(_) => HubRuntimeErrorCode::WorkerUnavailable,
        })
    }

    /// Reserve queue capacity and publish the new state under the same lock.
    /// The worker cannot observe a request before its state is published, and
    /// a full queue must not cancel the operation that already owns that state.
    fn submit_request(
        &self,
        wake: Option<CompletionWake>,
        prepare: impl FnOnce(&RuntimeData) -> Result<Work, HubRuntimeErrorCode>,
    ) -> Result<u64, HubRuntimeErrorCode> {
        if lock(&self.inner.handle)
            .as_ref()
            .is_none_or(JoinHandle::is_finished)
        {
            return Err(HubRuntimeErrorCode::WorkerUnavailable);
        }
        let sender = lock(&self.inner.sender)
            .as_ref()
            .cloned()
            .ok_or(HubRuntimeErrorCode::WorkerUnavailable)?;
        let mut data = lock(&self.inner.data);
        if data.shutdown {
            return Err(HubRuntimeErrorCode::WorkerUnavailable);
        }
        // An accepted write owns its generation until persistence and cache
        // publication finish. Read-only work may supersede other reads only.
        if matches!(
            data.metadata_change,
            HubMetadataChangeState::Applying { .. }
        ) || matches!(data.library_change, HubMetadataChangeState::Applying { .. })
        {
            return Err(HubRuntimeErrorCode::WorkerBusy);
        }
        let request = data
            .requested
            .checked_add(1)
            .ok_or(HubRuntimeErrorCode::RequestIdExhausted)?;
        let work = prepare(&data)?;
        let cancellation = match &work {
            Work::Scan { cancellation, .. } => Some(cancellation.clone()),
            _ => None,
        };
        let reviewing = matches!(&work, Work::ReviewFiles { .. });
        let applying = matches!(&work, Work::ApplyMetadata(_));
        let applying_library = matches!(&work, Work::ApplyLibrary { .. });
        sender
            .try_send(WorkRequest {
                request,
                work,
                wake,
            })
            .map_err(|error| match error {
                mpsc::TrySendError::Full(_) => HubRuntimeErrorCode::WorkerBusy,
                mpsc::TrySendError::Disconnected(_) => {
                    HubRuntimeErrorCode::WorkerUnavailable
                }
            })?;
        if let Some(active) = data.active_cancellation.take() {
            active.cancel();
        }
        if let HubRuntimeState::Loading { request: cancelled } = data.state {
            data.state = if data.catalog.is_empty() {
                HubRuntimeState::InitialSetup
            } else {
                HubRuntimeState::Stale {
                    generation: data.successful_generation,
                    diagnostic_code: "ssh-inventory-refresh-cancelled",
                    failed_request: cancelled,
                }
            };
        }
        data.requested = request;
        data.reviewed_grants = None;
        data.grant_review = if reviewing {
            GrantReviewState::Reviewing { request }
        } else {
            GrantReviewState::None
        };
        if let Some(cancellation) = cancellation {
            data.active_cancellation = Some(cancellation);
            data.state = HubRuntimeState::Loading { request };
        }
        if applying {
            data.metadata_change = HubMetadataChangeState::Applying { request };
        }
        if applying_library {
            data.library_change = HubMetadataChangeState::Applying { request };
        }
        Ok(request)
    }

    pub fn request_explicit_scan(&self, grants: Vec<InventoryGrant>) -> u64 {
        self.submit_request(None, |_| {
            Ok(Work::Scan {
                grants,
                cancellation: ScanCancellation::default(),
            })
        })
        .unwrap_or(0)
    }

    pub fn review_exact_files(
        &self,
        paths: Vec<PathBuf>,
        kind: GrantKind,
        wake: CompletionWake,
    ) -> Result<u64, HubRuntimeErrorCode> {
        if paths.is_empty()
            || paths.len() > MAX_SOURCE_FILES
            || paths.iter().any(|path| !path.is_absolute())
        {
            return Err(HubRuntimeErrorCode::InvalidSelection);
        }
        self.submit_request(Some(wake), |_| Ok(Work::ReviewFiles { paths, kind }))
    }

    pub fn confirm_reviewed_scan(
        &self,
        reviewed_request: u64,
        wake: CompletionWake,
    ) -> Result<u64, HubRuntimeErrorCode> {
        self.submit_request(Some(wake), |data| {
            let Some((request, grants)) = &data.reviewed_grants else {
                return Err(HubRuntimeErrorCode::StaleReview);
            };
            if *request != reviewed_request || *request != data.requested {
                return Err(HubRuntimeErrorCode::StaleReview);
            }
            Ok(Work::Scan {
                grants: grants.clone(),
                cancellation: ScanCancellation::default(),
            })
        })
    }

    /// Scan the files the person last confirmed again, for example after
    /// editing a config. The files are the exact ones from that confirmed
    /// review, held in memory only; nothing new is chosen, so no new file access
    /// is granted. A failed scan keeps the last good catalog, as any scan does.
    pub fn rescan_reviewed_files(
        &self,
        wake: CompletionWake,
    ) -> Result<u64, HubRuntimeErrorCode> {
        self.submit_request(Some(wake), |data| {
            let Some(grants) = &data.rescan_grants else {
                return Err(HubRuntimeErrorCode::NoReviewedFiles);
            };
            Ok(Work::Scan {
                grants: grants.clone(),
                cancellation: ScanCancellation::default(),
            })
        })
    }

    pub fn discard_review(&self, reviewed_request: u64) -> bool {
        let mut data = lock(&self.inner.data);
        let owns_review = matches!(
            data.grant_review,
            GrantReviewState::Reviewing { request }
                | GrantReviewState::Ready { request, .. }
                | GrantReviewState::Error { request, .. }
                if request == reviewed_request
        );
        if data.shutdown || !owns_review {
            return false;
        }
        data.completed = data.requested;
        data.reviewed_grants = None;
        data.grant_review = GrantReviewState::None;
        self.inner.settled.notify_all();
        true
    }

    pub fn review_metadata_change(
        &self,
        connection_id: &str,
        favorite: Option<bool>,
        tags: Option<Vec<String>>,
    ) -> Result<MetadataChangeReview, HubRuntimeErrorCode> {
        let data = lock(&self.inner.data);
        if !data
            .catalog
            .iter()
            .any(|entry| entry.summary.id == connection_id)
        {
            return Err(HubRuntimeErrorCode::UnknownConnection);
        }
        let current = data
            .metadata
            .connections
            .iter()
            .find(|item| item.connection_id == connection_id);
        let before = effective_metadata(&data, connection_id);
        let after = HubMetadataValues {
            favorite: favorite.unwrap_or(before.favorite),
            tags: tags.unwrap_or_else(|| before.tags.clone()),
        };
        let candidate = metadata_with_change(
            &data.metadata,
            connection_id,
            &after,
            current.and_then(|item| item.display_name.clone()),
            current.and_then(|item| item.last_used_at_ms),
        );
        candidate
            .validate()
            .map_err(|_| HubRuntimeErrorCode::InvalidMetadata)?;
        Ok(MetadataChangeReview {
            connection_id: connection_id.to_owned(),
            expected_revision: data.metadata.revision,
            before,
            after,
        })
    }

    pub fn apply_metadata_change(
        &self,
        review: MetadataChangeReview,
        wake: CompletionWake,
    ) -> Result<u64, HubRuntimeErrorCode> {
        self.submit_request(Some(wake), |data| {
            if !data
                .catalog
                .iter()
                .any(|entry| entry.summary.id == review.connection_id)
            {
                return Err(HubRuntimeErrorCode::UnknownConnection);
            }
            if review.expected_revision != data.metadata.revision {
                return Err(HubRuntimeErrorCode::StaleMetadata);
            }
            let values = effective_metadata(data, &review.connection_id);
            if values != review.before {
                return Err(HubRuntimeErrorCode::StaleMetadata);
            }
            Ok(Work::ApplyMetadata(review))
        })
    }

    /// Compose one current inventory record into a pure pending F2 plan.
    /// The runtime lock is held only while cloning bounded in-memory inputs;
    /// composition performs no I/O and creates no runtime authority.
    pub fn prepare_direct_openssh(
        &self,
        connection_id: &str,
    ) -> Result<DirectOpenSshPreparation, HubRuntimeErrorCode> {
        if connection_id.starts_with("saved-profile-") {
            let profile = {
                let data = lock(&self.inner.data);
                if data.shutdown || !data.initialized {
                    return Err(HubRuntimeErrorCode::ConnectionNotReady);
                }
                let profile = data
                    .library
                    .document
                    .profiles
                    .profiles
                    .iter()
                    .find(|profile| saved_profile_id(profile) == connection_id)
                    .ok_or(HubRuntimeErrorCode::UnknownConnection)?;
                // Never silently substitute the default identity for a source
                // binding while the credential-aware launch adapter is gated.
                if profile.identity.owner
                    == super::library::CREDENTIAL_SOURCE_IDENTITY_OWNER
                {
                    return Err(HubRuntimeErrorCode::UnsupportedConnectionRoute);
                }
                let mut profile = profile.clone();
                let metadata = effective_metadata(&data, connection_id);
                profile.id = connection_id.to_owned();
                profile.favorite = metadata.favorite;
                profile.tags = metadata.tags;
                if profile
                    .tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case("production"))
                {
                    profile.environment.kind =
                        automexia_connectivity::connections::EnvironmentKind::Production;
                    profile.environment.risk = EnvironmentRisk::Production;
                    profile.environment.label = "Production".into();
                }
                profile.source.revision = format!(
                    "library-{}-metadata-{}",
                    data.library.revision, data.metadata.revision
                );
                profile
            };
            return automexia_connectivity::connections::prepare_direct_openssh(&profile)
                .map_err(|_| HubRuntimeErrorCode::UnsupportedConnectionRoute);
        }
        let (record, metadata, generation, metadata_revision) = {
            let data = lock(&self.inner.data);
            let generation = match data.state {
                HubRuntimeState::Ready { generation }
                    if generation > 0 && generation == data.successful_generation =>
                {
                    generation
                }
                _ => return Err(HubRuntimeErrorCode::ConnectionNotReady),
            };
            let record = data
                .records
                .iter()
                .find(|record| record.id == connection_id)
                .cloned()
                .ok_or(HubRuntimeErrorCode::UnknownConnection)?;
            let metadata = data
                .metadata
                .connections
                .iter()
                .find(|item| item.connection_id == connection_id)
                .cloned();
            (record, metadata, generation, data.metadata.revision)
        };
        prepare_inventory_direct_openssh(
            &record,
            metadata.as_ref(),
            generation,
            metadata_revision,
        )
        .map_err(|error| match error {
            InventoryPreparationError::InvalidRecord
            | InventoryPreparationError::InvalidModel => {
                HubRuntimeErrorCode::InvalidConnection
            }
        })
    }

    /// Rebuild a reconnect from the current inventory and reject any receipt
    /// whose opaque profile identity or source revision no longer matches.
    /// The returned preparation still requires a new executable observation,
    /// host-trust observation, review, and explicit approval.
    pub fn prepare_managed_reconnect(
        &self,
        receipt: &ManagedReceiptRecord,
    ) -> Result<DirectOpenSshPreparation, HubRuntimeErrorCode> {
        let (public_connection_id, source_revision) = receipt
            .reconnect_identity()
            .ok_or(HubRuntimeErrorCode::UnsupportedConnectionRoute)?;
        if public_connection_id.starts_with("saved-profile-") {
            let preparation = self.prepare_direct_openssh(public_connection_id)?;
            if preparation.profile().source.revision != source_revision {
                return Err(HubRuntimeErrorCode::StaleReconnect);
            }
            return Ok(preparation);
        }
        let (record, metadata, generation, metadata_revision) = {
            let data = lock(&self.inner.data);
            let generation = match data.state {
                HubRuntimeState::Ready { generation }
                    if generation > 0 && generation == data.successful_generation =>
                {
                    generation
                }
                _ => return Err(HubRuntimeErrorCode::ConnectionNotReady),
            };
            let record = data
                .records
                .iter()
                .find(|record| stable_profile_id(record) == public_connection_id)
                .cloned()
                .ok_or(HubRuntimeErrorCode::StaleReconnect)?;
            let metadata = data
                .metadata
                .connections
                .iter()
                .find(|item| item.connection_id == record.id)
                .cloned();
            (record, metadata, generation, data.metadata.revision)
        };
        let preparation = prepare_inventory_direct_openssh(
            &record,
            metadata.as_ref(),
            generation,
            metadata_revision,
        )
        .map_err(|_| HubRuntimeErrorCode::InvalidConnection)?;
        if preparation.profile().source.revision != source_revision {
            return Err(HubRuntimeErrorCode::StaleReconnect);
        }
        Ok(preparation)
    }
    pub fn publish_provider_capsule(
        &self,
        capsule: &ProviderCapsule,
    ) -> Result<u64, ProviderProductError> {
        let mut data = lock(&self.inner.data);
        if data.shutdown {
            return Err(ProviderProductError::runtime_unavailable());
        }
        let snapshot = data.providers.publish(capsule)?;
        let revision = snapshot.revision;
        data.providers = snapshot;
        self.inner.settled.notify_all();
        Ok(revision)
    }

    pub fn revoke_provider_capsule(
        &self,
        capsule_id: &str,
        session_id: u64,
    ) -> Result<u64, ProviderProductError> {
        let mut data = lock(&self.inner.data);
        if data.shutdown {
            return Err(ProviderProductError::runtime_unavailable());
        }
        let snapshot = data.providers.revoke(capsule_id, session_id)?;
        let revision = snapshot.revision;
        data.providers = snapshot;
        self.inner.settled.notify_all();
        Ok(revision)
    }

    pub fn managed_receipt_records(&self) -> Arc<Vec<ManagedReceiptRecord>> {
        Arc::clone(&lock(&self.inner.data).receipt_records)
    }

    pub fn wait_for_managed_receipts(
        &self,
        minimum_count: usize,
        timeout: Duration,
    ) -> bool {
        let deadline = Instant::now() + timeout;
        let mut data = lock(&self.inner.data);
        loop {
            if data.receipt_records.len() >= minimum_count {
                return true;
            }
            if matches!(data.receipt_store_state, HubStoreState::Unavailable { .. }) {
                return false;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let (next, result) = self
                .inner
                .settled
                .wait_timeout(data, remaining)
                .unwrap_or_else(|error| error.into_inner());
            data = next;
            if result.timed_out() && data.receipt_records.len() < minimum_count {
                return false;
            }
        }
    }
    pub fn state(&self) -> HubRuntimeState {
        lock(&self.inner.data).state.clone()
    }

    pub fn catalog(&self) -> Arc<Vec<ConnectionCatalogEntry>> {
        Arc::clone(&lock(&self.inner.data).catalog)
    }

    pub fn snapshot(&self) -> HubRuntimeSnapshot {
        let data = lock(&self.inner.data);
        HubRuntimeSnapshot {
            state: data.state.clone(),
            catalog: Arc::clone(&data.catalog),
            grant_review: data.grant_review.clone(),
            metadata_change: data.metadata_change.clone(),
            library_change: data.library_change.clone(),
            metadata_revision: data.metadata.revision,
            store_state: data.store_state,
            receipt_store_state: data.receipt_store_state,
            receipt_count: data.receipt_records.len(),
            library: data.library.clone(),
            providers: data.providers.clone(),
            rescan_file_count: data.rescan_grants.as_ref().map_or(0, |grants| {
                grants.iter().map(|grant| grant.entries().len()).sum()
            }),
            scan_notes: Arc::clone(&data.scan_notes),
        }
    }

    pub fn wait_for_settled(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut data = lock(&self.inner.data);
        loop {
            if data.initialized && data.completed >= data.requested {
                return true;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            let (next, result) = self
                .inner
                .settled
                .wait_timeout(data, remaining)
                .unwrap_or_else(|error| error.into_inner());
            data = next;
            if result.timed_out()
                && (!data.initialized || data.completed < data.requested)
            {
                return false;
            }
        }
    }

    pub fn shutdown(&self) {
        let cancellation = {
            let mut data = lock(&self.inner.data);
            if data.shutdown {
                return;
            }
            data.shutdown = true;
            data.state = HubRuntimeState::Shutdown;
            data.completed = data.requested;
            data.reviewed_grants = None;
            data.grant_review = GrantReviewState::None;
            data.providers = ProviderProductSnapshot::default();
            self.inner.settled.notify_all();
            data.active_cancellation.take()
        };
        if let Some(cancellation) = cancellation {
            cancellation.cancel();
        }
        lock(&self.inner.sender).take();
        if let Some(handle) = lock(&self.inner.handle).take() {
            if handle.thread().id() != thread::current().id() {
                let _ = handle.join();
            }
        }
    }
}

impl ManagedReceiptSink for ConnectionHubRuntime {
    fn try_persist(
        &self,
        record: ManagedReceiptRecord,
    ) -> ManagedReceiptPersistenceState {
        let sender = match lock(&self.inner.sender).as_ref().cloned() {
            Some(sender) => sender,
            None => return ManagedReceiptPersistenceState::Unavailable,
        };
        let request = {
            let mut data = lock(&self.inner.data);
            if data.shutdown
                || matches!(data.receipt_store_state, HubStoreState::Unavailable { .. })
            {
                return ManagedReceiptPersistenceState::Unavailable;
            }
            if data.pending_receipts.len() == MAX_MANAGED_RECEIPTS {
                data.pending_receipts.pop_front();
            }
            data.pending_receipts.push_back(record);
            data.requested
        };
        match sender.try_send(WorkRequest {
            request,
            work: Work::FlushReceipts,
            wake: None,
        }) {
            Ok(()) | Err(mpsc::TrySendError::Full(_)) => {
                ManagedReceiptPersistenceState::Queued
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                let mut data = lock(&self.inner.data);
                data.pending_receipts.clear();
                data.receipt_store_state = HubStoreState::Unavailable {
                    diagnostic_code: RECEIPT_STORE_DIAGNOSTIC,
                };
                ManagedReceiptPersistenceState::Unavailable
            }
        }
    }
}

fn worker_loop(inner: Weak<RuntimeInner>, receiver: mpsc::Receiver<WorkRequest>) {
    let mut stores = None;
    while let Ok(work_request) = receiver.recv() {
        let Some(runtime) = inner.upgrade() else {
            return;
        };
        let WorkRequest {
            request,
            work,
            wake,
        } = work_request;
        let is_initialization = matches!(&work, Work::Initialize(_));
        let is_receipt_flush = matches!(&work, Work::FlushReceipts);
        let is_reload = matches!(&work, Work::ReloadSaved | Work::RecordUse(_));
        if !is_initialization
            && !is_receipt_flush
            && !is_reload
            && !is_current_request(&runtime, request)
        {
            if matches!(&work, Work::ApplyLibrary { .. }) {
                library_worker::publish_cancelled(&runtime, request);
                if let Some(wake) = wake {
                    wake.wake();
                }
            }
            let _ = flush_pending_receipts(&runtime, stores.as_ref());
            if lock(&runtime.data).shutdown {
                return;
            }
            continue;
        }
        let published = match work {
            Work::Initialize(startup) => {
                complete_initialization(&runtime, request, startup, &mut stores)
            }
            Work::ReviewFiles { paths, kind } => {
                complete_file_review(&runtime, request, paths, kind, stores.is_some())
            }
            Work::Scan {
                grants,
                cancellation,
            } => complete_scan(&runtime, request, grants, cancellation, stores.is_some()),
            Work::ApplyMetadata(review) => {
                complete_metadata_change(&runtime, request, review, stores.as_ref())
            }
            Work::ApplyLibrary {
                expected_revision,
                edit,
            } => library_worker::complete_edit(
                &runtime,
                request,
                expected_revision,
                *edit,
                stores.as_ref(),
            ),
            Work::FlushReceipts => flush_pending_receipts(&runtime, stores.as_ref()),
            Work::ReloadSaved => {
                library_worker::complete_reload(&runtime, stores.as_ref())
            }
            Work::RecordUse(used) => {
                library_worker::complete_use(&runtime, &used, stores.as_ref())
            }
            #[cfg(test)]
            Work::TestBarrier { started, release } => {
                let _ = started.send(());
                let (released, ready) = &*release;
                let mut released = lock(released);
                while !*released {
                    released = ready
                        .wait(released)
                        .unwrap_or_else(|error| error.into_inner());
                }
                true
            }
        };
        if !is_receipt_flush {
            let _ = flush_pending_receipts(&runtime, stores.as_ref());
        }
        if published {
            if let Some(wake) = wake {
                wake.wake();
            }
        }
        if lock(&runtime.data).shutdown {
            return;
        }
    }
    if let Some(runtime) = inner.upgrade() {
        let _ = flush_pending_receipts(&runtime, stores.as_ref());
    }
}

fn is_current_request(inner: &RuntimeInner, request: u64) -> bool {
    let data = lock(&inner.data);
    !data.shutdown && request == data.requested
}

fn complete_initialization(
    inner: &RuntimeInner,
    request: u64,
    startup: Startup,
    stores: &mut Option<WorkerStores>,
) -> bool {
    let initialized = initialize_stores(startup);
    let initial_catalog =
        initialized
            .as_ref()
            .ok()
            .map(|(_, metadata, library, _, _, _)| {
                let records = Arc::clone(&lock(&inner.data).records);
                compose_hub_catalog(&records, metadata, library, request.max(1))
            });
    let mut data = lock(&inner.data);
    data.initialized = true;
    data.completed = data.completed.max(request);
    match initialized {
        Ok((
            worker_stores,
            metadata,
            library,
            recovered,
            receipt_document,
            receipt_store_state,
        )) => {
            data.metadata = metadata;
            data.library = library;
            let catalog = initial_catalog.unwrap_or(Err(()));
            data.store_state = if recovered {
                HubStoreState::Recovered
            } else {
                HubStoreState::Ready
            };
            data.receipt_records = Arc::new(receipt_document.records);
            data.receipt_store_state = receipt_store_state;
            if matches!(data.state, HubRuntimeState::Initializing) {
                match catalog {
                    Ok(catalog) if !catalog.is_empty() => {
                        data.catalog = Arc::new(catalog);
                        data.successful_generation = request.max(1);
                        data.state = HubRuntimeState::Ready {
                            generation: request.max(1),
                        };
                    }
                    Ok(_) => data.state = HubRuntimeState::InitialSetup,
                    Err(()) => {
                        data.state = HubRuntimeState::Error {
                            diagnostic_code: CATALOG_DIAGNOSTIC,
                            failed_request: request,
                        }
                    }
                }
            }
            *stores = Some(worker_stores);
        }
        Err(()) => {
            data.store_state = HubStoreState::Unavailable {
                diagnostic_code: STORE_DIAGNOSTIC,
            };
            data.receipt_store_state = HubStoreState::Unavailable {
                diagnostic_code: RECEIPT_STORE_DIAGNOSTIC,
            };
            data.state = HubRuntimeState::Error {
                diagnostic_code: STORE_DIAGNOSTIC,
                failed_request: request,
            };
        }
    }
    inner.settled.notify_all();
    true
}

fn initialize_stores(
    startup: Startup,
) -> Result<
    (
        WorkerStores,
        MetadataDocument,
        HubLibrarySnapshot,
        bool,
        ManagedReceiptDocument,
        HubStoreState,
    ),
    (),
> {
    match startup {
        Startup::Preloaded {
            metadata_store,
            metadata,
        } => {
            let recovered = metadata.origin == MetadataLoadOrigin::PreviousRecovery
                || metadata.rejected_primary;
            Ok((
                WorkerStores {
                    metadata: metadata_store,
                    library: None,
                    receipts: None,
                },
                metadata.document,
                HubLibrarySnapshot::default(),
                recovered,
                ManagedReceiptDocument::default(),
                HubStoreState::Unavailable {
                    diagnostic_code: RECEIPT_STORE_DIAGNOSTIC,
                },
            ))
        }
        Startup::Root(root) => {
            let metadata_store =
                MetadataStore::new(root.join("extensions").join("devops-ssh"))
                    .map_err(|_| ())?;
            let metadata = metadata_store.load_with_recovery().map_err(|_| ())?;
            let connections_root = root.join("connections");
            let library_store =
                ConnectionLibraryStore::open(&connections_root).map_err(|_| ())?;
            let library = library_store.load().map_err(|_| ())?;
            let recovered = metadata.origin == MetadataLoadOrigin::PreviousRecovery
                || metadata.rejected_primary
                || matches!(
                    library.origin,
                    LibraryLoadOrigin::PreviousRecovery
                        | LibraryLoadOrigin::PreviousMigrationPreview
                )
                || library.rejected_primary;
            let migration_preview = matches!(
                library.origin,
                LibraryLoadOrigin::PrimaryMigrationPreview
                    | LibraryLoadOrigin::PreviousMigrationPreview
            );
            let snapshot = HubLibrarySnapshot::from_document(
                &library.document,
                recovered,
                migration_preview,
            );
            let (receipt_store, receipt_document, receipt_store_state) =
                match ManagedReceiptStore::open(&connections_root)
                    .and_then(|store| store.load().map(|loaded| (store, loaded)))
                {
                    Ok((store, loaded)) => {
                        let state = if loaded.origin
                            == ManagedReceiptLoadOrigin::PreviousRecovery
                            || loaded.rejected_primary
                        {
                            HubStoreState::Recovered
                        } else {
                            HubStoreState::Ready
                        };
                        (Some(store), loaded.document, state)
                    }
                    Err(_) => (
                        None,
                        ManagedReceiptDocument::default(),
                        HubStoreState::Unavailable {
                            diagnostic_code: RECEIPT_STORE_DIAGNOSTIC,
                        },
                    ),
                };
            Ok((
                WorkerStores {
                    metadata: metadata_store,
                    library: Some(library_store),
                    receipts: receipt_store,
                },
                metadata.document,
                snapshot,
                recovered,
                receipt_document,
                receipt_store_state,
            ))
        }
    }
}

fn flush_pending_receipts(inner: &RuntimeInner, stores: Option<&WorkerStores>) -> bool {
    let pending = {
        let mut data = lock(&inner.data);
        if data.pending_receipts.is_empty() {
            return true;
        }
        data.pending_receipts.drain(..).collect::<Vec<_>>()
    };
    let Some(store) = stores.and_then(|stores| stores.receipts.as_ref()) else {
        let mut data = lock(&inner.data);
        data.receipt_store_state = HubStoreState::Unavailable {
            diagnostic_code: RECEIPT_STORE_DIAGNOSTIC,
        };
        inner.settled.notify_all();
        return false;
    };
    match store.append_batch(&pending) {
        Ok(document) => {
            let mut data = lock(&inner.data);
            data.receipt_records = Arc::new(document.records);
            data.receipt_store_state = HubStoreState::Ready;
            inner.settled.notify_all();
            true
        }
        Err(_) => {
            let mut data = lock(&inner.data);
            data.receipt_store_state = HubStoreState::Unavailable {
                diagnostic_code: RECEIPT_STORE_DIAGNOSTIC,
            };
            inner.settled.notify_all();
            false
        }
    }
}

fn complete_file_review(
    inner: &RuntimeInner,
    request: u64,
    paths: Vec<PathBuf>,
    kind: GrantKind,
    stores_ready: bool,
) -> bool {
    if !stores_ready {
        return complete_review_failure(inner, request, STORE_DIAGNOSTIC);
    }
    match review_files(paths, kind) {
        Ok((grants, files)) => {
            let mut data = lock(&inner.data);
            if data.shutdown
                || request != data.requested
                || !matches!(data.grant_review, GrantReviewState::Reviewing { request: active } if active == request)
            {
                return false;
            }
            data.reviewed_grants = Some((request, grants));
            data.grant_review = GrantReviewState::Ready {
                request,
                files: Arc::new(files),
            };
            data.completed = data.completed.max(request);
            inner.settled.notify_all();
            true
        }
        Err(()) => complete_review_failure(inner, request, SELECTION_DIAGNOSTIC),
    }
}

fn review_files(
    paths: Vec<PathBuf>,
    kind: GrantKind,
) -> Result<(Vec<InventoryGrant>, Vec<ReviewedGrantFile>), ()> {
    if paths.is_empty() || paths.len() > MAX_SOURCE_FILES {
        return Err(());
    }
    let mut reviewed = BTreeMap::new();
    for (index, path) in paths.into_iter().enumerate() {
        if !path.is_absolute() {
            return Err(());
        }
        let parent = path.parent().ok_or(())?;
        let grant = InventoryGrant::new(
            format!("selected-{}", index.saturating_add(1)),
            parent,
            [&path],
            kind,
        )
        .map_err(|_| ())?;
        let canonical = grant.entries().first().cloned().ok_or(())?;
        reviewed.entry(canonical.clone()).or_insert_with(|| {
            (
                grant,
                ReviewedGrantFile {
                    display_path: safe_path_display(&canonical),
                    kind,
                },
            )
        });
    }
    let (grants, files): (Vec<_>, Vec<_>) = reviewed.into_values().unzip();
    Ok((grants, files))
}

fn safe_path_display(path: &Path) -> String {
    let mut display = String::with_capacity(MAX_REVIEW_PATH_DISPLAY_BYTES.min(256));
    for character in path.to_string_lossy().chars() {
        let character = if automexia_text::is_forbidden_in_shown_text(character) {
            '\u{fffd}'
        } else {
            character
        };
        if display.len().saturating_add(character.len_utf8())
            > MAX_REVIEW_PATH_DISPLAY_BYTES.saturating_sub(3)
        {
            display.push_str("...");
            break;
        }
        display.push(character);
    }
    display
}

fn complete_review_failure(
    inner: &RuntimeInner,
    request: u64,
    diagnostic_code: &'static str,
) -> bool {
    let mut data = lock(&inner.data);
    if data.shutdown
        || request != data.requested
        || !matches!(data.grant_review, GrantReviewState::Reviewing { request: active } if active == request)
    {
        return false;
    }
    data.reviewed_grants = None;
    data.grant_review = GrantReviewState::Error {
        request,
        diagnostic_code,
    };
    data.completed = data.completed.max(request);
    inner.settled.notify_all();
    true
}

fn complete_scan(
    inner: &RuntimeInner,
    request: u64,
    grants: Vec<InventoryGrant>,
    cancellation: ScanCancellation,
    stores_ready: bool,
) -> bool {
    if !stores_ready {
        return complete_scan_failure_with(inner, request, STORE_DIAGNOSTIC);
    }
    let outcome = scan_inventory_cancellable(
        &grants,
        InventoryLimits::default(),
        request,
        cancellation,
    );
    let Ok(outcome) = outcome else {
        return complete_scan_failure(inner, request);
    };
    let notes = ScanNotes::from_diagnostics(&outcome.diagnostics, &grants);
    let records = outcome.snapshot.records;
    let (metadata, library) = {
        let data = lock(&inner.data);
        (data.metadata.clone(), data.library.clone())
    };
    let Ok(catalog) = compose_hub_catalog(&records, &metadata, &library, request) else {
        return complete_scan_failure_with(inner, request, CATALOG_DIAGNOSTIC);
    };
    let mut data = lock(&inner.data);
    if data.shutdown || request != data.requested {
        return false;
    }
    data.records = Arc::new(records);
    data.catalog = Arc::new(catalog);
    data.rescan_grants = Some(grants);
    data.scan_notes = Arc::new(notes);
    data.successful_generation = request;
    data.completed = data.completed.max(request);
    data.active_cancellation = None;
    data.state = HubRuntimeState::Ready {
        generation: request,
    };
    inner.settled.notify_all();
    true
}

fn complete_scan_failure(inner: &RuntimeInner, request: u64) -> bool {
    complete_scan_failure_with(inner, request, REFRESH_DIAGNOSTIC)
}

fn complete_scan_failure_with(
    inner: &RuntimeInner,
    request: u64,
    diagnostic_code: &'static str,
) -> bool {
    let mut data = lock(&inner.data);
    if data.shutdown || request != data.requested {
        return false;
    }
    data.completed = data.completed.max(request);
    data.active_cancellation = None;
    data.state = if data.catalog.is_empty() {
        HubRuntimeState::Error {
            diagnostic_code,
            failed_request: request,
        }
    } else {
        HubRuntimeState::Stale {
            generation: data.successful_generation,
            diagnostic_code,
            failed_request: request,
        }
    };
    inner.settled.notify_all();
    true
}

fn complete_metadata_change(
    inner: &RuntimeInner,
    request: u64,
    review: MetadataChangeReview,
    stores: Option<&WorkerStores>,
) -> bool {
    let Some(stores) = stores else {
        return complete_metadata_failure(inner, request, STORE_DIAGNOSTIC);
    };
    let current = lock(&inner.data).metadata.clone();
    if current.revision != review.expected_revision {
        return complete_metadata_conflict(inner, request, current);
    }
    let existing = current
        .connections
        .iter()
        .find(|item| item.connection_id == review.connection_id);
    let candidate = metadata_with_change(
        &current,
        &review.connection_id,
        &review.after,
        existing.and_then(|item| item.display_name.clone()),
        existing.and_then(|item| item.last_used_at_ms),
    );
    if candidate.validate().is_err() {
        return complete_metadata_failure(inner, request, METADATA_DIAGNOSTIC);
    }
    let (records, library, generation) = {
        let data = lock(&inner.data);
        (
            Arc::clone(&data.records),
            data.library.clone(),
            data.successful_generation,
        )
    };
    let catalog_valid =
        compose_hub_catalog(&records, &candidate, &library, generation).is_ok();
    if !catalog_valid {
        return complete_metadata_failure(inner, request, CATALOG_DIAGNOSTIC);
    }
    match stores
        .metadata
        .compare_and_swap(review.expected_revision, &candidate)
    {
        Ok(next) => complete_metadata_success(inner, request, next),
        Err(_) => match stores.metadata.load_with_recovery() {
            Ok(current) if current.document.revision != review.expected_revision => {
                complete_metadata_conflict(inner, request, current.document)
            }
            Ok(_) | Err(_) => {
                complete_metadata_failure(inner, request, METADATA_DIAGNOSTIC)
            }
        },
    }
}

fn complete_metadata_success(
    inner: &RuntimeInner,
    request: u64,
    metadata: MetadataDocument,
) -> bool {
    let (records, library, generation) = {
        let data = lock(&inner.data);
        (
            Arc::clone(&data.records),
            data.library.clone(),
            data.successful_generation,
        )
    };
    let Ok(catalog) = compose_hub_catalog(&records, &metadata, &library, generation)
    else {
        return complete_metadata_failure(inner, request, CATALOG_DIAGNOSTIC);
    };
    let mut data = lock(&inner.data);
    if data.shutdown || request != data.requested {
        return false;
    }
    data.catalog = Arc::new(catalog);
    let revision = metadata.revision;
    data.metadata = metadata;
    data.metadata_change = HubMetadataChangeState::Applied { request, revision };
    data.completed = data.completed.max(request);
    inner.settled.notify_all();
    true
}

fn complete_metadata_conflict(
    inner: &RuntimeInner,
    request: u64,
    metadata: MetadataDocument,
) -> bool {
    let (records, library, generation) = {
        let data = lock(&inner.data);
        (
            Arc::clone(&data.records),
            data.library.clone(),
            data.successful_generation,
        )
    };
    let Ok(catalog) = compose_hub_catalog(&records, &metadata, &library, generation)
    else {
        return complete_metadata_failure(inner, request, CATALOG_DIAGNOSTIC);
    };
    let mut data = lock(&inner.data);
    if data.shutdown || request != data.requested {
        return false;
    }
    data.catalog = Arc::new(catalog);
    let current_revision = metadata.revision;
    data.metadata = metadata;
    data.metadata_change = HubMetadataChangeState::Conflict {
        request,
        current_revision,
    };
    data.completed = data.completed.max(request);
    inner.settled.notify_all();
    true
}

fn complete_metadata_failure(
    inner: &RuntimeInner,
    request: u64,
    diagnostic_code: &'static str,
) -> bool {
    let mut data = lock(&inner.data);
    if data.shutdown || request != data.requested {
        return false;
    }
    data.metadata_change = HubMetadataChangeState::Error {
        request,
        diagnostic_code,
    };
    data.completed = data.completed.max(request);
    inner.settled.notify_all();
    true
}

fn metadata_with_change(
    current: &MetadataDocument,
    connection_id: &str,
    values: &HubMetadataValues,
    display_name: Option<String>,
    last_used_at_ms: Option<u64>,
) -> MetadataDocument {
    let mut next = current.clone();
    if let Some(item) = next
        .connections
        .iter_mut()
        .find(|item| item.connection_id == connection_id)
    {
        item.favorite = values.favorite;
        item.tags.clone_from(&values.tags);
    } else {
        next.connections.push(ConnectionMetadata {
            connection_id: connection_id.to_owned(),
            display_name,
            tags: values.tags.clone(),
            favorite: values.favorite,
            last_used_at_ms,
        });
    }
    next.connections
        .sort_by(|left, right| left.connection_id.cmp(&right.connection_id));
    next
}

pub(super) fn saved_profile_id(profile: &ConnectionProfileV1) -> String {
    // Separate persisted profiles from inventory aliases, including equal names.
    format!(
        "saved-profile-{}",
        blake3::hash(profile.id.as_bytes()).to_hex()
    )
}

fn effective_metadata(data: &RuntimeData, connection_id: &str) -> HubMetadataValues {
    if let Some(item) = data
        .metadata
        .connections
        .iter()
        .find(|item| item.connection_id == connection_id)
    {
        return HubMetadataValues {
            favorite: item.favorite,
            tags: item.tags.clone(),
        };
    }
    let profile = data
        .library
        .document
        .profiles
        .profiles
        .iter()
        .find(|profile| saved_profile_id(profile) == connection_id);
    HubMetadataValues {
        favorite: profile.is_some_and(|profile| profile.favorite),
        tags: profile.map_or_else(Vec::new, |profile| profile.tags.clone()),
    }
}

fn compose_hub_catalog(
    records: &[ConnectionRecord],
    metadata: &MetadataDocument,
    library: &HubLibrarySnapshot,
    generation: u64,
) -> Result<Vec<ConnectionCatalogEntry>, ()> {
    let mut catalog = compose_catalog(records, metadata, generation);
    let metadata_by_id = metadata
        .connections
        .iter()
        .map(|item| (item.connection_id.as_str(), item))
        .collect::<BTreeMap<_, _>>();
    for profile in &library.document.profiles.profiles {
        let id = saved_profile_id(profile);
        let item = metadata_by_id.get(id.as_str()).copied();
        let tags = item.map_or_else(|| profile.tags.clone(), |item| item.tags.clone());
        let production = tags
            .iter()
            .any(|tag| tag.eq_ignore_ascii_case("production"));
        catalog.push(ConnectionCatalogEntry {
            summary: ConnectionSummary {
                id,
                display_name: item
                    .and_then(|item| item.display_name.clone())
                    .unwrap_or_else(|| profile.display_name.clone()),
                provider: profile.provider,
                target: profile.public_target.clone(),
                identity: profile.identity.public_label.clone(),
                environment: if production {
                    "Production".into()
                } else {
                    profile.environment.label.clone()
                },
                risk: if production {
                    EnvironmentRisk::Production
                } else {
                    profile.environment.risk
                },
                auth_state: AuthState::Unknown,
                favorite: item.map_or(profile.favorite, |item| item.favorite),
            },
            tags,
            source: if profile.source.kind
                == automexia_connectivity::connections::SourceKind::Imported
            {
                HubCatalogSource::ImportedProfile
            } else {
                HubCatalogSource::SavedProfile
            },
            source_revision: library.revision.max(metadata.revision),
            last_used_at_ms: item
                .and_then(|item| item.last_used_at_ms)
                .or(profile.last_used_at_ms),
        });
    }
    // Apply the existing resident-byte, entry and hostile-text limits to the
    // combined sources. A rejected refresh preserves the last-known-good list.
    project_connection_catalog(&catalog, &ConnectionCatalogQuery::default())
        .map_err(|_| ())?;
    Ok(catalog)
}

fn compose_catalog(
    records: &[ConnectionRecord],
    metadata: &MetadataDocument,
    generation: u64,
) -> Vec<ConnectionCatalogEntry> {
    let metadata_by_id = metadata
        .connections
        .iter()
        .map(|item| (item.connection_id.as_str(), item))
        .collect::<BTreeMap<_, _>>();
    records
        .iter()
        .map(|record| {
            let metadata_item = metadata_by_id.get(record.id.as_str()).copied();
            let tags = metadata_item.map_or_else(Vec::new, |item| item.tags.clone());
            let production = tags
                .iter()
                .any(|tag| tag.eq_ignore_ascii_case("production"));
            let (environment, risk) = if production {
                ("Production".to_owned(), EnvironmentRisk::Production)
            } else {
                ("Unclassified".to_owned(), EnvironmentRisk::Development)
            };
            let source = match record.source {
                SourceKind::OpenSshUser | SourceKind::AutomexiaMetadata => {
                    HubCatalogSource::OpenSshUser
                }
                SourceKind::OpenSshSystem => HubCatalogSource::OpenSshSystem,
            };
            ConnectionCatalogEntry {
                summary: ConnectionSummary {
                    id: record.id.clone(),
                    display_name: metadata_item
                        .and_then(|item| item.display_name.clone())
                        .unwrap_or_else(|| record.alias.clone()),
                    provider: ProviderKind::Ssh,
                    target: public_target(record),
                    identity: identity_label(record.identity_hint).to_owned(),
                    environment,
                    risk,
                    auth_state: AuthState::Unknown,
                    favorite: metadata_item.is_some_and(|item| item.favorite),
                },
                tags,
                source,
                source_revision: metadata.revision.max(generation),
                last_used_at_ms: metadata_item.and_then(|item| item.last_used_at_ms),
            }
        })
        .collect()
}

fn public_target(record: &ConnectionRecord) -> String {
    let host = record.hostname.as_deref().unwrap_or(&record.alias);
    let mut target = record
        .username
        .as_ref()
        .map_or_else(|| host.to_owned(), |user| format!("{user}@{host}"));
    if let Some(port) = record.port {
        target.push(':');
        target.push_str(&port.to_string());
    }
    target
}

const fn identity_label(hint: IdentityHint) -> &'static str {
    match hint {
        IdentityHint::AgentOrDefault => "OpenSSH agent or default identity",
        IdentityHint::FileReferencePresent => "OpenSSH identity file reference",
        IdentityHint::CertificateReferencePresent => "OpenSSH certificate reference",
        IdentityHint::HardwareOrProviderReferencePresent => {
            "OpenSSH hardware or provider reference"
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_connectivity::connections::{
        ConnectionReceipt, OpaqueReference, OperationResultState,
        CONNECTION_SCHEMA_VERSION,
    };

    #[test]
    fn file_chooser_starts_in_the_openssh_folder_only_when_it_exists() {
        let home = tempfile::tempdir().unwrap();
        // No home folder, or a home without .ssh: keep the chooser's own default.
        assert_eq!(openssh_file_chooser_folder_in(None), None);
        assert_eq!(
            openssh_file_chooser_folder_in(Some(home.path().to_path_buf())),
            None
        );
        // A file named .ssh is not a folder to start in.
        std::fs::write(home.path().join(".ssh"), b"not a folder").unwrap();
        assert_eq!(
            openssh_file_chooser_folder_in(Some(home.path().to_path_buf())),
            None
        );
        std::fs::remove_file(home.path().join(".ssh")).unwrap();
        std::fs::create_dir(home.path().join(".ssh")).unwrap();
        assert_eq!(
            openssh_file_chooser_folder_in(Some(home.path().to_path_buf())),
            Some(home.path().join(".ssh"))
        );
    }

    struct PausedWorker(Arc<(Mutex<bool>, Condvar)>);

    impl Drop for PausedWorker {
        fn drop(&mut self) {
            let (released, ready) = &*self.0;
            *lock(released) = true;
            ready.notify_all();
        }
    }

    fn pause_worker(runtime: &ConnectionHubRuntime) -> PausedWorker {
        let (started, observed) = mpsc::channel();
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let paused = PausedWorker(Arc::clone(&release));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let result = runtime.enqueue(WorkRequest {
                request: lock(&runtime.inner.data).requested,
                work: Work::TestBarrier {
                    started: started.clone(),
                    release: Arc::clone(&release),
                },
                wake: None,
            });
            if result.is_ok() {
                break;
            }
            assert_eq!(result, Err(HubRuntimeErrorCode::WorkerBusy));
            assert!(
                Instant::now() < deadline,
                "worker must drain cancelled reads"
            );
            thread::yield_now();
        }
        observed.recv_timeout(Duration::from_secs(5)).unwrap();
        paused
    }

    fn test_inventory(root: &Path) -> (PathBuf, InventoryGrant) {
        let source = root.join("config");
        std::fs::write(&source, "Host example\n HostName example.test\n").unwrap();
        let grant =
            InventoryGrant::new("test", root, [&source], GrantKind::User).unwrap();
        (source, grant)
    }

    #[test]
    fn library_save_reserves_its_generation_until_disk_and_catalog_publication() {
        use crate::automexia::connections::LibraryEdit;
        use automexia_connectivity::connections::{
            CredentialProvider, CredentialSourceV1, SshAgentEndpoint,
        };
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let (source, grant) = test_inventory(temporary.path());
        let paused = pause_worker(&runtime);
        let edit = || LibraryEdit::PutCredentialSource {
            expected_entity_revision: None,
            source: CredentialSourceV1 {
                schema_version: 1,
                id: "agent".into(),
                revision: 1,
                display_name: "Agent".into(),
                provider: CredentialProvider::SystemSshAgent,
                endpoint: SshAgentEndpoint::System,
            },
        };
        let request = runtime
            .apply_library_edit(0, edit(), Box::new(|| {}))
            .unwrap();
        assert_eq!(runtime.request_explicit_scan(vec![grant]), 0);
        assert_eq!(
            runtime.review_exact_files(vec![source], GrantKind::User, Box::new(|| {})),
            Err(HubRuntimeErrorCode::WorkerBusy)
        );
        assert_eq!(
            runtime.apply_library_edit(0, edit(), Box::new(|| {})),
            Err(HubRuntimeErrorCode::WorkerBusy)
        );
        assert_eq!(
            runtime.snapshot().library_change,
            HubMetadataChangeState::Applying { request }
        );
        drop(paused);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(
            runtime
                .snapshot()
                .library
                .document
                .credential_sources
                .sources
                .len(),
            1
        );
        assert!(
            matches!(runtime.snapshot().library_change, HubMetadataChangeState::Applied { request: completed, .. } if completed == request)
        );
        let persisted =
            ConnectionLibraryStore::open(temporary.path().join("connections"))
                .unwrap()
                .load()
                .unwrap();
        assert_eq!(persisted.document, *runtime.snapshot().library.document);
    }

    #[test]
    fn a_reload_shows_what_another_process_saved_and_stays_silent_otherwise() {
        use crate::automexia::connections::{
            direct_openssh::prepare_literal_direct_openssh_typed, preview_library_edit,
            LibraryEdit,
        };
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(runtime.state(), HubRuntimeState::InitialSetup);
        let (woken, wakes) = mpsc::channel();
        let reload = || {
            let woken = woken.clone();
            runtime.reload_saved(Box::new(move || woken.send(()).unwrap()));
        };
        let settled = || {
            let deadline = Instant::now() + Duration::from_secs(5);
            while lock(&runtime.inner.data).reload_queued {
                assert!(Instant::now() < deadline, "the reload must finish");
                thread::yield_now();
            }
        };
        reload();
        settled();
        assert!(wakes.try_recv().is_err(), "nothing changed on disk");
        assert_eq!(runtime.state(), HubRuntimeState::InitialSetup);

        // Another process saves a server while a review is open here.
        let store =
            ConnectionLibraryStore::open(temporary.path().join("connections")).unwrap();
        let prepared =
            prepare_literal_direct_openssh_typed("web.example.com", "", "").unwrap();
        let mut profile = prepared.profile().clone();
        profile.display_name = "web".into();
        let document = store.load().unwrap().document;
        store
            .commit_edit(
                &preview_library_edit(&document, LibraryEdit::put_profile(None, profile))
                    .unwrap(),
            )
            .unwrap();
        let (source, _) = test_inventory(temporary.path());
        let review = runtime
            .review_exact_files(vec![source], GrantKind::User, Box::new(|| {}))
            .unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let paused = pause_worker(&runtime);
        reload();
        reload();
        drop(paused);
        wakes.recv_timeout(Duration::from_secs(5)).unwrap();
        settled();
        assert!(wakes.try_recv().is_err(), "one waiting reload is enough");
        assert_eq!(catalog_names(&runtime), ["web"]);
        let snapshot = runtime.snapshot();
        assert_eq!(snapshot.library.revision, 1);
        assert_eq!(snapshot.state, HubRuntimeState::Ready { generation: 1 });
        assert!(
            matches!(snapshot.grant_review, GrantReviewState::Ready { request, .. } if request == review),
            "a reload must not take an open review away"
        );

        // Last use is metadata and arrives the same way.
        let metadata =
            MetadataStore::new(temporary.path().join("extensions/devops-ssh")).unwrap();
        let mut document = metadata.load().unwrap();
        document.connections.push(ConnectionMetadata {
            connection_id: runtime.catalog()[0].summary.id.clone(),
            last_used_at_ms: Some(7),
            ..ConnectionMetadata::default()
        });
        metadata
            .compare_and_swap(document.revision, &document)
            .unwrap();
        reload();
        wakes.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(runtime.catalog()[0].last_used_at_ms, Some(7));

        // A use is written next to what is on disk now, not over it.
        runtime.record_use(&runtime.catalog()[0], 9, {
            let woken = woken.clone();
            Box::new(move || woken.send(()).unwrap())
        });
        wakes.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(runtime.catalog()[0].last_used_at_ms, Some(9));
        let stored = metadata.load().unwrap();
        assert_eq!(stored.connections.len(), 1);
        assert_eq!(stored.connections[0].last_used_at_ms, Some(9));

        // A file that cannot be read keeps the last good list.
        settled();
        std::fs::write(store.path(), b"not json").unwrap();
        reload();
        settled();
        assert!(wakes.try_recv().is_err());
        assert_eq!(catalog_names(&runtime), ["web"]);
        runtime.shutdown();
        reload();
        assert!(!lock(&runtime.inner.data).reload_queued);
    }

    #[test]
    fn rejected_library_input_never_publishes_a_phantom_pending_write() {
        use crate::automexia::connections::LibraryEdit;
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let before = lock(&runtime.inner.data).requested;
        assert_eq!(
            runtime.apply_library_edit(
                0,
                LibraryEdit::RemoveProfile {
                    expected_entity_revision: 1,
                    profile_id: "x".repeat(129)
                },
                Box::new(|| {})
            ),
            Err(HubRuntimeErrorCode::InvalidSelection)
        );
        assert_eq!(
            runtime.snapshot().library_change,
            HubMetadataChangeState::Idle
        );
        assert_eq!(lock(&runtime.inner.data).requested, before);
        let paused = pause_worker(&runtime);
        for _ in 0..WORK_QUEUE_CAPACITY {
            runtime
                .enqueue(WorkRequest {
                    request: before,
                    work: Work::FlushReceipts,
                    wake: None,
                })
                .unwrap();
        }
        assert_eq!(
            runtime.apply_library_edit(
                0,
                LibraryEdit::RemoveProfile {
                    expected_entity_revision: 1,
                    profile_id: "absent".into()
                },
                Box::new(|| {})
            ),
            Err(HubRuntimeErrorCode::WorkerBusy)
        );
        assert_eq!(
            runtime.snapshot().library_change,
            HubMetadataChangeState::Idle
        );
        assert_eq!(lock(&runtime.inner.data).requested, before);
        drop(paused);
    }

    fn catalog_names(runtime: &ConnectionHubRuntime) -> Vec<String> {
        let mut names = runtime
            .catalog()
            .iter()
            .map(|entry| entry.summary.display_name.clone())
            .collect::<Vec<_>>();
        names.sort();
        names
    }

    #[test]
    fn scan_again_reads_the_confirmed_files_again_and_only_those() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));

        // Nothing was confirmed in this run, so there is nothing to scan again.
        assert_eq!(runtime.snapshot().rescan_file_count, 0);
        assert_eq!(
            runtime.rescan_reviewed_files(Box::new(|| {})),
            Err(HubRuntimeErrorCode::NoReviewedFiles)
        );
        assert_eq!(runtime.state(), HubRuntimeState::InitialSetup);

        let (source, _) = test_inventory(temporary.path());
        let review = runtime
            .review_exact_files(vec![source.clone()], GrantKind::User, Box::new(|| {}))
            .unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        // A review that was only looked at grants nothing.
        assert_eq!(runtime.snapshot().rescan_file_count, 0);
        runtime
            .confirm_reviewed_scan(review, Box::new(|| {}))
            .unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(runtime.snapshot().rescan_file_count, 1);
        assert_eq!(catalog_names(&runtime), ["example"]);

        // Editing the file and scanning again picks up the change without
        // choosing the file again.
        std::fs::write(
            &source,
            "Host example\n HostName example.test\nHost added\n HostName added.test\n",
        )
        .unwrap();
        let before = lock(&runtime.inner.data).requested;
        let request = runtime.rescan_reviewed_files(Box::new(|| {})).unwrap();
        assert_eq!(request, before + 1);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert!(matches!(runtime.state(), HubRuntimeState::Ready { .. }));
        assert_eq!(catalog_names(&runtime), ["added", "example"]);
        assert_eq!(runtime.snapshot().rescan_file_count, 1);

        // A file next to it that was never chosen is never read.
        let other = temporary.path().join("other");
        std::fs::write(&other, "Host stranger\n HostName stranger.test\n").unwrap();
        let request = runtime.rescan_reviewed_files(Box::new(|| {})).unwrap();
        assert!(request > before);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(catalog_names(&runtime), ["added", "example"]);
    }

    #[test]
    fn a_failed_scan_again_keeps_the_last_good_catalog_and_can_be_retried() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let (source, grant) = test_inventory(temporary.path());
        assert_ne!(runtime.request_explicit_scan(vec![grant]), 0);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(runtime.snapshot().rescan_file_count, 1);

        let saved = std::fs::read(&source).unwrap();
        std::fs::remove_file(&source).unwrap();
        runtime.rescan_reviewed_files(Box::new(|| {})).unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert!(matches!(runtime.state(), HubRuntimeState::Stale { .. }));
        // The people who chose the file keep their last good list, and the
        // choice survives so they can retry once the file is back.
        assert_eq!(catalog_names(&runtime), ["example"]);
        assert_eq!(runtime.snapshot().rescan_file_count, 1);

        std::fs::write(&source, saved).unwrap();
        runtime.rescan_reviewed_files(Box::new(|| {})).unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert!(matches!(runtime.state(), HubRuntimeState::Ready { .. }));
        assert_eq!(catalog_names(&runtime), ["example"]);
    }

    #[test]
    fn confirming_different_files_replaces_what_scan_again_reads() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let (first, grant) = test_inventory(temporary.path());
        assert_ne!(runtime.request_explicit_scan(vec![grant]), 0);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));

        let second = temporary.path().join("second");
        std::fs::write(&second, "Host second\n HostName second.test\n").unwrap();
        let review = runtime
            .review_exact_files(vec![second.clone()], GrantKind::User, Box::new(|| {}))
            .unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        // Choosing again does not forget the old files until the new ones are
        // confirmed and scanned.
        assert_eq!(runtime.snapshot().rescan_file_count, 1);
        runtime
            .confirm_reviewed_scan(review, Box::new(|| {}))
            .unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(catalog_names(&runtime), ["second"]);

        // The first file changes, but it is no longer one the person chose.
        std::fs::write(&first, "Host changed\n HostName changed.test\n").unwrap();
        runtime.rescan_reviewed_files(Box::new(|| {})).unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(catalog_names(&runtime), ["second"]);
        assert_eq!(runtime.snapshot().rescan_file_count, 1);
    }

    #[test]
    fn scan_again_is_refused_once_the_worker_has_stopped() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let (_, grant) = test_inventory(temporary.path());
        assert_ne!(runtime.request_explicit_scan(vec![grant]), 0);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));

        runtime.shutdown();
        assert_eq!(
            runtime.rescan_reviewed_files(Box::new(|| {})),
            Err(HubRuntimeErrorCode::WorkerUnavailable)
        );
    }

    #[test]
    fn cancelled_review_cannot_leave_superseded_scan_loading() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let (source, grant) = test_inventory(temporary.path());
        let paused = pause_worker(&runtime);
        assert_ne!(runtime.request_explicit_scan(vec![grant.clone()]), 0);
        let review = runtime
            .review_exact_files(vec![source], GrantKind::User, Box::new(|| {}))
            .unwrap();
        assert!(runtime.discard_review(review));
        drop(paused);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(runtime.state(), HubRuntimeState::InitialSetup);
        assert_eq!(runtime.snapshot().grant_review, GrantReviewState::None);
        // Cancellation is immediately visible; the bounded queue drains on
        // the worker. Observe that drain before asserting a subsequent submit.
        drop(pause_worker(&runtime));
        assert_ne!(runtime.request_explicit_scan(vec![grant]), 0);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(runtime.catalog().len(), 1);
    }

    #[test]
    fn accepted_metadata_write_cannot_be_superseded_by_inventory_work() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let (source, grant) = test_inventory(temporary.path());
        runtime.request_explicit_scan(vec![grant.clone()]);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let review = runtime
            .review_metadata_change("openssh:example", Some(true), None)
            .unwrap();
        let paused = pause_worker(&runtime);
        runtime
            .apply_metadata_change(review, Box::new(|| {}))
            .unwrap();
        assert_eq!(
            runtime.review_exact_files(vec![source], GrantKind::User, Box::new(|| {})),
            Err(HubRuntimeErrorCode::WorkerBusy)
        );
        assert_eq!(runtime.request_explicit_scan(vec![grant]), 0);
        drop(paused);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert!(runtime.catalog()[0].summary.favorite);
        let saved =
            MetadataStore::new(temporary.path().join("extensions").join("devops-ssh"))
                .unwrap()
                .load_with_recovery()
                .unwrap();
        assert!(saved.document.connections[0].favorite);
        assert_eq!(
            runtime.snapshot().metadata_revision,
            saved.document.revision
        );
    }

    #[test]
    fn full_queue_preserves_review_for_retry_and_never_reuses_generation() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let (source, _) = test_inventory(temporary.path());
        let reviewed = runtime
            .review_exact_files(vec![source.clone()], GrantKind::User, Box::new(|| {}))
            .unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let paused = pause_worker(&runtime);
        for _ in 0..WORK_QUEUE_CAPACITY {
            runtime
                .enqueue(WorkRequest {
                    request: reviewed,
                    work: Work::FlushReceipts,
                    wake: None,
                })
                .unwrap();
        }
        assert_eq!(
            runtime.confirm_reviewed_scan(reviewed, Box::new(|| {})),
            Err(HubRuntimeErrorCode::WorkerBusy)
        );
        assert!(
            matches!(runtime.snapshot().grant_review, GrantReviewState::Ready { request, .. } if request == reviewed)
        );
        assert_eq!(lock(&runtime.inner.data).requested, reviewed);
        assert!(runtime.discard_review(reviewed));
        drop(paused);
        runtime.shutdown();

        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        lock(&runtime.inner.data).requested = u64::MAX;
        assert_eq!(
            runtime.review_exact_files(vec![source], GrantKind::User, Box::new(|| {})),
            Err(HubRuntimeErrorCode::RequestIdExhausted)
        );
        assert_eq!(runtime.snapshot().grant_review, GrantReviewState::None);
    }

    fn managed_receipt(index: usize) -> ManagedReceiptRecord {
        ManagedReceiptRecord::new(
            ConnectionReceipt {
                schema_version: CONNECTION_SCHEMA_VERSION,
                operation_id: format!("operation-{index}"),
                session_id: format!("session-{index}"),
                capsule_id: format!("capsule-{index}"),
                approved_intent_digest: format!("{index:064x}"),
                source_revision: format!("source-{index}"),
                process_ownership_references: vec![OpaqueReference::new(format!(
                    "process-{index}"
                ))],
                route_ownership_references: vec![OpaqueReference::new(format!(
                    "route-{index}"
                ))],
                tunnel_ownership_references: Vec::new(),
                started_at_ms: index as u64,
                outcome: OperationResultState::Succeeded,
            },
            Some((format!("profile-{index}"), format!("source-{index}"))),
            index as u64 + 1,
        )
        .unwrap()
    }

    #[test]
    fn saturated_work_queue_rejects_immediately_and_remains_bounded() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));

        let request = {
            let mut data = lock(&runtime.inner.data);
            data.requested = data.requested.saturating_add(1);
            data.requested
        };
        let (started, observed_start) = mpsc::channel();
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let work = || WorkRequest {
            request,
            work: Work::TestBarrier {
                started: started.clone(),
                release: Arc::clone(&release),
            },
            wake: None,
        };

        assert_eq!(runtime.enqueue(work()), Ok(()));
        observed_start
            .recv_timeout(Duration::from_secs(2))
            .expect("worker must enter the deterministic barrier");
        for _ in 0..WORK_QUEUE_CAPACITY {
            assert_eq!(runtime.enqueue(work()), Ok(()));
        }
        assert_eq!(
            runtime.enqueue(work()),
            Err(HubRuntimeErrorCode::WorkerBusy)
        );
        assert_eq!(
            runtime.try_persist(managed_receipt(1)),
            ManagedReceiptPersistenceState::Queued
        );

        let (released, ready) = &*release;
        *lock(released) = true;
        ready.notify_all();
        runtime.shutdown();
        assert_eq!(runtime.state(), HubRuntimeState::Shutdown);
        let persisted = ManagedReceiptStore::open(temporary.path().join("connections"))
            .unwrap()
            .load()
            .unwrap();
        assert_eq!(persisted.document.records.len(), 1);
    }

    #[test]
    fn managed_receipts_survive_restart_with_only_fresh_review_identity() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(
            runtime.try_persist(managed_receipt(7)),
            ManagedReceiptPersistenceState::Queued
        );
        assert!(runtime.wait_for_managed_receipts(1, Duration::from_secs(5)));
        let records = runtime.managed_receipt_records();
        assert_eq!(records.len(), 1);
        assert_eq!(
            records[0].reconnect_identity(),
            Some(("profile-7", "source-7"))
        );
        runtime.shutdown();

        let restarted = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(restarted.wait_for_settled(Duration::from_secs(5)));
        let records = restarted.managed_receipt_records();
        assert_eq!(records.len(), 1);
        assert_eq!(
            records[0].reconnect_identity(),
            Some(("profile-7", "source-7"))
        );
        assert_eq!(restarted.snapshot().receipt_count, 1);
        restarted.shutdown();
    }
    #[test]
    fn direct_review_preparation_requires_a_current_exact_runtime_record() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let record = ConnectionRecord {
            id: "openssh:prod".into(),
            alias: "prod".into(),
            hostname: Some("prod.example.invalid".into()),
            username: None,
            port: None,
            proxy_jump: Vec::new(),
            proxy_jump_configured: false,
            identity_hint: IdentityHint::AgentOrDefault,
            source: SourceKind::OpenSshUser,
        };
        {
            let mut data = lock(&runtime.inner.data);
            data.records = Arc::new(vec![record.clone()]);
            data.catalog = Arc::new(compose_catalog(&[record], &data.metadata, 9));
            data.successful_generation = 9;
            data.state = HubRuntimeState::Ready { generation: 9 };
        }

        let prepared = runtime.prepare_direct_openssh("openssh:prod").unwrap();
        assert_eq!(prepared.profile().revision, 9);
        let reconnect_receipt = ManagedReceiptRecord::new(
            ConnectionReceipt {
                schema_version: CONNECTION_SCHEMA_VERSION,
                operation_id: "operation-reconnect".into(),
                session_id: "session-reconnect".into(),
                capsule_id: "capsule-reconnect".into(),
                approved_intent_digest: "d".repeat(64),
                source_revision: prepared.profile().source.revision.clone(),
                process_ownership_references: vec![OpaqueReference::new(
                    "process-reconnect",
                )],
                route_ownership_references: vec![OpaqueReference::new("route-reconnect")],
                tunnel_ownership_references: Vec::new(),
                started_at_ms: 10,
                outcome: OperationResultState::Succeeded,
            },
            Some((
                prepared.profile().id.clone(),
                prepared.profile().source.revision.clone(),
            )),
            20,
        )
        .unwrap();
        assert_eq!(
            runtime
                .prepare_managed_reconnect(&reconnect_receipt)
                .unwrap()
                .profile(),
            prepared.profile()
        );
        lock(&runtime.inner.data).metadata.revision = 1;
        assert_eq!(
            runtime.prepare_managed_reconnect(&reconnect_receipt),
            Err(HubRuntimeErrorCode::StaleReconnect)
        );
        lock(&runtime.inner.data).metadata.revision = 0;
        assert_eq!(
            runtime.prepare_direct_openssh("openssh:missing"),
            Err(HubRuntimeErrorCode::UnknownConnection)
        );
        lock(&runtime.inner.data).state = HubRuntimeState::Stale {
            generation: 9,
            diagnostic_code: REFRESH_DIAGNOSTIC,
            failed_request: 10,
        };
        assert_eq!(
            runtime.prepare_direct_openssh("openssh:prod"),
            Err(HubRuntimeErrorCode::ConnectionNotReady)
        );
    }
}
#[cfg(test)]
mod provider_runtime_contracts {
    use super::*;
    use automexia_connectivity::connections::{
        EnvironmentRisk, OpaqueReference, ProviderContextFreshness,
        ProviderContextProvenance, ProviderContextTemplate, ProviderProvenanceKind,
        ProviderScopeBinding, CONNECTION_SCHEMA_VERSION,
    };

    fn capsule(revision: u64) -> ProviderCapsule {
        ProviderCapsule {
            schema_version: CONNECTION_SCHEMA_VERSION,
            capsule_id: "capsule-provider".into(),
            session_id: 19,
            revision,
            contexts: vec![ProviderContextTemplate {
                provider: ProviderKind::Aws,
                configuration_reference: OpaqueReference::new("aws-profile"),
                public_identity: "account 123456789012".into(),
                scope: vec![ProviderScopeBinding {
                    name: "region".into(),
                    public_value: "eu-west-1".into(),
                }],
                provenance: ProviderContextProvenance {
                    kind: ProviderProvenanceKind::OfficialCliObservation,
                    source_reference: OpaqueReference::new("aws-config"),
                    source_revision: format!("revision-{revision}"),
                    observed_at_ms: 100,
                },
                freshness: ProviderContextFreshness::Current,
                expires_at_ms: None,
                risk: EnvironmentRisk::Production,
            }],
            created_at_ms: 100,
        }
    }

    #[test]
    fn provider_publication_is_atomic_revisioned_and_shutdown_safe() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert_eq!(runtime.publish_provider_capsule(&capsule(1)).unwrap(), 1);
        let snapshot = runtime.snapshot();
        assert_eq!(snapshot.providers.revision, 1);
        assert_eq!(
            snapshot
                .providers
                .catalog
                .iter()
                .find(|item| item.provider == ProviderKind::Aws)
                .and_then(|item| item.public_identity.as_deref()),
            Some("account 123456789012")
        );
        assert_eq!(
            runtime
                .publish_provider_capsule(&capsule(1))
                .unwrap_err()
                .code(),
            crate::automexia::connections::ProviderProductErrorCode::StalePublication
        );
        assert_eq!(
            runtime
                .revoke_provider_capsule("capsule-provider", 19)
                .unwrap(),
            2
        );
        assert!(runtime
            .snapshot()
            .providers
            .catalog
            .iter()
            .all(|item| !item.configured));
        runtime.shutdown();
        assert_eq!(
            runtime
                .publish_provider_capsule(&capsule(2))
                .unwrap_err()
                .code(),
            crate::automexia::connections::ProviderProductErrorCode::RuntimeUnavailable
        );
    }

    #[test]
    fn a_scan_keeps_notes_about_what_it_skipped_until_the_next_scan_replaces_them() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert!(runtime.snapshot().scan_notes.is_empty());

        let source = temporary.path().join("config");
        let noisy = "Host example\n HostName example.test\n ProxyCommand nc %h %p\nMatch host other\n User q\n";
        std::fs::write(&source, noisy).unwrap();
        let grant = InventoryGrant::new(
            "selected-1",
            temporary.path(),
            [&source],
            GrantKind::User,
        )
        .unwrap();
        assert_ne!(runtime.request_explicit_scan(vec![grant]), 0);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let notes = runtime.snapshot().scan_notes;
        assert_eq!(notes.total, 2);
        assert_eq!(notes.omitted(), 0);
        let mut messages = notes
            .notes
            .iter()
            .map(|note| note.message.as_str())
            .collect::<Vec<_>>();
        messages.sort_unstable();
        assert!(messages[0].starts_with("conditional Match block excluded"));
        assert!(messages[1].starts_with("proxycommand excluded"));
        // Only the folder and name of the chosen file are shown.
        assert!(notes.notes.iter().all(|note| note.file.ends_with("/config")
            && !note
                .file
                .contains(temporary.path().to_string_lossy().as_ref())));

        // A failed scan keeps the notes that explain the catalog still on show.
        let missing = temporary.path().join("moved");
        std::fs::rename(&source, &missing).unwrap();
        runtime.rescan_reviewed_files(Box::new(|| {})).unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert!(matches!(runtime.state(), HubRuntimeState::Stale { .. }));
        assert_eq!(runtime.snapshot().scan_notes.total, 2);

        // The next successful scan replaces them, and a clean file leaves none.
        std::fs::rename(&missing, &source).unwrap();
        std::fs::write(&source, "Host example\n HostName example.test\n").unwrap();
        runtime.rescan_reviewed_files(Box::new(|| {})).unwrap();
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        assert!(matches!(runtime.state(), HubRuntimeState::Ready { .. }));
        assert!(runtime.snapshot().scan_notes.is_empty());
    }
}
