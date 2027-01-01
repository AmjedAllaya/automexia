//! The inventory worker also owns local library edits. No persistence on input.

use super::*;
use crate::automexia::connections::library::{preview_library_edit, LibraryEdit};
use crate::automexia::connections::saved_servers::mark_used;

const LIBRARY_EDIT_DIAGNOSTIC: &str = "connection-library-edit-rejected";

impl ConnectionHubRuntime {
    pub fn apply_library_edit(
        &self,
        expected_revision: u64,
        edit: LibraryEdit,
        wake: CompletionWake,
    ) -> Result<u64, HubRuntimeErrorCode> {
        // Validate bounded caller input before retaining it in the queue.
        let valid = match &edit {
            LibraryEdit::PutCredentialSource { source, .. } => {
                automexia_connectivity::connections::validate_credential_source(source)
                    .is_ok()
            }
            LibraryEdit::PutProfile { profile, .. } => {
                automexia_connectivity::connections::validate_profile(profile).is_ok()
            }
            LibraryEdit::RemoveCredentialSource { source_id, .. } => {
                source_id.len() <= 128
            }
            LibraryEdit::RemoveProfile { profile_id, .. } => profile_id.len() <= 128,
            LibraryEdit::SetPreferences { preferences } => {
                crate::automexia::connections::library::validate_preferences(preferences)
                    .is_ok()
            }
            _ => false,
        };
        if !valid {
            return Err(HubRuntimeErrorCode::InvalidSelection);
        }
        self.submit_request(Some(wake), |data| {
            if !data.initialized
                || !matches!(
                    data.store_state,
                    HubStoreState::Ready | HubStoreState::Recovered
                )
            {
                return Err(HubRuntimeErrorCode::StoreUnavailable);
            }
            if data.library.revision != expected_revision {
                return Err(HubRuntimeErrorCode::StaleReview);
            }
            Ok(Work::ApplyLibrary {
                expected_revision,
                edit: Box::new(edit),
            })
        })
    }

    /// Read the saved connections again. `amx connect` and another Automexia
    /// window write the same private files, so the copy in memory may be old.
    /// The disk is read by the worker; `wake` runs only when something changed.
    /// This owns no request: it never cancels a scan or a review, and while one
    /// reload is waiting another adds nothing.
    pub fn reload_saved(&self, wake: CompletionWake) {
        let Some(sender) = lock(&self.inner.sender).as_ref().cloned() else {
            return;
        };
        let request = {
            let mut data = lock(&self.inner.data);
            if data.shutdown || !data.initialized || data.reload_queued {
                return;
            }
            data.reload_queued = true;
            data.requested
        };
        let queued = sender.try_send(WorkRequest {
            request,
            work: Work::ReloadSaved,
            wake: Some(wake),
        });
        if queued.is_err() {
            lock(&self.inner.data).reload_queued = false;
        }
    }

    /// Remember when a connection was last used, so the lists start with the
    /// ones in use. The worker writes it. Like a reload it owns no request and
    /// cancels nothing; when the queue is full or the file cannot be written the
    /// order of a list is all that is lost.
    pub fn record_use(
        &self,
        entry: &ConnectionCatalogEntry,
        now_ms: u64,
        wake: CompletionWake,
    ) {
        let Some(sender) = lock(&self.inner.sender).as_ref().cloned() else {
            return;
        };
        let request = {
            let data = lock(&self.inner.data);
            if data.shutdown || !data.initialized {
                return;
            }
            data.requested
        };
        let _ = sender.try_send(WorkRequest {
            request,
            work: Work::RecordUse(ConnectionUse {
                connection_id: entry.summary.id.clone(),
                tags: entry.tags.clone(),
                favorite: entry.summary.favorite,
                now_ms,
            }),
            wake: Some(wake),
        });
    }
}

/// One use of a connection, with the marks a new record has to keep.
pub(super) struct ConnectionUse {
    connection_id: String,
    tags: Vec<String>,
    favorite: bool,
    now_ms: u64,
}

pub(super) fn complete_use(
    inner: &RuntimeInner,
    used: &ConnectionUse,
    stores: Option<&WorkerStores>,
) -> bool {
    const ATTEMPTS: usize = 3;
    let Some(metadata) = stores.map(|stores| &stores.metadata) else {
        return false;
    };
    // Another process may write in between; then its version is marked instead.
    for _ in 0..ATTEMPTS {
        let Ok(mut document) = metadata.load() else {
            return false;
        };
        mark_used(
            &mut document,
            &used.connection_id,
            &used.tags,
            used.favorite,
            used.now_ms,
        );
        if metadata
            .compare_and_swap(document.revision, &document)
            .is_ok()
        {
            return reload(inner, stores);
        }
    }
    false
}

pub(super) fn complete_edit(
    inner: &RuntimeInner,
    request: u64,
    expected_revision: u64,
    edit: LibraryEdit,
    stores: Option<&WorkerStores>,
) -> bool {
    let Some(store) = stores.and_then(|stores| stores.library.as_ref()) else {
        return publish_error(inner, request);
    };
    let Ok(loaded) = store.load() else {
        return publish_error(inner, request);
    };
    if loaded.document.revision != expected_revision {
        return publish_document(inner, request, loaded.document, true);
    }
    let Ok(preview) = preview_library_edit(&loaded.document, edit) else {
        return publish_error(inner, request);
    };
    let (records, metadata, generation) = {
        let data = lock(&inner.data);
        (
            Arc::clone(&data.records),
            data.metadata.clone(),
            data.successful_generation,
        )
    };
    let library = HubLibrarySnapshot::from_document(&preview.document, false, false);
    let valid_catalog =
        compose_hub_catalog(&records, &metadata, &library, generation).is_ok();
    if !valid_catalog || !is_current_request(inner, request) {
        return publish_error(inner, request);
    }
    match store.commit_edit(&preview) {
        Ok(document) => publish_document(inner, request, document, false),
        Err(_) => match store.load() {
            Ok(loaded) if loaded.document.revision != expected_revision => {
                publish_document(inner, request, loaded.document, true)
            }
            _ => publish_error(inner, request),
        },
    }
}

/// Publish the files when they changed on disk. Anything that cannot be read as
/// a current document leaves the last good copy in place: recovery and migration
/// belong to startup, where the person is told about them.
pub(super) fn complete_reload(
    inner: &RuntimeInner,
    stores: Option<&WorkerStores>,
) -> bool {
    let changed = reload(inner, stores);
    lock(&inner.data).reload_queued = false;
    inner.settled.notify_all();
    changed
}

fn reload(inner: &RuntimeInner, stores: Option<&WorkerStores>) -> bool {
    let Some(stores) = stores else {
        return false;
    };
    let library = stores
        .library
        .as_ref()
        .and_then(|store| store.load().ok())
        .filter(|loaded| {
            !loaded.rejected_primary
                && matches!(
                    loaded.origin,
                    LibraryLoadOrigin::Primary | LibraryLoadOrigin::Empty
                )
        })
        .map(|loaded| loaded.document);
    let metadata = stores
        .metadata
        .load_with_recovery()
        .ok()
        .filter(|loaded| {
            !loaded.rejected_primary
                && matches!(
                    loaded.origin,
                    MetadataLoadOrigin::Primary | MetadataLoadOrigin::Empty
                )
        })
        .map(|loaded| loaded.document);
    let (records, current_library, current_metadata, generation) = {
        let data = lock(&inner.data);
        (
            Arc::clone(&data.records),
            data.library.clone(),
            data.metadata.clone(),
            data.successful_generation,
        )
    };
    let library = library
        .filter(|document| document.revision != current_library.revision)
        .map(|document| HubLibrarySnapshot::from_document(&document, false, false));
    let metadata =
        metadata.filter(|document| document.revision != current_metadata.revision);
    if library.is_none() && metadata.is_none() {
        return false;
    }
    let library = library.unwrap_or(current_library);
    let metadata = metadata.unwrap_or(current_metadata);
    let Ok(catalog) = compose_hub_catalog(&records, &metadata, &library, generation)
    else {
        return false;
    };
    // Only this worker writes these fields, so nothing changed since the copy.
    let mut data = lock(&inner.data);
    if data.shutdown {
        return false;
    }
    data.library = library;
    data.metadata = metadata;
    data.catalog = Arc::new(catalog);
    if !data.catalog.is_empty() {
        mark_ready(&mut data);
    }
    true
}

fn mark_ready(data: &mut RuntimeData) {
    if matches!(
        data.state,
        HubRuntimeState::InitialSetup | HubRuntimeState::Ready { .. }
    ) {
        data.successful_generation = data.successful_generation.max(1);
        data.state = HubRuntimeState::Ready {
            generation: data.successful_generation,
        };
    }
}

fn publish_document(
    inner: &RuntimeInner,
    request: u64,
    document: ConnectionLibraryDocument,
    conflict: bool,
) -> bool {
    let (records, metadata, generation) = {
        let data = lock(&inner.data);
        (
            Arc::clone(&data.records),
            data.metadata.clone(),
            data.successful_generation,
        )
    };
    let library = HubLibrarySnapshot::from_document(&document, false, false);
    let Ok(catalog) = compose_hub_catalog(&records, &metadata, &library, generation)
    else {
        return publish_error(inner, request);
    };
    let mut data = lock(&inner.data);
    // A newer request must not hide an already completed disk transaction.
    data.library = library;
    data.catalog = Arc::new(catalog);
    data.library_change = if conflict {
        HubMetadataChangeState::Conflict {
            request,
            current_revision: document.revision,
        }
    } else {
        HubMetadataChangeState::Applied {
            request,
            revision: document.revision,
        }
    };
    mark_ready(&mut data);
    data.completed = data.completed.max(request);
    inner.settled.notify_all();
    true
}

fn publish_error(inner: &RuntimeInner, request: u64) -> bool {
    let mut data = lock(&inner.data);
    data.library_change = HubMetadataChangeState::Error {
        request,
        diagnostic_code: LIBRARY_EDIT_DIAGNOSTIC,
    };
    data.completed = data.completed.max(request);
    inner.settled.notify_all();
    true
}

pub(super) fn publish_cancelled(inner: &RuntimeInner, request: u64) {
    let mut data = lock(&inner.data);
    if matches!(data.library_change, HubMetadataChangeState::Applying { request: active } if active == request)
    {
        data.library_change = HubMetadataChangeState::Error {
            request,
            diagnostic_code: "connection-library-edit-cancelled",
        };
    }
    data.completed = data.completed.max(request);
    inner.settled.notify_all();
}
