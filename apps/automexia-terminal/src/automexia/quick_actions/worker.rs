//! Lifecycle-owned CP2.2 service activation and latest-state search worker.

use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fmt,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Condvar, Mutex, MutexGuard,
    },
    time::{Duration, Instant},
};

use automexia_command_productivity::actions::{
    merge_action_search_hits, revalidate_provider_action, validate_search_query,
    ActionIndex, ActionLayer, ActionProvenance, ActionScope, ActionSearchHit,
    ActionUsage, IndexError, LayerIdentity, ProviderActionBinding, ProviderActionReview,
    ProviderActionSnapshot, QuickAction, SearchContext, UsageChange,
};
use automexia_extension_runtime::{
    BoundedWorker, CompletionWake, RefreshSubmission, WorkerShutdownStatus,
};

use super::usage::{UsageSaveError, UsageStore};
use super::{
    apply_import, export_to_path, preview_import, BulkChange, ExportPreview,
    ImportPreview, QuickActionMonitor, QuickActionService, QuickActionStore,
    ServiceStatus, StoreError, StoreErrorCode, TransferError, WorkspaceActionStore,
    WorkspaceTrustStore, WORKSPACE_ACTION_DIRECTORY_NAME, WORKSPACE_ACTION_FILE_NAME,
};

use crate::automexia::runtime::unix_time_ms;

/// How often an idle worker looks for file watcher events. A search or an edit
/// wakes it at once, so this only delays seeing a file that another program
/// changed. A short interval kept waking an idle terminal's processor.
const IDLE_POLL_INTERVAL: Duration = Duration::from_millis(500);
const SEARCH_COALESCE_INTERVAL: Duration = Duration::from_millis(12);
const WATCH_DEBOUNCE: Duration = Duration::from_millis(75);
const WATCH_RECONCILE: Duration = Duration::from_secs(5);
const WORKSPACE_RECONCILE: Duration = Duration::from_millis(250);
#[cfg(test)]
const WORKSPACE_AUTHORIZATION_TTL: Duration = Duration::from_millis(100);
#[cfg(not(test))]
const WORKSPACE_AUTHORIZATION_TTL: Duration = Duration::from_secs(30);
const MAX_WORKSPACE_CACHE_ENTRIES: usize = 32;
const MAX_RESULT_ROUTES: usize = 32;
/// Uses and pins that wait to be saved. Past this, the oldest is not saved.
const MAX_USAGE_CHANGES: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickActionRuntimeErrorCode {
    Store(StoreErrorCode),
    Index,
    InvalidQuery,
    RouteCapacity,
    WorkerUnavailable,
    ProviderSnapshot,
    StaleProviderSnapshot,
}

impl fmt::Display for QuickActionRuntimeErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(code) => write!(formatter, "store-{}", code.as_str()),
            Self::Index => formatter.write_str("index-error"),
            Self::InvalidQuery => formatter.write_str("invalid-query"),
            Self::RouteCapacity => formatter.write_str("route-capacity"),
            Self::WorkerUnavailable => formatter.write_str("worker-unavailable"),
            Self::ProviderSnapshot => formatter.write_str("provider-snapshot"),
            Self::StaleProviderSnapshot => formatter.write_str("stale-provider-snapshot"),
        }
    }
}

impl From<StoreError> for QuickActionRuntimeErrorCode {
    fn from(value: StoreError) -> Self {
        Self::Store(value.code())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickActionRuntimeStatus {
    Ready {
        revision: u64,
    },
    Recovered {
        revision: u64,
    },
    Stale {
        revision: u64,
        error: StoreErrorCode,
    },
    Disabled {
        error: QuickActionRuntimeErrorCode,
    },
}

#[derive(Clone, Debug)]
pub struct QuickActionSearchResult {
    pub request_id: u64,
    pub route_id: usize,
    pub query: String,
    pub hits: Vec<ActionSearchHit>,
    pub status: QuickActionRuntimeStatus,
    pub provider_generation: Option<u64>,
    provider_key: Option<ProviderSnapshotKey>,
    search_session_id: u64,
    search_capsule_revision: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchSubmission {
    Queued { request_id: u64 },
    Disabled { error: QuickActionRuntimeErrorCode },
}

struct SearchRequest {
    request_id: u64,
    route_id: usize,
    query: String,
    context: SearchContext,
    workspace_path: Option<PathBuf>,
    /// The header of the table a row action list is for, when it is for one.
    table_header: Option<Arc<[String]>>,
    wake: CompletionWake,
    provider_key: Option<ProviderSnapshotKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProviderSnapshotKey {
    session_id: u64,
    capsule_revision: u64,
    generation: u64,
}

impl ProviderSnapshotKey {
    fn from_snapshot(snapshot: &ProviderActionSnapshot) -> Self {
        Self {
            session_id: snapshot.session_id(),
            capsule_revision: snapshot.capsule_revision(),
            generation: snapshot.generation(),
        }
    }
}

struct PublishedProviderSnapshot {
    key: ProviderSnapshotKey,
    snapshot: ProviderActionSnapshot,
    index: ActionIndex,
}
#[derive(Clone, Debug)]
struct RouteWorkspaceAuthorization {
    workspace_path: PathBuf,
    workspace_identity: String,
    checked_at: Instant,
}

#[derive(Default)]
struct PendingState {
    latest_by_route: BTreeMap<usize, SearchRequest>,
    mutations: VecDeque<MutationRequest>,
    mutation_routes: BTreeMap<usize, u64>,
    mutation_results: BTreeMap<usize, MutationResult>,
    usage_changes: VecDeque<UsageChange>,
    shutdown: bool,
}

#[derive(Clone, Debug)]
pub enum ActionMutation {
    Create(QuickAction),
    Update(QuickAction),
    Delete(String),
    /// One change to several actions, saved together or not at all.
    Bulk(BulkChange),
    /// Portable-file work. It shares the one-per-route queue with edits, so file
    /// reads and writes run on the worker and never on a terminal thread.
    Transfer(TransferRequest),
}

/// An import or export the person asked for in the app. Machine-specific
/// working directories are always left out of an export and refused on import,
/// the safe default the command line also uses.
#[derive(Clone, Debug)]
pub enum TransferRequest {
    /// Write the person's own actions to a new file.
    Export { destination: PathBuf },
    /// Read a file and report what importing it would do, changing nothing.
    PreviewImport { source: PathBuf },
    /// Import a previously previewed file, if the actions are unchanged.
    ApplyImport {
        source: PathBuf,
        replace_conflicts: bool,
    },
}

/// What a finished transfer produced.
#[derive(Clone, Debug)]
pub enum TransferReport {
    Exported(ExportPreview),
    Previewed(ImportPreview),
    Imported(ImportPreview),
}

fn run_transfer(
    service: &QuickActionService,
    revision: u64,
    request: TransferRequest,
) -> Result<TransferReport, TransferError> {
    match request {
        TransferRequest::Export { destination } => {
            export_to_path(&service.snapshot(), &destination, false, false)
                .map(TransferReport::Exported)
        }
        TransferRequest::PreviewImport { source } => {
            preview_import(&service.snapshot(), &source, false)
                .map(|(_, preview)| TransferReport::Previewed(preview))
        }
        TransferRequest::ApplyImport {
            source,
            replace_conflicts,
        } => apply_import(service, &source, revision, false, replace_conflicts)
            .map(|(_, preview)| TransferReport::Imported(preview)),
    }
}

struct MutationRequest {
    route_id: usize,
    request_id: u64,
    revision: u64,
    operation: ActionMutation,
    wake: CompletionWake,
}

#[derive(Clone, Debug)]
pub struct MutationResult {
    pub request_id: u64,
    /// For an edit, the new revision or why it was refused. For a transfer, the
    /// current revision; its own outcome is in `transfer`.
    pub result: Result<u64, StoreErrorCode>,
    /// Set only for transfers.
    pub transfer: Option<Result<TransferReport, TransferError>>,
}

struct WorkerShared {
    pending: Arc<(Mutex<PendingState>, Condvar)>,
    latest_requested: Arc<Mutex<BTreeMap<usize, u64>>>,
    results: Arc<Mutex<BTreeMap<usize, QuickActionSearchResult>>>,
    workspace_trust_root: PathBuf,
    workspace_authorizations: Arc<Mutex<BTreeMap<usize, RouteWorkspaceAuthorization>>>,
    provider_snapshots: Arc<Mutex<BTreeMap<usize, Arc<PublishedProviderSnapshot>>>>,
    usage: SharedUsage,
    usage_store: UsageStore,
}

/// What is known about use and pins, saved or not. Lock it after the pending state.
type SharedUsage = Arc<Mutex<Arc<ActionUsage>>>;

struct WorkerRun {
    monitor: QuickActionMonitor,
    index: ActionIndex,
    shared: WorkerShared,
    _pending_cleanup: PendingCleanup,
}

// Queued callbacks may own foreign destructors. Retain them with the worker,
// including when retirement cancels its kickoff before the loop starts.
struct PendingCleanup {
    pending: Arc<(Mutex<PendingState>, Condvar)>,
}

impl Drop for PendingCleanup {
    fn drop(&mut self) {
        let queued = std::mem::take(&mut lock(&self.pending.0).latest_by_route);
        drop(queued);
        let mutations = std::mem::take(&mut lock(&self.pending.0).mutations);
        drop(mutations);
    }
}

struct RuntimeInner {
    service: Option<QuickActionService>,
    disabled: Option<QuickActionRuntimeErrorCode>,
    pending: Arc<(Mutex<PendingState>, Condvar)>,
    latest_requested: Arc<Mutex<BTreeMap<usize, u64>>>,
    results: Arc<Mutex<BTreeMap<usize, QuickActionSearchResult>>>,
    workspace_authorizations: Arc<Mutex<BTreeMap<usize, RouteWorkspaceAuthorization>>>,
    provider_snapshots: Arc<Mutex<BTreeMap<usize, Arc<PublishedProviderSnapshot>>>>,
    usage: SharedUsage,
    next_request: AtomicU64,
    worker: Option<BoundedWorker<WorkerRun>>,
}

impl RuntimeInner {
    fn request_shutdown(&self) {
        {
            // This is also the publication/route-retirement lock. No worker
            // result or authorization can appear after cancellation clears it.
            let mut state = lock(&self.pending.0);
            state.shutdown = true;
            state.mutation_routes.clear();
            state.mutation_results.clear();
            lock(&self.latest_requested).clear();
            lock(&self.results).clear();
            lock(&self.workspace_authorizations).clear();
            lock(&self.provider_snapshots).clear();
        }
        self.pending.1.notify_all();
        if let Some(worker) = &self.worker {
            worker.request_shutdown();
        }
    }

    fn worker_running(&self) -> bool {
        self.worker.as_ref().is_some_and(|worker| {
            worker.shutdown_status() == WorkerShutdownStatus::Running
        })
    }
}

impl Drop for RuntimeInner {
    fn drop(&mut self) {
        self.request_shutdown();
    }
}

#[derive(Clone)]
pub struct QuickActionRuntime(Arc<RuntimeInner>);

impl fmt::Debug for QuickActionRuntime {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("QuickActionRuntime")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl QuickActionRuntime {
    /// Queue one explicit edit per route. Filesystem writes remain with the
    /// existing worker and revision-checked store; admission never blocks.
    pub fn submit_mutation(
        &self,
        route_id: usize,
        revision: u64,
        operation: ActionMutation,
        wake: CompletionWake,
    ) -> Result<u64, &'static str> {
        let mut pending = lock(&self.0.pending.0);
        if pending.shutdown || !self.0.worker_running() {
            return Err("Quick Actions is unavailable.");
        }
        if pending.mutation_routes.contains_key(&route_id) {
            return Err("Wait for the previous save.");
        }
        if pending.mutation_routes.len() >= MAX_RESULT_ROUTES
            || pending.mutations.len() >= 8
        {
            return Err("Quick Actions is busy. Try again shortly.");
        }
        let request_id = self.0.next_request.fetch_add(1, Ordering::Relaxed);
        pending.mutation_routes.insert(route_id, request_id);
        pending.mutations.push_back(MutationRequest {
            route_id,
            request_id,
            revision,
            operation,
            wake,
        });
        drop(pending);
        self.0.pending.1.notify_all();
        Ok(request_id)
    }

    /// Remembers that the person just used an action, so the ones they use most are
    /// listed first. It counts at once and is saved by the worker.
    pub fn record_use(&self, action_id: &str) {
        self.remember(UsageChange::Used {
            id: action_id.to_owned(),
            at_ms: unix_time_ms(),
        });
    }

    /// Keeps an action at the top of the list, or lets it go back to its place.
    pub fn set_pinned(&self, action_id: &str, pinned: bool) {
        self.remember(UsageChange::Pinned {
            id: action_id.to_owned(),
            pinned,
        });
    }

    pub fn is_pinned(&self, action_id: &str) -> bool {
        lock(&self.0.usage).is_pinned(action_id)
    }

    fn remember(&self, change: UsageChange) {
        if !self.0.worker_running() {
            return;
        }
        let mut pending = lock(&self.0.pending.0);
        if pending.shutdown {
            return;
        }
        remember_usage(&mut pending, &self.0.usage, change);
        drop(pending);
        self.0.pending.1.notify_all();
    }

    pub fn take_mutation_result(
        &self,
        route_id: usize,
        request_id: u64,
    ) -> Option<MutationResult> {
        let mut pending = lock(&self.0.pending.0);
        if pending.mutation_results.get(&route_id)?.request_id != request_id {
            return None;
        }
        pending.mutation_routes.remove(&route_id);
        pending.mutation_results.remove(&route_id)
    }

    pub fn open_default() -> Self {
        let root = rio_backend::config::config_dir_path().join("actions");
        Self::open(root).unwrap_or_else(Self::disabled)
    }

    pub fn open(root: impl AsRef<Path>) -> Result<Self, QuickActionRuntimeErrorCode> {
        let store = QuickActionStore::open_or_create(root)?;
        let workspace_trust_root = store.root().join("workspace-trust");
        let usage_store = UsageStore::new(store.root());
        let usage = SharedUsage::default();
        let service = QuickActionService::open(store)?;
        let monitor = QuickActionMonitor::start(
            service.clone(),
            Instant::now(),
            WATCH_DEBOUNCE,
            WATCH_RECONCILE,
        )?;
        let initial = index_for_service(&service)?;
        let pending = Arc::new((Mutex::new(PendingState::default()), Condvar::new()));
        let latest_requested = Arc::new(Mutex::new(BTreeMap::new()));
        let results = Arc::new(Mutex::new(BTreeMap::new()));
        let workspace_authorizations = Arc::new(Mutex::new(BTreeMap::new()));
        let provider_snapshots = Arc::new(Mutex::new(BTreeMap::new()));
        let worker = spawn_worker(
            monitor,
            initial,
            WorkerShared {
                pending: Arc::clone(&pending),
                latest_requested: Arc::clone(&latest_requested),
                results: Arc::clone(&results),
                workspace_trust_root,
                workspace_authorizations: Arc::clone(&workspace_authorizations),
                provider_snapshots: Arc::clone(&provider_snapshots),
                usage: Arc::clone(&usage),
                usage_store,
            },
        )
        .ok_or(QuickActionRuntimeErrorCode::WorkerUnavailable)?;
        Ok(Self(Arc::new(RuntimeInner {
            service: Some(service),
            disabled: None,
            pending,
            latest_requested,
            results,
            workspace_authorizations,
            provider_snapshots,
            usage,
            next_request: AtomicU64::new(1),
            worker: Some(worker),
        })))
    }

    pub fn disabled(error: QuickActionRuntimeErrorCode) -> Self {
        Self(Arc::new(RuntimeInner {
            service: None,
            disabled: Some(error),
            pending: Arc::new((Mutex::new(PendingState::default()), Condvar::new())),
            latest_requested: Arc::new(Mutex::new(BTreeMap::new())),
            results: Arc::new(Mutex::new(BTreeMap::new())),
            workspace_authorizations: Arc::new(Mutex::new(BTreeMap::new())),
            provider_snapshots: Arc::new(Mutex::new(BTreeMap::new())),
            usage: SharedUsage::default(),
            next_request: AtomicU64::new(1),
            worker: None,
        }))
    }

    /// Cancel admission and publication without waiting for native cleanup.
    pub fn request_shutdown(&self) {
        self.0.request_shutdown();
    }

    /// Wait within one caller budget for actual native join acknowledgement.
    /// A timeout retains cleanup ownership; this runtime never restarts.
    pub fn shutdown_timeout(&self, timeout: Duration) -> bool {
        let started = Instant::now();
        self.request_shutdown();
        self.0.worker.as_ref().is_none_or(|worker| {
            worker.shutdown_timeout(timeout.saturating_sub(started.elapsed()))
        })
    }

    pub fn shutdown_status(&self) -> WorkerShutdownStatus {
        self.0
            .worker
            .as_ref()
            .map_or(WorkerShutdownStatus::Complete, |worker| {
                worker.shutdown_status()
            })
    }

    pub fn service(&self) -> Option<&QuickActionService> {
        self.0.service.as_ref()
    }

    pub fn status(&self) -> QuickActionRuntimeStatus {
        if let Some(error) = self.0.disabled {
            return QuickActionRuntimeStatus::Disabled { error };
        }
        if !self.0.worker_running() || lock(&self.0.pending.0).shutdown {
            return QuickActionRuntimeStatus::Disabled {
                error: QuickActionRuntimeErrorCode::WorkerUnavailable,
            };
        }
        let Some(service) = &self.0.service else {
            return QuickActionRuntimeStatus::Disabled {
                error: QuickActionRuntimeErrorCode::WorkerUnavailable,
            };
        };
        status_from_service(service.status())
    }

    pub fn submit(
        &self,
        route_id: usize,
        query: String,
        context: SearchContext,
        wake: CompletionWake,
    ) -> SearchSubmission {
        self.submit_for_workspace(route_id, query, context, None, wake)
    }

    pub fn submit_for_workspace(
        &self,
        route_id: usize,
        query: String,
        context: SearchContext,
        workspace_path: Option<PathBuf>,
        wake: CompletionWake,
    ) -> SearchSubmission {
        self.submit_search(route_id, query, context, workspace_path, None, wake)
    }

    /// Search for the actions that apply to the rows of a table with this
    /// header, under the same scope, shell, trust and shadowing rules as any
    /// other search. The result replaces the route's latest search.
    pub fn submit_for_table(
        &self,
        route_id: usize,
        query: String,
        context: SearchContext,
        workspace_path: Option<PathBuf>,
        header: Arc<[String]>,
        wake: CompletionWake,
    ) -> SearchSubmission {
        self.submit_search(route_id, query, context, workspace_path, Some(header), wake)
    }

    fn submit_search(
        &self,
        route_id: usize,
        query: String,
        context: SearchContext,
        workspace_path: Option<PathBuf>,
        table_header: Option<Arc<[String]>>,
        wake: CompletionWake,
    ) -> SearchSubmission {
        if let Some(error) = self.0.disabled {
            return SearchSubmission::Disabled { error };
        }
        if validate_search_query(&query).is_err() {
            return SearchSubmission::Disabled {
                error: QuickActionRuntimeErrorCode::InvalidQuery,
            };
        }
        if !self.0.worker_running() || lock(&self.0.pending.0).shutdown {
            return SearchSubmission::Disabled {
                error: QuickActionRuntimeErrorCode::WorkerUnavailable,
            };
        }
        let (pending, condition) = &*self.0.pending;
        let mut state = lock(pending);
        if state.shutdown {
            return SearchSubmission::Disabled {
                error: QuickActionRuntimeErrorCode::WorkerUnavailable,
            };
        }
        let mut latest_requested = lock(&self.0.latest_requested);
        if !latest_requested.contains_key(&route_id)
            && latest_requested.len() >= MAX_RESULT_ROUTES
        {
            return SearchSubmission::Disabled {
                error: QuickActionRuntimeErrorCode::RouteCapacity,
            };
        }
        let provider_key = current_provider_key(
            &lock(&self.0.provider_snapshots),
            route_id,
            context.session_id,
            context.capsule_revision,
        );
        let request_id = self.0.next_request.fetch_add(1, Ordering::AcqRel);
        latest_requested.insert(route_id, request_id);
        drop(latest_requested);
        state.latest_by_route.insert(
            route_id,
            SearchRequest {
                request_id,
                route_id,
                query,
                context,
                workspace_path,
                table_header,
                wake,
                provider_key,
            },
        );
        condition.notify_one();
        SearchSubmission::Queued { request_id }
    }

    pub fn workspace_action_is_authorized(
        &self,
        route_id: usize,
        workspace_path: Option<&Path>,
        action: &QuickAction,
    ) -> bool {
        let ActionProvenance::WorkspaceTask {
            workspace_identity, ..
        } = &action.provenance
        else {
            return true;
        };
        let Some(workspace_path) = workspace_path else {
            return false;
        };
        let authorizations = lock(&self.0.workspace_authorizations);
        let Some(authorization) = authorizations.get(&route_id) else {
            return false;
        };
        authorization.checked_at.elapsed() <= WORKSPACE_AUTHORIZATION_TTL
            && authorization.workspace_path == workspace_path
            && authorization.workspace_identity == *workspace_identity
    }

    pub fn publish_provider_snapshot(
        &self,
        route_id: usize,
        snapshot: ProviderActionSnapshot,
    ) -> Result<(), QuickActionRuntimeErrorCode> {
        if self.0.disabled.is_some() || !self.0.worker_running() {
            return Err(QuickActionRuntimeErrorCode::WorkerUnavailable);
        }
        let key = ProviderSnapshotKey::from_snapshot(&snapshot);
        let index = ActionIndex::build_with_provider_snapshot(Vec::new(), &snapshot)
            .map_err(|_| QuickActionRuntimeErrorCode::ProviderSnapshot)?;
        let published = Arc::new(PublishedProviderSnapshot {
            key,
            snapshot,
            index,
        });
        let state = lock(&self.0.pending.0);
        if state.shutdown {
            return Err(QuickActionRuntimeErrorCode::WorkerUnavailable);
        }
        let mut snapshots = lock(&self.0.provider_snapshots);
        if !snapshots.contains_key(&route_id) && snapshots.len() >= MAX_RESULT_ROUTES {
            return Err(QuickActionRuntimeErrorCode::RouteCapacity);
        }
        if snapshots.get(&route_id).is_some_and(|current| {
            current.key.session_id == key.session_id
                && current.key.capsule_revision == key.capsule_revision
                && current.key.generation >= key.generation
        }) {
            return Err(QuickActionRuntimeErrorCode::StaleProviderSnapshot);
        }
        snapshots.insert(route_id, published);
        drop(snapshots);
        lock(&self.0.results).remove(&route_id);
        Ok(())
    }

    pub fn clear_provider_snapshot(&self, route_id: usize) -> bool {
        let _state = lock(&self.0.pending.0);
        let removed = lock(&self.0.provider_snapshots).remove(&route_id).is_some();
        lock(&self.0.results).remove(&route_id);
        removed
    }

    pub(crate) fn provider_snapshot_matches(
        &self,
        route_id: usize,
        snapshot: &ProviderActionSnapshot,
    ) -> bool {
        let key = ProviderSnapshotKey::from_snapshot(snapshot);
        lock(&self.0.provider_snapshots)
            .get(&route_id)
            .is_some_and(|published| {
                published.key == key
                    && published.snapshot.snapshot_digest() == snapshot.snapshot_digest()
            })
    }

    pub fn revalidate_provider_binding(
        &self,
        route_id: usize,
        current_session_id: u64,
        current_capsule_revision: u64,
        binding: &ProviderActionBinding,
        now_ms: u64,
    ) -> Option<ProviderActionReview> {
        let published = lock(&self.0.provider_snapshots).get(&route_id).cloned()?;
        if published.key.session_id != current_session_id
            || published.key.capsule_revision != current_capsule_revision
        {
            return None;
        }
        Some(revalidate_provider_action(
            &published.snapshot,
            binding,
            now_ms,
        ))
    }
    pub fn take_result(
        &self,
        route_id: usize,
        minimum_request_id: u64,
    ) -> Option<QuickActionSearchResult> {
        let state = lock(&self.0.pending.0);
        if state.shutdown {
            return None;
        }
        let result = lock(&self.0.results).remove(&route_id)?;
        let provider_key = current_provider_key(
            &lock(&self.0.provider_snapshots),
            route_id,
            result.search_session_id,
            result.search_capsule_revision,
        );
        (result.request_id >= minimum_request_id && provider_key == result.provider_key)
            .then_some(result)
    }

    pub fn forget_route(&self, route_id: usize) {
        let (pending, _) = &*self.0.pending;
        let mut state = lock(pending);
        let removed = state.latest_by_route.remove(&route_id);
        state.mutation_routes.remove(&route_id);
        state.mutation_results.remove(&route_id);
        lock(&self.0.latest_requested).remove(&route_id);
        lock(&self.0.results).remove(&route_id);
        lock(&self.0.workspace_authorizations).remove(&route_id);
        lock(&self.0.provider_snapshots).remove(&route_id);
        drop(state);
        drop(removed);
    }
}

#[derive(Clone)]
struct CachedWorkspaceIndex {
    checked_at: Instant,
    user_revision: u64,
    index: ActionIndex,
    authorization: Option<RouteWorkspaceAuthorization>,
}

struct WorkspaceIndexCache {
    trust_root: PathBuf,
    entries: BTreeMap<PathBuf, CachedWorkspaceIndex>,
}

impl WorkspaceIndexCache {
    fn new(trust_root: PathBuf) -> Self {
        Self {
            trust_root,
            entries: BTreeMap::new(),
        }
    }

    fn index_for(
        &mut self,
        workspace_path: Option<&Path>,
        service: &QuickActionService,
        base: &ActionIndex,
        now: Instant,
    ) -> (ActionIndex, Option<RouteWorkspaceAuthorization>) {
        let Some(workspace_path) = workspace_path.filter(|path| path.is_absolute())
        else {
            return (base.clone(), None);
        };
        let key = workspace_path.to_path_buf();
        let user_revision = service.snapshot().revision();
        if let Some(cached) = self.entries.get(&key) {
            if cached.user_revision == user_revision
                && now.saturating_duration_since(cached.checked_at) < WORKSPACE_RECONCILE
            {
                return (cached.index.clone(), cached.authorization.clone());
            }
        }

        let base = index_for_service(service).unwrap_or_else(|_| base.clone());
        let (index, authorization) =
            match resolve_trusted_workspace(workspace_path, &self.trust_root) {
                Some((layer, workspace_identity)) => {
                    let index = index_for_service_with_workspace(service, Some(layer))
                        .unwrap_or_else(|_| base.clone());
                    let authorization = RouteWorkspaceAuthorization {
                        workspace_path: key.clone(),
                        workspace_identity,
                        checked_at: now,
                    };
                    (index, Some(authorization))
                }
                None => (base, None),
            };
        if !self.entries.contains_key(&key)
            && self.entries.len() >= MAX_WORKSPACE_CACHE_ENTRIES
        {
            if let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, entry)| entry.checked_at)
                .map(|(path, _)| path.clone())
            {
                self.entries.remove(&oldest);
            }
        }
        self.entries.insert(
            key,
            CachedWorkspaceIndex {
                checked_at: now,
                user_revision,
                index: index.clone(),
                authorization: authorization.clone(),
            },
        );
        (index, authorization)
    }
}

fn resolve_trusted_workspace(
    workspace_path: &Path,
    trust_root: &Path,
) -> Option<(ActionLayer, String)> {
    for workspace_root in workspace_path.ancestors().take(64) {
        let source = workspace_root
            .join(WORKSPACE_ACTION_DIRECTORY_NAME)
            .join(WORKSPACE_ACTION_FILE_NAME);
        match std::fs::symlink_metadata(&source) {
            Ok(metadata) if !metadata.file_type().is_symlink() && metadata.is_file() => {}
            Ok(_) => return None,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return None,
        }
        let workspace = WorkspaceActionStore::open(workspace_root)
            .ok()?
            .load()
            .ok()?;
        let trust = WorkspaceTrustStore::open_existing_read_only(trust_root).ok()??;
        let layer = trust.trusted_layer(&workspace).ok()?;
        let LayerIdentity::TrustedWorkspace { identity } = &layer.identity else {
            return None;
        };
        return Some((layer.clone(), identity.clone()));
    }
    None
}

fn spawn_worker(
    monitor: QuickActionMonitor,
    index: ActionIndex,
    shared: WorkerShared,
) -> Option<BoundedWorker<WorkerRun>> {
    let worker = BoundedWorker::new("automexia-quick-actions", 1, run_worker);
    let pending_cleanup = PendingCleanup {
        pending: Arc::clone(&shared.pending),
    };
    let run = WorkerRun {
        monitor,
        index,
        shared,
        _pending_cleanup: pending_cleanup,
    };
    (worker.try_submit(run) == RefreshSubmission::Queued).then_some(worker)
}

fn run_worker(run: WorkerRun) {
    let WorkerRun {
        mut monitor,
        mut index,
        shared,
        _pending_cleanup,
    } = run;
    let WorkerShared {
        pending,
        latest_requested,
        results,
        workspace_trust_root,
        workspace_authorizations,
        provider_snapshots,
        usage,
        mut usage_store,
    } = shared;
    let mut workspace_cache = WorkspaceIndexCache::new(workspace_trust_root);
    // Uses and pins another window kept from being saved. They are tried again.
    let mut unsaved_usage = Vec::new();
    loop {
        if lock(&pending.0).shutdown {
            break;
        }
        let mutation = lock(&pending.0).mutations.pop_front();
        if let Some(request) = mutation {
            let service = monitor.service();
            let mut transfer = None;
            let mut created = None;
            let saved = match request.operation {
                ActionMutation::Create(action) => {
                    created = Some(action.id.clone());
                    service.create(request.revision, action)
                }
                ActionMutation::Update(action) => {
                    service.update(request.revision, &action.id.clone(), action)
                }
                ActionMutation::Delete(id) => service.delete(request.revision, &id),
                ActionMutation::Bulk(change) => service.bulk(request.revision, change),
                ActionMutation::Transfer(operation) => {
                    transfer = Some(run_transfer(service, request.revision, operation));
                    Ok(service.snapshot())
                }
            };
            let result = saved
                .map(|snapshot| snapshot.revision())
                .map_err(|error| error.code());
            if let Ok(candidate) = index_for_service(service) {
                index = candidate;
            }
            let mut state = lock(&pending.0);
            if let (Ok(_), Some(id)) = (&result, created) {
                // Made to be used: it must not start at the end of a long list.
                let at_ms = unix_time_ms();
                remember_usage(&mut state, &usage, UsageChange::Used { id, at_ms });
            }
            if !state.shutdown
                && state.mutation_routes.get(&request.route_id)
                    == Some(&request.request_id)
            {
                state.mutation_results.insert(
                    request.route_id,
                    MutationResult {
                        request_id: request.request_id,
                        result,
                        transfer,
                    },
                );
                drop(state);
                request.wake.wake();
            }
        }
        // Rebuild after every exact-source reconciliation outcome. A
        // mutation performed through this process's shared service is
        // already published before the watcher sees it, so its subsequent
        // load is legitimately `Unchanged` even though the worker's index
        // still needs the newer generation.
        if monitor.poll(Instant::now()).is_some() {
            if let Ok(candidate) = index_for_service(monitor.service()) {
                index = candidate;
            }
        }
        let request = {
            let (slot, condition) = &*pending;
            let state = lock(slot);
            let (mut state, _) = condition
                .wait_timeout_while(state, IDLE_POLL_INTERVAL, |state| {
                    !state.shutdown
                        && state.latest_by_route.is_empty()
                        && state.mutations.is_empty()
                        && state.usage_changes.is_empty()
                })
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if state.shutdown {
                break;
            }
            // Keep one short, absolute coalescing window. Repeated wakeups
            // replace the slot but never extend the deadline, so rapid
            // typing publishes only the newest generation without letting
            // a malicious producer postpone search indefinitely.
            let deadline = Instant::now() + SEARCH_COALESCE_INTERVAL;
            while !state.shutdown {
                let now = Instant::now();
                if now >= deadline {
                    break;
                }
                let (next, _) = condition
                    .wait_timeout(state, deadline.saturating_duration_since(now))
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                state = next;
            }
            if state.shutdown {
                break;
            }
            std::mem::take(&mut state.latest_by_route)
        };
        if !request.is_empty() {
            if let Some(current) = usage_store.changed() {
                publish_usage(&pending.0, &usage, current, &unsaved_usage);
            }
        }
        for (_, request) in request {
            if lock(&pending.0).shutdown {
                break;
            }
            let published_provider = {
                let snapshots = lock(&provider_snapshots);
                if current_provider_key(
                    &snapshots,
                    request.route_id,
                    request.context.session_id,
                    request.context.capsule_revision,
                ) != request.provider_key
                {
                    continue;
                }
                request.provider_key.and_then(|key| {
                    snapshots
                        .get(&request.route_id)
                        .filter(|published| published.key == key)
                        .cloned()
                })
            };
            let (request_index, authorization) = workspace_cache.index_for(
                request.workspace_path.as_deref(),
                monitor.service(),
                &index,
                Instant::now(),
            );
            let search_session_id = request.context.session_id;
            let search_capsule_revision = request.context.capsule_revision;
            let mut context = request.context;
            context.workspace_identity = authorization
                .as_ref()
                .map(|authorization| authorization.workspace_identity.clone());
            context.workspace_trusted = authorization.is_some();
            let known_usage = Arc::clone(&lock(&usage));
            let now_ms = unix_time_ms();
            let search = |index: &ActionIndex| {
                index.search_ranked(
                    &request.query,
                    &context,
                    request.table_header.as_deref(),
                    |id| known_usage.standing(id, now_ms),
                )
            };
            let base_hits = search(&request_index).unwrap_or_default();
            let hits = published_provider
                .as_ref()
                .map(|published| {
                    let provider_hits = search(&published.index).unwrap_or_default();
                    merge_action_search_hits(provider_hits, base_hits.clone())
                })
                .unwrap_or(base_hits);
            // Serialize the final identity check and publication with shutdown,
            // route removal, provider replacement and new submissions.
            let state = lock(&pending.0);
            if state.shutdown
                || lock(&latest_requested).get(&request.route_id).copied()
                    != Some(request.request_id)
                || current_provider_key(
                    &lock(&provider_snapshots),
                    request.route_id,
                    search_session_id,
                    search_capsule_revision,
                ) != request.provider_key
            {
                continue;
            }
            let mut route_authorizations = lock(&workspace_authorizations);
            if let Some(authorization) = authorization {
                route_authorizations.insert(request.route_id, authorization);
            } else {
                route_authorizations.remove(&request.route_id);
            }
            drop(route_authorizations);
            let result = QuickActionSearchResult {
                request_id: request.request_id,
                route_id: request.route_id,
                query: request.query,
                hits,
                status: status_from_service(monitor.service().status()),
                provider_generation: request.provider_key.map(|key| key.generation),
                provider_key: request.provider_key,
                search_session_id,
                search_capsule_revision,
            };
            lock(&results).insert(request.route_id, result);
            drop(state);
            request.wake.wake();
        }
        // After the searches, so nobody waits for the disk to see their list.
        unsaved_usage.extend(std::mem::take(&mut lock(&pending.0).usage_changes));
        if !unsaved_usage.is_empty() {
            let snapshot = monitor.service().snapshot();
            let saved: BTreeSet<&str> = snapshot
                .actions()
                .document()
                .actions
                .iter()
                .map(|action| action.id.as_str())
                .collect();
            let outcome =
                usage_store.save(&unsaved_usage, unix_time_ms(), |id| saved.contains(id));
            match outcome {
                Ok(current) => {
                    unsaved_usage.clear();
                    publish_usage(&pending.0, &usage, current, &unsaved_usage);
                }
                Err(UsageSaveError::Busy) => {
                    let extra = unsaved_usage.len().saturating_sub(MAX_USAGE_CHANGES);
                    unsaved_usage.drain(..extra);
                }
                Err(UsageSaveError::Unavailable) => unsaved_usage.clear(),
            }
        }
    }
}

/// Takes in one use or pin: it counts at once and waits for the worker to save it.
fn remember_usage(state: &mut PendingState, usage: &SharedUsage, change: UsageChange) {
    Arc::make_mut(&mut lock(usage)).apply(&change);
    if state.usage_changes.len() >= MAX_USAGE_CHANGES {
        state.usage_changes.pop_front();
    }
    state.usage_changes.push_back(change);
}

/// Replaces what is known with what the file says, plus what is not in it yet.
fn publish_usage(
    pending: &Mutex<PendingState>,
    usage: &SharedUsage,
    mut current: ActionUsage,
    unsaved: &[UsageChange],
) {
    let state = lock(pending);
    for change in unsaved.iter().chain(&state.usage_changes) {
        current.apply(change);
    }
    *lock(usage) = Arc::new(current);
}

fn index_for_service(
    service: &QuickActionService,
) -> Result<ActionIndex, QuickActionRuntimeErrorCode> {
    index_for_service_with_workspace(service, None)
}

fn index_for_service_with_workspace(
    service: &QuickActionService,
    workspace: Option<ActionLayer>,
) -> Result<ActionIndex, QuickActionRuntimeErrorCode> {
    let snapshot = service.snapshot();
    let mut shell_user = Vec::new();
    let mut global_user = Vec::new();
    for action in &snapshot.actions().document().actions {
        match action.scope {
            ActionScope::ShellUser => shell_user.push(action.clone()),
            ActionScope::GlobalUser => global_user.push(action.clone()),
            _ => return Err(QuickActionRuntimeErrorCode::Index),
        }
    }
    let mut layers = vec![
        ActionLayer {
            identity: LayerIdentity::ShellUser,
            revision: snapshot.revision(),
            actions: shell_user,
        },
        ActionLayer {
            identity: LayerIdentity::GlobalUser,
            revision: snapshot.revision(),
            actions: global_user,
        },
    ];
    if let Some(workspace) = workspace {
        layers.push(workspace);
    }
    ActionIndex::build(layers).map_err(|_: IndexError| QuickActionRuntimeErrorCode::Index)
}

fn status_from_service(status: ServiceStatus) -> QuickActionRuntimeStatus {
    match status {
        ServiceStatus::Empty => QuickActionRuntimeStatus::Ready { revision: 0 },
        ServiceStatus::Fresh { revision } => QuickActionRuntimeStatus::Ready { revision },
        ServiceStatus::Recovered { revision, .. } => {
            QuickActionRuntimeStatus::Recovered { revision }
        }
        ServiceStatus::Stale { revision, error } => {
            QuickActionRuntimeStatus::Stale { revision, error }
        }
    }
}

fn current_provider_key(
    snapshots: &BTreeMap<usize, Arc<PublishedProviderSnapshot>>,
    route_id: usize,
    session_id: u64,
    capsule_revision: u64,
) -> Option<ProviderSnapshotKey> {
    snapshots
        .get(&route_id)
        .map(|published| published.key)
        .filter(|key| {
            key.session_id == session_id && key.capsule_revision == capsule_revision
        })
}
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_command_productivity::actions::{
        build_provider_action_snapshot, build_ssh_provider_action, ActionProvenance,
        ActionScope, ActionTemplate, ExecutionMode, ProviderActionDecision,
        ProviderActionSnapshot, QuickAction, RiskClass, ShellKind,
        WorkingDirectoryPolicy,
    };
    use automexia_connectivity::connections::{
        EnvironmentRisk, OpaqueReference, ProviderCapsule, ProviderContextFreshness,
        ProviderContextProvenance, ProviderContextTemplate, ProviderKind,
        ProviderProvenanceKind, ProviderScopeBinding, CONNECTION_SCHEMA_VERSION,
    };
    use std::{sync::mpsc, thread};

    fn action(index: usize) -> QuickAction {
        QuickAction {
            id: format!("search.action-{index}"),
            display_name: format!("Search action {index}"),
            description: String::new(),
            tags: vec!["test".into()],
            scope: ActionScope::GlobalUser,
            shells: vec![ShellKind::Bash],
            template: ActionTemplate::TypedArgv {
                executable_id: "git".into(),
                arguments: vec![],
            },
            placeholders: vec![],
            working_directory_policy: WorkingDirectoryPolicy::Inherit,
            risk: RiskClass::ReadOnly,
            execution: ExecutionMode::Insert,
            provenance: ActionProvenance::User,
            enabled: true,
            alias_projection: None,
            table_row: None,
        }
    }

    fn context() -> SearchContext {
        SearchContext {
            session_id: 8,
            capsule_revision: 1,
            workspace_identity: None,
            workspace_trusted: false,
            shell: ShellKind::Bash,
        }
    }

    fn provider_snapshot(generation: u64) -> ProviderActionSnapshot {
        let capsule = ProviderCapsule {
            schema_version: CONNECTION_SCHEMA_VERSION,
            capsule_id: "capsule.ssh.production".into(),
            session_id: 8,
            revision: 1,
            contexts: vec![ProviderContextTemplate {
                provider: ProviderKind::Ssh,
                configuration_reference: OpaqueReference::new("ssh.inventory.production"),
                public_identity: "engineer".into(),
                scope: vec![ProviderScopeBinding {
                    name: "target".into(),
                    public_value: "production-bastion".into(),
                }],
                provenance: ProviderContextProvenance {
                    kind: ProviderProvenanceKind::ImportedPublicMetadata,
                    source_reference: OpaqueReference::new("grant.ssh.inventory"),
                    source_revision: "revision-9".into(),
                    observed_at_ms: 100,
                },
                freshness: ProviderContextFreshness::Current,
                expires_at_ms: Some(10_000),
                risk: EnvironmentRisk::Production,
            }],
            created_at_ms: 100,
        };
        let candidate = build_ssh_provider_action(&capsule, generation, 200).unwrap();
        build_provider_action_snapshot(&capsule, generation, 200, vec![candidate])
            .unwrap()
    }

    #[test]
    fn provider_snapshots_are_route_isolated_monotonic_and_revalidated() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let first = provider_snapshot(1);
        let old_binding = first.binding("provider.ssh.target").unwrap().clone();
        runtime.publish_provider_snapshot(8, first).unwrap();

        let (sender, receiver) = mpsc::channel();
        runtime.submit(
            9,
            "production-bastion".into(),
            context(),
            Box::new(move || {
                let _ = sender.send(());
            }),
        );
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        let isolated = runtime.take_result(9, 0).unwrap();
        assert_eq!(isolated.provider_generation, None);
        assert!(isolated
            .hits
            .iter()
            .all(|hit| hit.action.id != "provider.ssh.target"));

        let (sender, receiver) = mpsc::channel();
        runtime.submit(
            8,
            "production-bastion".into(),
            context(),
            Box::new(move || {
                let _ = sender.send(());
            }),
        );
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();

        runtime
            .publish_provider_snapshot(8, provider_snapshot(2))
            .unwrap();
        assert!(runtime.take_result(8, 0).is_none());
        assert_eq!(
            runtime.publish_provider_snapshot(8, provider_snapshot(2)),
            Err(QuickActionRuntimeErrorCode::StaleProviderSnapshot)
        );
        assert_eq!(
            runtime
                .revalidate_provider_binding(8, 8, 1, &old_binding, 500)
                .unwrap()
                .decision(),
            ProviderActionDecision::Replaced
        );

        let (sender, receiver) = mpsc::channel();
        runtime.submit(
            8,
            "production-bastion".into(),
            context(),
            Box::new(move || {
                let _ = sender.send(());
            }),
        );
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        let result = runtime.take_result(8, 0).unwrap();
        assert_eq!(result.provider_generation, Some(2));
        let hit = result
            .hits
            .iter()
            .find(|hit| hit.action.id == "provider.ssh.target")
            .unwrap();
        assert!(hit.provider.is_some());
        let review = runtime
            .revalidate_provider_binding(8, 8, 1, hit.provider.as_deref().unwrap(), 500)
            .unwrap();
        assert_eq!(
            review.decision(),
            ProviderActionDecision::InsertWithoutEnter
        );
        assert!(review.requires_production_confirmation());
        assert!(runtime
            .revalidate_provider_binding(8, 9, 1, hit.provider.as_deref().unwrap(), 500,)
            .is_none());
        assert!(runtime
            .revalidate_provider_binding(8, 8, 2, hit.provider.as_deref().unwrap(), 500,)
            .is_none());

        assert!(runtime.clear_provider_snapshot(8));
        assert!(runtime
            .revalidate_provider_binding(8, 8, 1, hit.provider.as_deref().unwrap(), 500)
            .is_none());
        assert!(!runtime.clear_provider_snapshot(8));
        runtime.forget_route(9);
    }

    #[test]
    fn provider_snapshot_capacity_recovers_after_route_cleanup() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        for route_id in 1..=MAX_RESULT_ROUTES {
            runtime
                .publish_provider_snapshot(route_id, provider_snapshot(1))
                .unwrap();
        }
        assert_eq!(
            runtime
                .publish_provider_snapshot(MAX_RESULT_ROUTES + 1, provider_snapshot(1),),
            Err(QuickActionRuntimeErrorCode::RouteCapacity)
        );
        runtime.forget_route(1);
        runtime
            .publish_provider_snapshot(MAX_RESULT_ROUTES + 1, provider_snapshot(1))
            .unwrap();
    }

    #[test]
    fn latest_query_wins_and_wakes_only_its_route() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        runtime
            .service()
            .unwrap()
            .replace(
                0,
                automexia_command_productivity::actions::QuickActionDocument {
                    schema_version: 1,
                    revision: 1,
                    actions: (0..64).map(action).collect(),
                },
            )
            .unwrap();
        // Hold the worker in a callback while the queries arrive. Otherwise a
        // slow machine can pause this thread for longer than the coalescing
        // window, and the worker rightly publishes what is latest by then.
        let (held, holding) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        runtime
            .submit_mutation(
                9,
                1,
                ActionMutation::Create(action(64)),
                Box::new(move || {
                    let _ = held.send(());
                    let _ = released.recv_timeout(Duration::from_secs(10));
                }),
            )
            .unwrap();
        holding.recv_timeout(Duration::from_secs(10)).unwrap();
        let (sender, receiver) = mpsc::channel();
        for index in 0..500 {
            let sender = sender.clone();
            runtime.submit(
                8,
                format!("action {index}"),
                context(),
                Box::new(move || {
                    let _ = sender.send(index);
                }),
            );
        }
        drop(sender);
        release.send(()).unwrap();
        let woke = receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(woke, 499);
        // Every replaced query dropped its callback, so no other can follow.
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(10)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        );
        let result = runtime.take_result(8, 1).unwrap();
        assert_eq!(result.query, "action 499");
    }

    /// The identifiers a search finds, in the order the list shows them.
    fn listed(runtime: &QuickActionRuntime, query: &str) -> Vec<String> {
        let (sender, receiver) = mpsc::channel();
        let SearchSubmission::Queued { request_id } = runtime.submit(
            8,
            query.into(),
            context(),
            Box::new(move || {
                let _ = sender.send(());
            }),
        ) else {
            panic!("the search must be queued");
        };
        receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        let result = runtime.take_result(8, request_id).unwrap();
        let ids = result.hits.iter().map(|hit| hit.action.id.clone());
        ids.collect()
    }

    fn four_saved_actions(root: &Path) -> QuickActionStore {
        let store = QuickActionStore::open_or_create(root).unwrap();
        QuickActionService::open(store.clone())
            .unwrap()
            .replace(
                0,
                automexia_command_productivity::actions::QuickActionDocument {
                    schema_version: 1,
                    revision: 1,
                    actions: (0..4).map(action).collect(),
                },
            )
            .unwrap();
        store
    }

    fn wait_for_saved_usage(root: &Path, wanted: impl Fn(&ActionUsage) -> bool) {
        let path = root.join(super::super::usage::USAGE_FILE_NAME);
        let deadline = Instant::now() + Duration::from_secs(20);
        while !std::fs::read(&path)
            .ok()
            .and_then(|bytes| ActionUsage::parse(&bytes).ok())
            .is_some_and(|usage| wanted(&usage))
        {
            assert!(Instant::now() < deadline, "the use was never saved");
            thread::sleep(Duration::from_millis(10));
        }
    }

    const IDS: [&str; 4] = [
        "search.action-0",
        "search.action-1",
        "search.action-2",
        "search.action-3",
    ];

    #[test]
    fn used_and_pinned_actions_come_first_in_every_window_and_next_time() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("actions");
        let store = four_saved_actions(&path);
        let before = std::fs::read(path.join("actions.toml")).unwrap();
        let first = QuickActionRuntime::open(&path).unwrap();
        let second = QuickActionRuntime::open(&path).unwrap();
        assert_eq!(listed(&first, ""), IDS);
        assert_eq!(listed(&second, ""), IDS);

        // It counts at once in the window it happened in.
        first.record_use(IDS[2]);
        assert_eq!(listed(&first, "")[0], IDS[2]);
        wait_for_saved_usage(&path, |usage| !usage.is_empty());
        // The other window adds to it instead of replacing it.
        second.set_pinned(IDS[3], true);
        assert!(second.is_pinned(IDS[3]));
        wait_for_saved_usage(&path, |usage| usage.is_pinned(IDS[3]));
        let order = [IDS[3], IDS[2], IDS[0], IDS[1]];
        assert_eq!(listed(&second, ""), order);
        assert_eq!(listed(&first, ""), order);
        assert!(first.is_pinned(IDS[3]));

        drop((first, second));
        let next_time = QuickActionRuntime::open(&path).unwrap();
        assert_eq!(listed(&next_time, ""), order);
        next_time.set_pinned(IDS[3], false);
        assert_eq!(listed(&next_time, "")[0], IDS[2]);
        // Using an action never changes what is saved.
        assert_eq!(
            std::fs::read(store.root().join("actions.toml")).unwrap(),
            before
        );
    }

    #[test]
    fn a_new_action_starts_at_the_top() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("actions");
        four_saved_actions(&path);
        let runtime = QuickActionRuntime::open(&path).unwrap();
        let (sender, receiver) = mpsc::channel();
        runtime
            .submit_mutation(
                9,
                1,
                ActionMutation::Create(action(9)),
                Box::new(move || {
                    let _ = sender.send(());
                }),
            )
            .unwrap();
        receiver.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(listed(&runtime, "")[0], "search.action-9");
    }

    #[test]
    fn a_file_that_cannot_be_used_costs_only_the_order() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("actions");
        four_saved_actions(&path);
        let file = path.join(super::super::usage::USAGE_FILE_NAME);

        // Damaged: it starts again from nothing.
        std::fs::write(&file, b"{ not json").unwrap();
        let runtime = QuickActionRuntime::open(&path).unwrap();
        assert_eq!(listed(&runtime, ""), IDS);
        runtime.record_use(IDS[1]);
        wait_for_saved_usage(&path, |usage| !usage.is_empty());
        drop(runtime);

        // Written by a later version: left as it is, and this version goes on.
        let later = br#"{"schema_version":99,"better":true}"#;
        std::fs::write(&file, later).unwrap();
        let runtime = QuickActionRuntime::open(&path).unwrap();
        assert_eq!(listed(&runtime, ""), IDS);
        runtime.record_use(IDS[1]);
        assert_eq!(listed(&runtime, "")[0], IDS[1]);
        assert_eq!(listed(&runtime, "")[0], IDS[1]);
        assert_eq!(std::fs::read(&file).unwrap(), later);
    }

    #[test]
    fn a_use_is_saved_once_another_window_has_finished_writing() {
        use crate::automexia::private_fs::{open_private_lock, WriteLock};
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("actions");
        four_saved_actions(&path);
        let runtime = QuickActionRuntime::open(&path).unwrap();
        let writing =
            WriteLock::try_acquire(open_private_lock(&path.join(".usage.lock")).unwrap())
                .unwrap();
        runtime.record_use(IDS[1]);
        // Searching goes on, and the use counts, while it waits.
        assert_eq!(listed(&runtime, "")[0], IDS[1]);
        assert_eq!(listed(&runtime, "")[0], IDS[1]);
        assert!(!path.join(super::super::usage::USAGE_FILE_NAME).exists());
        drop(writing);
        wait_for_saved_usage(&path, |usage| !usage.is_empty());
    }

    #[test]
    fn an_idle_worker_still_sees_a_file_that_another_program_changed() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("actions");
        let runtime = QuickActionRuntime::open(&path).unwrap();
        // Another owner of the same store, as an editor or a second window is.
        QuickActionService::open(QuickActionStore::open_or_create(&path).unwrap())
            .unwrap()
            .replace(
                0,
                automexia_command_productivity::actions::QuickActionDocument {
                    schema_version: 1,
                    revision: 1,
                    actions: vec![action(0)],
                },
            )
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let (sender, receiver) = mpsc::channel();
            runtime.submit(
                8,
                "action".into(),
                context(),
                Box::new(move || {
                    let _ = sender.send(());
                }),
            );
            receiver.recv_timeout(Duration::from_secs(10)).unwrap();
            if runtime
                .take_result(8, 0)
                .is_some_and(|result| !result.hits.is_empty())
            {
                break;
            }
            assert!(Instant::now() < deadline, "the change was never seen");
            thread::sleep(Duration::from_millis(100));
        }
    }

    #[test]
    fn a_table_search_lists_only_the_actions_that_apply_to_its_header() {
        use automexia_command_productivity::actions::{
            ArgumentToken, ColumnBinding, Placeholder, TableRowBinding,
        };
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let mut row = action(1);
        row.id = "row.pods".into();
        row.template = ActionTemplate::TypedArgv {
            executable_id: "kubectl".into(),
            arguments: vec![ArgumentToken::Placeholder { name: "pod".into() }],
        };
        row.placeholders = vec![Placeholder {
            name: "pod".into(),
            prompt: "Pod".into(),
            sensitivity: Default::default(),
            required: true,
            default: None,
        }];
        row.table_row = Some(TableRowBinding {
            requires: vec!["Ready".into()],
            bindings: vec![ColumnBinding {
                placeholder: "pod".into(),
                column: "name".into(),
            }],
        });
        // A mutation rebuilds the worker's index before it reports, so the
        // searches below cannot race the filesystem watcher.
        for (revision, saved) in [(0, action(0)), (1, row)] {
            let (sender, receiver) = mpsc::channel();
            let id = runtime
                .submit_mutation(
                    9,
                    revision,
                    ActionMutation::Create(saved),
                    Box::new(move || {
                        let _ = sender.send(());
                    }),
                )
                .unwrap();
            receiver.recv_timeout(Duration::from_secs(3)).unwrap();
            assert_eq!(
                runtime.take_mutation_result(9, id).unwrap().result,
                Ok(revision + 1)
            );
        }

        let search = |header: &[&str]| {
            let (sender, receiver) = mpsc::channel();
            let header: Arc<[String]> =
                header.iter().map(|cell| (*cell).to_owned()).collect();
            let SearchSubmission::Queued { request_id } = runtime.submit_for_table(
                8,
                String::new(),
                context(),
                None,
                header,
                Box::new(move || {
                    let _ = sender.send(());
                }),
            ) else {
                panic!("the table search must be queued");
            };
            receiver.recv_timeout(Duration::from_secs(3)).unwrap();
            let mut ids: Vec<String> = runtime
                .take_result(8, request_id)
                .unwrap()
                .hits
                .iter()
                .map(|hit| hit.action.id.clone())
                .collect();
            ids.sort();
            ids
        };
        assert_eq!(search(&["NAME", "READY", "STATUS"]), ["row.pods"]);
        assert!(search(&["NAME", "TYPE"]).is_empty());
        assert!(search(&[]).is_empty());
    }

    #[test]
    fn quick_action_editor_mutations_publish_off_thread_and_reject_conflicts() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let (sender, receiver) = mpsc::channel();
        let id = runtime
            .submit_mutation(
                8,
                0,
                ActionMutation::Create(action(0)),
                Box::new(move || {
                    let _ = sender.send(());
                }),
            )
            .unwrap();
        assert!(runtime
            .submit_mutation(8, 0, ActionMutation::Create(action(1)), Box::new(|| {}))
            .is_err());
        receiver.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(runtime.take_mutation_result(8, id).unwrap().result, Ok(1));
        let (sender, receiver) = mpsc::channel();
        let id = runtime
            .submit_mutation(
                8,
                0,
                ActionMutation::Create(action(1)),
                Box::new(move || {
                    let _ = sender.send(());
                }),
            )
            .unwrap();
        receiver.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(
            runtime.take_mutation_result(8, id).unwrap().result,
            Err(StoreErrorCode::StaleRevision)
        );
        assert_eq!(
            runtime
                .service()
                .unwrap()
                .snapshot()
                .actions()
                .document()
                .actions
                .len(),
            1
        );
        let (sender, receiver) = mpsc::channel();
        let id = runtime
            .submit_mutation(
                8,
                1,
                ActionMutation::Delete(action(0).id),
                Box::new(move || {
                    let _ = sender.send(());
                }),
            )
            .unwrap();
        receiver.recv_timeout(Duration::from_secs(3)).unwrap();
        assert_eq!(runtime.take_mutation_result(8, id).unwrap().result, Ok(2));
        assert!(runtime
            .service()
            .unwrap()
            .snapshot()
            .actions()
            .document()
            .actions
            .is_empty());
        runtime.request_shutdown();
        assert!(runtime
            .submit_mutation(8, 2, ActionMutation::Create(action(0)), Box::new(|| {}))
            .is_err());
    }

    #[test]
    fn manager_changes_are_one_revision_each_and_are_taken_back_exactly() {
        use automexia_command_productivity::actions::materialize_pack_action;
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let run = |revision: u64, operation: ActionMutation| {
            let (sender, receiver) = mpsc::channel();
            let id = runtime
                .submit_mutation(
                    8,
                    revision,
                    operation,
                    Box::new(move || {
                        let _ = sender.send(());
                    }),
                )
                .unwrap();
            receiver.recv_timeout(Duration::from_secs(5)).unwrap();
            runtime.take_mutation_result(8, id).unwrap().result
        };
        let saved = || {
            let mut actions = runtime
                .service()
                .unwrap()
                .snapshot()
                .actions()
                .document()
                .actions
                .clone();
            actions.sort_by(|a, b| a.id.cmp(&b.id));
            actions
        };
        let starter = materialize_pack_action("git", "git.status").unwrap();
        let ids = vec![starter.id.clone(), action(0).id, action(1).id];
        let mut revision = 0;
        for created in [starter, action(0), action(1)] {
            revision = run(revision, ActionMutation::Create(created)).unwrap();
        }
        let before = saved();
        assert_eq!(before.len(), 3);

        // Turning three actions off, a starter among them, is one revision.
        let off = run(
            revision,
            ActionMutation::Bulk(BulkChange::SetEnabled {
                ids: ids.clone(),
                enabled: false,
            }),
        );
        assert_eq!(off, Ok(revision + 1));
        revision += 1;
        assert!(saved().iter().all(|action| !action.enabled));

        // A change made from an older view is refused and changes nothing.
        let stale = run(
            revision - 1,
            ActionMutation::Bulk(BulkChange::SetEnabled {
                ids: ids.clone(),
                enabled: true,
            }),
        );
        assert_eq!(stale, Err(StoreErrorCode::StaleRevision));
        assert!(saved().iter().all(|action| !action.enabled));

        // Taking it back restores every action exactly.
        revision = run(
            revision,
            ActionMutation::Bulk(BulkChange::SetEnabled {
                ids: ids.clone(),
                enabled: true,
            }),
        )
        .unwrap();
        assert_eq!(saved(), before);

        // Deleting many is one revision, and restoring them brings back the
        // same actions, starter provenance included.
        revision = run(
            revision,
            ActionMutation::Bulk(BulkChange::Delete { ids: ids.clone() }),
        )
        .unwrap();
        assert!(saved().is_empty());
        let restored = run(
            revision,
            ActionMutation::Bulk(BulkChange::Restore {
                actions: before.clone(),
            }),
        );
        assert_eq!(restored, Ok(revision + 1));
        assert_eq!(saved(), before);
        runtime.request_shutdown();
    }

    #[test]
    fn every_reviewed_starter_saves_through_the_editor_mutation_path() {
        use automexia_command_productivity::actions::{
            builtin_packs, materialize_pack_action,
        };
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let mut revision = 0;
        let mut expected = 0;
        for pack in builtin_packs() {
            for entry in &pack.actions {
                let starter = materialize_pack_action(&pack.id, &entry.action.id)
                    .expect("starter materializes");
                let (sender, receiver) = mpsc::channel();
                let id = runtime
                    .submit_mutation(
                        8,
                        revision,
                        ActionMutation::Create(starter),
                        Box::new(move || {
                            let _ = sender.send(());
                        }),
                    )
                    .unwrap();
                receiver.recv_timeout(Duration::from_secs(5)).unwrap();
                revision = runtime
                    .take_mutation_result(8, id)
                    .unwrap()
                    .result
                    .unwrap_or_else(|code| {
                        panic!("{} was rejected: {code:?}", entry.action.id)
                    });
                expected += 1;
            }
        }
        let saved = runtime.service().unwrap().snapshot();
        assert_eq!(saved.actions().document().actions.len(), expected);
        assert!(expected > 0);

        // Adding the same starter again is rejected and changes nothing.
        let again = materialize_pack_action("git", "git.status").unwrap();
        let (sender, receiver) = mpsc::channel();
        let id = runtime
            .submit_mutation(
                8,
                revision,
                ActionMutation::Create(again),
                Box::new(move || {
                    let _ = sender.send(());
                }),
            )
            .unwrap();
        receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(runtime.take_mutation_result(8, id).unwrap().result.is_err());
        assert_eq!(
            runtime
                .service()
                .unwrap()
                .snapshot()
                .actions()
                .document()
                .actions
                .len(),
            expected
        );
    }

    #[test]
    fn a_command_with_blanks_saves_reloads_and_asks_for_its_values() {
        use automexia_command_productivity::actions::{
            expand_for_shell, ActionProvenance, ActionScope, ExecutionMode,
            PlaceholderBindings, QuickAction, RiskClass, ShellKind,
            WorkingDirectoryPolicy,
        };
        let (template, placeholders) =
            automexia_ui_model::quick_actions::parse_command_with_blanks(
                "git switch {branch}",
            )
            .unwrap()
            .into_template(&[]);
        let action = QuickAction {
            id: "action-blank-1".into(),
            display_name: "Switch branch".into(),
            description: String::new(),
            tags: vec![],
            scope: ActionScope::GlobalUser,
            shells: vec![ShellKind::Bash, ShellKind::Powershell],
            template,
            placeholders,
            working_directory_policy: WorkingDirectoryPolicy::Inherit,
            risk: RiskClass::Mutating,
            execution: ExecutionMode::Insert,
            provenance: ActionProvenance::User,
            enabled: true,
            alias_projection: None,
            table_row: None,
        };
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("actions");
        {
            let runtime = QuickActionRuntime::open(directory.clone()).unwrap();
            let (sender, receiver) = mpsc::channel();
            let id = runtime
                .submit_mutation(
                    8,
                    0,
                    ActionMutation::Create(action),
                    Box::new(move || {
                        let _ = sender.send(());
                    }),
                )
                .unwrap();
            receiver.recv_timeout(Duration::from_secs(5)).unwrap();
            runtime
                .take_mutation_result(8, id)
                .unwrap()
                .result
                .expect("a parsed command with blanks is accepted by the store");
        }
        // A fresh runtime reads the same file back from disk.
        let runtime = QuickActionRuntime::open(directory).unwrap();
        let snapshot = runtime.service().unwrap().snapshot();
        let saved = snapshot
            .actions()
            .document()
            .actions
            .iter()
            .find(|saved| saved.id == "action-blank-1")
            .expect("the action survives a restart")
            .clone();
        assert_eq!(saved.placeholders.len(), 1);
        let mut bindings = PlaceholderBindings::default();
        bindings.insert("branch", "release/1.0");
        assert_eq!(
            expand_for_shell(&saved, ShellKind::Bash, &bindings)
                .unwrap()
                .command,
            "git 'switch' 'release/1.0'"
        );
        // A value is data, never shell syntax: it stays one quoted word.
        bindings.insert("branch", "x; rm -rf y");
        assert_eq!(
            expand_for_shell(&saved, ShellKind::Bash, &bindings)
                .unwrap()
                .command,
            "git 'switch' 'x; rm -rf y'"
        );
        // Without a value the blank is required.
        assert!(expand_for_shell(
            &saved,
            ShellKind::Bash,
            &PlaceholderBindings::default()
        )
        .is_err());
    }

    /// Queues one operation on the worker and waits for its result.
    fn run_on_worker(
        runtime: &QuickActionRuntime,
        revision: u64,
        operation: ActionMutation,
    ) -> MutationResult {
        let (sender, receiver) = mpsc::channel();
        let id = runtime
            .submit_mutation(
                8,
                revision,
                operation,
                Box::new(move || {
                    let _ = sender.send(());
                }),
            )
            .unwrap();
        receiver.recv_timeout(Duration::from_secs(5)).unwrap();
        runtime.take_mutation_result(8, id).unwrap()
    }

    fn transfer(
        runtime: &QuickActionRuntime,
        revision: u64,
        request: TransferRequest,
    ) -> Result<TransferReport, TransferError> {
        run_on_worker(runtime, revision, ActionMutation::Transfer(request))
            .transfer
            .expect("a transfer reports its own outcome")
    }

    fn saved_ids(runtime: &QuickActionRuntime) -> Vec<String> {
        runtime
            .service()
            .unwrap()
            .snapshot()
            .actions()
            .document()
            .actions
            .iter()
            .map(|action| action.id.clone())
            .collect()
    }

    #[test]
    fn actions_export_to_a_file_and_import_into_another_installation() {
        let root = tempfile::tempdir().unwrap();
        let source_root = tempfile::tempdir().unwrap();
        let source =
            QuickActionRuntime::open(source_root.path().join("actions")).unwrap();
        let mut revision = 0;
        for index in 0..3 {
            revision =
                run_on_worker(&source, revision, ActionMutation::Create(action(index)))
                    .result
                    .unwrap();
        }
        // A fixed working folder only means something on its own machine.
        let mut pinned = action(9);
        pinned.working_directory_policy = WorkingDirectoryPolicy::Fixed {
            path: "/somewhere/else".into(),
        };
        revision = run_on_worker(&source, revision, ActionMutation::Create(pinned))
            .result
            .unwrap();
        let file = root.path().join("shared.toml");
        let Ok(TransferReport::Exported(exported)) = transfer(
            &source,
            revision,
            TransferRequest::Export {
                destination: file.clone(),
            },
        ) else {
            panic!("the export should succeed");
        };
        assert_eq!(exported.exported_actions, 3);
        assert_eq!(exported.excluded_machine_paths, 1);
        // A transfer never changes the source's actions.
        assert_eq!(saved_ids(&source).len(), 4);
        // Exporting again does not overwrite the file.
        assert_eq!(
            transfer(
                &source,
                revision,
                TransferRequest::Export {
                    destination: file.clone()
                }
            )
            .unwrap_err(),
            TransferError::DestinationExists
        );

        let target_root = tempfile::tempdir().unwrap();
        let target =
            QuickActionRuntime::open(target_root.path().join("actions")).unwrap();
        let Ok(TransferReport::Previewed(preview)) = transfer(
            &target,
            0,
            TransferRequest::PreviewImport {
                source: file.clone(),
            },
        ) else {
            panic!("the preview should succeed");
        };
        assert_eq!(preview.imported_actions, 3);
        assert!(preview.conflicts.is_empty());
        // The preview names every action that would arrive, so the person can
        // see what they are importing and that none of it replaces their own.
        assert_eq!(preview.entries.len(), 3);
        assert!(preview.entries.iter().all(|entry| !entry.replaces));
        assert!(preview.entries.iter().all(|entry| !entry.name.is_empty()));
        // Previewing imports nothing.
        assert!(saved_ids(&target).is_empty());
        let Ok(TransferReport::Imported(imported)) = transfer(
            &target,
            0,
            TransferRequest::ApplyImport {
                source: file.clone(),
                replace_conflicts: false,
            },
        ) else {
            panic!("the import should succeed");
        };
        assert_eq!(imported.imported_actions, 3);
        let mut ids = saved_ids(&target);
        ids.sort();
        assert_eq!(
            ids,
            ["search.action-0", "search.action-1", "search.action-2"]
        );
        // Imported actions record where they came from and are never built-in.
        let snapshot = target.service().unwrap().snapshot();
        assert!(snapshot.actions().document().actions.iter().all(|action| {
            matches!(action.provenance, ActionProvenance::Imported { .. })
        }));
    }

    #[test]
    fn an_import_that_would_replace_actions_needs_the_explicit_choice() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let mut revision = run_on_worker(&runtime, 0, ActionMutation::Create(action(0)))
            .result
            .unwrap();
        let file = root.path().join("shared.toml");
        transfer(
            &runtime,
            revision,
            TransferRequest::Export {
                destination: file.clone(),
            },
        )
        .unwrap();

        let Ok(TransferReport::Previewed(preview)) = transfer(
            &runtime,
            revision,
            TransferRequest::PreviewImport {
                source: file.clone(),
            },
        ) else {
            panic!("the preview should succeed");
        };
        assert_eq!(preview.conflicts, ["search.action-0"]);
        // Exactly the action that is already saved is marked as replacing it.
        assert_eq!(
            preview
                .entries
                .iter()
                .filter(|entry| entry.replaces)
                .count(),
            preview.conflicts.len()
        );
        // Without replace the import is refused and nothing changes.
        assert_eq!(
            transfer(
                &runtime,
                revision,
                TransferRequest::ApplyImport {
                    source: file.clone(),
                    replace_conflicts: false
                }
            )
            .unwrap_err(),
            TransferError::Conflict
        );
        assert_eq!(runtime.service().unwrap().snapshot().revision(), revision);
        // Replacing is allowed when asked for, and keeps one copy.
        transfer(
            &runtime,
            revision,
            TransferRequest::ApplyImport {
                source: file.clone(),
                replace_conflicts: true,
            },
        )
        .unwrap();
        assert_eq!(saved_ids(&runtime), ["search.action-0"]);
        assert!(runtime.service().unwrap().snapshot().revision() > revision);

        // The actions changed after the preview: the old preview is refused.
        revision = runtime.service().unwrap().snapshot().revision() - 1;
        assert_eq!(
            transfer(
                &runtime,
                revision,
                TransferRequest::ApplyImport {
                    source: file,
                    replace_conflicts: true
                }
            )
            .unwrap_err(),
            TransferError::Store(StoreErrorCode::StaleRevision)
        );
    }

    #[test]
    fn unusable_files_are_refused_with_a_reason_and_change_nothing() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let preview = |path: PathBuf| {
            transfer(&runtime, 0, TransferRequest::PreviewImport { source: path })
        };
        let missing = root.path().join("missing.toml");
        assert!(preview(missing).is_err());

        let garbage = root.path().join("garbage.toml");
        std::fs::write(&garbage, "this is [not a quick action export").unwrap();
        assert_eq!(
            preview(garbage).unwrap_err(),
            TransferError::InvalidDocument
        );

        let binary = root.path().join("binary.toml");
        std::fs::write(&binary, [0xff, 0xfe, 0x00, 0x12]).unwrap();
        assert_eq!(preview(binary).unwrap_err(), TransferError::InvalidUtf8);

        let huge = root.path().join("huge.toml");
        std::fs::write(&huge, vec![b'a'; 1_048_577]).unwrap();
        assert_eq!(preview(huge).unwrap_err(), TransferError::SourceTooLarge);

        // A file changed after export no longer matches its digest.
        let source_root = tempfile::tempdir().unwrap();
        let source =
            QuickActionRuntime::open(source_root.path().join("actions")).unwrap();
        let revision = run_on_worker(&source, 0, ActionMutation::Create(action(0)))
            .result
            .unwrap();
        let exported = root.path().join("exported.toml");
        transfer(
            &source,
            revision,
            TransferRequest::Export {
                destination: exported.clone(),
            },
        )
        .unwrap();
        let text = std::fs::read_to_string(&exported).unwrap();
        let tampered = root.path().join("tampered.toml");
        std::fs::write(
            &tampered,
            text.replace("Search action 0", "Search action X"),
        )
        .unwrap();
        assert_eq!(
            preview(tampered).unwrap_err(),
            TransferError::DigestMismatch
        );

        #[cfg(unix)]
        {
            let link = root.path().join("link.toml");
            std::os::unix::fs::symlink(&exported, &link).unwrap();
            assert_eq!(
                preview(link).unwrap_err(),
                TransferError::LinkedOrSpecialFile
            );
        }
        assert!(saved_ids(&runtime).is_empty());
        assert_eq!(
            transfer(
                &runtime,
                0,
                TransferRequest::Export {
                    destination: root.path().join("no-such-folder").join("out.toml")
                }
            )
            .unwrap_err(),
            TransferError::InvalidDestination
        );
    }

    #[test]
    fn dropping_quick_actions_does_not_join_a_blocked_worker() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let (entered, started) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let (left, finished) = mpsc::channel();
        runtime.submit(
            1,
            String::new(),
            context(),
            Box::new(move || {
                entered.send(()).unwrap();
                // This gate is in the real search worker, outside its control
                // locks. A finite wait keeps the original blocking Drop safe.
                let released = resume.recv_timeout(Duration::from_secs(5));
                let _ = left.send(());
                assert!(released.is_ok());
            }),
        );
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let (dropped, returned) = mpsc::channel();
        let event_thread = thread::spawn(move || {
            drop(runtime);
            let _ = dropped.send(());
        });
        let responsive = returned.recv_timeout(Duration::from_millis(500)).is_ok();
        // Always release and join test helpers before checking responsiveness.
        // Handler return here is not evidence of native TLS destruction or join.
        let _ = release.send(());
        let finished = finished.recv_timeout(Duration::from_secs(5));
        let joined = event_thread.join();
        assert!(finished.is_ok());
        assert!(joined.is_ok());
        assert!(
            responsive,
            "Quick Actions Drop must not join an in-flight worker"
        );
    }

    #[test]
    fn shutdown_cancels_queued_routes_and_retains_blocked_callback_cleanup() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        runtime
            .publish_provider_snapshot(1, provider_snapshot(1))
            .unwrap();
        let (entered, started) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        runtime.submit(
            1,
            String::new(),
            context(),
            Box::new(move || {
                let _ = entered.send(());
                let _ = resume.recv_timeout(Duration::from_secs(5));
            }),
        );
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let (woke, wakeups) = mpsc::channel();
        runtime.submit(
            2,
            String::new(),
            context(),
            Box::new(move || {
                let _ = woke.send(());
            }),
        );
        let before = Instant::now();
        let acknowledged = runtime.shutdown_timeout(Duration::from_millis(20));
        let elapsed = before.elapsed();
        let status = runtime.shutdown_status();
        let result = runtime.take_result(1, 0);
        let provider = runtime.provider_snapshot_matches(1, &provider_snapshot(1));
        let submission = runtime.submit(3, String::new(), context(), Box::new(|| {}));
        let published = runtime.publish_provider_snapshot(3, provider_snapshot(1));
        let _ = release.send(());
        assert!(runtime.shutdown_timeout(Duration::from_secs(5)));
        assert!(!acknowledged);
        assert!(elapsed < Duration::from_millis(500));
        assert_eq!(status, WorkerShutdownStatus::Retiring);
        assert!(result.is_none());
        assert!(!provider);
        assert_eq!(
            submission,
            SearchSubmission::Disabled {
                error: QuickActionRuntimeErrorCode::WorkerUnavailable,
            }
        );
        assert_eq!(
            published,
            Err(QuickActionRuntimeErrorCode::WorkerUnavailable)
        );
        assert!(wakeups.try_recv().is_err());
        assert!(runtime.take_result(2, 0).is_none());
        assert_eq!(runtime.shutdown_status(), WorkerShutdownStatus::Complete);
        assert!(matches!(
            runtime.status(),
            QuickActionRuntimeStatus::Disabled {
                error: QuickActionRuntimeErrorCode::WorkerUnavailable,
            }
        ));
    }

    struct CleanupGate {
        entered: mpsc::Sender<thread::ThreadId>,
        release: mpsc::Receiver<()>,
    }

    impl Drop for CleanupGate {
        fn drop(&mut self) {
            let _ = self.entered.send(thread::current().id());
            let _ = self.release.recv_timeout(Duration::from_secs(5));
        }
    }

    thread_local! {
        static NATIVE_CLEANUP: std::cell::RefCell<Option<CleanupGate>> = const { std::cell::RefCell::new(None) };
    }

    #[test]
    fn shutdown_acknowledges_native_tls_cleanup_not_just_loop_return() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let (entered, started) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let (installed, installation) = mpsc::channel();
        runtime.submit(
            1,
            String::new(),
            context(),
            Box::new(move || {
                NATIVE_CLEANUP.with(|slot| {
                    *slot.borrow_mut() = Some(CleanupGate {
                        entered,
                        release: resume,
                    })
                });
                let _ = installed.send(());
            }),
        );
        installation.recv_timeout(Duration::from_secs(5)).unwrap();
        runtime.request_shutdown();
        let native_thread = started.recv_timeout(Duration::from_secs(5)).unwrap();
        let acknowledged = runtime.shutdown_timeout(Duration::from_millis(20));
        let status = runtime.shutdown_status();
        let _ = release.send(());
        assert!(runtime.shutdown_timeout(Duration::from_secs(5)));
        assert_ne!(native_thread, thread::current().id());
        assert!(!acknowledged);
        assert_eq!(status, WorkerShutdownStatus::Retiring);
        assert_eq!(runtime.shutdown_status(), WorkerShutdownStatus::Complete);
    }

    #[test]
    fn queued_callback_destruction_stays_with_worker_during_shutdown() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let (entered, started) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        runtime.submit(
            1,
            String::new(),
            context(),
            Box::new(move || {
                let _ = entered.send(());
                let _ = resume.recv_timeout(Duration::from_secs(5));
            }),
        );
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let (dropping, dropped) = mpsc::channel();
        let (finish_drop, drop_gate) = mpsc::channel();
        let guard = CleanupGate {
            entered: dropping,
            release: drop_gate,
        };
        let (woke, wakeups) = mpsc::channel();
        runtime.submit(
            2,
            String::new(),
            context(),
            Box::new(move || {
                let _ = woke.send(());
                drop(guard);
            }),
        );
        let before = Instant::now();
        runtime.request_shutdown();
        let elapsed = before.elapsed();
        let _ = release.send(());
        let cleanup_thread = dropped.recv_timeout(Duration::from_secs(5)).unwrap();
        let acknowledged = runtime.shutdown_timeout(Duration::from_millis(20));
        let _ = finish_drop.send(());
        assert!(runtime.shutdown_timeout(Duration::from_secs(5)));
        assert!(elapsed < Duration::from_millis(500));
        assert_ne!(cleanup_thread, thread::current().id());
        assert!(!acknowledged);
        assert!(wakeups.try_recv().is_err());
    }

    #[test]
    fn completion_can_request_shutdown_without_holding_publication_locks() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let callback_runtime = runtime.clone();
        let (finished, completed) = mpsc::channel();
        runtime.submit(
            1,
            String::new(),
            context(),
            Box::new(move || {
                assert!(callback_runtime.take_result(1, 0).is_some());
                callback_runtime.request_shutdown();
                let _ = finished.send(());
            }),
        );
        completed.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(runtime.shutdown_timeout(Duration::from_secs(5)));
        assert!(runtime.take_result(1, 0).is_none());
    }

    #[test]
    fn closing_a_queued_route_preserves_its_sibling() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let (entered, started) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        runtime.submit(
            1,
            String::new(),
            context(),
            Box::new(move || {
                let _ = entered.send(());
                let _ = resume.recv_timeout(Duration::from_secs(5));
            }),
        );
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let (woke, wakeups) = mpsc::channel();
        for route_id in [2, 3] {
            let woke = woke.clone();
            runtime.submit(
                route_id,
                String::new(),
                context(),
                Box::new(move || {
                    let _ = woke.send(route_id);
                }),
            );
        }
        runtime.forget_route(2);
        let _ = release.send(());
        assert_eq!(wakeups.recv_timeout(Duration::from_secs(5)).unwrap(), 3);
        assert!(runtime.take_result(2, 0).is_none());
        assert!(runtime.take_result(3, 0).is_some());
        assert!(runtime.shutdown_timeout(Duration::from_secs(5)));
        assert!(wakeups.try_recv().is_err());
    }

    #[test]
    fn repeated_open_search_shutdown_cycles_acknowledge_cleanup() {
        for cycle in 0..24 {
            let root = tempfile::tempdir().unwrap();
            let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
            let (sender, receiver) = mpsc::channel();
            runtime.submit(
                cycle + 1,
                String::new(),
                context(),
                Box::new(move || {
                    let _ = sender.send(());
                }),
            );
            receiver.recv_timeout(Duration::from_secs(2)).unwrap();
            assert!(runtime.shutdown_timeout(Duration::from_secs(2)));
            assert_eq!(runtime.shutdown_status(), WorkerShutdownStatus::Complete);
            drop(runtime);
        }
    }

    #[test]
    fn forgetting_a_closed_route_discards_its_published_result() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let (sender, receiver) = mpsc::channel();
        runtime.submit(
            55,
            String::new(),
            context(),
            Box::new(move || {
                let _ = sender.send(());
            }),
        );
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        runtime.forget_route(55);
        assert!(runtime.take_result(55, 0).is_none());
    }

    #[test]
    fn simultaneous_routes_are_coalesced_independently_without_starvation() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        let (sender, receiver) = mpsc::channel();
        for route_id in [11, 22] {
            let sender = sender.clone();
            assert!(matches!(
                runtime.submit(
                    route_id,
                    String::new(),
                    context(),
                    Box::new(move || {
                        let _ = sender.send(route_id);
                    }),
                ),
                SearchSubmission::Queued { .. }
            ));
        }
        let mut woke = [
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
        ];
        woke.sort_unstable();
        assert_eq!(woke, [11, 22]);
        assert!(runtime.take_result(11, 0).is_some());
        assert!(runtime.take_result(22, 0).is_some());
    }

    #[test]
    fn route_capacity_and_query_limits_fail_closed_and_recover_after_close() {
        let root = tempfile::tempdir().unwrap();
        let runtime = QuickActionRuntime::open(root.path().join("actions")).unwrap();
        for route_id in 1..=MAX_RESULT_ROUTES {
            assert!(matches!(
                runtime.submit(route_id, String::new(), context(), Box::new(|| {})),
                SearchSubmission::Queued { .. }
            ));
        }
        assert_eq!(
            runtime.submit(
                MAX_RESULT_ROUTES + 1,
                String::new(),
                context(),
                Box::new(|| {}),
            ),
            SearchSubmission::Disabled {
                error: QuickActionRuntimeErrorCode::RouteCapacity
            }
        );
        runtime.forget_route(1);
        assert!(matches!(
            runtime.submit(
                MAX_RESULT_ROUTES + 1,
                String::new(),
                context(),
                Box::new(|| {}),
            ),
            SearchSubmission::Queued { .. }
        ));
        assert_eq!(
            runtime.submit(2, "bad\u{202e}query".into(), context(), Box::new(|| {})),
            SearchSubmission::Disabled {
                error: QuickActionRuntimeErrorCode::InvalidQuery
            }
        );
    }

    #[test]
    fn trusted_workspace_tasks_are_cached_off_thread_and_revocation_fails_closed() {
        let root = tempfile::tempdir().unwrap();
        let actions_root = root.path().join("actions");
        let runtime = QuickActionRuntime::open(&actions_root).unwrap();
        let workspace = root.path().join("project");
        std::fs::create_dir(&workspace).unwrap();
        let workspace_store =
            super::super::WorkspaceActionStore::open(&workspace).unwrap();
        let saved = workspace_store
            .put_task_bridge(
                super::super::WorkspaceTaskBridgeInput {
                    action_id: "workspace.build".into(),
                    display_name: "Build workspace".into(),
                    description: "Explicit task bridge".into(),
                    runner: automexia_command_productivity::actions::TaskRunner::Just,
                    task_name: "build".into(),
                    shells: vec![ShellKind::Bash],
                    risk: RiskClass::Mutating,
                },
                0,
                false,
            )
            .unwrap();
        let trust = super::super::WorkspaceTrustStore::open_or_create(
            actions_root.join("workspace-trust"),
        )
        .unwrap();
        trust.trust(&saved, 0).unwrap();

        let (sender, receiver) = mpsc::channel();
        runtime.submit_for_workspace(
            77,
            String::new(),
            context(),
            Some(workspace.clone()),
            Box::new(move || {
                let _ = sender.send(());
            }),
        );
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        let result = runtime.take_result(77, 0).unwrap();
        let action = result
            .hits
            .iter()
            .find(|hit| hit.action.id == "workspace.build")
            .unwrap()
            .action
            .clone();
        assert!(runtime.workspace_action_is_authorized(77, Some(&workspace), &action));

        trust
            .revoke(workspace_store.workspace_identity(), 1)
            .unwrap();
        std::thread::sleep(WORKSPACE_RECONCILE + Duration::from_millis(25));
        assert!(!runtime.workspace_action_is_authorized(77, Some(&workspace), &action));
        let (sender, receiver) = mpsc::channel();
        runtime.submit_for_workspace(
            77,
            String::new(),
            context(),
            Some(workspace),
            Box::new(move || {
                let _ = sender.send(());
            }),
        );
        receiver.recv_timeout(Duration::from_secs(2)).unwrap();
        assert!(runtime
            .take_result(77, 0)
            .unwrap()
            .hits
            .iter()
            .all(|hit| hit.action.id != "workspace.build"));
    }
}
