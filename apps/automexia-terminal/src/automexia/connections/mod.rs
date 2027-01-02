//! Application-owned composition for the non-executing Connection Hub.

mod connect_cli;
mod controller;
mod credential_editor;
mod direct_openssh;
mod forward_spec;
mod library;
mod persistence_support;
mod profile_editor;
mod provider_transients;
mod providers;
mod receipts;
mod runtime;
mod saved_servers;
mod scan_notes;
mod server_access;
mod ssh_line;
mod typed_server;
mod wheel;
mod workspaces;
mod workspaces_cli;
pub use connect_cli::execute_connect_command;
pub use controller::{
    ConnectionHubController, DisabledHubAction, HubControllerEffect,
    HubControllerPresentation, MarkedServer, Marks, MAX_SIDE_BY_SIDE,
};
pub use credential_editor::{
    CredentialAction, CredentialEditor, CredentialEffect, CredentialFocus,
};
#[doc(hidden)]
pub use direct_openssh::{CurrentDirectOpenSshReview, CurrentDirectOpenSshReviewError};
use profile_editor::ProfileDraftSeed;
pub use profile_editor::{
    ProfileAction, ProfileDraft, ProfileEditor, ProfileEffect, ProfileFocus,
};

pub use library::{
    preview_library_edit, ConnectionLibraryDocument, ConnectionLibraryStore,
    HubPreferences, LibraryEdit, LibraryEditPreview, LibraryError, LibraryErrorCode,
    LibraryExportPreview, LibraryImportPreview, LibraryLoadOrigin, LibraryLoadResult,
    LibraryTransferDocument, ProfilePut, CONNECTION_LIBRARY_FILE,
    CONNECTION_LIBRARY_LOCK_FILE, CONNECTION_LIBRARY_PREVIOUS_FILE,
    CONNECTION_LIBRARY_SCHEMA, MAX_CONNECTION_LIBRARY_BYTES,
};

pub use provider_transients::{
    ProviderTransientBinding, ProviderTransientError, ProviderTransientErrorCode,
    ProviderTransientHandle, ProviderTransientManager, MAX_PROVIDER_TRANSIENTS,
    MAX_PROVIDER_TRANSIENT_AGE,
};
pub use providers::{
    ProviderProductError, ProviderProductErrorCode, ProviderProductPublication,
    ProviderProductSnapshot, MAX_PRODUCT_PROVIDERS, MAX_PROVIDER_SCOPE_SUMMARY_BYTES,
    PROVIDER_ACTIVATION_BLOCKER,
};
pub use receipts::{
    ManagedReceiptDocument, ManagedReceiptError, ManagedReceiptErrorCode,
    ManagedReceiptLoadOrigin, ManagedReceiptLoadResult, ManagedReceiptPersistenceState,
    ManagedReceiptRecord, ManagedReceiptSink, ManagedReceiptStore, MANAGED_RECEIPT_FILE,
    MANAGED_RECEIPT_LOCK_FILE, MANAGED_RECEIPT_PREVIOUS_FILE, MANAGED_RECEIPT_SCHEMA,
    MAX_MANAGED_RECEIPTS, MAX_MANAGED_RECEIPT_BYTES,
};
pub use runtime::{
    openssh_file_chooser_folder, platform_setup_guidance, ConnectionHubRuntime,
    GrantReviewState, HubLibrarySnapshot, HubMetadataChangeState, HubMetadataValues,
    HubRuntimeErrorCode, HubRuntimeSnapshot, HubRuntimeState, HubStoreState,
    MetadataChangeReview, PlatformFamily, ReviewedGrantFile, SetupGuidance,
};
#[doc(hidden)]
pub use saved_servers::{
    add_settings_hosts, find, saved_servers, NameMatch, SavedServer,
};
pub use scan_notes::{ScanNote, ScanNotes, MAX_SCAN_NOTE_KINDS};
pub use typed_server::{TypedServer, TYPED_SERVER_ID};
pub use workspaces::{
    m6_activation_readiness, review_library_broadcast, review_library_recipe,
    review_library_workspace_restore, M6ActivationBlocker, M6ActivationReadiness,
    RecipeReviewRequest, WorkspaceProductError, WorkspaceProductErrorCode,
};
pub use workspaces_cli::{execute_workspaces_command, execute_workspaces_command_at};
