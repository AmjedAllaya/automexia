//! Route-local, renderer-neutral controller for the read-only Connection Hub.

use std::{path::PathBuf, sync::Arc};

use automexia_connectivity::connections::{
    DirectOpenSshLaunchBinding, DirectOpenSshPreparation, WorkspaceRestorePlan,
};
use automexia_devops_ssh::GrantKind;
use automexia_extension_runtime::CompletionWake;
use unicode_segmentation::UnicodeSegmentation;

use super::direct_openssh::{
    parse_literal_direct_openssh_port, prepare_literal_direct_openssh_typed,
    split_literal_destination, validate_literal_direct_openssh_destination,
    validate_literal_direct_openssh_destination_draft,
    validate_literal_direct_openssh_user, CurrentDirectOpenSshReview,
    CurrentDirectOpenSshReviewError,
};
use automexia_ui_model::connection_hub::{
    apply_hub_key, hub_catalog_controls_visible, project_connection_catalog,
    project_connection_hub, project_direct_openssh_preparation,
    project_direct_openssh_review, project_provider_catalog, project_provider_review,
    project_workspace_catalog, project_workspace_restore,
    validate_connection_catalog_query, ConnectionCatalogEntry,
    ConnectionCatalogProjection, ConnectionCatalogQuery, ConnectionHubView,
    ConnectionReviewView, ConnectionSummary, HubCatalogGrouping, HubCatalogSource,
    HubContentState, HubFocus, HubKey, HubProjectionRequest, HubRoute,
    HubVisualPreferences, InteractionEffect, InteractionState, ProviderCatalogItem,
    ProviderCatalogView, ProviderReviewView, Viewport, WorkspaceCatalogView,
    WorkspaceRestoreView, MAX_CATALOG_QUERY_BYTES, MAX_VISIBLE_ROWS,
};

mod marks;
mod picker;
pub use marks::{MarkedServer, Marks, MAX_SIDE_BY_SIDE};

use super::scan_notes::ScanNotes;
use super::wheel::WheelAccumulator;
use super::{
    platform_setup_guidance, review_library_workspace_restore, ConnectionHubRuntime,
    GrantReviewState, HubLibrarySnapshot, HubMetadataChangeState, HubPreferences,
    HubRuntimeErrorCode, HubRuntimeSnapshot, HubRuntimeState, HubStoreState, LibraryEdit,
    MetadataChangeReview, PlatformFamily, ProviderProductPublication, SetupGuidance,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisabledHubAction {
    pub label: &'static str,
    pub reason: &'static str,
    pub disabled: bool,
}

const DISABLED_ACTIONS: [DisabledHubAction; 4] = [
    DisabledHubAction {
        label: "Connect",
        reason: "Connection execution is unavailable in this read-only phase",
        disabled: true,
    },
    DisabledHubAction {
        label: "Login",
        reason: "Authentication is unavailable in this read-only phase",
        disabled: true,
    },
    DisabledHubAction {
        label: "Refresh cloud providers",
        reason: "Provider and network access are unavailable in this read-only phase",
        disabled: true,
    },
    DisabledHubAction {
        label: "Run recipe",
        reason: "Processes and automation are unavailable in this read-only phase",
        disabled: true,
    },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DirectOpenSshPreparationOrigin {
    Inventory,
    Literal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HubControllerEffect {
    None,
    Interaction(InteractionEffect),
    MetadataReviewReady,
    LiteralReviewReady,
    MetadataSubmitted { request: u64 },
    Closed { restore_focus_to: String },
    Error(HubRuntimeErrorCode),
}

#[derive(Clone, Debug, PartialEq)]
pub struct HubControllerPresentation {
    pub ssh_picker: bool,
    pub profile_editor: Option<super::ProfileEditor>,
    pub credential_editor: Option<super::CredentialEditor>,
    pub view: ConnectionHubView,
    pub query: String,
    pub catalog_query: ConnectionCatalogQuery,
    pub row_group_labels: Vec<Option<String>>,
    pub ime_preedit: Option<String>,
    pub literal_destination: Option<String>,
    pub literal_user: Option<String>,
    pub literal_port: Option<String>,
    pub literal_destination_diagnostic: Option<&'static str>,
    pub literal_destination_valid: bool,
    pub grant_review_offset: usize,
    pub metadata_review: Option<MetadataChangeReview>,
    pub tag_editor: Option<String>,
    pub selected_entry: Option<ConnectionCatalogEntry>,
    pub direct_openssh_review: Option<ConnectionReviewView>,
    pub direct_openssh_diagnostic: Option<&'static str>,
    pub grant_review: GrantReviewState,
    pub metadata_change: HubMetadataChangeState,
    pub library: HubLibrarySnapshot,
    pub store_state: HubStoreState,
    pub setup_guidance: SetupGuidance,
    pub disabled_actions: Vec<DisabledHubAction>,
    pub workspace_catalog: Option<WorkspaceCatalogView>,
    pub workspace_restore: Option<WorkspaceRestoreView>,
    pub provider_catalog: Option<ProviderCatalogView>,
    pub provider_review: Option<ProviderReviewView>,
    /// How many files "scan again" would read right now; zero when the action
    /// is not offered, which includes while an editor or review is open.
    pub rescan_file_count: usize,
    /// How many items the last scan skipped; zero when scan notes are not
    /// offered right now, which includes while an editor or review is open.
    pub scan_note_count: usize,
    /// The notes themselves while the scan notes panel is open.
    pub scan_notes: Option<Arc<ScanNotes>>,
    /// The note the panel is on, so a long list can be walked on a small card.
    pub scan_notes_cursor: usize,
    /// The server the picker's search field stands for, which has a row.
    pub typed_server: Option<super::TypedServer>,
    /// Why a pasted `ssh` command cannot be used.
    pub typed_problem: Option<&'static str>,
    /// Enter opens the details of the highlighted connection first, because it
    /// is marked as production.
    pub enter_shows_details: bool,
    /// The servers marked in the picker, which Enter opens side by side.
    pub marks: Marks,
}

pub struct ConnectionHubController {
    hub_query_before_picker: Option<ConnectionCatalogQuery>,
    profile_editor: Option<super::ProfileEditor>,
    credential_editor: Option<super::CredentialEditor>,
    runtime: ConnectionHubRuntime,
    runtime_snapshot: HubRuntimeSnapshot,
    query: ConnectionCatalogQuery,
    ime_preedit: Option<String>,
    literal_destination: Option<String>,
    literal_user: String,
    literal_port: String,
    literal_destination_diagnostic: Option<&'static str>,
    grant_review_offset: usize,
    grant_review_request: Option<u64>,
    metadata_review: Option<MetadataChangeReview>,
    tag_editor: Option<String>,
    tag_editor_connection: Option<(String, u64)>,
    projection: ConnectionCatalogProjection,
    /// One per row: the projected connections and, in the picker, the typed one.
    projected_summaries: Vec<ConnectionSummary>,
    typed: picker::Typed,
    marks: Marks,
    interaction: InteractionState,
    selected_id: Option<String>,
    direct_openssh_preparation: Option<DirectOpenSshPreparation>,
    direct_openssh_preparation_origin: Option<DirectOpenSshPreparationOrigin>,
    current_direct_openssh_review: Option<CurrentDirectOpenSshReview>,
    direct_openssh_diagnostic: Option<&'static str>,
    #[cfg(test)]
    projection_refresh_count: u64,
    library_preferences_applied: bool,
    /// The view last handed to the library worker, so closing the Hub twice
    /// before the first save is visible does not queue the same edit again.
    preferences_submitted: Option<HubPreferences>,
    active: bool,
    workspace_selected_index: usize,
    workspace_restore: Option<WorkspaceRestorePlan>,
    workspace_review_generation: u64,
    provider_selected_index: usize,
    provider_review: Option<ProviderCatalogItem>,
    provider_review_revision: u64,
    wheel: WheelAccumulator,
    scan_notes_open: bool,
    scan_notes_cursor: usize,
}

/// The accessibility tree while the scan notes panel is open: one modal dialog
/// holding every note as a row with its full wording, and the way out.
fn scan_notes_accessibility_tree(
    notes: &ScanNotes,
    cursor: usize,
) -> Vec<automexia_ui_model::connection_hub::AccessibilityNode> {
    use automexia_ui_model::connection_hub::{AccessibilityNode, AccessibilityRole};
    let node = |id: String,
                role: AccessibilityRole,
                name: String,
                description: String,
                modal: bool,
                focusable: bool,
                selected: bool,
                actions: Vec<String>| AccessibilityNode {
        id,
        role,
        name,
        description,
        modal,
        focusable,
        selected,
        disabled: false,
        live: false,
        actions,
    };
    let mut nodes = vec![node(
        "scan-notes".into(),
        AccessibilityRole::Dialog,
        "Scan notes".into(),
        format!(
            "{} item(s) the scan skipped on purpose. Nothing was changed or run.",
            notes.total
        ),
        true,
        false,
        false,
        Vec::new(),
    )];
    for (index, note) in notes.notes.iter().enumerate() {
        nodes.push(node(
            format!("scan-note-{index}"),
            AccessibilityRole::Row,
            format!("{}: {}, {} time(s)", note.file, note.message, note.count),
            String::new(),
            false,
            true,
            index == cursor,
            Vec::new(),
        ));
    }
    if notes.omitted() > 0 {
        nodes.push(node(
            "scan-notes-omitted".into(),
            AccessibilityRole::Status,
            format!(
                "{} more item(s) of other kinds are not listed",
                notes.omitted()
            ),
            String::new(),
            false,
            false,
            false,
            Vec::new(),
        ));
    }
    nodes.push(node(
        "scan-notes-close".into(),
        AccessibilityRole::Button,
        "Close scan notes. Escape".into(),
        String::new(),
        false,
        true,
        false,
        vec!["activate".into()],
    ));
    nodes
}

/// `current` moved by `delta` and clamped into `0..count`, or `None` when the
/// list is empty or the move would leave the selection where it is.
fn stepped_index(current: usize, delta: isize, count: usize) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let target = current.saturating_add_signed(delta).min(last);
    (target != current).then_some(target)
}

impl ConnectionHubController {
    /// The runtime that holds the saved connections. Other surfaces read saved
    /// hosts from it; only this controller changes them.
    pub fn runtime(&self) -> &ConnectionHubRuntime {
        &self.runtime
    }

    pub fn new(runtime: ConnectionHubRuntime) -> Self {
        let runtime_snapshot = runtime.snapshot();
        let query = ConnectionCatalogQuery::default();
        let projection = project_connection_catalog(&runtime_snapshot.catalog, &query)
            .unwrap_or_else(|_| ConnectionCatalogProjection {
                indices: Vec::new(),
                groups: Vec::new(),
                source_revision: 0,
                content_state: HubContentState::Empty,
            });
        let projected_summaries =
            projected_summaries(&runtime_snapshot.catalog, &projection);
        let result_count = projection.indices.len();
        Self {
            hub_query_before_picker: None,
            profile_editor: None,
            credential_editor: None,
            runtime,
            runtime_snapshot,
            query,
            ime_preedit: None,
            literal_destination: None,
            literal_user: String::new(),
            literal_port: String::new(),
            literal_destination_diagnostic: None,
            grant_review_offset: 0,
            grant_review_request: None,
            metadata_review: None,
            tag_editor: None,
            tag_editor_connection: None,
            projection,
            projected_summaries,
            typed: picker::Typed::default(),
            marks: Marks::default(),
            interaction: InteractionState::new(
                result_count,
                MAX_VISIBLE_ROWS,
                "terminal-grid".into(),
            ),
            selected_id: None,
            direct_openssh_preparation: None,
            direct_openssh_preparation_origin: None,
            current_direct_openssh_review: None,
            direct_openssh_diagnostic: None,
            #[cfg(test)]
            projection_refresh_count: 1,
            library_preferences_applied: false,
            preferences_submitted: None,
            active: false,
            workspace_selected_index: 0,
            workspace_restore: None,
            workspace_review_generation: 0,
            provider_selected_index: 0,
            provider_review: None,
            provider_review_revision: 0,
            wheel: WheelAccumulator::default(),
            scan_notes_open: false,
            scan_notes_cursor: 0,
        }
    }

    pub fn open(&mut self, opener_id: impl Into<String>) {
        let opener_id = opener_id.into();
        self.close();
        self.cancel_literal_destination_entry();
        self.clear_direct_openssh_preparation();
        self.workspace_restore = None;
        self.provider_review = None;
        self.scan_notes_open = false;
        self.active = true;
        self.interaction = InteractionState::new(
            self.projected_summaries.len(),
            MAX_VISIBLE_ROWS,
            opener_id,
        );
        self.sync();
        self.selected_id = self.row_id(self.interaction.selected_index);
    }

    /// Reuse the Hub owner without inheriting unrelated filters or writing preferences.
    pub fn open_ssh_picker(&mut self, opener_id: impl Into<String>) {
        self.open(opener_id);
        self.hub_query_before_picker = Some(std::mem::take(&mut self.query));
        self.selected_id = None;
        self.interaction.selected_index = 0;
        self.refresh_projection();
        self.interaction.focus = HubFocus::Search;
    }

    pub const fn is_ssh_picker(&self) -> bool {
        self.hub_query_before_picker.is_some()
    }

    pub const fn is_active(&self) -> bool {
        self.active
    }

    pub fn catalog_controls_visible(&self) -> bool {
        self.interaction.route == HubRoute::Results
            && self.credential_editor.is_none()
            && self.profile_editor.is_none()
            && (self.is_ssh_picker()
                || hub_catalog_controls_visible(self.content_state()))
            && self.owned_grant_review().is_none()
            && self.metadata_review.is_none()
            && self.tag_editor.is_none()
            && self.literal_destination.is_none()
    }

    pub fn close(&mut self) -> String {
        self.profile_editor = None;
        self.credential_editor = None;
        self.clear_direct_openssh_preparation();
        self.cancel_literal_destination_entry();
        self.discard_owned_review();
        self.metadata_review = None;
        self.cancel_tag_editor();
        self.workspace_restore = None;
        self.provider_review = None;
        self.ime_preedit = None;
        let _ = self.clear_marks();
        self.wheel.reset();
        self.scan_notes_open = false;
        self.active = false;
        if let Some(query) = self.hub_query_before_picker.take() {
            self.query = query;
            self.refresh_projection();
        }
        self.remember_view();
        self.interaction.opener_id.clone()
    }

    /// The part of the query that is a standing view rather than a search.
    fn view_preferences(&self) -> HubPreferences {
        HubPreferences {
            grouping: self.query.grouping,
            favorites_only: self.query.favorites_only,
            recent_only: self.query.recent_only,
            tag: self.query.tag.clone(),
            source: self.query.source,
        }
    }

    /// Remember grouping and filters for the next launch. This runs once when
    /// the Hub closes, never while typing or toggling: the save goes to the
    /// library worker, so it never touches the disk on an input path, and it
    /// can never race an open editor because none is open at that point.
    /// Search text is deliberately not remembered, and the SSH picker's own
    /// clean query has already been swapped back out before this runs.
    ///
    /// Until the saved view has been read once, the in-memory view is only the
    /// default, so saving then would erase the person's real settings.
    fn remember_view(&mut self) {
        if !self.library_preferences_applied {
            return;
        }
        let view = self.view_preferences();
        let stored = &self.runtime_snapshot.library.preferences;
        let pending = self.preferences_submitted.as_ref();
        if view == *stored && pending.is_none() || pending == Some(&view) {
            return;
        }
        let revision = self.runtime_snapshot.library.revision;
        // Best effort: a refused save (store unavailable, newer revision) is
        // simply tried again the next time the Hub closes.
        if self
            .runtime
            .apply_library_edit(
                revision,
                LibraryEdit::SetPreferences {
                    preferences: view.clone(),
                },
                Box::new(|| {}),
            )
            .is_ok()
        {
            self.preferences_submitted = Some(view);
        }
    }

    pub fn query(&self) -> &str {
        &self.query.text
    }

    pub fn catalog_query(&self) -> &ConnectionCatalogQuery {
        &self.query
    }

    pub fn focus(&self) -> HubFocus {
        self.interaction.focus.clone()
    }

    pub const fn execution_requested(&self) -> bool {
        self.interaction.execution_requested
    }
    pub const fn route(&self) -> HubRoute {
        self.interaction.route
    }

    pub fn direct_openssh_preparation(&self) -> Option<&DirectOpenSshPreparation> {
        self.direct_openssh_preparation.as_ref()
    }
    #[doc(hidden)]
    pub fn install_direct_openssh_review(
        &mut self,
        review: CurrentDirectOpenSshReview,
    ) -> bool {
        let is_current = self.active
            && self.interaction.route == HubRoute::Review
            && self
                .direct_openssh_preparation
                .as_ref()
                .is_some_and(|prepared| review.matches_preparation(prepared));
        if !is_current {
            return false;
        }
        self.current_direct_openssh_review = Some(review);
        self.direct_openssh_diagnostic = None;
        true
    }

    #[doc(hidden)]
    pub fn direct_openssh_binding(
        &self,
        now_ms: u64,
    ) -> Result<DirectOpenSshLaunchBinding, CurrentDirectOpenSshReviewError> {
        let review = self
            .current_direct_openssh_review
            .as_ref()
            .ok_or(CurrentDirectOpenSshReviewError::Stale)?;
        let preparation = self
            .direct_openssh_preparation
            .as_ref()
            .ok_or(CurrentDirectOpenSshReviewError::Stale)?;
        if !review.matches_preparation(preparation) {
            return Err(CurrentDirectOpenSshReviewError::Stale);
        }
        review.bind(now_ms)
    }

    #[doc(hidden)]
    pub fn invalidate_direct_openssh_review(&mut self) {
        self.current_direct_openssh_review = None;
    }

    pub fn report_direct_openssh_diagnostic(&mut self, diagnostic: &'static str) {
        self.direct_openssh_diagnostic = Some(diagnostic);
    }

    /// The connection list is showing with a row highlighted and nothing else
    /// owns the screen, so Insert and Copy can act on that row.
    pub fn row_actions_available(&self) -> bool {
        self.active
            && self.catalog_controls_visible()
            && !self.scan_notes_open
            && self.interaction.selected_index < self.projected_summaries.len()
    }

    /// The command for the highlighted connection, for Insert and Copy straight
    /// from the list. It is prepared by the same checks as a review, and a
    /// connection that cannot be prepared says so instead.
    pub fn selected_openssh_command(&mut self) -> Option<String> {
        if !self.row_actions_available() {
            return None;
        }
        let prepared = match self.highlighted_typed_server() {
            Some(server) => server.prepare(),
            None => {
                let id = self.selected_entry()?.summary.id.clone();
                self.runtime.prepare_direct_openssh(&id).ok()
            }
        };
        if prepared.is_none() {
            self.direct_openssh_diagnostic = Some("connection-row-unprepared");
        }
        prepared.map(|prepared| prepared.user_owned_command())
    }

    pub fn focus_search(&mut self) {
        self.interaction.focus = HubFocus::Search;
    }

    pub fn open_connections(&mut self) -> bool {
        if !self.can_change_section() {
            return false;
        }
        self.clear_direct_openssh_preparation();
        self.workspace_restore = None;
        self.provider_review = None;
        self.interaction.route = HubRoute::Results;
        self.interaction.focus = HubFocus::Results;
        true
    }

    pub fn open_workspaces(&mut self) -> bool {
        if !self.can_change_section() {
            return false;
        }
        self.clear_direct_openssh_preparation();
        self.workspace_restore = None;
        self.provider_review = None;
        self.workspace_selected_index = self
            .workspace_selected_index
            .min(self.workspace_count().saturating_sub(1));
        self.interaction.route = HubRoute::Workspaces;
        self.interaction.focus = HubFocus::WorkspaceList;
        true
    }

    pub fn select_workspace_index(&mut self, index: usize) -> bool {
        if self.interaction.route != HubRoute::Workspaces
            || index >= self.workspace_count()
        {
            return false;
        }
        self.workspace_selected_index = index;
        self.interaction.focus = HubFocus::WorkspaceList;
        true
    }

    pub fn review_selected_workspace(&mut self) -> bool {
        if self.interaction.route != HubRoute::Workspaces || self.workspace_count() == 0 {
            return false;
        }
        let Some(generation) = self.workspace_review_generation.checked_add(1) else {
            return false;
        };
        let Some(workspace) = self
            .runtime_snapshot
            .library
            .document
            .workspaces
            .workspaces
            .get(self.workspace_selected_index)
        else {
            return false;
        };
        let Ok(review) = review_library_workspace_restore(
            &self.runtime_snapshot.library.document,
            &workspace.id,
            generation,
        ) else {
            return false;
        };
        self.workspace_review_generation = generation;
        self.workspace_restore = Some(review);
        self.interaction.route = HubRoute::WorkspaceReview;
        self.interaction.focus = HubFocus::Review;
        true
    }

    pub fn back_to_workspaces(&mut self) -> bool {
        if self.interaction.route != HubRoute::WorkspaceReview {
            return false;
        }
        self.workspace_restore = None;
        self.interaction.route = HubRoute::Workspaces;
        self.interaction.focus = HubFocus::WorkspaceList;
        true
    }

    fn workspace_count(&self) -> usize {
        self.runtime_snapshot
            .library
            .document
            .workspaces
            .workspaces
            .len()
    }
    pub fn open_providers(&mut self) -> bool {
        if !self.can_change_section() {
            return false;
        }
        self.clear_direct_openssh_preparation();
        self.workspace_restore = None;
        self.provider_review = None;
        self.provider_selected_index = self
            .provider_selected_index
            .min(self.provider_count().saturating_sub(1));
        self.interaction.route = HubRoute::Providers;
        self.interaction.focus = HubFocus::ProviderList;
        true
    }

    pub fn open_credentials(&mut self) -> bool {
        if !self.can_change_section() {
            return false;
        }
        self.ime_preedit = None;
        self.credential_editor =
            Some(super::CredentialEditor::new(&self.runtime_snapshot.library));
        true
    }

    pub fn open_profiles(&mut self) -> bool {
        if !self.can_change_section() {
            return false;
        }
        self.ime_preedit = None;
        self.profile_editor =
            Some(super::ProfileEditor::new(&self.runtime_snapshot.library));
        true
    }

    pub fn profile_editor(&self) -> Option<&super::ProfileEditor> {
        self.profile_editor.as_ref()
    }

    pub fn profile_action(&mut self, action: super::ProfileAction, wake: CompletionWake) {
        self.ime_preedit = None;
        let Some(mut editor) = self.profile_editor.take() else {
            return;
        };
        match editor.apply(action) {
            super::ProfileEffect::Close => return,
            super::ProfileEffect::None => {}
            super::ProfileEffect::Save { revision, edit } => {
                match self.runtime.apply_library_edit(revision, edit, wake) {
                    Ok(request) => {
                        editor.pending = Some(request);
                        editor.notice = Some("Saving connection...");
                    }
                    Err(_) => {
                        editor.notice = Some("Could not save. Cancel and reopen this edit to use the latest settings.");
                    }
                }
            }
        }
        self.profile_editor = Some(editor);
    }

    pub fn credential_editor(&self) -> Option<&super::CredentialEditor> {
        self.credential_editor.as_ref()
    }

    pub fn credential_action(
        &mut self,
        action: super::CredentialAction,
        wake: CompletionWake,
    ) {
        self.ime_preedit = None;
        let Some(mut editor) = self.credential_editor.take() else {
            return;
        };
        match editor.apply(action) {
            super::CredentialEffect::Close => return,
            super::CredentialEffect::None => {}
            super::CredentialEffect::Save { revision, edit } => {
                match self.runtime.apply_library_edit(revision, edit, wake) {
                    Ok(request) => {
                        editor.pending = Some(request);
                        editor.notice = Some("Saving credential source...");
                    }
                    Err(_) => {
                        editor.notice =
                            Some("Could not save. Refresh the source list and try again.")
                    }
                }
            }
        }
        self.credential_editor = Some(editor);
    }

    pub fn provider_action_publication(&self) -> Option<ProviderProductPublication> {
        self.runtime_snapshot.providers.publication().cloned()
    }

    pub fn select_provider_index(&mut self, index: usize) -> bool {
        if self.interaction.route != HubRoute::Providers || index >= self.provider_count()
        {
            return false;
        }
        self.provider_selected_index = index;
        self.interaction.focus = HubFocus::ProviderList;
        true
    }

    pub fn review_selected_provider(&mut self) -> bool {
        if self.interaction.route != HubRoute::Providers {
            return false;
        }
        let Some(provider) = self
            .runtime_snapshot
            .providers
            .catalog
            .get(self.provider_selected_index)
            .cloned()
        else {
            return false;
        };
        self.provider_review = Some(provider);
        self.provider_review_revision = self.runtime_snapshot.providers.revision;
        self.interaction.route = HubRoute::ProviderReview;
        self.interaction.focus = HubFocus::Review;
        true
    }

    pub fn back_to_providers(&mut self) -> bool {
        if self.interaction.route != HubRoute::ProviderReview {
            return false;
        }
        self.provider_review = None;
        self.interaction.route = HubRoute::Providers;
        self.interaction.focus = HubFocus::ProviderList;
        true
    }

    fn provider_count(&self) -> usize {
        self.runtime_snapshot.providers.catalog.len()
    }

    pub fn can_begin_literal_destination_entry(&self) -> bool {
        self.active
            && self.profile_editor.is_none()
            && self.credential_editor.is_none()
            && self.interaction.route == HubRoute::Results
            && self.literal_destination.is_none()
            && self.owned_grant_review().is_none()
            && self.metadata_review.is_none()
            && self.tag_editor.is_none()
    }

    fn can_change_section(&self) -> bool {
        self.active
            && !self.is_ssh_picker()
            && self.profile_editor.is_none()
            && self.credential_editor.is_none()
            && self.literal_destination.is_none()
            && self.metadata_review.is_none()
            && self.tag_editor.is_none()
            && self.owned_grant_review().is_none()
    }

    pub fn begin_literal_destination_entry(&mut self) -> bool {
        if !self.can_begin_literal_destination_entry() {
            return false;
        }
        self.clear_direct_openssh_preparation();
        self.literal_destination = Some(String::new());
        self.literal_user.clear();
        self.literal_port.clear();
        self.literal_destination_diagnostic = None;
        self.ime_preedit = None;
        self.interaction.focus = HubFocus::LiteralDestination;
        true
    }

    pub fn literal_destination_entry_is_active(&self) -> bool {
        self.literal_destination.is_some()
    }

    pub fn literal_destination(&self) -> Option<&str> {
        self.literal_destination.as_deref()
    }

    pub fn literal_user(&self) -> Option<&str> {
        self.literal_destination
            .as_ref()
            .map(|_| self.literal_user.as_str())
    }

    pub fn literal_port(&self) -> Option<&str> {
        self.literal_destination
            .as_ref()
            .map(|_| self.literal_port.as_str())
    }

    pub const fn literal_destination_diagnostic(&self) -> Option<&'static str> {
        self.literal_destination_diagnostic
    }

    pub fn literal_destination_is_valid(&self) -> bool {
        self.literal_destination_diagnostic.is_none()
            && self
                .literal_destination
                .as_deref()
                .is_some_and(|destination| {
                    validate_literal_direct_openssh_destination(destination).is_ok()
                        && validate_literal_direct_openssh_user(&self.literal_user)
                            .is_ok()
                        && parse_literal_direct_openssh_port(&self.literal_port).is_ok()
                })
    }

    pub fn focus_literal_destination(&mut self) {
        if self.literal_destination.is_some() {
            self.interaction.focus = HubFocus::LiteralDestination;
        }
    }

    pub fn focus_literal_user(&mut self) {
        if self.literal_destination.is_some() {
            self.interaction.focus = HubFocus::LiteralUser;
        }
    }

    pub fn focus_literal_port(&mut self) {
        if self.literal_destination.is_some() {
            self.interaction.focus = HubFocus::LiteralPort;
        }
    }

    pub fn append_literal_field(&mut self, value: &str) -> bool {
        let result = match self.interaction.focus {
            HubFocus::LiteralDestination => {
                let Some(current) = self.literal_destination.as_ref() else {
                    return false;
                };
                // A destination pasted into an empty host field, such as
                // `operator@host:2222` or `[2001:db8::1]:2222`, fills the
                // separate host, user and port fields. Typed characters never
                // take this path, so an IPv6 colon stays part of the host.
                if current.is_empty() && value.chars().nth(1).is_some() {
                    if let Some(parts) = split_literal_destination(value) {
                        self.literal_destination = Some(parts.host);
                        if let Some(user) = parts.user {
                            self.literal_user = user;
                        }
                        if let Some(port) = parts.port {
                            self.literal_port = port;
                        }
                        self.literal_destination_diagnostic = None;
                        return true;
                    }
                }
                let mut candidate = current.clone();
                candidate.push_str(value);
                validate_literal_direct_openssh_destination_draft(&candidate)
                    .map(|()| self.literal_destination = Some(candidate))
            }
            HubFocus::LiteralUser => {
                let mut candidate = self.literal_user.clone();
                candidate.push_str(value);
                validate_literal_direct_openssh_user(&candidate)
                    .map(|()| self.literal_user = candidate)
            }
            HubFocus::LiteralPort => {
                let mut candidate = self.literal_port.clone();
                candidate.push_str(value);
                parse_literal_direct_openssh_port(&candidate)
                    .map(|_| self.literal_port = candidate)
            }
            _ => return false,
        };
        match result {
            Ok(()) => {
                self.literal_destination_diagnostic = None;
                true
            }
            Err(error) => {
                self.literal_destination_diagnostic = Some(error.diagnostic());
                false
            }
        }
    }

    pub fn append_literal_destination(&mut self, value: &str) -> bool {
        if self.interaction.focus != HubFocus::LiteralDestination {
            return false;
        }
        self.append_literal_field(value)
    }

    pub fn backspace_literal_field(&mut self) {
        match self.interaction.focus {
            HubFocus::LiteralDestination => {
                if let Some(destination) = self.literal_destination.as_mut() {
                    destination.pop();
                }
            }
            HubFocus::LiteralUser => {
                self.literal_user.pop();
            }
            HubFocus::LiteralPort => {
                self.literal_port.pop();
            }
            _ => return,
        }
        self.literal_destination_diagnostic = None;
        self.ime_preedit = None;
    }

    pub fn backspace_literal_destination(&mut self) {
        if self.interaction.focus == HubFocus::LiteralDestination {
            self.backspace_literal_field();
        }
    }

    pub fn cycle_literal_destination_focus(&mut self, reverse: bool) {
        if self.literal_destination.is_none() {
            return;
        }
        self.interaction.focus = match (reverse, &self.interaction.focus) {
            (false, HubFocus::LiteralDestination) | (true, HubFocus::LiteralPort) => {
                HubFocus::LiteralUser
            }
            (false, HubFocus::LiteralUser) | (true, HubFocus::PrimaryAction) => {
                HubFocus::LiteralPort
            }
            (false, HubFocus::LiteralPort) | (true, HubFocus::Back) => {
                HubFocus::PrimaryAction
            }
            (false, HubFocus::PrimaryAction) | (true, HubFocus::LiteralDestination) => {
                HubFocus::Back
            }
            _ => HubFocus::LiteralDestination,
        };
    }

    pub fn confirm_literal_destination(&mut self) -> HubControllerEffect {
        let Some(destination) = self.literal_destination.as_deref() else {
            return HubControllerEffect::None;
        };
        match prepare_literal_direct_openssh_typed(
            destination,
            &self.literal_user,
            &self.literal_port,
        ) {
            Ok(prepared) => {
                self.literal_destination = None;
                self.literal_user.clear();
                self.literal_port.clear();
                self.literal_destination_diagnostic = None;
                self.ime_preedit = None;
                self.direct_openssh_preparation = Some(prepared);
                self.direct_openssh_preparation_origin =
                    Some(DirectOpenSshPreparationOrigin::Literal);
                self.direct_openssh_diagnostic = None;
                self.interaction.route = HubRoute::Review;
                self.interaction.focus = HubFocus::Review;
                HubControllerEffect::LiteralReviewReady
            }
            Err(error) => {
                self.literal_destination_diagnostic = Some(error.diagnostic());
                self.interaction.focus = HubFocus::LiteralDestination;
                HubControllerEffect::None
            }
        }
    }

    pub fn activate_literal_destination_focus(&mut self) -> HubControllerEffect {
        match self.interaction.focus {
            HubFocus::LiteralDestination
            | HubFocus::LiteralUser
            | HubFocus::LiteralPort
            | HubFocus::PrimaryAction => self.confirm_literal_destination(),
            HubFocus::Back => {
                self.cancel_literal_destination_entry();
                HubControllerEffect::None
            }
            _ => HubControllerEffect::None,
        }
    }

    pub fn cancel_literal_destination_entry(&mut self) {
        self.literal_destination = None;
        self.literal_user.clear();
        self.literal_port.clear();
        self.literal_destination_diagnostic = None;
        self.ime_preedit = None;
        if self.interaction.route == HubRoute::Results {
            self.interaction.focus = HubFocus::Results;
        }
    }

    pub fn select_projected_index(&mut self, index: usize) {
        if self.catalog_controls_visible() && index < self.projected_summaries.len() {
            self.clear_direct_openssh_preparation();
            self.interaction.selected_index = index;
            self.interaction.focus = self.list_focus();
            self.selected_id = self.row_id(index);
        }
    }

    pub fn set_search_text(&mut self, value: &str) -> bool {
        let mut query = self.query.clone();
        query.text = value.to_owned();
        let Ok((projection, typed)) = self.project_catalog(&query) else {
            return false;
        };
        self.query = query;
        if self.is_ssh_picker() {
            // Enter uses the highlighted row, so new text starts at the best
            // match again. A message about the last row no longer applies.
            self.selected_id = None;
            self.interaction.selected_index = 0;
            self.direct_openssh_diagnostic = None;
        }
        self.install_projection(projection, typed);
        true
    }

    pub fn set_ime_preedit(&mut self, value: Option<&str>) -> bool {
        let Some(value) = value.filter(|value| !value.is_empty()) else {
            self.ime_preedit = None;
            return true;
        };
        if let Some(editor) = &self.profile_editor {
            if !editor.text_focused()
                || value.len() > 1024
                || value.chars().any(automexia_text::is_forbidden)
            {
                return false;
            }
            self.ime_preedit = Some(value.to_owned());
            return true;
        }
        if let Some(editor) = &self.credential_editor {
            if editor.pending.is_some()
                || !editor.text_focused()
                || value.len() > 1024
                || value.chars().any(automexia_text::is_forbidden)
            {
                return false;
            }
            self.ime_preedit = Some(value.to_owned());
            return true;
        }
        if let Some(destination) = self.literal_destination.as_ref() {
            let result = match self.interaction.focus {
                HubFocus::LiteralDestination => {
                    let mut candidate = destination.clone();
                    candidate.push_str(value);
                    validate_literal_direct_openssh_destination_draft(&candidate)
                }
                HubFocus::LiteralUser => {
                    let mut candidate = self.literal_user.clone();
                    candidate.push_str(value);
                    validate_literal_direct_openssh_user(&candidate)
                }
                HubFocus::LiteralPort => {
                    let mut candidate = self.literal_port.clone();
                    candidate.push_str(value);
                    parse_literal_direct_openssh_port(&candidate).map(|_| ())
                }
                _ => {
                    self.ime_preedit = None;
                    return false;
                }
            };
            return match result {
                Ok(()) => {
                    self.literal_destination_diagnostic = None;
                    self.ime_preedit = Some(value.to_owned());
                    true
                }
                Err(error) => {
                    self.ime_preedit = None;
                    self.literal_destination_diagnostic = Some(error.diagnostic());
                    false
                }
            };
        }
        if let Some(editor) = self.tag_editor.as_ref() {
            if editor.len().saturating_add(value.len()) > MAX_CATALOG_QUERY_BYTES
                || value.chars().any(automexia_text::is_forbidden)
            {
                return false;
            }
            self.ime_preedit = Some(value.to_owned());
            return true;
        }
        if !self.catalog_controls_visible() || self.interaction.focus != HubFocus::Search
        {
            self.ime_preedit = None;
            return false;
        }
        let mut candidate = self.query.clone();
        candidate.text.push_str(value);
        if validate_connection_catalog_query(&candidate).is_err() {
            return false;
        }
        self.ime_preedit = Some(value.to_owned());
        true
    }

    pub fn commit_ime(&mut self, value: &str) -> bool {
        if !self.active
            || self.metadata_review.is_some()
            || self.owned_grant_review().is_some()
        {
            return false;
        }
        let value = super::typed_server::one_line(value);
        let value = value.as_ref();
        if let Some(editor) = &mut self.profile_editor {
            if !editor.text_focused()
                || value.len() > 1024
                || value.chars().any(automexia_text::is_forbidden)
            {
                return false;
            }
            editor.apply(super::ProfileAction::Append(value.to_owned()));
            self.ime_preedit = None;
            return true;
        }
        if let Some(editor) = &mut self.credential_editor {
            if editor.pending.is_some()
                || !editor.text_focused()
                || value.len() > 1024
                || value.chars().any(automexia_text::is_forbidden)
            {
                return false;
            }
            editor.apply(super::CredentialAction::Append(value.to_owned()));
            self.ime_preedit = None;
            return true;
        }
        let accepted = if self.literal_destination.is_some() {
            self.append_literal_field(value)
        } else if self.tag_editor.is_some() {
            self.append_tag_editor(value)
        } else if self.catalog_controls_visible()
            && self.interaction.focus == HubFocus::Search
        {
            let accepted = self.append_search_text(value);
            if !accepted && self.is_ssh_picker() {
                self.direct_openssh_diagnostic = Some("connection-search-refused");
            }
            accepted
        } else {
            false
        };
        if accepted {
            self.ime_preedit = None;
        }
        accepted
    }

    pub fn text_input_active(&self) -> bool {
        self.active
            && self.metadata_review.is_none()
            && self.owned_grant_review().is_none()
            && (self
                .profile_editor
                .as_ref()
                .is_some_and(super::ProfileEditor::text_focused)
                || self.credential_editor.as_ref().is_some_and(|editor| {
                    editor.pending.is_none() && editor.text_focused()
                })
                || self.tag_editor.is_some()
                || (self.literal_destination.is_some()
                    && matches!(
                        self.interaction.focus,
                        HubFocus::LiteralDestination
                            | HubFocus::LiteralUser
                            | HubFocus::LiteralPort
                    ))
                || (self.catalog_controls_visible()
                    && self.interaction.focus == HubFocus::Search))
    }

    pub fn backspace_navigates(&self) -> bool {
        self.active
            && !self.text_composing()
            && (!self.text_input_active()
                || (self.catalog_controls_visible()
                    && self.interaction.focus == HubFocus::Search
                    && self.query.text.is_empty()))
    }

    pub fn text_composing(&self) -> bool {
        self.ime_preedit
            .as_ref()
            .is_some_and(|value| !value.is_empty())
    }

    pub fn append_search_text(&mut self, value: &str) -> bool {
        let mut next = self.query.text.clone();
        next.push_str(value);
        self.set_search_text(&next)
    }

    pub fn backspace_search(&mut self) {
        let mut next = self.query.text.clone();
        pop_grapheme(&mut next);
        let _ = self.set_search_text(&next);
    }

    pub fn toggle_favorites_filter(&mut self) {
        self.query.favorites_only = !self.query.favorites_only;
        self.refresh_projection();
    }

    pub fn toggle_recent_filter(&mut self) {
        self.query.recent_only = !self.query.recent_only;
        self.refresh_projection();
    }

    pub fn cycle_source_filter(&mut self) {
        self.query.source = match self.query.source {
            None => Some(HubCatalogSource::OpenSshUser),
            Some(HubCatalogSource::OpenSshUser) => Some(HubCatalogSource::OpenSshSystem),
            Some(HubCatalogSource::OpenSshSystem) => Some(HubCatalogSource::SavedProfile),
            Some(HubCatalogSource::SavedProfile) => {
                Some(HubCatalogSource::ImportedProfile)
            }
            Some(HubCatalogSource::ImportedProfile) => None,
        };
        self.refresh_projection();
    }

    pub fn cycle_grouping(&mut self) {
        if self.is_ssh_picker() {
            return;
        }
        self.query.grouping = match self.query.grouping {
            HubCatalogGrouping::None => HubCatalogGrouping::Source,
            HubCatalogGrouping::Source => HubCatalogGrouping::Environment,
            HubCatalogGrouping::Environment => HubCatalogGrouping::Favorite,
            HubCatalogGrouping::Favorite => HubCatalogGrouping::None,
        };
        self.refresh_projection();
    }

    pub fn clear_filters(&mut self) {
        self.query.text.clear();
        self.ime_preedit = None;
        self.query.favorites_only = false;
        self.query.recent_only = false;
        self.query.tag = None;
        self.query.source = None;
        self.refresh_projection();
    }

    pub fn grant_review_is_pending(&self) -> bool {
        matches!(
            self.owned_grant_review(),
            Some(GrantReviewState::Ready { .. })
        )
    }

    pub fn pending_grant_review_request(&self) -> Option<u64> {
        match self.owned_grant_review() {
            Some(GrantReviewState::Ready { request, .. }) => Some(*request),
            _ => None,
        }
    }

    pub fn jump_grant_review(&mut self, end: bool) {
        let len = match self.owned_grant_review() {
            Some(GrantReviewState::Ready { files, .. }) => files.len(),
            _ => 0,
        };
        self.grant_review_offset = if end { len.saturating_sub(1) } else { 0 };
    }

    pub fn scroll_grant_review(&mut self, delta: isize) {
        let Some(GrantReviewState::Ready { files, .. }) = self.owned_grant_review()
        else {
            self.grant_review_offset = 0;
            return;
        };
        let last = files.len().saturating_sub(1);
        self.grant_review_offset = self
            .grant_review_offset
            .saturating_add_signed(delta)
            .min(last);
    }

    /// Mouse-wheel motion in lines, positive toward the top of the list. The
    /// wheel moves the same selection the arrow keys do and nothing else.
    pub fn scroll_lines(&mut self, lines_toward_top: f32) -> bool {
        let rows = self.wheel.push_lines(lines_toward_top);
        self.scroll_rows(rows)
    }

    /// Precision-trackpad motion in logical pixels, positive toward the top.
    pub fn scroll_pixels(&mut self, pixels_toward_top: f64) -> bool {
        let rows = self.wheel.push_pixels(pixels_toward_top);
        self.scroll_rows(rows)
    }

    /// Forget a partial row at the start or end of a trackpad gesture.
    pub fn reset_scroll_gesture(&mut self) {
        self.wheel.reset();
    }

    /// Move the list the wheel is over by whole rows (`+` toward the end).
    /// Inert while an editor, a typed host, a tag edit or a pending change owns
    /// input, so the wheel can never alter what a review is about to confirm.
    fn scroll_rows(&mut self, rows_toward_end: isize) -> bool {
        if rows_toward_end == 0 {
            return false;
        }
        if self.scan_notes_open {
            // The panel owns the wheel: it walks the notes and nothing behind.
            let moved = self.move_scan_notes_cursor(rows_toward_end);
            if !moved {
                self.wheel.reset();
            }
            return moved;
        }
        let moved = self.active
            && self.profile_editor.is_none()
            && self.credential_editor.is_none()
            && self.tag_editor.is_none()
            && self.literal_destination.is_none()
            && self.metadata_review.is_none()
            && self.move_list_selection(rows_toward_end);
        if !moved {
            // At an end of the list or nothing to scroll: stale momentum must
            // not have to be cancelled before the opposite direction moves.
            self.wheel.reset();
        }
        moved
    }

    fn move_list_selection(&mut self, rows_toward_end: isize) -> bool {
        if matches!(
            self.owned_grant_review(),
            Some(GrantReviewState::Ready { .. })
        ) {
            let before = self.grant_review_offset;
            self.scroll_grant_review(rows_toward_end);
            return self.grant_review_offset != before;
        }
        match self.interaction.route {
            HubRoute::Results if self.catalog_controls_visible() => {
                let count = self.projected_summaries.len();
                let Some(target) = stepped_index(
                    self.interaction.selected_index,
                    rows_toward_end,
                    count,
                ) else {
                    return false;
                };
                // Wheeling must not pull the caret out of the search field.
                let searching = self.interaction.focus == HubFocus::Search;
                self.select_projected_index(target);
                if searching {
                    self.interaction.focus = HubFocus::Search;
                }
                true
            }
            HubRoute::Workspaces => {
                let count = self.workspace_count();
                stepped_index(self.workspace_selected_index, rows_toward_end, count)
                    .is_some_and(|target| self.select_workspace_index(target))
            }
            HubRoute::Providers => {
                let count = self.provider_count();
                stepped_index(self.provider_selected_index, rows_toward_end, count)
                    .is_some_and(|target| self.select_provider_index(target))
            }
            _ => false,
        }
    }

    pub fn cancel_grant_review(&mut self) {
        self.discard_owned_review();
    }

    /// Whether the Hub can scan the last confirmed files again right now: some
    /// were confirmed and scanned in this run, no scan is already running, and
    /// nothing else (an editor, a review, a typed host, the SSH picker) owns
    /// the screen or is about to confirm a change.
    pub fn can_rescan(&self) -> bool {
        self.results_are_idle()
            && self.runtime_snapshot.rescan_file_count > 0
            && !self.scan_notes_open
    }

    /// The connection list is showing and nothing else owns the screen: no
    /// scan is running and no editor, review, typed host or picker is open.
    fn results_are_idle(&self) -> bool {
        self.active
            && !self.is_ssh_picker()
            && self.interaction.route == HubRoute::Results
            && !matches!(
                self.runtime_snapshot.state,
                HubRuntimeState::Initializing | HubRuntimeState::Loading { .. }
            )
            && self.profile_editor.is_none()
            && self.credential_editor.is_none()
            && self.literal_destination.is_none()
            && self.metadata_review.is_none()
            && self.tag_editor.is_none()
            && self.owned_grant_review().is_none()
    }

    fn results_are_idle_with_notes(&self) -> bool {
        self.results_are_idle() && !self.runtime_snapshot.scan_notes.is_empty()
    }

    /// Whether the last scan skipped anything worth explaining and the Hub is
    /// idle enough to show the explanation.
    pub fn can_open_scan_notes(&self) -> bool {
        self.results_are_idle() && !self.runtime_snapshot.scan_notes.is_empty()
    }

    pub const fn scan_notes_are_open(&self) -> bool {
        self.scan_notes_open
    }

    /// Show what the last scan skipped. Read only: it changes nothing and
    /// reads no file.
    pub fn open_scan_notes(&mut self) -> bool {
        if !self.can_open_scan_notes() {
            return false;
        }
        self.scan_notes_open = true;
        self.scan_notes_cursor = 0;
        self.wheel.reset();
        true
    }

    /// Move the note the panel is on by `delta` (`+` toward the end), kept
    /// inside the list. Returns whether it moved.
    pub fn move_scan_notes_cursor(&mut self, delta: isize) -> bool {
        if !self.scan_notes_open {
            return false;
        }
        let last = self
            .runtime_snapshot
            .scan_notes
            .notes
            .len()
            .saturating_sub(1);
        let next = self
            .scan_notes_cursor
            .saturating_add_signed(delta)
            .min(last);
        let moved = next != self.scan_notes_cursor;
        self.scan_notes_cursor = next;
        moved
    }

    pub fn scan_notes_cursor_to_end(&mut self) {
        if self.scan_notes_open {
            self.scan_notes_cursor = self
                .runtime_snapshot
                .scan_notes
                .notes
                .len()
                .saturating_sub(1);
        }
    }

    pub fn scan_notes_cursor_to_start(&mut self) {
        if self.scan_notes_open {
            self.scan_notes_cursor = 0;
        }
    }

    pub fn close_scan_notes(&mut self) {
        self.scan_notes_open = false;
    }

    /// Scan the files the person last confirmed again, without asking for
    /// them again. The grants are the exact ones from that confirmed review,
    /// held in memory only, so this reads nothing the person did not choose in
    /// this run. Returns the request id so the caller can wait for the result.
    pub fn rescan_reviewed_files(
        &mut self,
        wake: CompletionWake,
    ) -> Result<u64, HubRuntimeErrorCode> {
        if !self.can_rescan() {
            return Err(HubRuntimeErrorCode::NoReviewedFiles);
        }
        self.runtime.rescan_reviewed_files(wake)
    }

    pub fn sync(&mut self) {
        let next_snapshot = self.runtime.snapshot();
        let saved = self.sync_server_form(&next_snapshot);
        if let Some(editor) = &mut self.credential_editor {
            editor.sync(&next_snapshot.library, &next_snapshot.library_change);
        }
        let library_changed =
            self.runtime_snapshot.library.revision != next_snapshot.library.revision;
        let catalog_changed =
            !Arc::ptr_eq(&self.runtime_snapshot.catalog, &next_snapshot.catalog);
        let providers_changed =
            self.runtime_snapshot.providers.revision != next_snapshot.providers.revision;
        let review_binding_changed = self.runtime_snapshot.state != next_snapshot.state
            || self.runtime_snapshot.metadata_revision != next_snapshot.metadata_revision
            || catalog_changed;
        self.runtime_snapshot = next_snapshot;
        // The notes describe the catalog behind them: a new scan, an editor or
        // a section change takes the panel away.
        if self.scan_notes_open && !self.results_are_idle_with_notes() {
            self.scan_notes_open = false;
        }
        if self
            .preferences_submitted
            .as_ref()
            .is_some_and(|view| *view == self.runtime_snapshot.library.preferences)
        {
            self.preferences_submitted = None;
        }
        if providers_changed {
            self.provider_review = None;
            self.provider_selected_index = self
                .provider_selected_index
                .min(self.provider_count().saturating_sub(1));
            if self.interaction.route == HubRoute::ProviderReview {
                self.interaction.route = HubRoute::Providers;
                self.interaction.focus = HubFocus::ProviderList;
            }
        }
        if library_changed {
            self.workspace_restore = None;
            self.workspace_selected_index = self
                .workspace_selected_index
                .min(self.workspace_count().saturating_sub(1));
            if self.interaction.route == HubRoute::WorkspaceReview {
                self.interaction.route = HubRoute::Workspaces;
                self.interaction.focus = HubFocus::WorkspaceList;
            }
        }
        let mut refresh_projection = catalog_changed;
        if catalog_changed {
            self.keep_known_marks();
        }
        if !self.library_preferences_applied
            && !matches!(self.runtime_snapshot.state, HubRuntimeState::Initializing)
        {
            let preferences = &self.runtime_snapshot.library.preferences;
            let query = self
                .hub_query_before_picker
                .as_mut()
                .unwrap_or(&mut self.query);
            query.favorites_only = preferences.favorites_only;
            query.recent_only = preferences.recent_only;
            query.tag.clone_from(&preferences.tag);
            query.source = preferences.source;
            query.grouping = preferences.grouping;
            self.library_preferences_applied = true;
            refresh_projection = true;
        }
        if self.metadata_review.as_ref().is_some_and(|review| {
            review.expected_revision != self.runtime_snapshot.metadata_revision
        }) {
            self.metadata_review = None;
        }
        if self.grant_review_request.is_some()
            && self.grant_review_request
                != grant_review_request(&self.runtime_snapshot.grant_review)
        {
            self.grant_review_request = None;
            self.grant_review_offset = 0;
        }
        if refresh_projection {
            self.refresh_projection();
        }
        if review_binding_changed
            && self.interaction.route == HubRoute::Review
            && self.direct_openssh_preparation_origin
                == Some(DirectOpenSshPreparationOrigin::Inventory)
        {
            self.refresh_direct_openssh_preparation();
        }
        let review_len = match self.owned_grant_review() {
            Some(GrantReviewState::Ready { files, .. }) => files.len(),
            _ => 0,
        };
        self.grant_review_offset =
            self.grant_review_offset.min(review_len.saturating_sub(1));
        if let Some(id) = saved {
            self.show_saved_server(&id);
        }
    }

    pub fn presentation(
        &self,
        viewport: Viewport,
        preferences: HubVisualPreferences,
    ) -> HubControllerPresentation {
        let content_state = self.content_state();
        let mut view = project_connection_hub(HubProjectionRequest {
            viewport,
            preferences,
            content_state,
            route: self.interaction.route,
            connections: &self.projected_summaries,
            selected_id: self.selected_id.as_deref(),
            focus: self.interaction.focus.clone(),
            opener_id: &self.interaction.opener_id,
            live_announcement: self
                .literal_destination_diagnostic
                .or_else(|| self.live_announcement()),
            literal_destination_entry: self.literal_destination.is_some(),
            literal_destination_valid: self.literal_destination_is_valid(),
            always_searchable: self.is_ssh_picker(),
        });
        if self.is_ssh_picker() {
            self.describe_picker(&mut view.accessibility_tree);
            self.describe_marks(&mut view.accessibility_tree);
        }
        if self.scan_notes_open {
            view.accessibility_tree = scan_notes_accessibility_tree(
                &self.runtime_snapshot.scan_notes,
                self.scan_notes_cursor,
            );
        }
        if let Some(editor) = &self.credential_editor {
            view.accessibility_tree = editor.accessibility_tree();
        }
        if let Some(editor) = &self.profile_editor {
            view.accessibility_tree = editor.accessibility_tree();
        }
        let row_group_labels = view
            .visible_range
            .clone()
            .map(|position| {
                self.projection
                    .groups
                    .iter()
                    .find(|group| group.range.start == position)
                    .map(|group| group.label.clone())
            })
            .collect();
        let workspace_catalog =
            (self.interaction.route == HubRoute::Workspaces).then(|| {
                project_workspace_catalog(
                    &self.runtime_snapshot.library.document.workspaces.workspaces,
                    self.workspace_selected_index,
                    viewport,
                )
            });
        let workspace_restore = if self.interaction.route == HubRoute::WorkspaceReview {
            self.workspace_restore.as_ref().map(|review| {
                project_workspace_restore(
                    review,
                    viewport,
                    format!("workspace-row-{}", review.workspace_id),
                )
            })
        } else {
            None
        };
        let provider_catalog =
            (self.interaction.route == HubRoute::Providers).then(|| {
                project_provider_catalog(
                    &self.runtime_snapshot.providers.catalog,
                    self.provider_selected_index,
                    viewport,
                )
            });
        let provider_review = if self.interaction.route == HubRoute::ProviderReview
            && self.provider_review_revision == self.runtime_snapshot.providers.revision
        {
            self.provider_review.as_ref().map(|provider| {
                project_provider_review(
                    provider,
                    viewport,
                    format!("provider-row-{:?}", provider.provider).to_ascii_lowercase(),
                )
            })
        } else {
            None
        };
        HubControllerPresentation {
            ssh_picker: self.is_ssh_picker(),
            profile_editor: self.profile_editor.clone(),
            credential_editor: self.credential_editor.clone(),
            view,
            query: self.query.text.clone(),
            catalog_query: self.query.clone(),
            row_group_labels,
            ime_preedit: self.ime_preedit.clone(),
            literal_destination: self.literal_destination.clone(),
            literal_user: self.literal_user().map(str::to_owned),
            literal_port: self.literal_port().map(str::to_owned),
            literal_destination_diagnostic: self.literal_destination_diagnostic,
            literal_destination_valid: self.literal_destination_is_valid(),
            grant_review_offset: self.grant_review_offset,
            metadata_review: self.metadata_review.clone(),
            tag_editor: self.tag_editor.clone(),
            selected_entry: self.selected_entry().cloned(),
            direct_openssh_review: self
                .current_direct_openssh_review
                .as_ref()
                .map(|review| project_direct_openssh_review(review.review(), viewport))
                .or_else(|| {
                    self.direct_openssh_preparation.as_ref().map(|prepared| {
                        project_direct_openssh_preparation(prepared, viewport)
                    })
                }),
            direct_openssh_diagnostic: self.direct_openssh_diagnostic,
            grant_review: self
                .owned_grant_review()
                .cloned()
                .unwrap_or(GrantReviewState::None),
            metadata_change: self.runtime_snapshot.metadata_change.clone(),
            library: self.runtime_snapshot.library.clone(),
            store_state: self.runtime_snapshot.store_state,
            setup_guidance: platform_setup_guidance(current_platform()),
            disabled_actions: DISABLED_ACTIONS.to_vec(),
            workspace_catalog,
            workspace_restore,
            provider_catalog,
            provider_review,
            rescan_file_count: if self.can_rescan() {
                self.runtime_snapshot.rescan_file_count
            } else {
                0
            },
            scan_note_count: if self.can_open_scan_notes() {
                self.runtime_snapshot.scan_notes.total
            } else {
                0
            },
            scan_notes: self
                .scan_notes_open
                .then(|| Arc::clone(&self.runtime_snapshot.scan_notes)),
            scan_notes_cursor: self.scan_notes_cursor,
            typed_server: self.typed.server().cloned(),
            typed_problem: self.typed.problem(),
            enter_shows_details: self.enter_shows_details(),
            marks: self.marks.clone(),
        }
    }

    pub fn handle_key(
        &mut self,
        key: HubKey,
        wake: CompletionWake,
    ) -> HubControllerEffect {
        if !self.active {
            return HubControllerEffect::None;
        }
        if self.profile_editor.is_some() {
            self.profile_action(super::ProfileAction::Key(key), wake);
            return HubControllerEffect::None;
        }
        if self.credential_editor.is_some() {
            self.credential_action(super::CredentialAction::Key(key), wake);
            return HubControllerEffect::None;
        }
        if self.tag_editor.is_some() {
            return match key {
                HubKey::Enter => self.finish_tag_editor(),
                HubKey::Escape => {
                    self.cancel_tag_editor();
                    HubControllerEffect::None
                }
                _ => HubControllerEffect::None,
            };
        }
        if self.interaction.route == HubRoute::Workspaces {
            match key {
                HubKey::Up => {
                    self.workspace_selected_index =
                        self.workspace_selected_index.saturating_sub(1);
                    return HubControllerEffect::Interaction(
                        InteractionEffect::SelectionChanged(
                            self.workspace_selected_index,
                        ),
                    );
                }
                HubKey::Down => {
                    self.workspace_selected_index = self
                        .workspace_selected_index
                        .saturating_add(1)
                        .min(self.workspace_count().saturating_sub(1));
                    return HubControllerEffect::Interaction(
                        InteractionEffect::SelectionChanged(
                            self.workspace_selected_index,
                        ),
                    );
                }
                HubKey::Home => {
                    self.workspace_selected_index = 0;
                    return HubControllerEffect::Interaction(
                        InteractionEffect::SelectionChanged(0),
                    );
                }
                HubKey::End => {
                    self.workspace_selected_index =
                        self.workspace_count().saturating_sub(1);
                    return HubControllerEffect::Interaction(
                        InteractionEffect::SelectionChanged(
                            self.workspace_selected_index,
                        ),
                    );
                }
                HubKey::Enter => {
                    let _ = self.review_selected_workspace();
                    return HubControllerEffect::Interaction(InteractionEffect::None);
                }
                HubKey::Escape => {
                    self.interaction.route = HubRoute::Results;
                    self.interaction.focus = HubFocus::Results;
                    return HubControllerEffect::Interaction(
                        InteractionEffect::BackToResults,
                    );
                }
                _ => {}
            }
        } else if self.interaction.route == HubRoute::WorkspaceReview
            && key == HubKey::Escape
        {
            let _ = self.back_to_workspaces();
            return HubControllerEffect::Interaction(InteractionEffect::BackToResults);
        } else if self.interaction.route == HubRoute::Providers {
            match key {
                HubKey::Up => {
                    self.provider_selected_index =
                        self.provider_selected_index.saturating_sub(1);
                    return HubControllerEffect::Interaction(
                        InteractionEffect::SelectionChanged(self.provider_selected_index),
                    );
                }
                HubKey::Down => {
                    self.provider_selected_index = self
                        .provider_selected_index
                        .saturating_add(1)
                        .min(self.provider_count().saturating_sub(1));
                    return HubControllerEffect::Interaction(
                        InteractionEffect::SelectionChanged(self.provider_selected_index),
                    );
                }
                HubKey::Home => {
                    self.provider_selected_index = 0;
                    return HubControllerEffect::Interaction(
                        InteractionEffect::SelectionChanged(0),
                    );
                }
                HubKey::End => {
                    self.provider_selected_index =
                        self.provider_count().saturating_sub(1);
                    return HubControllerEffect::Interaction(
                        InteractionEffect::SelectionChanged(self.provider_selected_index),
                    );
                }
                HubKey::Enter => {
                    let _ = self.review_selected_provider();
                    return HubControllerEffect::Interaction(InteractionEffect::None);
                }
                HubKey::Escape => {
                    self.interaction.route = HubRoute::Results;
                    self.interaction.focus = HubFocus::Results;
                    return HubControllerEffect::Interaction(
                        InteractionEffect::BackToResults,
                    );
                }
                _ => {}
            }
        } else if self.interaction.route == HubRoute::ProviderReview
            && key == HubKey::Escape
        {
            let _ = self.back_to_providers();
            return HubControllerEffect::Interaction(InteractionEffect::BackToResults);
        }
        if self.literal_destination.is_some() {
            return match key {
                HubKey::Enter => self.activate_literal_destination_focus(),
                HubKey::Escape => {
                    self.cancel_literal_destination_entry();
                    HubControllerEffect::None
                }
                HubKey::Tab => {
                    self.cycle_literal_destination_focus(false);
                    HubControllerEffect::Interaction(InteractionEffect::FocusChanged(
                        self.interaction.focus.clone(),
                    ))
                }
                HubKey::ShiftTab => {
                    self.cycle_literal_destination_focus(true);
                    HubControllerEffect::Interaction(InteractionEffect::FocusChanged(
                        self.interaction.focus.clone(),
                    ))
                }
                _ => HubControllerEffect::None,
            };
        }
        if self.metadata_review.is_some() {
            return match key {
                HubKey::Enter => self.confirm_metadata_review(wake),
                HubKey::Escape => {
                    self.metadata_review = None;
                    HubControllerEffect::None
                }
                _ => HubControllerEffect::None,
            };
        }
        if key == HubKey::Escape
            && self.is_ssh_picker()
            && self.catalog_controls_visible()
            && self.clear_marks()
        {
            self.direct_openssh_diagnostic = None;
            return HubControllerEffect::None;
        }
        let searching = self.interaction.focus == HubFocus::Search;
        let effect = apply_hub_key(&mut self.interaction, key);
        match &effect {
            InteractionEffect::SelectionChanged(index) => {
                self.clear_direct_openssh_preparation();
                self.selected_id = self.row_id(*index);
                if searching {
                    self.interaction.focus = self.list_focus();
                }
            }
            InteractionEffect::OpenReview { selected_index } => {
                self.selected_id = self.row_id(*selected_index);
                self.refresh_direct_openssh_preparation();
            }
            InteractionEffect::BackToResults => {
                self.clear_direct_openssh_preparation();
                self.interaction.focus = self.list_focus();
            }
            InteractionEffect::ToggleFavorite { selected_index } => {
                return self.toggle_favorite_at(*selected_index);
            }
            InteractionEffect::CloseAndRestoreFocus(opener) => {
                self.clear_direct_openssh_preparation();
                self.discard_owned_review();
                self.close();
                return HubControllerEffect::Closed {
                    restore_focus_to: opener.clone(),
                };
            }
            _ => {}
        }
        HubControllerEffect::Interaction(effect)
    }

    pub fn toggle_favorite_at(&mut self, projected_index: usize) -> HubControllerEffect {
        let Some(entry) = self.entry_at(projected_index) else {
            return HubControllerEffect::None;
        };
        let review = match self.runtime.review_metadata_change(
            &entry.summary.id,
            Some(!entry.summary.favorite),
            None,
        ) {
            Ok(review) => review,
            Err(error) => return HubControllerEffect::Error(error),
        };
        self.metadata_review = Some(review);
        HubControllerEffect::MetadataReviewReady
    }

    pub fn metadata_review_is_pending(&self) -> bool {
        self.metadata_review.is_some()
    }

    pub fn confirm_metadata_review(
        &mut self,
        wake: CompletionWake,
    ) -> HubControllerEffect {
        let Some(review) = self.metadata_review.take() else {
            return HubControllerEffect::None;
        };
        match self.runtime.apply_metadata_change(review.clone(), wake) {
            Ok(request) => HubControllerEffect::MetadataSubmitted { request },
            Err(error) => {
                self.metadata_review = Some(review);
                HubControllerEffect::Error(error)
            }
        }
    }

    pub fn begin_tag_editor_at(&mut self, projected_index: usize) -> HubControllerEffect {
        if !self.catalog_controls_visible() {
            return HubControllerEffect::None;
        }
        self.select_projected_index(projected_index);
        let Some(entry) = self.entry_at(projected_index) else {
            return HubControllerEffect::None;
        };
        let text = entry.tags.join(", ");
        let binding = (
            entry.summary.id.clone(),
            self.runtime_snapshot.metadata_revision,
        );
        self.tag_editor_connection = Some(binding);
        self.tag_editor = Some(text);
        self.ime_preedit = None;
        HubControllerEffect::None
    }

    pub fn begin_selected_tag_editor(&mut self) -> HubControllerEffect {
        self.begin_tag_editor_at(self.interaction.selected_index)
    }

    pub fn tag_editor_is_active(&self) -> bool {
        self.tag_editor.is_some()
    }

    pub fn append_tag_editor(&mut self, value: &str) -> bool {
        let Some(current) = self.tag_editor.as_mut() else {
            return false;
        };
        if current.len().saturating_add(value.len()) > MAX_CATALOG_QUERY_BYTES
            || value.chars().any(automexia_text::is_forbidden)
        {
            return false;
        }
        current.push_str(value);
        true
    }

    pub fn backspace_tag_editor(&mut self) {
        if let Some(editor) = self.tag_editor.as_mut() {
            pop_grapheme(editor);
        }
    }

    pub fn cancel_tag_editor(&mut self) {
        self.tag_editor = None;
        self.tag_editor_connection = None;
        self.ime_preedit = None;
    }

    pub fn finish_tag_editor(&mut self) -> HubControllerEffect {
        let Some(value) = self.tag_editor.take() else {
            return HubControllerEffect::None;
        };
        self.ime_preedit = None;
        let Some((connection_id, revision)) = self.tag_editor_connection.clone() else {
            return HubControllerEffect::None;
        };
        if revision != self.runtime_snapshot.metadata_revision {
            self.tag_editor = Some(value);
            return HubControllerEffect::Error(HubRuntimeErrorCode::StaleMetadata);
        }
        let mut folded = std::collections::BTreeSet::new();
        let tags = value
            .split(',')
            .map(str::trim)
            .filter(|tag| !tag.is_empty())
            .filter(|tag| folded.insert(tag.to_lowercase()))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let review =
            match self
                .runtime
                .review_metadata_change(&connection_id, None, Some(tags))
            {
                Ok(review) => review,
                Err(error) => {
                    self.tag_editor = Some(value);
                    return HubControllerEffect::Error(error);
                }
            };
        if review.expected_revision != revision {
            self.tag_editor = Some(value);
            self.sync();
            return HubControllerEffect::Error(HubRuntimeErrorCode::StaleMetadata);
        }
        self.metadata_review = Some(review);
        self.tag_editor_connection = None;
        HubControllerEffect::MetadataReviewReady
    }

    pub fn review_exact_files(
        &mut self,
        paths: Vec<PathBuf>,
        kind: GrantKind,
        wake: CompletionWake,
    ) -> Result<u64, HubRuntimeErrorCode> {
        let request = self.runtime.review_exact_files(paths, kind, wake)?;
        self.grant_review_offset = 0;
        self.grant_review_request = Some(request);
        Ok(request)
    }

    pub fn confirm_reviewed_scan(
        &mut self,
        review: u64,
        wake: CompletionWake,
    ) -> Result<u64, HubRuntimeErrorCode> {
        if self.grant_review_request != Some(review) {
            return Err(HubRuntimeErrorCode::StaleReview);
        }
        let result = self.runtime.confirm_reviewed_scan(review, wake);
        if result.is_ok() {
            self.grant_review_offset = 0;
            self.grant_review_request = None;
        }
        result
    }

    pub fn shutdown(&self) {
        self.runtime.shutdown();
    }

    fn refresh_direct_openssh_preparation(&mut self) {
        self.current_direct_openssh_review = None;
        self.direct_openssh_preparation = None;
        self.direct_openssh_preparation_origin = None;
        self.direct_openssh_diagnostic = None;
        if let Some(server) = self.highlighted_typed_server() {
            self.direct_openssh_preparation = server.prepare();
            self.direct_openssh_preparation_origin =
                Some(DirectOpenSshPreparationOrigin::Literal);
            return;
        }
        let Some(connection_id) = self.selected_id.as_deref() else {
            self.direct_openssh_diagnostic =
                Some(HubRuntimeErrorCode::UnknownConnection.diagnostic_code());
            return;
        };
        match self.runtime.prepare_direct_openssh(connection_id) {
            Ok(prepared) => {
                self.direct_openssh_preparation = Some(prepared);
                self.direct_openssh_preparation_origin =
                    Some(DirectOpenSshPreparationOrigin::Inventory);
            }
            Err(error) => self.direct_openssh_diagnostic = Some(error.diagnostic_code()),
        }
    }

    fn clear_direct_openssh_preparation(&mut self) {
        self.current_direct_openssh_review = None;
        self.direct_openssh_preparation = None;
        self.direct_openssh_preparation_origin = None;
        self.direct_openssh_diagnostic = None;
    }

    fn owned_grant_review(&self) -> Option<&GrantReviewState> {
        let request = self.grant_review_request?;
        (grant_review_request(&self.runtime_snapshot.grant_review) == Some(request))
            .then_some(&self.runtime_snapshot.grant_review)
    }

    fn discard_owned_review(&mut self) {
        if let Some(request) = self.grant_review_request.take() {
            let _ = self.runtime.discard_review(request);
        }
        self.grant_review_offset = 0;
    }

    fn project_catalog(
        &self,
        query: &ConnectionCatalogQuery,
    ) -> Result<
        (ConnectionCatalogProjection, picker::Typed),
        automexia_ui_model::connection_hub::HubCatalogError,
    > {
        let catalog = &self.runtime_snapshot.catalog;
        if self.is_ssh_picker() {
            picker::project(catalog, query)
        } else {
            project_connection_catalog(catalog, query)
                .map(|projection| (projection, picker::Typed::default()))
        }
    }

    fn refresh_projection(&mut self) {
        let (projection, typed) =
            self.project_catalog(&self.query).unwrap_or_else(|_| {
                (
                    ConnectionCatalogProjection {
                        indices: Vec::new(),
                        groups: Vec::new(),
                        source_revision: self.runtime_snapshot.metadata_revision,
                        content_state: HubContentState::Error,
                    },
                    picker::Typed::default(),
                )
            });
        self.install_projection(projection, typed);
    }

    fn install_projection(
        &mut self,
        projection: ConnectionCatalogProjection,
        typed: picker::Typed,
    ) {
        // A disappearing review target must never retarget a different host.
        if self.interaction.route == HubRoute::Review
            && self.direct_openssh_preparation_origin
                != Some(DirectOpenSshPreparationOrigin::Literal)
            && !self.selected_id.as_ref().is_some_and(|id| {
                projection
                    .indices
                    .iter()
                    .any(|index| self.runtime_snapshot.catalog[*index].summary.id == *id)
            })
        {
            self.clear_direct_openssh_preparation();
            self.interaction.route = HubRoute::Results;
            self.interaction.focus = HubFocus::Results;
            self.direct_openssh_diagnostic = Some("connection-launch-review-stale");
        }
        self.projected_summaries =
            projected_summaries(&self.runtime_snapshot.catalog, &projection);
        typed.add_row(&mut self.projected_summaries);
        self.typed = typed;
        self.projection = projection;
        #[cfg(test)]
        {
            self.projection_refresh_count =
                self.projection_refresh_count.saturating_add(1);
        }
        self.interaction.result_count = self.projected_summaries.len();
        self.interaction.selected_index = self
            .selected_id
            .as_deref()
            .and_then(|selected| {
                self.projected_summaries
                    .iter()
                    .position(|summary| summary.id == selected)
            })
            .unwrap_or(self.interaction.selected_index)
            .min(self.projected_summaries.len().saturating_sub(1));
        self.selected_id = self.row_id(self.interaction.selected_index);
    }

    #[cfg(test)]
    const fn projection_refresh_count(&self) -> u64 {
        self.projection_refresh_count
    }

    fn entry_at(&self, projected_index: usize) -> Option<&ConnectionCatalogEntry> {
        let index = self.typed.connection_index(projected_index)?;
        let catalog_index = *self.projection.indices.get(index)?;
        self.runtime_snapshot.catalog.get(catalog_index)
    }

    fn selected_entry(&self) -> Option<&ConnectionCatalogEntry> {
        self.entry_at(self.interaction.selected_index)
    }

    fn content_state(&self) -> HubContentState {
        let state = self.catalog_state();
        // A typed server is a usable row whatever the state of the saved ones.
        if self.typed.server().is_some()
            && (state == HubContentState::FilteredEmpty
                || !hub_catalog_controls_visible(state))
        {
            return HubContentState::Ready;
        }
        state
    }

    fn catalog_state(&self) -> HubContentState {
        match self.runtime_snapshot.state {
            HubRuntimeState::Initializing | HubRuntimeState::Loading { .. } => {
                HubContentState::Loading
            }
            HubRuntimeState::InitialSetup => HubContentState::InitialSetup,
            HubRuntimeState::Ready { .. } => {
                if self.runtime_snapshot.store_state == HubStoreState::Recovered {
                    HubContentState::PartialFailure
                } else {
                    self.projection.content_state
                }
            }
            HubRuntimeState::Stale { .. } => HubContentState::Stale,
            HubRuntimeState::Error { .. } | HubRuntimeState::Shutdown => {
                HubContentState::Error
            }
        }
    }

    fn live_announcement(&self) -> Option<&'static str> {
        if self
            .tag_editor_connection
            .as_ref()
            .is_some_and(|(_, revision)| {
                *revision != self.runtime_snapshot.metadata_revision
            })
        {
            return Some(
                "Tags changed elsewhere; Esc cancels this draft so you can reopen it",
            );
        }
        if self.tag_editor.is_some() {
            return None;
        }
        match self.runtime_snapshot.metadata_change {
            HubMetadataChangeState::Applied { .. } => Some("Connection metadata saved"),
            HubMetadataChangeState::Conflict { .. } => {
                Some("Connection metadata changed elsewhere; current values reloaded")
            }
            HubMetadataChangeState::Error { .. } => {
                Some("Connection metadata was not saved")
            }
            HubMetadataChangeState::Idle | HubMetadataChangeState::Applying { .. } => {
                None
            }
        }
    }
}

fn grant_review_request(state: &GrantReviewState) -> Option<u64> {
    match state {
        GrantReviewState::Reviewing { request }
        | GrantReviewState::Ready { request, .. }
        | GrantReviewState::Error { request, .. } => Some(*request),
        GrantReviewState::None => None,
    }
}

fn projected_summaries(
    catalog: &[ConnectionCatalogEntry],
    projection: &ConnectionCatalogProjection,
) -> Vec<ConnectionSummary> {
    projection
        .indices
        .iter()
        .filter_map(|index| catalog.get(*index))
        .map(|entry| entry.summary.clone())
        .collect()
}

/// Remove the last user-perceived character, as the saved-connection and
/// credential editors do, so Backspace never leaves an orphaned combining mark,
/// emoji modifier or half of a flag behind.
fn pop_grapheme(text: &mut String) {
    if let Some((start, _)) = text.grapheme_indices(true).next_back() {
        text.truncate(start);
    }
}

fn current_platform() -> PlatformFamily {
    #[cfg(target_os = "windows")]
    {
        PlatformFamily::Windows
    }
    #[cfg(target_os = "macos")]
    {
        PlatformFamily::MacOs
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        PlatformFamily::Linux
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn initial_setup_does_not_expose_catalog_controls() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let mut controller = ConnectionHubController::new(runtime);
        controller.open("terminal-grid");

        assert_eq!(controller.content_state(), HubContentState::InitialSetup);
        assert!(!controller.catalog_controls_visible());
        assert!(!controller.set_ime_preedit(Some("hidden")));
        assert!(!controller.commit_ime("hidden"));
        assert!(controller.query().is_empty());
    }

    #[test]
    fn backspace_leaves_empty_search_but_preserves_text_and_value_editors() {
        let temporary = tempfile::tempdir().unwrap();
        let config = temporary.path().join("config");
        std::fs::write(&config, b"Host demo\n  HostName public.example.invalid\n")
            .unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let grant = automexia_devops_ssh::InventoryGrant::new(
            "test-user-config",
            temporary.path(),
            [&config],
            GrantKind::User,
        )
        .unwrap();
        assert!(runtime.request_explicit_scan(vec![grant]) > 0);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let mut controller = ConnectionHubController::new(runtime);
        controller.open("terminal-grid");
        assert!(controller.catalog_controls_visible());
        controller.focus_search();
        assert!(controller.text_input_active());
        assert!(controller.backspace_navigates());

        assert!(controller.set_search_text("demo"));
        assert!(!controller.backspace_navigates());
        controller.backspace_search();
        assert_eq!(controller.query(), "dem");
        assert!(controller.set_search_text(""));
        assert!(controller.set_ime_preedit(Some("d")));
        assert!(!controller.backspace_navigates());
        assert!(controller.set_ime_preedit(None));
        assert!(controller.backspace_navigates());
        assert!(matches!(
            controller.handle_key(HubKey::Escape, Box::new(|| {})),
            HubControllerEffect::Closed { .. }
        ));
        assert!(!controller.is_active());
        assert!(!controller.backspace_navigates());

        controller.open("terminal-grid");
        assert!(controller.begin_literal_destination_entry());
        assert!(!controller.backspace_navigates());
        assert!(controller.append_literal_destination("demo"));
        assert!(!controller.backspace_navigates());
        controller.close();
        assert!(!controller.backspace_navigates());
    }

    #[test]
    fn unchanged_sync_and_presentation_reuse_the_cached_projection() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let mut controller = ConnectionHubController::new(runtime);
        controller.open("terminal-grid");
        let refreshes = controller.projection_refresh_count();

        for _ in 0..32 {
            controller.sync();
            let _ = controller.presentation(
                Viewport::new(1_280.0, 800.0, 1.0),
                HubVisualPreferences::default(),
            );
        }
        assert_eq!(controller.projection_refresh_count(), refreshes);

        controller.toggle_favorites_filter();
        assert_eq!(
            controller.projection_refresh_count(),
            refreshes.saturating_add(1)
        );
    }

    #[test]
    fn literal_destination_entry_is_bounded_focus_trapped_transient_and_review_only() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let mut controller = ConnectionHubController::new(runtime);
        controller.open("terminal-grid");

        assert!(controller.begin_literal_destination_entry());
        assert!(controller.literal_destination_entry_is_active());
        assert_eq!(controller.focus(), HubFocus::LiteralDestination);
        assert!(controller.append_literal_destination("host"));
        assert!(!controller.append_literal_destination("@operator"));
        assert_eq!(controller.literal_destination(), Some("host"));
        assert_eq!(
            controller.literal_destination_diagnostic(),
            Some(
                "Use one host or alias with letters, numbers, dots, underscores, or hyphens, or a full IPv6 address."
            )
        );
        assert!(controller.append_literal_destination(".example.invalid"));
        assert!(controller.set_ime_preedit(Some("-canary")));
        assert!(controller.commit_ime("-canary"));
        assert_eq!(
            controller.literal_destination(),
            Some("host.example.invalid-canary")
        );
        assert!(controller.literal_destination_is_valid());

        controller.cycle_literal_destination_focus(false);
        assert_eq!(controller.focus(), HubFocus::LiteralUser);
        assert!(controller.append_literal_field("operator"));
        controller.cycle_literal_destination_focus(false);
        assert_eq!(controller.focus(), HubFocus::LiteralPort);
        assert!(controller.append_literal_field("2222"));
        controller.cycle_literal_destination_focus(false);
        assert_eq!(controller.focus(), HubFocus::PrimaryAction);
        controller.cycle_literal_destination_focus(false);
        assert_eq!(controller.focus(), HubFocus::Back);
        controller.cycle_literal_destination_focus(false);
        assert_eq!(controller.focus(), HubFocus::LiteralDestination);

        let before = controller.presentation(
            Viewport::new(1_280.0, 800.0, 1.0),
            HubVisualPreferences::default(),
        );
        assert_eq!(
            before.literal_destination.as_deref(),
            Some("host.example.invalid-canary")
        );
        assert_eq!(before.literal_user.as_deref(), Some("operator"));
        assert_eq!(before.literal_port.as_deref(), Some("2222"));
        assert_eq!(before.library.profile_count, 0);
        assert!(before.direct_openssh_review.is_none());

        assert_eq!(
            controller.confirm_literal_destination(),
            HubControllerEffect::LiteralReviewReady
        );
        let prepared = controller.presentation(
            Viewport::new(1_280.0, 800.0, 1.0),
            HubVisualPreferences::default(),
        );
        assert_eq!(prepared.view.route, HubRoute::Review);
        assert!(prepared.literal_destination.is_none());
        assert!(prepared.literal_destination_diagnostic.is_none());
        assert_eq!(prepared.library.profile_count, 0);
        let review = prepared.direct_openssh_review.unwrap();
        assert!(!review.execution_enabled);
        assert!(review.sections.iter().any(|section| {
            section.heading == "Environment risk"
                && section.summary == "Production"
                && section.blocking
        }));
        assert!(review.sections.iter().any(|section| {
            section.heading == "Public target"
                && section.summary == "operator@host.example.invalid-canary:2222"
        }));

        controller.sync();
        let after_sync = controller.presentation(
            Viewport::new(1_280.0, 800.0, 1.0),
            HubVisualPreferences::default(),
        );
        assert!(after_sync.direct_openssh_review.is_some());

        let effect = controller.handle_key(HubKey::Escape, Box::new(|| {}));
        assert_eq!(
            effect,
            HubControllerEffect::Interaction(InteractionEffect::BackToResults)
        );
        assert!(controller
            .presentation(
                Viewport::new(1_280.0, 800.0, 1.0),
                HubVisualPreferences::default(),
            )
            .direct_openssh_review
            .is_none());
    }

    #[test]
    fn literal_destination_cancel_and_close_clear_transient_editor_state() {
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let mut controller = ConnectionHubController::new(runtime);
        controller.open("terminal-grid");

        assert!(controller.begin_literal_destination_entry());
        assert!(controller.append_literal_destination("cancel-canary"));
        assert_eq!(
            controller.handle_key(HubKey::Tab, Box::new(|| {})),
            HubControllerEffect::Interaction(InteractionEffect::FocusChanged(
                HubFocus::LiteralUser
            ))
        );
        assert_eq!(
            controller.handle_key(HubKey::ShiftTab, Box::new(|| {})),
            HubControllerEffect::Interaction(InteractionEffect::FocusChanged(
                HubFocus::LiteralDestination
            ))
        );
        assert_eq!(
            controller.handle_key(HubKey::Escape, Box::new(|| {})),
            HubControllerEffect::None
        );
        assert!(!controller.literal_destination_entry_is_active());
        assert!(controller.literal_destination_diagnostic().is_none());
        assert_eq!(controller.focus(), HubFocus::Results);

        assert!(controller.begin_literal_destination_entry());
        assert!(controller.append_literal_destination("close-canary"));
        assert_eq!(controller.close(), "terminal-grid");
        assert!(!controller.is_active());
        assert!(!controller.literal_destination_entry_is_active());
        assert!(controller.literal_destination_diagnostic().is_none());
    }

    #[test]
    fn enter_prepares_a_redacted_disabled_review_and_escape_discards_it() {
        let temporary = tempfile::tempdir().unwrap();
        let config = temporary.path().join("config");
        std::fs::write(
            &config,
            b"Host private-alias-canary\n  HostName public.example.invalid\n",
        )
        .unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let grant = automexia_devops_ssh::InventoryGrant::new(
            "test-user-config",
            temporary.path(),
            [&config],
            GrantKind::User,
        )
        .unwrap();
        assert!(runtime.request_explicit_scan(vec![grant]) > 0);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));

        let mut controller = ConnectionHubController::new(runtime);
        controller.open("terminal-grid");
        let effect = controller.handle_key(HubKey::Enter, Box::new(|| {}));
        assert!(matches!(
            effect,
            HubControllerEffect::Interaction(InteractionEffect::OpenReview {
                selected_index: 0
            })
        ));
        assert!(!controller.catalog_controls_visible());
        let presentation = controller.presentation(
            Viewport::new(1_280.0, 800.0, 1.0),
            HubVisualPreferences::default(),
        );
        assert_eq!(presentation.view.route, HubRoute::Review);
        let review = presentation.direct_openssh_review.unwrap();
        assert_eq!(review.sections.len(), 9);
        assert!(!review.execution_enabled);
        assert!(presentation.direct_openssh_diagnostic.is_none());
        assert!(!format!("{review:?}").contains("private-alias-canary"));

        let effect = controller.handle_key(HubKey::Escape, Box::new(|| {}));
        assert_eq!(
            effect,
            HubControllerEffect::Interaction(InteractionEffect::BackToResults)
        );
        let presentation = controller.presentation(
            Viewport::new(1_280.0, 800.0, 1.0),
            HubVisualPreferences::default(),
        );
        assert_eq!(presentation.view.route, HubRoute::Results);
        assert!(presentation.direct_openssh_review.is_none());
    }

    #[test]
    fn insert_and_copy_prepare_the_highlighted_row_without_opening_its_review() {
        let temporary = tempfile::tempdir().unwrap();
        let config = temporary.path().join("config");
        std::fs::write(
            &config,
            b"Host private-alias-canary\n  HostName public.example.invalid\n",
        )
        .unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let grant = automexia_devops_ssh::InventoryGrant::new(
            "test-user-config",
            temporary.path(),
            [&config],
            GrantKind::User,
        )
        .unwrap();
        assert!(runtime.request_explicit_scan(vec![grant]) > 0);
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let mut controller = ConnectionHubController::new(runtime);
        assert!(controller.selected_openssh_command().is_none());

        controller.open("terminal-grid");
        let command = controller.selected_openssh_command().unwrap();
        assert!(command.starts_with("ssh "));
        assert!(command.ends_with(" private-alias-canary"));
        assert!(!command.contains(['\n', '\r']), "nothing may press Enter");
        assert_eq!(controller.route(), HubRoute::Results);
        assert!(controller.direct_openssh_preparation().is_none());

        // Not behind a dialog, and not from a review, which has its own.
        let _ = controller.begin_selected_tag_editor();
        assert!(controller.tag_editor_is_active());
        assert!(controller.selected_openssh_command().is_none());
        controller.cancel_tag_editor();
        assert!(controller.begin_literal_destination_entry());
        assert!(controller.selected_openssh_command().is_none());
        controller.cancel_literal_destination_entry();
        controller.handle_key(HubKey::Enter, Box::new(|| {}));
        assert!(!controller.row_actions_available());
        controller.close();

        controller.open_ssh_picker("terminal-grid");
        assert_eq!(controller.selected_openssh_command(), Some(command));
    }

    #[test]
    fn current_executable_review_projects_binds_and_is_invalidated_on_exit() {
        use automexia_connectivity::connections::ResolvedExecutable;

        const NOW_MS: u64 = 1_700_000_000_000;
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(Duration::from_secs(5)));
        let mut controller = ConnectionHubController::new(runtime);
        controller.open("terminal-grid");
        assert!(controller.begin_literal_destination_entry());
        assert!(controller.append_literal_destination("host.example.invalid"));
        assert_eq!(
            controller.confirm_literal_destination(),
            HubControllerEffect::LiteralReviewReady
        );
        let preparation = controller.direct_openssh_preparation().unwrap().clone();
        let review = CurrentDirectOpenSshReview::new(
            preparation,
            ResolvedExecutable {
                executable_id: "ssh".into(),
                identity_digest: "e".repeat(64),
            },
            4,
            NOW_MS,
        )
        .unwrap();
        assert!(controller.install_direct_openssh_review(review));
        assert!(controller.direct_openssh_binding(NOW_MS + 1).is_ok());

        let presentation = controller.presentation(
            Viewport::new(1_280.0, 800.0, 1.0),
            HubVisualPreferences::default(),
        );
        let projected = presentation.direct_openssh_review.unwrap();
        assert!(projected.sections.iter().any(|section| {
            section.heading == "Launcher and package"
                && section.summary.contains("canonical identity bound")
        }));

        assert_eq!(
            controller.handle_key(HubKey::Escape, Box::new(|| {})),
            HubControllerEffect::Interaction(InteractionEffect::BackToResults)
        );
        assert_eq!(
            controller.direct_openssh_binding(NOW_MS + 1),
            Err(CurrentDirectOpenSshReviewError::Stale)
        );
    }
}
