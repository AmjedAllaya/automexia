//! Sugarloaf adapter for the renderer-neutral read-only Connection Hub.

use automexia_extension_api::split_grapheme_prefix;
use automexia_ui_model::connection_hub::{
    hub_catalog_controls_visible, HubCatalogGrouping, HubCatalogSource, HubContentState,
    HubFocus, HubLayout, HubRoute, TunnelReviewView,
};
use rio_backend::sugarloaf::{text::DrawOpts, Sugarloaf};

use crate::automexia::connections::{
    GrantReviewState, HubControllerPresentation, HubMetadataChangeState, HubStoreState,
    MetadataChangeReview, ReviewedGrantFile, ScanNotes,
};
use crate::renderer::responsive::Viewport;
use crate::renderer::ui_theme::{color_u8, UiTheme, CARD_RADIUS};

const ORDER: u8 = 20;
mod credentials;
mod profiles;
const SETUP_CARD_MAX_WIDTH: f32 = 840.0;
const SETUP_CARD_MAX_HEIGHT: f32 = 500.0;
const LITERAL_CARD_MAX_WIDTH: f32 = 840.0;
const LITERAL_CARD_MAX_HEIGHT: f32 = 420.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HubIcon {
    Connections,
    FolderAdd,
    Search,
    Group,
    Favorite,
    Recent,
    Source,
    Clear,
    Shield,
    Status,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Rect {
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x
            && x <= self.x + self.width
            && y >= self.y
            && y <= self.y + self.height
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionHubHit {
    OpenCredentials,
    OpenProfiles,
    Profile(crate::automexia::connections::ProfileAction),
    Credential(crate::automexia::connections::CredentialAction),
    Search,
    OpenConnections,
    OpenWorkspaces,
    OpenProviders,
    SelectProvider { visible_index: usize },
    ReviewProvider,
    BackToProviders,
    SelectWorkspace { visible_index: usize },
    ReviewWorkspace,
    BackToWorkspaces,
    BeginLiteralDestination,
    LiteralDestinationField,
    LiteralUserField,
    LiteralPortField,
    ConfirmLiteralDestination,
    CancelLiteralDestination,
    ReviewFiles,
    RescanFiles,
    OpenScanNotes,
    CloseScanNotes,
    ConfirmReviewedScan { request: u64 },
    CancelReviewedScan,
    CycleGrouping,
    ToggleFavoritesFilter,
    ToggleRecentFilter,
    CycleSourceFilter,
    ClearFilters,
    BeginTagEditor,
    ConfirmMetadataChange,
    CancelOverlay,
    SelectRow { visible_index: usize },
    ToggleFavorite { visible_index: usize },
    CopyCommand,
    InsertCommand,
    ApproveOnce,
    ApproveSession,
    DenyManagedLaunch,
    BackToResults,
    Close,
    Inert,
}

#[derive(Clone, Debug)]
struct Layout {
    card: Rect,
    search: Rect,
    review_host: Rect,
    review_files: Rect,
    filters: [Rect; 5],
    confirm_scan: Option<(u64, Rect)>,
    cancel_scan: Option<Rect>,
    rescan: Option<Rect>,
    notes_button: Option<Rect>,
    notes_close: Option<Rect>,
    review_panel: Option<Rect>,
    overlay_panel: Option<Rect>,
    literal_destination_field: Option<Rect>,
    literal_user_field: Option<Rect>,
    literal_port_field: Option<Rect>,
    overlay_confirm: Option<Rect>,
    overlay_cancel: Option<Rect>,
    close: Rect,
    rows: Vec<(Rect, Rect)>,
    row_start: usize,
    inspector: Option<Rect>,
    edit_tags: Option<Rect>,
    setup_panel: Option<Rect>,
    connection_review_panel: Option<Rect>,
    connection_review_cards: Vec<Rect>,
    connection_review_back: Option<Rect>,
    connection_review_insert: Option<Rect>,
    connection_review_copy: Option<Rect>,
    connection_review_primary: Option<Rect>,
    connection_review_session: Option<Rect>,
    connection_review_deny: Option<Rect>,
    catalog_chrome_visible: bool,
    compact: bool,
}

#[derive(Clone, Debug)]
struct WorkspaceLayout {
    panel: Rect,
    rows: Vec<Rect>,
    row_start: usize,
    back: Option<Rect>,
    primary: Option<Rect>,
}

// The neutral projection is bounded but can contain more rows than this card
// fits (group headings and fixed card limits change the available space).
// Keep selection in the actual painted slice, with the same offset for hits.
fn focused_row_start(count: usize, capacity: usize, selected: Option<usize>) -> usize {
    selected
        .unwrap_or(0)
        .saturating_sub(capacity.saturating_sub(1))
        .min(count.saturating_sub(capacity))
}

#[derive(Default)]
pub struct ConnectionHub {
    presentation: Option<HubControllerPresentation>,
}

impl ConnectionHub {
    pub(crate) fn accessibility_summary(&self) -> String {
        let Some(presentation) = &self.presentation else {
            return String::new();
        };
        let mut text = String::from("Connections. ");
        for node in presentation.view.accessibility_tree.iter().take(48) {
            if text.len() + node.name.len() > 7000 {
                break;
            }
            text.push_str(&node.name);
            text.push_str(". ");
        }
        text
    }

    pub(crate) fn accessibility_surface(
        &self,
        dimensions: (f32, f32, f32),
    ) -> automexia_ui_model::accessibility::Surface {
        use automexia_ui_model::accessibility::{hub_node, physical_bounds, Surface};
        let viewport =
            accesskit::Rect::new(0.0, 0.0, dimensions.0 as f64, dimensions.1 as f64);
        let Some(p) = &self.presentation else {
            return Surface::dialog(u64::MAX - 5, "Connections", viewport);
        };
        let layout = Self::layout(p, dimensions);
        let bounds = physical_bounds(
            [
                layout.card.x,
                layout.card.y,
                layout.card.width,
                layout.card.height,
            ],
            dimensions.2,
            viewport,
        )
        .unwrap_or(viewport);
        // Match paint's topmost editor/review. Covered catalogs are not part of
        // the native tree and cannot leak behind a credential/review dialog.
        let owned;
        let nodes = if let Some(editor) = &p.profile_editor {
            owned = editor.accessibility_tree();
            &owned
        } else if let Some(editor) = &p.credential_editor {
            owned = editor.accessibility_tree();
            &owned
        } else if let Some(review) = &p.provider_review {
            &review.accessibility_tree
        } else if let Some(review) = &p.workspace_restore {
            &review.accessibility_tree
        } else if let Some(review) = &p.direct_openssh_review {
            &review.accessibility_tree
        } else if let Some(catalog) = &p.provider_catalog {
            &catalog.accessibility_tree
        } else if let Some(catalog) = &p.workspace_catalog {
            &catalog.accessibility_tree
        } else {
            &p.view.accessibility_tree
        };
        let title = nodes
            .first()
            .map_or("Connections", |node| node.name.as_str());
        let mut surface = Surface::dialog(u64::MAX - 5, title, bounds);
        let mut focus_assigned = false;
        for (index, source) in nodes.iter().take(256).enumerate() {
            if source.role
                == automexia_ui_model::connection_hub::AccessibilityRole::Dialog
            {
                continue;
            }
            let focused = !focus_assigned
                && source.selected
                && source.focusable
                && !source.disabled;
            focus_assigned |= focused;
            surface.push(index as u64 + 1, hub_node(source), focused);
        }
        surface
    }

    pub fn is_active(&self) -> bool {
        self.presentation.is_some()
    }

    pub fn set_presentation(&mut self, presentation: Option<HubControllerPresentation>) {
        self.presentation = presentation;
    }

    pub fn hit_test(
        &self,
        mouse_x: f32,
        mouse_y: f32,
        dimensions: (f32, f32, f32),
    ) -> Option<ConnectionHubHit> {
        if let Some(editor) = self
            .presentation
            .as_ref()
            .and_then(|p| p.profile_editor.as_ref())
        {
            return Some(profiles::hit_test(editor, mouse_x, mouse_y, dimensions));
        }
        if let Some(editor) = self
            .presentation
            .as_ref()
            .and_then(|p| p.credential_editor.as_ref())
        {
            return Some(credentials::hit_test(editor, mouse_x, mouse_y, dimensions));
        }
        let presentation = self.presentation.as_ref()?;
        let layout = Self::layout(presentation, dimensions);
        if presentation.literal_destination.is_some() {
            if layout.close.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::CancelLiteralDestination);
            }
        } else if !presentation.ssh_picker {
            let (
                connections_tab,
                workspaces_tab,
                providers_tab,
                credentials_tab,
                profiles_tab,
            ) = hub_tabs(&layout);
            if connections_tab.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::OpenConnections);
            }
            if workspaces_tab.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::OpenWorkspaces);
            }
            if providers_tab.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::OpenProviders);
            }
            if profiles_tab.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::OpenProfiles);
            }
            if credentials_tab.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::OpenCredentials);
            }
            if layout.close.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::Close);
            }
        }
        if layout.close.contains(mouse_x, mouse_y) {
            return Some(ConnectionHubHit::Close);
        }
        if matches!(
            presentation.view.route,
            HubRoute::Providers | HubRoute::ProviderReview
        ) {
            let provider = provider_layout(presentation, &layout);
            if provider
                .back
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
            {
                return Some(ConnectionHubHit::BackToProviders);
            }
            if presentation.view.route == HubRoute::Providers {
                for (visible_index, row) in provider.rows.iter().enumerate() {
                    if row.contains(mouse_x, mouse_y) {
                        let visible_index = provider.row_start + visible_index;
                        return Some(ConnectionHubHit::SelectProvider { visible_index });
                    }
                }
            }
            if provider
                .primary
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
            {
                return Some(if presentation.view.route == HubRoute::Providers {
                    ConnectionHubHit::ReviewProvider
                } else {
                    ConnectionHubHit::Inert
                });
            }
            if provider.panel.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::Inert);
            }
        }
        if matches!(
            presentation.view.route,
            HubRoute::Workspaces | HubRoute::WorkspaceReview
        ) {
            let workspace = workspace_layout(presentation, &layout);
            if workspace
                .back
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
            {
                return Some(ConnectionHubHit::BackToWorkspaces);
            }
            if presentation.view.route == HubRoute::Workspaces {
                for (visible_index, row) in workspace.rows.iter().enumerate() {
                    if row.contains(mouse_x, mouse_y) {
                        let visible_index = workspace.row_start + visible_index;
                        return Some(ConnectionHubHit::SelectWorkspace { visible_index });
                    }
                }
            }
            if workspace
                .primary
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
            {
                return Some(if presentation.view.route == HubRoute::Workspaces {
                    ConnectionHubHit::ReviewWorkspace
                } else {
                    ConnectionHubHit::Inert
                });
            }
            if workspace.panel.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::Inert);
            }
        }
        if layout.overlay_panel.is_some() {
            if presentation.scan_notes.is_some() {
                // The notes panel is read only: its Close button leaves it, and
                // the rest of the card is inert under it.
                return Some(
                    if layout
                        .notes_close
                        .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
                    {
                        ConnectionHubHit::CloseScanNotes
                    } else {
                        ConnectionHubHit::Inert
                    },
                );
            }
            if presentation.literal_destination.is_some() {
                if layout
                    .literal_destination_field
                    .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
                {
                    return Some(ConnectionHubHit::LiteralDestinationField);
                }
                if layout
                    .literal_user_field
                    .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
                {
                    return Some(ConnectionHubHit::LiteralUserField);
                }
                if layout
                    .literal_port_field
                    .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
                {
                    return Some(ConnectionHubHit::LiteralPortField);
                }
                if layout
                    .overlay_confirm
                    .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
                {
                    return Some(if presentation.literal_destination_valid {
                        ConnectionHubHit::ConfirmLiteralDestination
                    } else {
                        ConnectionHubHit::Inert
                    });
                }
                if layout
                    .overlay_cancel
                    .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
                {
                    return Some(ConnectionHubHit::CancelLiteralDestination);
                }
                return Some(ConnectionHubHit::Inert);
            }
            if layout
                .overlay_confirm
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
            {
                return Some(ConnectionHubHit::ConfirmMetadataChange);
            }
            if layout
                .overlay_cancel
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
            {
                return Some(ConnectionHubHit::CancelOverlay);
            }
            return Some(ConnectionHubHit::Inert);
        }
        if layout
            .connection_review_back
            .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::BackToResults);
        }
        if presentation.direct_openssh_review.is_some()
            && layout
                .connection_review_insert
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::InsertCommand);
        }
        if presentation.direct_openssh_review.is_some()
            && layout
                .connection_review_copy
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::CopyCommand);
        }
        let (approval_enabled, allow_session_enabled) = presentation
            .direct_openssh_review
            .as_ref()
            .map_or((false, false), |review| {
                (review.approval_action_enabled, review.allow_session_enabled)
            });
        if approval_enabled
            && layout
                .connection_review_primary
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::ApproveOnce);
        }
        if approval_enabled
            && allow_session_enabled
            && layout
                .connection_review_session
                .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::ApproveSession);
        }
        if layout
            .connection_review_deny
            .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::DenyManagedLaunch);
        }
        if layout.connection_review_panel.is_some() {
            return Some(ConnectionHubHit::Inert);
        }
        if literal_entry_action_visible(presentation)
            && layout.review_host.contains(mouse_x, mouse_y)
        {
            return Some(ConnectionHubHit::BeginLiteralDestination);
        }
        if layout.review_files.contains(mouse_x, mouse_y) {
            return Some(ConnectionHubHit::ReviewFiles);
        }
        if let Some((request, rect)) = layout.confirm_scan {
            if rect.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::ConfirmReviewedScan { request });
            }
        }
        if layout
            .cancel_scan
            .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::CancelReviewedScan);
        }
        if layout
            .rescan
            .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::RescanFiles);
        }
        if layout
            .notes_button
            .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::OpenScanNotes);
        }
        if layout.catalog_chrome_visible {
            if layout.search.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::Search);
            }
            for (index, filter) in layout.filters.iter().enumerate() {
                if index == 4 && !filters_are_active(presentation) {
                    continue;
                }
                if filter.contains(mouse_x, mouse_y) {
                    let hit = match index {
                        0 if presentation.ssh_picker => ConnectionHubHit::Inert,
                        0 => ConnectionHubHit::CycleGrouping,
                        1 => ConnectionHubHit::ToggleFavoritesFilter,
                        2 => ConnectionHubHit::ToggleRecentFilter,
                        3 => ConnectionHubHit::CycleSourceFilter,
                        4 => ConnectionHubHit::ClearFilters,
                        _ => continue,
                    };
                    return Some(hit);
                }
            }
        }
        if layout
            .review_panel
            .is_some_and(|panel| panel.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::Inert);
        }
        if layout
            .edit_tags
            .is_some_and(|rect| rect.contains(mouse_x, mouse_y))
        {
            return Some(ConnectionHubHit::BeginTagEditor);
        }
        for (visible_index, (row, favorite)) in layout.rows.iter().enumerate() {
            let visible_index = layout.row_start + visible_index;
            if favorite.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::ToggleFavorite { visible_index });
            }
            if row.contains(mouse_x, mouse_y) {
                return Some(ConnectionHubHit::SelectRow { visible_index });
            }
        }
        Some(ConnectionHubHit::Inert)
    }

    pub(crate) fn render(
        &self,
        sugarloaf: &mut Sugarloaf,
        dimensions: (f32, f32, f32),
        theme: &UiTheme,
    ) {
        let Some(presentation) = self.presentation.as_ref() else {
            return;
        };
        if let Some(editor) = &presentation.profile_editor {
            profiles::render(
                editor,
                presentation.ime_preedit.as_deref(),
                sugarloaf,
                dimensions,
                theme,
            );
            return;
        }
        if let Some(editor) = &presentation.credential_editor {
            credentials::render(
                editor,
                presentation.ime_preedit.as_deref(),
                sugarloaf,
                dimensions,
                theme,
            );
            return;
        }
        let layout = Self::layout(presentation, dimensions);
        sugarloaf.begin_modal_layer();
        rounded(sugarloaf, layout.card, theme.border, CARD_RADIUS);
        rounded(
            sugarloaf,
            inset(layout.card, 1.0),
            if presentation.view.reduced_transparency {
                theme.background
            } else {
                [
                    theme.background[0],
                    theme.background[1],
                    theme.background[2],
                    0.98,
                ]
            },
            13.0,
        );

        let title = text(18.0, color_u8(theme.text), true);
        let body = text(13.0, color_u8(theme.text), false);
        let small = text(11.0, color_u8(theme.muted_text), false);
        let label = text(12.0, color_u8(theme.text), false);
        let operation_status = operation_status(presentation);
        let left = layout.card.x + if layout.compact { 14.0 } else { 22.0 };

        let brand = Rect {
            x: left,
            y: layout.card.y + 16.0,
            width: 32.0,
            height: 32.0,
        };
        let header_end =
            if presentation.literal_destination.is_some() || presentation.ssh_picker {
                layout.close.x
            } else {
                hub_tabs(&layout).4.x
            };
        if header_end - left >= 36.0 {
            rounded(sugarloaf, brand, theme.raised, 9.0);
            draw_hub_icon(
                sugarloaf,
                HubIcon::Connections,
                brand.x + 5.0,
                brand.y + 5.0,
                theme.accent,
                theme.raised,
            );
        }
        let hub_title = if presentation.ssh_picker {
            "Connect…"
        } else if header_end - left < 200.0 {
            "Hub"
        } else {
            "Connection Hub"
        };
        if header_end - left >= 86.0 {
            sugarloaf.text_mut().draw(
                left + 42.0,
                layout.card.y + 17.0,
                hub_title,
                &title,
            );
        }
        if layout.card.width >= 650.0
            && layout.setup_panel.is_none()
            && header_end - left >= 220.0
        {
            let subtitle = if presentation.ssh_picker {
                "Uses system OpenSSH"
            } else if presentation.view.route == HubRoute::Review {
                "Connection review"
            } else if presentation.view.route == HubRoute::Workspaces {
                "Saved environments"
            } else if presentation.view.route == HubRoute::WorkspaceReview {
                "Workspace restore review"
            } else if presentation.view.route == HubRoute::Providers {
                "Cloud and cluster contexts"
            } else if presentation.view.route == HubRoute::ProviderReview {
                "Provider context review"
            } else if presentation.literal_destination.is_some() {
                "Direct SSH host"
            } else {
                "SSH inventory"
            };
            sugarloaf.text_mut().draw(
                left + 48.0,
                layout.card.y + 42.0,
                subtitle,
                &small,
            );
        }

        if presentation.literal_destination.is_none() && !presentation.ssh_picker {
            let (
                connections_tab,
                workspaces_tab,
                providers_tab,
                credentials_tab,
                profiles_tab,
            ) = hub_tabs(&layout);
            let connections_active = matches!(
                presentation.view.route,
                HubRoute::Results | HubRoute::Review | HubRoute::RecipePlanner
            );
            section_tab(
                sugarloaf,
                connections_tab,
                if tabs_show_labels(&layout) {
                    "Connections"
                } else {
                    ""
                },
                "C",
                connections_active,
                &label,
                theme,
            );
            section_tab(
                sugarloaf,
                workspaces_tab,
                if tabs_show_labels(&layout) {
                    "Workspaces"
                } else {
                    ""
                },
                "W",
                matches!(
                    presentation.view.route,
                    HubRoute::Workspaces | HubRoute::WorkspaceReview
                ),
                &label,
                theme,
            );
            section_tab(
                sugarloaf,
                providers_tab,
                if tabs_show_labels(&layout) {
                    "Providers"
                } else {
                    ""
                },
                "P",
                matches!(
                    presentation.view.route,
                    HubRoute::Providers | HubRoute::ProviderReview
                ),
                &label,
                theme,
            );
            close_button(sugarloaf, layout.close, &label, theme);
            section_tab(
                sugarloaf,
                credentials_tab,
                if tabs_show_labels(&layout) {
                    "Vaults"
                } else {
                    ""
                },
                "K",
                false,
                &label,
                theme,
            );
            section_tab(
                sugarloaf,
                profiles_tab,
                if tabs_show_labels(&layout) {
                    "Saved"
                } else {
                    ""
                },
                "N",
                false,
                &label,
                theme,
            );
        } else {
            close_button(sugarloaf, layout.close, &label, theme);
        }

        if matches!(
            presentation.view.route,
            HubRoute::Providers | HubRoute::ProviderReview
        ) {
            render_provider_surface(
                sugarloaf,
                presentation,
                &layout,
                &body,
                &small,
                &label,
                theme,
            );
            render_status_footer(
                sugarloaf,
                presentation,
                &layout,
                left,
                &operation_status,
                &small,
                theme,
            );
            sugarloaf.end_modal_layer();
            return;
        }
        if matches!(
            presentation.view.route,
            HubRoute::Workspaces | HubRoute::WorkspaceReview
        ) {
            render_workspace_surface(
                sugarloaf,
                presentation,
                &layout,
                &body,
                &small,
                &label,
                theme,
            );
            render_status_footer(
                sugarloaf,
                presentation,
                &layout,
                left,
                &operation_status,
                &small,
                theme,
            );
            sugarloaf.end_modal_layer();
            return;
        }

        if layout.catalog_chrome_visible {
            rounded(sugarloaf, layout.search, theme.surface, 8.0);
            draw_hub_icon(
                sugarloaf,
                HubIcon::Search,
                layout.search.x + 11.0,
                layout.search.y + 8.0,
                theme.accent,
                theme.surface,
            );
            let query = if let (None, Some(preedit)) = (
                &presentation.tag_editor,
                presentation.ime_preedit.as_deref(),
            ) {
                format!("{}{}", presentation.query, preedit)
            } else if presentation.query.is_empty() {
                "Search connections".to_owned()
            } else {
                presentation.query.clone()
            };
            sugarloaf.text_mut().draw(
                layout.search.x + 40.0,
                layout.search.y + 10.0,
                &query,
                &body,
            );
            action_button_with_shortcut(
                sugarloaf,
                layout.review_host,
                (
                    if layout.compact { "Host" } else { "Enter host" },
                    Some("L"),
                ),
                HubIcon::Connections,
                theme.raised,
                theme.accent,
                HubControlStyle {
                    options: &label,
                    theme,
                },
            );
            action_button_with_shortcut(
                sugarloaf,
                layout.review_files,
                (
                    if layout.compact {
                        "Files"
                    } else {
                        "Choose files"
                    },
                    Some("F"),
                ),
                HubIcon::FolderAdd,
                theme.raised,
                theme.text,
                HubControlStyle {
                    options: &label,
                    theme,
                },
            );

            let grouping = grouping_label(presentation.catalog_query.grouping);
            let source = source_label(presentation.catalog_query.source);
            let filter_labels = if layout.compact {
                [
                    grouping.to_owned(),
                    "Favorites".to_owned(),
                    "Recent".to_owned(),
                    source.to_owned(),
                    "Clear".to_owned(),
                ]
            } else {
                [
                    format!("Grouped: {grouping}"),
                    "Favorites".to_owned(),
                    "Recent".to_owned(),
                    format!("Source: {source}"),
                    "Clear".to_owned(),
                ]
            };
            let filter_active = [
                presentation.catalog_query.grouping != HubCatalogGrouping::None,
                presentation.catalog_query.favorites_only,
                presentation.catalog_query.recent_only,
                presentation.catalog_query.source.is_some(),
                filters_are_active(presentation),
            ];
            let filter_icons = [
                HubIcon::Group,
                HubIcon::Favorite,
                HubIcon::Recent,
                HubIcon::Source,
                HubIcon::Clear,
            ];
            let filter_colors = [
                theme.purple,
                theme.warning,
                theme.success,
                theme.accent,
                theme.warning,
            ];
            for (index, rect) in layout.filters.iter().copied().enumerate() {
                if index == 4 && !filters_are_active(presentation) {
                    continue;
                }
                if index == 0 && presentation.ssh_picker {
                    sugarloaf.text_mut().draw(
                        rect.x + 4.0,
                        rect.y + 10.0,
                        "Recent first",
                        &small,
                    );
                    continue;
                }
                filter_button(
                    sugarloaf,
                    rect,
                    &filter_labels[index],
                    filter_icons[index],
                    filter_colors[index],
                    filter_active[index],
                    HubControlStyle {
                        options: &small,
                        theme,
                    },
                );
            }
        } else if presentation.view.route == HubRoute::Results
            && layout.setup_panel.is_none()
            && presentation.literal_destination.is_none()
        {
            action_button_with_shortcut(
                sugarloaf,
                layout.review_host,
                ("Enter host", Some("L")),
                HubIcon::Connections,
                theme.raised,
                theme.accent,
                HubControlStyle {
                    options: &label,
                    theme,
                },
            );
            action_button_with_shortcut(
                sugarloaf,
                layout.review_files,
                ("Choose different files", Some("F")),
                HubIcon::FolderAdd,
                theme.raised,
                theme.accent,
                HubControlStyle {
                    options: &label,
                    theme,
                },
            );
        }

        if let Some((_, rect)) = layout.confirm_scan {
            action_button(
                sugarloaf,
                rect,
                "Scan selected files",
                HubIcon::Status,
                theme.raised,
                theme.text,
                HubControlStyle {
                    options: &label,
                    theme,
                },
            );
        }
        if let Some(rect) = layout.cancel_scan {
            button(sugarloaf, rect, "Cancel", false, &label, theme);
        }

        for ((visible_index, row), &(row_rect, favorite_rect)) in presentation
            .view
            .rows
            .iter()
            .enumerate()
            .skip(layout.row_start)
            .zip(&layout.rows)
        {
            rounded(
                sugarloaf,
                row_rect,
                if row.selected {
                    theme.raised
                } else {
                    theme.surface
                },
                7.0,
            );
            let group = presentation
                .row_group_labels
                .get(visible_index)
                .and_then(Option::as_deref);
            if let Some(group) = group {
                let value = format!("{} group", truncated(group, 46));
                sugarloaf.text_mut().draw(
                    row_rect.x + 12.0,
                    row_rect.y + 5.0,
                    &value,
                    &small,
                );
            }
            let name = truncated(&row.display_name, if layout.compact { 24 } else { 40 });
            let name_y = if group.is_some() { 22.0 } else { 8.0 };
            sugarloaf.text_mut().draw(
                row_rect.x + 12.0,
                row_rect.y + name_y,
                &name,
                &label,
            );
            if !layout.compact {
                let detail = format!(
                    "{} · {} · {}",
                    row.provider_label,
                    row.environment,
                    truncated(&row.target, 42)
                );
                sugarloaf.text_mut().draw(
                    row_rect.x + 12.0,
                    row_rect.y + if group.is_some() { 42.0 } else { 29.0 },
                    &detail,
                    &small,
                );
            }
            draw_hub_icon(
                sugarloaf,
                HubIcon::Favorite,
                favorite_rect.x + 6.0,
                favorite_rect.y + (favorite_rect.height - 22.0) * 0.5,
                if row.favorite {
                    theme.warning
                } else {
                    theme.accent
                },
                if row.selected {
                    theme.raised
                } else {
                    theme.surface
                },
            );
        }

        if let (Some(inspector), Some(entry)) =
            (layout.inspector, presentation.selected_entry.as_ref())
        {
            rounded(sugarloaf, inspector, theme.surface, 8.0);
            sugarloaf.text_mut().draw(
                inspector.x + 14.0,
                inspector.y + 14.0,
                "Public details",
                &label,
            );
            let details = [
                format!("Target  {}", truncated(&entry.summary.target, 44)),
                format!("Identity  {}", truncated(&entry.summary.identity, 44)),
                format!("Environment  {}", truncated(&entry.summary.environment, 32)),
                format!("Source  {}", entry.source.label()),
                format!("Revision  {}", entry.source_revision),
                format!(
                    "Tags  {}",
                    if entry.tags.is_empty() {
                        "None".into()
                    } else {
                        truncated(&entry.tags.join(", "), 48)
                    }
                ),
            ];
            for (index, detail) in details.iter().enumerate() {
                sugarloaf.text_mut().draw(
                    inspector.x + 14.0,
                    inspector.y + 42.0 + index as f32 * 24.0,
                    detail,
                    &body,
                );
            }
            if let Some(edit_tags) = layout.edit_tags {
                button(
                    sugarloaf,
                    edit_tags,
                    "Edit public tags (T)",
                    false,
                    &label,
                    theme,
                );
            }
            sugarloaf.text_mut().draw(
                inspector.x + 14.0,
                inspector.y + inspector.height - 42.0,
                "Browsing only · connection stays closed",
                &small,
            );
        }

        if let Some(panel) = layout.connection_review_panel {
            render_connection_review(sugarloaf, panel, &layout, presentation, theme);
        }

        if let Some(panel) = layout.setup_panel {
            render_setup_state(
                sugarloaf,
                panel,
                [layout.review_host, layout.review_files],
                presentation,
                &operation_status,
                layout.compact,
                theme,
            );
        } else if presentation.view.rows.is_empty()
            && layout.review_panel.is_none()
            && layout.overlay_panel.is_none()
        {
            let heading = match presentation.view.content_state {
                HubContentState::FilteredEmpty => "No connections match these filters",
                HubContentState::Loading => "Preparing your local inventory",
                HubContentState::Error => "Connection inventory is unavailable",
                _ => "No SSH hosts yet",
            };
            sugarloaf.text_mut().draw(
                layout.filters[0].x,
                layout.filters[0].y + 48.0,
                heading,
                &label,
            );
            sugarloaf.text_mut().draw(
                layout.filters[0].x,
                layout.filters[0].y + 75.0,
                &truncated(&operation_status, if layout.compact { 58 } else { 110 }),
                &body,
            );
        }

        if let (Some(panel), GrantReviewState::Ready { ref files, .. }) =
            (layout.review_panel, &presentation.grant_review)
        {
            render_grant_review(
                sugarloaf,
                panel,
                files,
                presentation.grant_review_offset,
                theme,
            );
        }

        if let Some(panel) = layout.overlay_panel {
            if let (
                Some(value),
                Some(user),
                Some(port),
                Some(host_field),
                Some(user_field),
                Some(port_field),
            ) = (
                presentation.literal_destination.as_deref(),
                presentation.literal_user.as_deref(),
                presentation.literal_port.as_deref(),
                layout.literal_destination_field,
                layout.literal_user_field,
                layout.literal_port_field,
            ) {
                render_literal_destination_editor(
                    sugarloaf,
                    panel,
                    [host_field, user_field, port_field],
                    [value, user, port],
                    LiteralEditorFeedback {
                        ime_preedit: presentation.ime_preedit.as_deref(),
                        diagnostic: presentation.literal_destination_diagnostic,
                    },
                    &presentation.view.focus,
                    theme,
                );
            } else if let Some(value) = presentation.tag_editor.as_deref() {
                render_tag_editor(
                    sugarloaf,
                    panel,
                    value,
                    presentation.ime_preedit.as_deref(),
                    presentation.view.live_announcement.as_deref(),
                    theme,
                );
            } else if let Some(review) = presentation.metadata_review.as_ref() {
                render_metadata_review(sugarloaf, panel, review, theme);
            } else if let Some(notes) = presentation.scan_notes.as_deref() {
                render_scan_notes(
                    sugarloaf,
                    panel,
                    notes,
                    presentation.scan_notes_cursor,
                    theme,
                );
            }
            if let Some(close) = layout.notes_close {
                button(sugarloaf, close, "Close", false, &label, theme);
            }
            if let Some(confirm) = layout.overlay_confirm {
                let (caption, disabled) = if presentation.literal_destination.is_some() {
                    ("Review", !presentation.literal_destination_valid)
                } else if presentation.tag_editor.is_some() {
                    ("Review change", false)
                } else {
                    ("Save reviewed change", false)
                };
                button(sugarloaf, confirm, caption, disabled, &label, theme);
            }
            if let Some(cancel) = layout.overlay_cancel {
                button(sugarloaf, cancel, "Cancel", false, &label, theme);
            }
        }

        if layout.setup_panel.is_none() && presentation.literal_destination.is_none() {
            render_status_footer(
                sugarloaf,
                presentation,
                &layout,
                left,
                &operation_status,
                &small,
                theme,
            );
        }
        sugarloaf.end_modal_layer();
    }
    fn layout(
        presentation: &HubControllerPresentation,
        dimensions: (f32, f32, f32),
    ) -> Layout {
        let viewport = Viewport::from_physical(dimensions.0, dimensions.1, dimensions.2);
        let margin = if viewport.width < 420.0 || viewport.height < 320.0 {
            6.0
        } else {
            18.0
        };
        let catalog_chrome_visible = catalog_chrome_visible(presentation);
        let literal_entry_active = presentation.literal_destination.is_some();
        let overlay_active = presentation.metadata_review.is_some()
            || presentation.tag_editor.is_some()
            || presentation.scan_notes.is_some()
            || literal_entry_active;
        let review_ready =
            matches!(presentation.grant_review, GrantReviewState::Ready { .. });
        let connection_review_active = presentation.view.route == HubRoute::Review
            && !review_ready
            && !overlay_active;
        let simple_state = !catalog_chrome_visible
            && !review_ready
            && !overlay_active
            && !connection_review_active;
        let maximum_width: f32 = if literal_entry_active {
            LITERAL_CARD_MAX_WIDTH
        } else if connection_review_active {
            920.0
        } else if simple_state {
            SETUP_CARD_MAX_WIDTH
        } else {
            1100.0
        };
        let maximum_height: f32 = if literal_entry_active {
            LITERAL_CARD_MAX_HEIGHT
        } else if connection_review_active {
            620.0
        } else if simple_state {
            SETUP_CARD_MAX_HEIGHT
        } else {
            760.0
        };
        let width = maximum_width.min((viewport.width - margin * 2.0).max(1.0));
        let height = maximum_height.min((viewport.height - margin * 2.0).max(1.0));
        let card = Rect {
            x: ((viewport.width - width) * 0.5).max(0.0),
            y: ((viewport.height - height) * 0.5).max(0.0),
            width,
            height,
        };
        let compact = presentation.view.layout == HubLayout::Narrow || width < 650.0;
        let gap = if compact { 7.0 } else { 10.0 };
        let inner = if compact { 12.0 } else { 20.0 };
        let close = bounded_to(
            Rect {
                x: card.x + card.width - inner - 40.0,
                y: card.y + 12.0,
                width: 40.0,
                height: 40.0,
            },
            card,
        );
        let setup_panel = (simple_state && presentation.view.route == HubRoute::Results)
            .then(|| {
                bounded_to(
                    Rect {
                        x: card.x + inner,
                        y: card.y + 66.0,
                        width: (card.width - inner * 2.0).max(1.0),
                        height: (card.height - 82.0).max(1.0),
                    },
                    card,
                )
            });
        let action_width = if compact { 142.0 } else { 174.0 };
        let review_files = if let Some(panel) = setup_panel {
            let width = 234.0_f32.min((panel.width - 24.0).max(1.0));
            bounded_to(
                Rect {
                    x: panel.x + (panel.width - width) * 0.5,
                    y: panel.y + (panel.height - 64.0).max(2.0),
                    width,
                    height: 44.0,
                },
                panel,
            )
        } else {
            bounded_to(
                Rect {
                    x: card.x + card.width - inner - action_width,
                    y: card.y + 78.0,
                    width: action_width,
                    height: 40.0,
                },
                card,
            )
        };
        let review_host = if let Some(panel) = setup_panel {
            let total_width = (panel.width - 24.0).clamp(1.0, 480.0);
            let width = ((total_width - gap) * 0.5).max(1.0);
            bounded_to(
                Rect {
                    x: panel.x + (panel.width - total_width) * 0.5,
                    y: review_files.y,
                    width,
                    height: review_files.height,
                },
                panel,
            )
        } else {
            bounded_to(
                Rect {
                    x: review_files.x - gap - action_width,
                    y: review_files.y,
                    width: action_width,
                    height: review_files.height,
                },
                card,
            )
        };
        let review_files = if setup_panel.is_some() {
            bounded_to(
                Rect {
                    x: review_host.x + review_host.width + gap,
                    y: review_host.y,
                    width: review_host.width,
                    height: review_host.height,
                },
                setup_panel.unwrap_or(card),
            )
        } else {
            review_files
        };
        let search = bounded_to(
            Rect {
                x: card.x + inner,
                y: card.y + 78.0,
                width: (review_host.x - gap - (card.x + inner)).max(1.0),
                height: 40.0,
            },
            card,
        );
        let filter_gap = if compact { 3.0 } else { 6.0 };
        let filter_width = ((card.width - inner * 2.0 - filter_gap * 4.0) / 5.0).max(1.0);
        let filters = std::array::from_fn(|index| {
            bounded_to(
                Rect {
                    x: card.x + inner + index as f32 * (filter_width + filter_gap),
                    y: card.y + 126.0,
                    width: filter_width,
                    height: 32.0,
                },
                card,
            )
        });
        let confirm_scan = match presentation.grant_review {
            GrantReviewState::Ready { request, .. } => Some((
                request,
                bounded_to(
                    Rect {
                        x: card.x + inner,
                        y: card.y + 130.0,
                        width: (card.width - inner * 2.0).min(210.0),
                        height: 36.0,
                    },
                    card,
                ),
            )),
            _ => None,
        };
        let cancel_scan = confirm_scan.map(|(_, confirm)| {
            bounded_to(
                Rect {
                    x: confirm.x + confirm.width + gap,
                    y: confirm.y,
                    width: if compact { 92.0 } else { 112.0 },
                    height: confirm.height,
                },
                card,
            )
        });
        // "Scan again" sits at the right end of the status footer's first line,
        // which is drawn only when no setup panel or host entry replaces it.
        let rescan = (presentation.rescan_file_count > 0
            && setup_panel.is_none()
            && !literal_entry_active
            && !overlay_active
            && !presentation.ssh_picker
            && confirm_scan.is_none()
            && presentation.view.route == HubRoute::Results)
            .then(|| rescan_button_rect(status_footer_rect(card, compact), compact));
        // "Scan notes" sits just left of "Scan again" on the same line, or at the
        // right end when there is nothing to scan again.
        let notes_button = (presentation.scan_note_count > 0
            && setup_panel.is_none()
            && !literal_entry_active
            && !overlay_active
            && !presentation.ssh_picker
            && confirm_scan.is_none()
            && presentation.view.route == HubRoute::Results)
            .then(|| {
                notes_button_rect(
                    status_footer_rect(card, compact),
                    compact,
                    rescan.map(|rescan| rescan.width + 8.0).unwrap_or(0.0),
                    presentation.scan_note_count,
                )
            });
        let rows_top = card.y
            + if confirm_scan.is_some() {
                176.0
            } else if catalog_chrome_visible {
                168.0
            } else {
                84.0
            };
        let inspector_width = if catalog_chrome_visible
            && confirm_scan.is_none()
            && !overlay_active
            && presentation.view.inspector_visible
        {
            (card.width * 0.31)
                .max(240.0)
                .min((card.width - inner * 2.0).max(1.0))
        } else {
            0.0
        };
        let list_width = (card.width
            - inner * 2.0
            - inspector_width
            - if inspector_width > 0.0 { gap } else { 0.0 })
        .max(1.0);
        let row_height = if presentation.row_group_labels.iter().any(Option::is_some) {
            if compact {
                56.0
            } else {
                64.0
            }
        } else if compact {
            44.0
        } else {
            52.0
        };
        let rows_bottom = card.y + card.height - 68.0;
        let review_panel = confirm_scan.map(|_| {
            bounded_to(
                Rect {
                    x: card.x + inner,
                    y: rows_top,
                    width: (card.width - inner * 2.0).max(1.0),
                    height: (rows_bottom - rows_top).max(1.0),
                },
                card,
            )
        });
        let overlay_panel = overlay_active.then(|| {
            if literal_entry_active && card.width >= 280.0 && card.height >= 220.0 {
                let panel_inset = if compact { 8.0 } else { 20.0 };
                let top = card.y + 66.0;
                let available = (card.height - 84.0).max(1.0);
                let desired_height: f32 = if compact { 278.0 } else { 244.0 };
                let height = desired_height.min(available);
                bounded_to(
                    Rect {
                        x: card.x + panel_inset,
                        y: top + (available - height) * 0.5,
                        width: (card.width - panel_inset * 2.0).max(1.0),
                        height,
                    },
                    card,
                )
            } else if card.height < 180.0 {
                inset(card, 1.0)
            } else {
                bounded_to(
                    Rect {
                        x: card.x + inner,
                        y: rows_top,
                        width: (card.width - inner * 2.0).max(1.0),
                        height: (rows_bottom - rows_top).max(1.0),
                    },
                    card,
                )
            }
        });
        let literal_destination_field = overlay_panel
            .filter(|_| presentation.literal_destination.is_some())
            .map(|panel| {
                let stacked = panel.width < 560.0 && panel.height >= 210.0;
                bounded_to(
                    Rect {
                        x: panel.x + 14.0,
                        y: panel.y + if panel.height < 180.0 { 2.0 } else { 82.0 },
                        width: if stacked {
                            (panel.width - 28.0).max(1.0)
                        } else {
                            ((panel.width - 40.0) * 0.5).max(1.0)
                        },
                        height: if panel.height < 180.0 {
                            (panel.height - 50.0).max(1.0)
                        } else {
                            42.0
                        },
                    },
                    panel,
                )
            });
        let literal_user_field =
            literal_destination_field
                .zip(overlay_panel)
                .map(|(destination, panel)| {
                    let stacked = panel.width < 560.0 && panel.height >= 210.0;
                    bounded_to(
                        Rect {
                            x: if stacked {
                                panel.x + 14.0
                            } else {
                                destination.x + destination.width + 6.0
                            },
                            y: if stacked {
                                destination.y + destination.height + 24.0
                            } else {
                                destination.y
                            },
                            width: if stacked {
                                ((panel.width - 34.0) * 0.64).max(1.0)
                            } else {
                                ((panel.width - 40.0) * 0.28).max(1.0)
                            },
                            height: destination.height,
                        },
                        panel,
                    )
                });
        let literal_port_field =
            literal_user_field.zip(overlay_panel).map(|(user, panel)| {
                bounded_to(
                    Rect {
                        x: user.x + user.width + 6.0,
                        y: user.y,
                        width: (panel.x + panel.width
                            - 14.0
                            - (user.x + user.width + 6.0))
                            .max(1.0),
                        height: user.height,
                    },
                    panel,
                )
            });
        let overlay_confirm = overlay_panel
            .filter(|_| presentation.scan_notes.is_none())
            .map(|panel| {
                let comfortable_literal = literal_entry_active && panel.height >= 180.0;
                let desired_confirm = if literal_entry_active {
                    if compact {
                        132.0
                    } else {
                        144.0
                    }
                } else if compact {
                    122.0
                } else {
                    156.0
                };
                let desired_cancel = if literal_entry_active {
                    108.0
                } else if compact {
                    86.0
                } else {
                    110.0
                };
                let available = (panel.width - 28.0 - gap).max(2.0);
                let width = if available >= desired_confirm + desired_cancel {
                    desired_confirm
                } else {
                    (available * 0.5).max(1.0)
                };
                bounded_to(
                    Rect {
                        x: panel.x + 14.0,
                        y: panel.y + panel.height
                            - if comfortable_literal { 54.0 } else { 48.0 },
                        width,
                        height: if comfortable_literal { 40.0 } else { 34.0 },
                    },
                    panel,
                )
            });
        let overlay_cancel =
            overlay_confirm.zip(overlay_panel).map(|(confirm, panel)| {
                let desired_confirm = if literal_entry_active {
                    if compact {
                        132.0
                    } else {
                        144.0
                    }
                } else if compact {
                    122.0
                } else {
                    156.0
                };
                let desired_cancel = if literal_entry_active {
                    108.0
                } else if compact {
                    86.0
                } else {
                    110.0
                };
                let available = (panel.width - 28.0 - gap).max(2.0);
                let width = if available >= desired_confirm + desired_cancel {
                    desired_cancel
                } else {
                    (available - confirm.width).max(1.0)
                };
                bounded_to(
                    Rect {
                        x: confirm.x + confirm.width + gap,
                        y: confirm.y,
                        width,
                        height: confirm.height,
                    },
                    panel,
                )
            });
        // The notes panel has one button: the way out, where the other
        // overlays put their first action.
        let notes_close = overlay_panel
            .filter(|_| presentation.scan_notes.is_some())
            .map(|panel| {
                bounded_to(
                    Rect {
                        x: panel.x + 14.0,
                        y: panel.y + panel.height - 48.0,
                        width: if compact { 86.0 } else { 110.0 },
                        height: 34.0,
                    },
                    panel,
                )
            });
        // Text batches outlive background quads in the renderer. Omit covered
        // catalog rows entirely so their glyphs cannot paint over an editor or
        // the connection review, and so a click there cannot reach them.
        let visible_rows = if overlay_active || connection_review_active {
            0
        } else {
            presentation.view.rows.len()
        };
        let mut rows = Vec::with_capacity(visible_rows);
        for index in 0..visible_rows {
            let y = rows_top + index as f32 * (row_height + 5.0);
            if y + row_height > rows_bottom {
                break;
            }
            let row = Rect {
                x: card.x + inner,
                y,
                width: list_width,
                height: row_height,
            };
            let favorite = Rect {
                x: row.x + row.width - 40.0,
                y: row.y + 5.0,
                width: 34.0,
                height: row.height - 10.0,
            };
            rows.push((row, favorite));
        }
        let row_start = focused_row_start(
            presentation.view.rows.len(),
            rows.len(),
            presentation.view.rows.iter().position(|row| row.selected),
        );
        let inspector = (inspector_width > 0.0).then_some(bounded_to(
            Rect {
                x: card.x + card.width - inner - inspector_width,
                y: rows_top,
                width: inspector_width,
                height: (rows_bottom - rows_top).max(1.0),
            },
            card,
        ));
        let edit_tags = inspector.map(|panel| {
            bounded_to(
                Rect {
                    x: panel.x + 14.0,
                    y: panel.y + panel.height - 82.0,
                    width: (panel.width - 28.0).max(1.0),
                    height: 32.0,
                },
                panel,
            )
        });
        let connection_review_back = connection_review_active.then(|| {
            let tiny = card.height < 360.0;
            bounded_to(
                Rect {
                    x: card.x + inner,
                    y: card.y + if tiny { 60.0 } else { 78.0 },
                    width: 112.0,
                    height: if tiny { 28.0 } else { 36.0 },
                },
                card,
            )
        });
        let connection_review_panel = connection_review_active.then(|| {
            let tiny = card.height < 360.0;
            let top = if tiny { 92.0 } else { 126.0 };
            bounded_to(
                Rect {
                    x: card.x + inner,
                    y: card.y + top,
                    width: (card.width - inner * 2.0).max(1.0),
                    height: (card.height - top - if tiny { 52.0 } else { 58.0 }).max(1.0),
                },
                card,
            )
        });
        // One action row of five equal targets. Putting the reviewed command at
        // your own prompt and copying it are the actions that always work, so
        // they lead; the managed decisions follow and Cancel stays last.
        let connection_review_insert = connection_review_panel.map(|panel| {
            let tiny = panel.height < 180.0;
            let action_gap = if tiny { 4.0 } else { 8.0 };
            bounded_to(
                Rect {
                    x: panel.x + 14.0,
                    y: panel.y + panel.height - if tiny { 34.0 } else { 48.0 },
                    width: ((panel.width - 28.0 - action_gap * 4.0) / 5.0).max(1.0),
                    height: if tiny { 28.0 } else { 34.0 },
                },
                panel,
            )
        });
        let connection_review_copy = connection_review_panel
            .zip(connection_review_insert)
            .map(|(panel, insert)| {
                let action_gap = if panel.height < 180.0 { 4.0 } else { 8.0 };
                bounded_to(
                    Rect {
                        x: insert.x + insert.width + action_gap,
                        ..insert
                    },
                    panel,
                )
            });
        let connection_review_primary = connection_review_panel
            .zip(connection_review_copy)
            .map(|(panel, copy)| {
                let action_gap = if panel.height < 180.0 { 4.0 } else { 8.0 };
                bounded_to(
                    Rect {
                        x: copy.x + copy.width + action_gap,
                        ..copy
                    },
                    panel,
                )
            });
        let connection_review_session = connection_review_panel
            .zip(connection_review_primary)
            .map(|(panel, primary)| {
                let action_gap = if panel.height < 180.0 { 4.0 } else { 8.0 };
                bounded_to(
                    Rect {
                        x: primary.x + primary.width + action_gap,
                        ..primary
                    },
                    panel,
                )
            });
        let connection_review_deny = connection_review_panel
            .zip(connection_review_session)
            .map(|(panel, session)| {
                let action_gap = if panel.height < 180.0 { 4.0 } else { 8.0 };
                bounded_to(
                    Rect {
                        x: session.x + session.width + action_gap,
                        ..session
                    },
                    panel,
                )
            });
        let mut connection_review_cards = Vec::new();
        if let (Some(panel), Some(primary)) =
            (connection_review_panel, connection_review_copy)
        {
            let tiny = panel.height < 180.0;
            let review_gap = if tiny { 4.0 } else { gap };
            let cards_top = panel.y + if tiny { 6.0 } else { 42.0 };
            // A launch diagnostic is written just above the actions, so the
            // cards end above it instead of running underneath.
            let status_room = if panel.height >= 200.0
                && presentation.direct_openssh_diagnostic.is_some()
            {
                14.0
            } else {
                0.0
            };
            let cards_bottom =
                (primary.y - review_gap - status_room).max(cards_top + 1.0);
            if compact {
                let height =
                    ((cards_bottom - cards_top - review_gap * 2.0) / 3.0).max(1.0);
                for index in 0..3 {
                    connection_review_cards.push(bounded_to(
                        Rect {
                            x: panel.x + 14.0,
                            y: cards_top + index as f32 * (height + review_gap),
                            width: (panel.width - 28.0).max(1.0),
                            height,
                        },
                        panel,
                    ));
                }
            } else {
                let width = ((panel.width - 28.0 - gap * 2.0) / 3.0).max(1.0);
                for index in 0..3 {
                    connection_review_cards.push(bounded_to(
                        Rect {
                            x: panel.x + 14.0 + index as f32 * (width + gap),
                            y: cards_top,
                            width,
                            height: (cards_bottom - cards_top).max(1.0),
                        },
                        panel,
                    ));
                }
            }
        }
        // On a card too small to give the footer its own strip, the button
        // would sit on top of another control and take its clicks, so it is
        // dropped and the keyboard keeps the action.
        let clear_of_controls = |button: &Rect| {
            [search, review_host, review_files, close]
                .iter()
                .chain(filters.iter())
                .chain(inspector.iter())
                .chain(edit_tags.iter())
                .chain(rows.iter().flat_map(|(row, favorite)| [row, favorite]))
                .all(|other| rects_apart(*button, *other))
        };
        let rescan = rescan.filter(clear_of_controls);
        let notes_button = notes_button
            .filter(clear_of_controls)
            .filter(|button| rescan.is_none_or(|rescan| rects_apart(*button, rescan)));
        Layout {
            card,
            search,
            review_host,
            review_files,
            filters,
            confirm_scan,
            cancel_scan,
            rescan,
            notes_button,
            notes_close,
            review_panel,
            overlay_panel,
            literal_destination_field,
            literal_user_field,
            literal_port_field,
            overlay_confirm,
            overlay_cancel,
            close,
            rows,
            row_start,
            inspector,
            edit_tags,
            setup_panel,
            connection_review_panel,
            connection_review_cards,
            connection_review_back,
            connection_review_insert,
            connection_review_copy,
            connection_review_primary,
            connection_review_session,
            connection_review_deny,
            catalog_chrome_visible,
            compact,
        }
    }
}

/// The rounded strip at the bottom of the card that shows the status line and
/// the keys of the current view.
fn status_footer_rect(card: Rect, compact: bool) -> Rect {
    let left = card.x + if compact { 14.0 } else { 22.0 };
    Rect {
        x: left,
        y: card.y + card.height - 58.0,
        width: (card.x + card.width - left - if compact { 14.0 } else { 22.0 }).max(1.0),
        height: 48.0,
    }
}

/// True when two rectangles share no area.
fn rects_apart(a: Rect, b: Rect) -> bool {
    a.x + a.width <= b.x
        || b.x + b.width <= a.x
        || a.y + a.height <= b.y
        || b.y + b.height <= a.y
}

const RESCAN_LABEL: &str = "Scan again";
const RESCAN_LABEL_COMPACT: &str = "Rescan";

/// The "Scan again" button on the right of the footer's first line. Its width
/// follows its caption, so it never grows past what the caption needs.
fn rescan_button_rect(footer: Rect, compact: bool) -> Rect {
    let width = if compact { 78.0 } else { 104.0 };
    bounded_to(
        Rect {
            x: footer.x + footer.width - 8.0 - width,
            y: footer.y + 4.0,
            width,
            height: 24.0,
        },
        footer,
    )
}

/// The "Scan notes (N)" button, to the left of "Scan again" when that is shown.
/// Its width follows its caption, so a count of three digits still fits.
fn notes_button_rect(
    footer: Rect,
    compact: bool,
    taken_on_the_right: f32,
    count: usize,
) -> Rect {
    let digits = count.to_string().len() as f32;
    let width = if compact { 66.0 } else { 100.0 } + digits * 8.0;
    bounded_to(
        Rect {
            x: footer.x + footer.width - 8.0 - taken_on_the_right - width,
            y: footer.y + 4.0,
            width,
            height: 24.0,
        },
        footer,
    )
}

fn notes_button_label(count: usize, compact: bool) -> String {
    if compact {
        format!("Notes ({count})")
    } else {
        format!("Scan notes ({count})")
    }
}

/// Tabs carry their names when the header has room for all of them beside the
/// title; otherwise each shows only its key.
fn tabs_show_labels(layout: &Layout) -> bool {
    !layout.compact && layout.card.width >= 760.0
}

fn hub_tabs(layout: &Layout) -> (Rect, Rect, Rect, Rect, Rect) {
    let gap = 6.0;
    // Each width holds that tab's name, its key and some padding, so a longer
    // name never runs into its neighbour.
    let [profiles_width, connections_width, workspaces_width, providers_width, credentials_width] =
        if tabs_show_labels(layout) {
            [84.0, 118.0, 112.0, 104.0, 84.0]
        } else if layout.compact {
            [34.0; 5]
        } else {
            [40.0; 5]
        };
    let tab_before = |right: Rect, width: f32| {
        bounded_to(
            Rect {
                x: right.x - gap - width,
                width,
                ..right
            },
            layout.card,
        )
    };
    let credentials = tab_before(layout.close, credentials_width);
    let providers = tab_before(credentials, providers_width);
    let workspaces = tab_before(providers, workspaces_width);
    let connections = tab_before(workspaces, connections_width);
    let profiles = tab_before(connections, profiles_width);
    (connections, workspaces, providers, credentials, profiles)
}

fn workspace_layout(
    presentation: &HubControllerPresentation,
    layout: &Layout,
) -> WorkspaceLayout {
    let inner = if layout.compact { 12.0 } else { 20.0 };
    let panel = bounded_to(
        Rect {
            x: layout.card.x + inner,
            y: layout.card.y + 78.0,
            width: (layout.card.width - inner * 2.0).max(1.0),
            height: (layout.card.height - 136.0).max(1.0),
        },
        layout.card,
    );
    let row_height = if layout.compact { 48.0 } else { 62.0 };
    let rows_top = panel.y + if layout.compact { 46.0 } else { 58.0 };
    let rows_bottom = panel.y + panel.height - 52.0;
    let mut rows = Vec::new();
    if let Some(catalog) = presentation.workspace_catalog.as_ref() {
        rows.reserve(catalog.rows.len());
        for index in 0..catalog.rows.len() {
            let y = rows_top + index as f32 * (row_height + 6.0);
            if y + row_height > rows_bottom {
                break;
            }
            rows.push(bounded_to(
                Rect {
                    x: panel.x + 12.0,
                    y,
                    width: (panel.width - 24.0).max(1.0),
                    height: row_height,
                },
                panel,
            ));
        }
    }
    let back = (presentation.view.route == HubRoute::WorkspaceReview).then(|| {
        bounded_to(
            Rect {
                x: panel.x + 12.0,
                y: panel.y + 10.0,
                width: if layout.compact { 76.0 } else { 104.0 },
                height: 34.0,
            },
            panel,
        )
    });
    let primary = if presentation.view.route == HubRoute::Workspaces {
        presentation
            .workspace_catalog
            .as_ref()
            .filter(|catalog| !catalog.rows.is_empty())
            .map(|_| {
                bounded_to(
                    Rect {
                        x: panel.x + panel.width - 188.0,
                        y: panel.y + panel.height - 42.0,
                        width: 176.0,
                        height: 32.0,
                    },
                    panel,
                )
            })
    } else {
        Some(bounded_to(
            Rect {
                x: panel.x + panel.width - 206.0,
                y: panel.y + panel.height - 42.0,
                width: 194.0,
                height: 32.0,
            },
            panel,
        ))
    };
    WorkspaceLayout {
        panel,
        row_start: presentation
            .workspace_catalog
            .as_ref()
            .map_or(0, |catalog| {
                focused_row_start(
                    catalog.rows.len(),
                    rows.len(),
                    catalog.rows.iter().position(|row| row.selected),
                )
            }),
        rows,
        back,
        primary,
    }
}

fn provider_layout(
    presentation: &HubControllerPresentation,
    layout: &Layout,
) -> WorkspaceLayout {
    let inner = if layout.compact { 12.0 } else { 20.0 };
    let panel = bounded_to(
        Rect {
            x: layout.card.x + inner,
            y: layout.card.y + 78.0,
            width: (layout.card.width - inner * 2.0).max(1.0),
            height: (layout.card.height - 136.0).max(1.0),
        },
        layout.card,
    );
    let row_height = if layout.compact { 54.0 } else { 64.0 };
    let rows_top = panel.y + if layout.compact { 46.0 } else { 58.0 };
    let rows_bottom = panel.y + panel.height - 52.0;
    let mut rows = Vec::new();
    if let Some(catalog) = presentation.provider_catalog.as_ref() {
        rows.reserve(catalog.rows.len());
        for index in 0..catalog.rows.len() {
            let y = rows_top + index as f32 * (row_height + 6.0);
            if y + row_height > rows_bottom {
                break;
            }
            rows.push(bounded_to(
                Rect {
                    x: panel.x + 12.0,
                    y,
                    width: (panel.width - 24.0).max(1.0),
                    height: row_height,
                },
                panel,
            ));
        }
    }
    let back = (presentation.view.route == HubRoute::ProviderReview).then(|| {
        bounded_to(
            Rect {
                x: panel.x + 12.0,
                y: panel.y + 10.0,
                width: if layout.compact { 76.0 } else { 104.0 },
                height: 34.0,
            },
            panel,
        )
    });
    let primary = if presentation.view.route == HubRoute::Providers {
        presentation
            .provider_catalog
            .as_ref()
            .filter(|catalog| !catalog.rows.is_empty())
            .map(|_| {
                bounded_to(
                    Rect {
                        x: panel.x + panel.width - 188.0,
                        y: panel.y + panel.height - 42.0,
                        width: 176.0,
                        height: 32.0,
                    },
                    panel,
                )
            })
    } else {
        Some(bounded_to(
            Rect {
                x: panel.x + panel.width - 206.0,
                y: panel.y + panel.height - 42.0,
                width: 194.0,
                height: 32.0,
            },
            panel,
        ))
    };
    WorkspaceLayout {
        panel,
        row_start: presentation.provider_catalog.as_ref().map_or(0, |catalog| {
            focused_row_start(
                catalog.rows.len(),
                rows.len(),
                catalog.rows.iter().position(|row| row.selected),
            )
        }),
        rows,
        back,
        primary,
    }
}

fn render_provider_surface(
    sugarloaf: &mut Sugarloaf,
    presentation: &HubControllerPresentation,
    layout: &Layout,
    body: &DrawOpts,
    small: &DrawOpts,
    label: &DrawOpts,
    theme: &UiTheme,
) {
    let geometry = provider_layout(presentation, layout);
    rounded(sugarloaf, geometry.panel, theme.surface, 10.0);
    if presentation.view.route == HubRoute::Providers {
        sugarloaf.text_mut().draw(
            geometry.panel.x + 14.0,
            geometry.panel.y + 12.0,
            "Providers",
            label,
        );
        let Some(catalog) = presentation.provider_catalog.as_ref() else {
            return;
        };
        let nothing_published = catalog.rows.len() == catalog.total_providers
            && !catalog.rows.iter().any(|row| row.configured);
        sugarloaf.text_mut().draw(
            geometry.panel.x + 14.0,
            geometry.panel.y + 32.0,
            &truncated(
                if nothing_published {
                    "No public contexts published yet · sign in with each provider's own tool in a terminal"
                } else {
                    "Cached public contexts only"
                },
                (((geometry.panel.width - 28.0) / 7.0).floor() as usize).max(8),
            ),
            small,
        );
        for (row, &rect) in catalog
            .rows
            .iter()
            .skip(geometry.row_start)
            .zip(&geometry.rows)
        {
            rounded(
                sugarloaf,
                rect,
                if row.selected {
                    theme.raised
                } else {
                    theme.surface
                },
                8.0,
            );
            sugarloaf.text_mut().draw(
                rect.x + 12.0,
                rect.y + 8.0,
                &format!("{}  {}", row.semantic_icon, row.provider_label),
                label,
            );
            let detail = if row.configured {
                format!(
                    "{} · {} · {} · {} risk",
                    row.public_identity,
                    row.scope_summary,
                    row.freshness_label,
                    row.risk_label
                )
            } else {
                format!("{} · {}", row.public_identity, row.freshness_label)
            };
            sugarloaf.text_mut().draw(
                rect.x + 12.0,
                rect.y + if layout.compact { 30.0 } else { 34.0 },
                &truncated(&detail, if layout.compact { 44 } else { 96 }),
                small,
            );
        }
        if let Some(primary) = geometry.primary {
            action_button(
                sugarloaf,
                primary,
                "Review provider",
                HubIcon::Status,
                theme.raised,
                theme.text,
                HubControlStyle {
                    options: label,
                    theme,
                },
            );
        }
        return;
    }

    if let Some(back) = geometry.back {
        button(sugarloaf, back, "← Providers", false, label, theme);
    }
    let Some(review) = presentation.provider_review.as_ref() else {
        sugarloaf.text_mut().draw(
            geometry.panel.x + 14.0,
            geometry.panel.y + 72.0,
            "Provider review is no longer current",
            body,
        );
        return;
    };
    sugarloaf.text_mut().draw(
        geometry.panel.x + 14.0,
        geometry.panel.y + 54.0,
        &format!("{}  {}", review.semantic_icon, review.title),
        label,
    );
    let details = [
        ("Identity", review.identity.as_str()),
        ("Scope", review.scope_summary.as_str()),
        ("Source", review.source_summary.as_str()),
        ("Tool", review.executable_id.as_str()),
        ("State", review.auth_label.as_str()),
        ("Freshness", review.freshness_label.as_str()),
    ];
    let top = geometry.panel.y + 90.0;
    let bottom = geometry.panel.y + geometry.panel.height - 82.0;
    for (index, (heading, value)) in details.into_iter().enumerate() {
        let y = top + index as f32 * 50.0;
        if y + 42.0 > bottom {
            break;
        }
        let card = Rect {
            x: geometry.panel.x + 14.0,
            y,
            width: (geometry.panel.width - 28.0).max(1.0),
            height: 42.0,
        };
        rounded(sugarloaf, card, theme.raised, 7.0);
        sugarloaf
            .text_mut()
            .draw(card.x + 10.0, card.y + 5.0, heading, small);
        sugarloaf.text_mut().draw(
            card.x + 10.0,
            card.y + 22.0,
            &truncated(value, if layout.compact { 42 } else { 96 }),
            label,
        );
    }
    sugarloaf.text_mut().draw(
        geometry.panel.x + 14.0,
        geometry.panel.y + geometry.panel.height - 58.0,
        &truncated(&review.activation_blocker, 96),
        small,
    );
    if let Some(primary) = geometry.primary {
        button(
            sugarloaf,
            primary,
            "Activation gates pending",
            true,
            label,
            theme,
        );
    }
}
fn render_workspace_surface(
    sugarloaf: &mut Sugarloaf,
    presentation: &HubControllerPresentation,
    layout: &Layout,
    body: &DrawOpts,
    small: &DrawOpts,
    label: &DrawOpts,
    theme: &UiTheme,
) {
    let geometry = workspace_layout(presentation, layout);
    rounded(sugarloaf, geometry.panel, theme.surface, 10.0);
    if presentation.view.route == HubRoute::Workspaces {
        sugarloaf.text_mut().draw(
            geometry.panel.x + 14.0,
            geometry.panel.y + 12.0,
            "Saved workspaces",
            label,
        );
        sugarloaf.text_mut().draw(
            geometry.panel.x + 14.0,
            geometry.panel.y + 32.0,
            "Layouts and current profile bindings · W",
            small,
        );
        let Some(catalog) = presentation.workspace_catalog.as_ref() else {
            return;
        };
        if catalog.rows.is_empty() {
            sugarloaf.text_mut().draw(
                geometry.panel.x + 14.0,
                geometry.panel.y + 76.0,
                "No workspaces saved yet",
                body,
            );
            sugarloaf.text_mut().draw(
                geometry.panel.x + 14.0,
                geometry.panel.y + 101.0,
                "Use `automexia workspaces put` to preview and save one.",
                small,
            );
            return;
        }
        for (row, &rect) in catalog
            .rows
            .iter()
            .skip(geometry.row_start)
            .zip(&geometry.rows)
        {
            rounded(
                sugarloaf,
                rect,
                if row.selected {
                    theme.raised
                } else {
                    theme.surface
                },
                8.0,
            );
            sugarloaf.text_mut().draw(
                rect.x + 12.0,
                rect.y + 8.0,
                &truncated(&row.display_name, if layout.compact { 28 } else { 54 }),
                label,
            );
            let detail = format!(
                "{} · {} risk · {} window(s) · {} connection(s)",
                row.environment, row.risk_label, row.window_count, row.connection_count
            );
            sugarloaf.text_mut().draw(
                rect.x + 12.0,
                rect.y + if layout.compact { 28.0 } else { 34.0 },
                &truncated(&detail, if layout.compact { 44 } else { 92 }),
                small,
            );
        }
        if let Some(primary) = geometry.primary {
            action_button(
                sugarloaf,
                primary,
                "Review restore",
                HubIcon::Status,
                theme.raised,
                theme.text,
                HubControlStyle {
                    options: label,
                    theme,
                },
            );
        }
        return;
    }

    if let Some(back) = geometry.back {
        button(sugarloaf, back, "← Workspaces", false, label, theme);
    }
    let Some(review) = presentation.workspace_restore.as_ref() else {
        sugarloaf.text_mut().draw(
            geometry.panel.x + 14.0,
            geometry.panel.y + 72.0,
            "Workspace review is no longer current",
            body,
        );
        return;
    };
    sugarloaf.text_mut().draw(
        geometry.panel.x + 14.0,
        geometry.panel.y + 54.0,
        review.title,
        label,
    );
    sugarloaf.text_mut().draw(
        geometry.panel.x + 14.0,
        geometry.panel.y + 78.0,
        &format!("{} · fresh sessions only", review.summary),
        body,
    );
    let targets_top = geometry.panel.y + 112.0;
    let targets_bottom = geometry.panel.y + geometry.panel.height - 54.0;
    for (index, target) in review.targets.iter().enumerate() {
        let y = targets_top + index as f32 * 46.0;
        if y + 40.0 > targets_bottom {
            break;
        }
        let rect = Rect {
            x: geometry.panel.x + 14.0,
            y,
            width: (geometry.panel.width - 28.0).max(1.0),
            height: 40.0,
        };
        rounded(sugarloaf, rect, theme.raised, 7.0);
        sugarloaf.text_mut().draw(
            rect.x + 10.0,
            rect.y + 6.0,
            &truncated(&target.label, 48),
            label,
        );
        sugarloaf.text_mut().draw(
            rect.x + 10.0,
            rect.y + 23.0,
            &truncated(&target.location, 72),
            small,
        );
    }
    sugarloaf.text_mut().draw(
        geometry.panel.x + 14.0,
        geometry.panel.y + geometry.panel.height - 34.0,
        "Auto-reconnect off · interrupted actions never resume",
        small,
    );
    if let Some(primary) = geometry.primary {
        button(
            sugarloaf,
            primary,
            "Activation gates pending",
            true,
            label,
            theme,
        );
    }
}

fn catalog_chrome_visible(presentation: &HubControllerPresentation) -> bool {
    presentation.view.route == HubRoute::Results
        && matches!(presentation.grant_review, GrantReviewState::None)
        && presentation.metadata_review.is_none()
        && presentation.tag_editor.is_none()
        && presentation.literal_destination.is_none()
        && hub_catalog_controls_visible(presentation.view.content_state)
}

fn literal_entry_action_visible(presentation: &HubControllerPresentation) -> bool {
    presentation.view.route == HubRoute::Results
        && matches!(presentation.grant_review, GrantReviewState::None)
        && presentation.metadata_review.is_none()
        && presentation.tag_editor.is_none()
        && presentation.literal_destination.is_none()
}

fn filters_are_active(presentation: &HubControllerPresentation) -> bool {
    !presentation.query.is_empty()
        || presentation.catalog_query.favorites_only
        || presentation.catalog_query.recent_only
        || presentation.catalog_query.source.is_some()
        || presentation.catalog_query.tag.is_some()
}

fn tunnel_review_summary(tunnel: &TunnelReviewView) -> String {
    let target = tunnel
        .target_endpoint
        .as_deref()
        .unwrap_or("dynamic destinations");
    format!(
        "{} · {} → {} · {}",
        tunnel.kind_label, tunnel.listen_endpoint, target, tunnel.state_label
    )
}

fn tunnel_review_color(tunnel: &TunnelReviewView, theme: &UiTheme) -> [f32; 4] {
    if tunnel.blocking {
        theme.warning
    } else if tunnel.state_label == "Ready" {
        theme.success
    } else {
        theme.accent
    }
}

/// Draw `value` word-wrapped to `width`, from the given point downwards and
/// never past `bottom`, marking a cut with an ellipsis. Returns the y below the
/// last line drawn.
fn draw_wrapped(
    sugarloaf: &mut Sugarloaf,
    (x, mut y): (f32, f32),
    (width, bottom): (f32, f32),
    value: &str,
    options: &DrawOpts,
) -> f32 {
    let advance = sugarloaf.text_mut().measure("0", options).max(1.0);
    let line_height = options.font_size + 3.0;
    let fitting = ((bottom - y) / line_height).floor().max(0.0) as usize;
    for line in fitted_lines(value, (width / advance).floor() as usize, fitting) {
        sugarloaf.text_mut().draw(x, y, &line, options);
        y += line_height;
    }
    y
}

/// At most `max_lines` lines of `value`, each at most `max_graphemes` long; the
/// last one ends in an ellipsis when some of the text did not fit.
fn fitted_lines(value: &str, max_graphemes: usize, max_lines: usize) -> Vec<String> {
    let mut lines = wrap_without_truncation(value, max_graphemes);
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        if let Some(last) = lines.last_mut() {
            let kept = split_grapheme_prefix(last, max_graphemes.saturating_sub(1))
                .0
                .to_owned();
            *last = format!("{}…", kept.trim_end());
        }
    }
    lines
}

fn render_connection_review(
    sugarloaf: &mut Sugarloaf,
    panel: Rect,
    layout: &Layout,
    presentation: &HubControllerPresentation,
    theme: &UiTheme,
) {
    let body = text(12.0, color_u8(theme.text), false);
    let small = text(10.0, color_u8(theme.muted_text), false);
    let label = text(12.0, color_u8(theme.text), true);
    rounded(sugarloaf, panel, theme.surface, 10.0);
    if let Some(back) = layout.connection_review_back {
        button(sugarloaf, back, "← Back", false, &label, theme);
    }
    if panel.height >= 180.0 {
        sugarloaf.text_mut().draw(
            panel.x + 14.0,
            panel.y + 12.0,
            "Review connection",
            &label,
        );
        sugarloaf.text_mut().draw(
            panel.x + 148.0,
            panel.y + 14.0,
            "Protected checks run before any process starts",
            &small,
        );
    }

    if let Some(review) = presentation.direct_openssh_review.as_ref() {
        let groups = [
            ("Connection", HubIcon::Connections, theme.accent, [1, 0, 2]),
            ("Safety", HubIcon::Shield, theme.warning, [4, 5, 6]),
            ("Launch", HubIcon::Status, theme.purple, [3, 7, 8]),
        ];
        for (card, (heading, icon, color, indices)) in
            layout.connection_review_cards.iter().copied().zip(groups)
        {
            rounded(sugarloaf, card, theme.raised, 8.0);
            if card.height >= 30.0 {
                draw_hub_icon(
                    sugarloaf,
                    icon,
                    card.x + 10.0,
                    card.y + 7.0,
                    color,
                    theme.raised,
                );
                sugarloaf
                    .text_mut()
                    .draw(card.x + 39.0, card.y + 10.0, heading, &label);
            } else if card.height >= 20.0 {
                sugarloaf
                    .text_mut()
                    .draw(card.x + 8.0, card.y + 4.0, heading, &small);
            }
            let value = text(11.0, color_u8(theme.text), false);
            let caption = text(10.0, color_u8(theme.muted_text), false);
            let width = card.width - 22.0;
            let bottom = card.y + card.height - 6.0;
            if heading == "Safety" && card.height >= 52.0 {
                if review.tunnels.is_empty() {
                    if let Some(section) = review.sections.get(4) {
                        draw_wrapped(
                            sugarloaf,
                            (card.x + 11.0, card.y + 34.0),
                            (width, bottom),
                            &section.summary,
                            &value,
                        );
                    }
                } else if card.height >= 76.0 {
                    let mut y = card.y + 34.0;
                    if let Some(section) = review.sections.get(4) {
                        y = draw_wrapped(
                            sugarloaf,
                            (card.x + 11.0, y),
                            (width, bottom),
                            &section.summary,
                            &value,
                        ) + 6.0;
                    }
                    let mut shown = 0;
                    for tunnel in &review.tunnels {
                        if y + 28.0 > bottom {
                            break;
                        }
                        draw_hub_icon(
                            sugarloaf,
                            HubIcon::Connections,
                            card.x + 9.0,
                            y,
                            tunnel_review_color(tunnel, theme),
                            theme.raised,
                        );
                        // Keep a line free for the count of hidden tunnels.
                        let next = draw_wrapped(
                            sugarloaf,
                            (card.x + 39.0, y + 2.0),
                            (card.width - 50.0, bottom - 14.0),
                            &tunnel_review_summary(tunnel),
                            &value,
                        );
                        y = next.max(y + 22.0) + 6.0;
                        shown += 1;
                    }
                    let hidden = review.tunnels.len() - shown;
                    if hidden > 0 && y + 12.0 <= bottom {
                        sugarloaf.text_mut().draw(
                            card.x + 39.0,
                            y,
                            &format!("+ {hidden} more reviewed tunnel(s)"),
                            &caption,
                        );
                    }
                } else {
                    let confirmation = if review.allow_session_enabled {
                        "reviewed with connection"
                    } else {
                        "fresh Allow once required"
                    };
                    draw_wrapped(
                        sugarloaf,
                        (card.x + 11.0, card.y + 34.0),
                        (width, bottom),
                        &format!(
                            "{} typed tunnel(s) · {confirmation}",
                            review.tunnels.len()
                        ),
                        &value,
                    );
                }
                continue;
            }
            if card.height >= 104.0 {
                let mut y = card.y + 34.0;
                for index in indices {
                    if let Some(section) = review.sections.get(index) {
                        y = draw_wrapped(
                            sugarloaf,
                            (card.x + 11.0, y),
                            (width, bottom),
                            section.heading,
                            &caption,
                        );
                        y = draw_wrapped(
                            sugarloaf,
                            (card.x + 11.0, y),
                            (width, bottom),
                            &section.summary,
                            &value,
                        ) + 7.0;
                    }
                }
            } else if card.height >= 52.0 {
                let summary = match heading {
                    "Connection" => review
                        .sections
                        .get(1)
                        .map(|section| section.summary.as_str()),
                    "Safety" => Some("Protected checks required · strict host keys"),
                    _ => review
                        .sections
                        .get(8)
                        .map(|section| section.summary.as_str()),
                }
                .unwrap_or("Review unavailable");
                draw_wrapped(
                    sugarloaf,
                    (card.x + 11.0, card.y + 34.0),
                    (width, bottom),
                    summary,
                    &value,
                );
            }
        }
    } else {
        sugarloaf.text_mut().draw(
            panel.x + 14.0,
            panel.y + 54.0,
            "This connection cannot be prepared yet",
            &body,
        );
        let diagnostic = managed_launch_recovery(
            presentation
                .direct_openssh_diagnostic
                .unwrap_or("connection-review-unavailable"),
        );
        sugarloaf
            .text_mut()
            .draw(panel.x + 14.0, panel.y + 82.0, diagnostic, &small);
    }
    let (approval_enabled, allow_session_enabled) = presentation
        .direct_openssh_review
        .as_ref()
        .map_or((false, false), |review| {
            (review.approval_action_enabled, review.allow_session_enabled)
        });
    if panel.height >= 200.0 {
        if let Some(diagnostic) = presentation.direct_openssh_diagnostic {
            let status = format!("⚠ {}", managed_launch_recovery(diagnostic));
            if let Some(copy) = layout.connection_review_insert {
                sugarloaf.text_mut().draw(
                    copy.x,
                    copy.y - 19.0,
                    &truncated(&status, 72),
                    &text(10.0, color_u8(theme.warning), true),
                );
            }
        }
    }
    if let Some(insert) = layout.connection_review_insert {
        let ready = presentation.direct_openssh_review.is_some();
        let caption = fitted_caption(
            sugarloaf,
            insert.width,
            &label,
            &["Insert command  I", "Insert  I", "Insert"],
        );
        button(sugarloaf, insert, caption, !ready, &label, theme);
    }
    if let Some(copy) = layout.connection_review_copy {
        let ready = presentation.direct_openssh_review.is_some();
        let caption = fitted_caption(
            sugarloaf,
            copy.width,
            &label,
            &["Copy command  C", "Copy  C", "Copy"],
        );
        button(sugarloaf, copy, caption, !ready, &label, theme);
    }
    if let Some(primary) = layout.connection_review_primary {
        let reviewed_label = presentation
            .direct_openssh_review
            .as_ref()
            .map_or("Allow once", |review| review.primary_label);
        let caption = if approval_enabled {
            fitted_caption(
                sugarloaf,
                primary.width,
                &label,
                &[reviewed_label, "Allow once  A", "Once  A", "A"],
            )
        } else {
            fitted_caption(sugarloaf, primary.width, &label, &["Unavailable", "N/A"])
        };
        button(
            sugarloaf,
            primary,
            caption,
            !approval_enabled,
            &label,
            theme,
        );
    }
    if let Some(session) = layout.connection_review_session {
        let candidates: &[&str] = if !approval_enabled {
            &["Session unavailable", "Session", "N/A"]
        } else if !allow_session_enabled {
            &["Allow once required", "Once only", "N/A"]
        } else {
            &["Allow for session  S", "Session  S", "S"]
        };
        let caption = fitted_caption(sugarloaf, session.width, &label, candidates);
        button(
            sugarloaf,
            session,
            caption,
            !(approval_enabled && allow_session_enabled),
            &label,
            theme,
        );
    }
    if let Some(deny) = layout.connection_review_deny {
        let caption =
            fitted_caption(sugarloaf, deny.width, &label, &["Cancel  D", "Cancel", "D"]);
        button(sugarloaf, deny, caption, false, &label, theme);
    }
}

/// Pick the first caption that fits the control, falling back to the last,
/// shortest one, so a narrow window or large text scale never lets a label
/// spill into its neighbor.
fn fitted_caption<'a>(
    sugarloaf: &mut Sugarloaf,
    width: f32,
    options: &DrawOpts,
    candidates: &[&'a str],
) -> &'a str {
    let available = (width - 12.0).max(1.0);
    for candidate in candidates.iter().copied() {
        if sugarloaf.text_mut().measure(candidate, options) <= available {
            return candidate;
        }
    }
    candidates.last().copied().unwrap_or("")
}

fn managed_launch_recovery(diagnostic: &str) -> &'static str {
    match diagnostic {
        "connection-trust-command-copied" => {
            "Command copied; paste and review it in your terminal"
        }
        "connection-trust-copy-failed" => "Clipboard unavailable; nothing was copied",
        "connection-insert-terminal-busy" => {
            "A full-screen program owns the terminal; nothing was inserted"
        }
        "connection-insert-failed" => {
            "The terminal is no longer available; nothing was inserted"
        }
        "connection-launch-review-checking" => {
            "Checking the current connection; no connection has started"
        }
        "connection-launch-review-busy" => {
            "A connection check is already running; try again when it finishes"
        }
        "connection-launch-review-unavailable" => {
            "Connection checks are unavailable; reopen the review"
        }
        "connection-launch-pty-unavailable" => {
            "The terminal session could not be created; try again"
        }
        "connection-launch-protected-review-pending" => {
            "Managed launch is pending security review · use Insert or Copy command"
        }
        "connection-launch-package-attestation-unavailable" => {
            "Package verification is unavailable"
        }
        "connection-launch-openssh-unavailable" => "System OpenSSH was not found",
        "connection-launch-executable-changed" => "OpenSSH changed; review again",
        "connection-launch-capacity-reached" => "50 managed sessions are already active",
        "connection-launch-review-stale" => "This review changed; reopen it",
        "connection-launch-tunnel-allow-once-required" => {
            "This tunnel requires a fresh Allow once decision"
        }
        "connection-launch-working-directory-unavailable" => {
            "A safe working folder is unavailable"
        }
        "connection-launch-route-unavailable" => "A new terminal route is unavailable",
        "connection-launch-publication-failed" => "The new terminal could not be opened",
        "connection-launch-denied" => "The connection request was denied",
        _ => "Managed SSH is unavailable",
    }
}

struct SetupCopy<'a> {
    title: &'a str,
    description: &'a str,
    action: &'a str,
}

fn setup_copy<'a>(
    presentation: &'a HubControllerPresentation,
    operation_status: &'a str,
) -> SetupCopy<'a> {
    let state = presentation.view.content_state;
    let title = match (&presentation.grant_review, state) {
        (GrantReviewState::Reviewing { .. }, _) => "Reviewing files",
        (GrantReviewState::Error { .. }, _) => "Files need attention",
        (_, HubContentState::InitialSetup) => "Add a connection",
        (_, HubContentState::Loading) => "Preparing connections",
        (_, HubContentState::Error) => "Connections need attention",
        _ => "No connections yet",
    };
    let description = match (&presentation.grant_review, state) {
        (GrantReviewState::Reviewing { .. } | GrantReviewState::Error { .. }, _) => {
            operation_status
        }
        (_, HubContentState::InitialSetup) => {
            "Review one host or choose SSH config files."
        }
        (_, HubContentState::Loading | HubContentState::Error) => operation_status,
        _ => "Choose a config file whenever you are ready.",
    };
    let action = if matches!(presentation.grant_review, GrantReviewState::Error { .. })
        || state == HubContentState::Empty
    {
        "Choose again"
    } else {
        "Choose files"
    };
    SetupCopy {
        title,
        description,
        action,
    }
}

fn render_setup_state(
    sugarloaf: &mut Sugarloaf,
    panel: Rect,
    actions: [Rect; 2],
    presentation: &HubControllerPresentation,
    operation_status: &str,
    compact: bool,
    theme: &UiTheme,
) {
    let [host_action, file_action] = actions;
    let heading = text(
        if compact { 16.0 } else { 18.0 },
        color_u8(theme.text),
        true,
    );
    let body = text(13.0, color_u8(theme.text), false);
    let small = text(11.0, color_u8(theme.muted_text), false);
    let label = text(12.0, color_u8(theme.text), true);
    let detailed = panel.width >= 340.0 && panel.height >= 220.0;
    let state = presentation.view.content_state;
    let copy = setup_copy(presentation, operation_status);
    let icon_color =
        if matches!(presentation.grant_review, GrantReviewState::Error { .. })
            || state == HubContentState::Error
        {
            theme.warning
        } else {
            theme.purple
        };

    if detailed {
        let content_height = 166.0;
        let available_height = (host_action.y - panel.y).max(content_height);
        let content_y = panel.y + ((available_height - content_height) * 0.5).max(16.0);
        let orb = Rect {
            x: panel.x + (panel.width - 44.0) * 0.5,
            y: content_y,
            width: 44.0,
            height: 44.0,
        };
        rounded(sugarloaf, orb, theme.raised, 14.0);
        draw_hub_icon(
            sugarloaf,
            HubIcon::Connections,
            orb.x + 11.0,
            orb.y + 11.0,
            icon_color,
            theme.raised,
        );
        draw_centered(
            sugarloaf,
            panel,
            content_y + 58.0,
            copy.title,
            &heading,
            7.5,
        );
        draw_centered(
            sugarloaf,
            panel,
            content_y + 89.0,
            copy.description,
            &body,
            7.0,
        );

        let safety_text = "Local review only · nothing connects";
        let safety_width = sugarloaf.text_mut().measure(safety_text, &small);
        let safety_x = panel.x + ((panel.width - safety_width - 29.0) * 0.5).max(4.0);
        draw_hub_icon(
            sugarloaf,
            HubIcon::Shield,
            safety_x,
            content_y + 119.0,
            theme.success,
            theme.background,
        );
        sugarloaf.text_mut().draw(
            safety_x + 29.0,
            content_y + 126.0,
            safety_text,
            &small,
        );
    } else if panel.height >= 70.0 {
        draw_centered(sugarloaf, panel, panel.y + 14.0, copy.title, &heading, 7.5);
        draw_centered(
            sugarloaf,
            panel,
            panel.y + 41.0,
            copy.description,
            &small,
            7.0,
        );
    }

    action_button_with_shortcut(
        sugarloaf,
        host_action,
        (if compact { "Host" } else { "Enter host" }, Some("L")),
        HubIcon::Connections,
        theme.raised,
        theme.accent,
        HubControlStyle {
            options: &label,
            theme,
        },
    );
    action_button_with_shortcut(
        sugarloaf,
        file_action,
        (copy.action, Some("F")),
        HubIcon::FolderAdd,
        theme.raised,
        theme.text,
        HubControlStyle {
            options: &label,
            theme,
        },
    );
}

fn render_status_footer(
    sugarloaf: &mut Sugarloaf,
    presentation: &HubControllerPresentation,
    layout: &Layout,
    left: f32,
    operation_status: &str,
    options: &DrawOpts,
    theme: &UiTheme,
) {
    let footer = Rect {
        x: left,
        ..status_footer_rect(layout.card, layout.compact)
    };
    rounded(sugarloaf, footer, theme.raised, 9.0);
    let warning = matches!(presentation.grant_review, GrantReviewState::Error { .. })
        || matches!(
            presentation.view.content_state,
            HubContentState::Denied
                | HubContentState::Unsupported
                | HubContentState::RevokedCapability
                | HubContentState::Error
        );
    let icon_color = if warning {
        theme.warning
    } else if presentation.view.content_state == HubContentState::Loading {
        theme.accent
    } else {
        theme.success
    };
    draw_hub_icon(
        sugarloaf,
        HubIcon::Status,
        footer.x + 10.0,
        footer.y + 4.0,
        icon_color,
        theme.raised,
    );
    let summary = status_summary(presentation, operation_status);
    let hint_width = (footer.width - 20.0).max(0.0);
    let hint =
        fitted_footer_hint(sugarloaf, footer_hint_candidates(presentation), hint_width);
    super::ui_theme::draw_shortcut_hint(
        sugarloaf.text_mut(),
        [footer.x + 10.0, footer.y + 29.0, hint_width, 16.0],
        hint,
        10.0,
        *theme,
    );
    // The status line stops short of the "Scan again" button instead of
    // running underneath it.
    let summary_width = footer.width
        - 49.0
        - layout.rescan.map_or(0.0, |rescan| rescan.width + 8.0)
        - layout.notes_button.map_or(0.0, |notes| notes.width + 8.0);
    sugarloaf.text_mut().draw(
        footer.x + 39.0,
        footer.y + 8.0,
        &truncated(&summary, (summary_width / 7.0).floor().max(8.0) as usize),
        options,
    );
    if let Some(notes) = layout.notes_button {
        button(
            sugarloaf,
            notes,
            &notes_button_label(presentation.scan_note_count, layout.compact),
            false,
            options,
            theme,
        );
    }
    if let Some(rescan) = layout.rescan {
        button(
            sugarloaf,
            rescan,
            if layout.compact {
                RESCAN_LABEL_COMPACT
            } else {
                RESCAN_LABEL
            },
            false,
            options,
            theme,
        );
    }
}

/// Keys that work in the current view, ordered from the most to the least
/// detailed wording. The last entry is always short enough for any card, and
/// every entry follows the `Key: action | Key: action` form that
/// `draw_shortcut_hint` colours and wraps. Order mirrors the key routing in
/// `Screen::dispatch_connection_hub_key`, so a hint is only shown for keys the
/// view currently accepts.
fn footer_hint_candidates(
    presentation: &HubControllerPresentation,
) -> &'static [&'static str] {
    const BACK: &[&str] = &["Esc / Backspace / Alt+Left: back", "Esc: back"];
    if presentation.scan_notes.is_some() {
        return &[
            "Up / Down: move | Enter / Esc / D: close",
            "Enter / Esc: close",
        ];
    }
    if presentation.metadata_review.is_some() {
        return &[
            "Enter: apply this change | Esc: cancel",
            "Enter: apply | Esc: cancel",
        ];
    }
    if presentation.tag_editor.is_some() {
        return &[
            "Comma-separated tags | Enter: review change | Esc: cancel",
            "Enter: review | Esc: cancel",
        ];
    }
    if matches!(presentation.grant_review, GrantReviewState::Ready { .. }) {
        return &[
            "Up / Down / PgUp / PgDn: scroll | Enter: scan these files | Esc: cancel",
            "Enter: scan files | Esc: cancel",
        ];
    }
    if presentation.literal_destination.is_some() {
        return &[
            "Tab: next field | Enter: review command | Esc: cancel",
            "Enter: review | Esc: cancel",
        ];
    }
    if presentation.ssh_picker {
        return &[
            "Uses system OpenSSH | Enter: preview | Esc: back",
            "Enter: preview | Esc: back",
        ];
    }
    match presentation.view.route {
        HubRoute::Review => match presentation.direct_openssh_review.as_ref() {
            Some(review) if review.approval_action_enabled => &[
                "Enter: allow once | S: allow session | I: insert command | C: copy command | D: deny | Esc: back",
                "Enter: allow | I: insert | C: copy | Esc: back",
                "I: insert | C: copy | Esc: back",
            ],
            Some(_) => &[
                "I: insert command | C: copy command | Esc / Backspace / Alt+Left: back",
                "I: insert | C: copy | Esc: back",
            ],
            None => BACK,
        },
        HubRoute::Workspaces | HubRoute::Providers => &[
            "Up / Down: move | Enter: review | Esc / Backspace / Alt+Left: back",
            "Enter: review | Esc: back",
        ],
        HubRoute::Results
            if hub_catalog_controls_visible(presentation.view.content_state) =>
        {
            if presentation.view.focus == HubFocus::Search {
                &[
                    "Type to filter | Enter: review | Esc / Alt+Left: back",
                    "Type to filter | Esc: back",
                ]
            } else {
                match (
                    presentation.rescan_file_count > 0,
                    presentation.scan_note_count > 0,
                ) {
                    (true, true) => &[
                        "Enter: review | Space: favorite | /: search | G: group | V: favorites | R: recent | S: source | T: tags | U: scan again | D: scan notes | X: clear | Esc: back",
                        "Enter: review | /: search | G V R S: filters | T: tags | U: rescan | D: notes | Esc: back",
                        "Enter: review | /: search | U: rescan | D: notes | Esc: back",
                        "Esc: back",
                    ],
                    (true, false) => &[
                        "Enter: review | Space: favorite | /: search | G: group | V: favorites | R: recent | S: source | T: tags | U: scan again | X: clear | Esc: back",
                        "Enter: review | /: search | G V R S: filters | T: tags | U: rescan | Esc: back",
                        "Enter: review | /: search | U: rescan | Esc: back",
                        "Esc: back",
                    ],
                    (false, true) => &[
                        "Enter: review | Space: favorite | /: search | G: group | V: favorites | R: recent | S: source | T: tags | D: scan notes | X: clear | Esc: back",
                        "Enter: review | /: search | G V R S: filters | T: tags | D: notes | Esc: back",
                        "Enter: review | /: search | D: notes | Esc: back",
                        "Esc: back",
                    ],
                    (false, false) => &[
                        "Enter: review | Space: favorite | /: search | G: group | V: favorites | R: recent | S: source | T: tags | X: clear | Esc: back",
                        "Enter: review | /: search | G V R S: filters | T: tags | Esc: back",
                        "Enter: review | /: search | Esc: back",
                        "Esc: back",
                    ],
                }
            }
        }
        _ => BACK,
    }
}

/// First candidate that fits `width` on one line; the shortest otherwise.
fn fitted_footer_hint(
    sugarloaf: &mut Sugarloaf,
    candidates: &'static [&'static str],
    width: f32,
) -> &'static str {
    let options = DrawOpts {
        font_size: 10.0,
        bold: true,
        ..DrawOpts::default()
    };
    candidates
        .iter()
        .copied()
        .find(|candidate| sugarloaf.text_mut().measure(candidate, &options) <= width)
        .or_else(|| candidates.last().copied())
        .unwrap_or("Esc: back")
}

/// Footer status for the sections that are not the connection list. The
/// connection counters below describe the SSH inventory and would be wrong, and
/// at worst mislead, under Workspaces and Providers.
fn route_status_summary(presentation: &HubControllerPresentation) -> Option<String> {
    match presentation.view.route {
        HubRoute::Workspaces => Some(
            match presentation
                .workspace_catalog
                .as_ref()
                .map_or(0, |catalog| catalog.total_workspaces)
            {
                0 => "No saved workspaces yet · review only".into(),
                total => format!("{total} saved workspace(s) · review only"),
            },
        ),
        HubRoute::WorkspaceReview => Some(
            "Review only · restoring is disabled pending protected activation".into(),
        ),
        HubRoute::Providers => Some(format!(
            "{} provider tool(s) · review only · nothing is contacted",
            presentation
                .provider_catalog
                .as_ref()
                .map_or(0, |catalog| catalog.total_providers)
        )),
        HubRoute::ProviderReview => {
            Some("Review only · no provider process or network request runs".into())
        }
        _ => None,
    }
}

fn status_summary(
    presentation: &HubControllerPresentation,
    operation_status: &str,
) -> String {
    if let Some(summary) = route_status_summary(presentation) {
        return summary;
    }
    if presentation.literal_destination.is_some() {
        return presentation
            .literal_destination_diagnostic
            .map_or_else(|| "Enter one host · preparation only".into(), str::to_owned);
    }
    if presentation.view.route == HubRoute::Review {
        let managed_launch_available = presentation
            .direct_openssh_review
            .as_ref()
            .is_some_and(|review| review.approval_action_enabled);
        return presentation.direct_openssh_diagnostic.map_or_else(
            || {
                if managed_launch_available {
                    "Choose an approval · protected checks run before launch".into()
                } else {
                    "Managed launch is unavailable · insert or copy the command and run it in your terminal".into()
                }
            },
            |diagnostic| managed_launch_recovery(diagnostic).into(),
        );
    }
    match &presentation.grant_review {
        GrantReviewState::Reviewing { .. } => "Reviewing selected files".into(),
        GrantReviewState::Ready { files, .. } => {
            format!("{} file(s) selected · review before scanning", files.len())
        }
        GrantReviewState::Error { .. } => operation_status.into(),
        GrantReviewState::None => match presentation.view.content_state {
            HubContentState::InitialSetup => "Ready for local SSH files".into(),
            HubContentState::Loading => "Preparing local inventory".into(),
            HubContentState::Ready => {
                let shown = format!(
                    "{} connection(s) shown · local browsing only",
                    presentation.view.rows.len()
                );
                if presentation.scan_note_count > 0 {
                    format!(
                        "{shown} · scan skipped {} item(s)",
                        presentation.scan_note_count
                    )
                } else {
                    shown
                }
            }
            HubContentState::FilteredEmpty => {
                "No matches · adjust or clear filters".into()
            }
            HubContentState::Empty => "Local inventory is empty".into(),
            HubContentState::PartialFailure => {
                "Some sources need attention · cached results remain".into()
            }
            HubContentState::Stale => "Cached results · refresh when ready".into(),
            HubContentState::Offline => "Offline · cached results remain".into(),
            _ => operation_status.into(),
        },
    }
}

fn draw_centered(
    sugarloaf: &mut Sugarloaf,
    panel: Rect,
    y: f32,
    value: &str,
    options: &DrawOpts,
    approximate_character_width: f32,
) {
    let maximum = (panel.width / approximate_character_width).floor().max(3.0) as usize;
    let visible = truncated(value, maximum);
    let width = sugarloaf.text_mut().measure(&visible, options);
    sugarloaf.text_mut().draw(
        panel.x + ((panel.width - width) * 0.5).max(2.0),
        y,
        &visible,
        options,
    );
}

struct HubIconCanvas<'a, 'font> {
    sugarloaf: &'a mut Sugarloaf<'font>,
    x: f32,
    y: f32,
    color: [f32; 4],
    fill: [f32; 4],
}

impl HubIconCanvas<'_, '_> {
    fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.sugarloaf.line(
            self.x + x1,
            self.y + y1,
            self.x + x2,
            self.y + y2,
            1.45,
            0.13,
            self.color,
            ORDER,
        );
    }

    fn outline(&mut self, x: f32, y: f32, width: f32, height: f32, radius: f32) {
        self.sugarloaf.rounded_rect(
            None,
            self.x + x,
            self.y + y,
            width,
            height,
            self.color,
            0.12,
            radius,
            ORDER,
        );
        let stroke = 1.4_f32.min(width * 0.2).min(height * 0.2);
        self.sugarloaf.rounded_rect(
            None,
            self.x + x + stroke,
            self.y + y + stroke,
            (width - stroke * 2.0).max(0.1),
            (height - stroke * 2.0).max(0.1),
            self.fill,
            0.13,
            (radius - stroke).max(0.0),
            ORDER,
        );
    }

    fn dot(&mut self, x: f32, y: f32, size: f32) {
        self.sugarloaf.rounded_rect(
            None,
            self.x + x,
            self.y + y,
            size,
            size,
            self.color,
            0.13,
            size * 0.5,
            ORDER,
        );
    }

    fn plus(&mut self, x: f32, y: f32, radius: f32) {
        self.line(x - radius, y, x + radius, y);
        self.line(x, y - radius, x, y + radius);
    }

    fn check(&mut self, x: f32, y: f32) {
        self.line(x, y + 2.0, x + 3.0, y + 5.0);
        self.line(x + 3.0, y + 5.0, x + 8.0, y - 1.0);
    }
}

fn draw_hub_icon(
    sugarloaf: &mut Sugarloaf,
    icon: HubIcon,
    x: f32,
    y: f32,
    color: [f32; 4],
    fill: [f32; 4],
) {
    let mut canvas = HubIconCanvas {
        sugarloaf,
        x,
        y,
        color,
        fill,
    };
    match icon {
        HubIcon::Connections => {
            canvas.outline(2.0, 2.5, 18.0, 6.5, 2.5);
            canvas.outline(2.0, 13.0, 18.0, 6.5, 2.5);
            canvas.dot(5.0, 4.8, 2.0);
            canvas.dot(5.0, 15.3, 2.0);
            canvas.line(10.0, 9.0, 10.0, 13.0);
        }
        HubIcon::FolderAdd => {
            canvas.line(2.0, 7.0, 8.0, 7.0);
            canvas.line(8.0, 7.0, 11.0, 10.0);
            canvas.line(11.0, 10.0, 20.0, 10.0);
            canvas.line(20.0, 10.0, 20.0, 20.0);
            canvas.line(20.0, 20.0, 2.0, 20.0);
            canvas.line(2.0, 20.0, 2.0, 7.0);
            canvas.plus(15.0, 15.0, 2.6);
        }
        HubIcon::Search => {
            canvas.outline(2.0, 2.0, 13.0, 13.0, 6.5);
            canvas.line(14.0, 14.0, 20.0, 20.0);
        }
        HubIcon::Group => {
            canvas.dot(2.0, 3.0, 3.0);
            canvas.dot(2.0, 10.0, 3.0);
            canvas.dot(2.0, 17.0, 3.0);
            canvas.line(8.0, 4.5, 20.0, 4.5);
            canvas.line(8.0, 11.5, 17.0, 11.5);
            canvas.line(8.0, 18.5, 19.0, 18.5);
        }
        HubIcon::Favorite => {
            for (x1, y1, x2, y2) in [
                (11.0, 2.0, 13.5, 8.0),
                (13.5, 8.0, 20.0, 8.5),
                (20.0, 8.5, 15.0, 12.5),
                (15.0, 12.5, 16.5, 19.0),
                (16.5, 19.0, 11.0, 15.5),
                (11.0, 15.5, 5.5, 19.0),
                (5.5, 19.0, 7.0, 12.5),
                (7.0, 12.5, 2.0, 8.5),
                (2.0, 8.5, 8.5, 8.0),
                (8.5, 8.0, 11.0, 2.0),
            ] {
                canvas.line(x1, y1, x2, y2);
            }
        }
        HubIcon::Recent => {
            canvas.outline(2.0, 2.0, 18.0, 18.0, 9.0);
            canvas.line(11.0, 6.0, 11.0, 11.0);
            canvas.line(11.0, 11.0, 15.0, 13.5);
        }
        HubIcon::Source => {
            canvas.outline(2.0, 3.0, 18.0, 6.0, 2.5);
            canvas.outline(2.0, 13.0, 18.0, 6.0, 2.5);
            canvas.dot(5.0, 5.0, 2.0);
            canvas.dot(5.0, 15.0, 2.0);
        }
        HubIcon::Clear => {
            canvas.line(5.0, 5.0, 17.0, 17.0);
            canvas.line(17.0, 5.0, 5.0, 17.0);
        }
        HubIcon::Shield => {
            canvas.line(11.0, 2.0, 18.0, 5.0);
            canvas.line(18.0, 5.0, 17.0, 14.0);
            canvas.line(17.0, 14.0, 11.0, 20.0);
            canvas.line(11.0, 20.0, 5.0, 14.0);
            canvas.line(5.0, 14.0, 4.0, 5.0);
            canvas.line(4.0, 5.0, 11.0, 2.0);
            canvas.check(7.0, 9.0);
        }
        HubIcon::Status => {
            canvas.outline(2.0, 2.0, 18.0, 18.0, 9.0);
            canvas.check(7.0, 9.0);
        }
    }
}
fn operation_status(presentation: &HubControllerPresentation) -> String {
    match &presentation.grant_review {
        GrantReviewState::Reviewing { .. } => {
            return "Reviewing the exact selected files; no scan has started.".into();
        }
        GrantReviewState::Ready { files, .. } => {
            return format!(
                "{} exact file(s) reviewed; inspect every path, then scan or cancel.",
                files.len()
            );
        }
        GrantReviewState::Error {
            diagnostic_code, ..
        } => {
            return format!(
                "The file selection was rejected ({diagnostic_code}); choose exact local OpenSSH files and try again."
            );
        }
        GrantReviewState::None => {}
    }
    match presentation.metadata_change {
        HubMetadataChangeState::Applying { .. } => {
            return "Saving reviewed public metadata with compare-and-swap.".into();
        }
        HubMetadataChangeState::Applied { revision, .. } => {
            return format!("Public metadata saved at revision {revision}.");
        }
        HubMetadataChangeState::Conflict {
            current_revision, ..
        } => {
            return format!(
                "Metadata changed elsewhere; revision {current_revision} was reloaded without overwriting it."
            );
        }
        HubMetadataChangeState::Error {
            diagnostic_code, ..
        } => {
            return format!(
                "Public metadata was not saved ({diagnostic_code}); current values remain available."
            );
        }
        HubMetadataChangeState::Idle => {}
    }
    match presentation.store_state {
        HubStoreState::Initializing => "Opening the private local stores.".into(),
        HubStoreState::Recovered => {
            "Recovered the last valid private store; review current values before editing.".into()
        }
        HubStoreState::Unavailable { diagnostic_code } => format!(
            "The private store is unavailable ({diagnostic_code}); browsing can continue but edits are disabled."
        ),
        HubStoreState::Ready => presentation.view.status_text.into(),
    }
}

fn grouping_label(grouping: HubCatalogGrouping) -> &'static str {
    match grouping {
        HubCatalogGrouping::None => "None",
        HubCatalogGrouping::Source => "Source",
        HubCatalogGrouping::Environment => "Environment",
        HubCatalogGrouping::Favorite => "Favorite",
    }
}

fn source_label(source: Option<HubCatalogSource>) -> &'static str {
    match source {
        None => "All",
        Some(HubCatalogSource::OpenSshUser) => "SSH user",
        Some(HubCatalogSource::OpenSshSystem) => "SSH system",
        Some(HubCatalogSource::SavedProfile) => "Saved",
        Some(HubCatalogSource::ImportedProfile) => "Imported",
    }
}

struct LiteralEditorFeedback<'a> {
    ime_preedit: Option<&'a str>,
    diagnostic: Option<&'a str>,
}

fn render_literal_destination_editor(
    sugarloaf: &mut Sugarloaf,
    panel: Rect,
    fields: [Rect; 3],
    values: [&str; 3],
    feedback: LiteralEditorFeedback<'_>,
    focus: &HubFocus,
    theme: &UiTheme,
) {
    let LiteralEditorFeedback {
        ime_preedit,
        diagnostic,
    } = feedback;
    rounded(sugarloaf, panel, theme.surface, 12.0);
    let tiny = panel.height < 180.0;
    let heading = text(15.0, color_u8(theme.text), true);
    let body = text(13.0, color_u8(theme.text), false);
    let small = text(11.0, color_u8(theme.muted_text), false);
    let warning = text(11.0, color_u8(theme.warning), false);
    if !tiny {
        let orb = Rect {
            x: panel.x + 14.0,
            y: panel.y + 12.0,
            width: 34.0,
            height: 34.0,
        };
        rounded(sugarloaf, orb, theme.raised, 10.0);
        draw_hub_icon(
            sugarloaf,
            HubIcon::Connections,
            orb.x + 6.0,
            orb.y + 6.0,
            theme.accent,
            theme.raised,
        );
        sugarloaf.text_mut().draw(
            panel.x + 58.0,
            panel.y + 16.0,
            "Enter a host",
            &heading,
        );
        sugarloaf.text_mut().draw(
            panel.x + 58.0,
            panel.y + 38.0,
            "Host required · user and port optional",
            &small,
        );
    }
    let focuses = [
        HubFocus::LiteralDestination,
        HubFocus::LiteralUser,
        HubFocus::LiteralPort,
    ];
    let placeholders = ["host.example.com", "user (optional)", "port"];
    let field_labels = ["Host", "User", "Port"];
    for index in 0..3 {
        let focused = focus == &focuses[index];
        if !tiny {
            sugarloaf.text_mut().draw(
                fields[index].x,
                fields[index].y - 16.0,
                field_labels[index],
                &small,
            );
        }
        rounded(
            sugarloaf,
            fields[index],
            if focused {
                theme.raised
            } else {
                theme.background
            },
            7.0,
        );
        let composed = if focused {
            format!("{}{}", values[index], ime_preedit.unwrap_or_default())
        } else {
            values[index].to_owned()
        };
        let visible_characters =
            (((fields[index].width - 12.0) / 7.0).floor() as usize).clamp(1, 72);
        let visible = if composed.is_empty() {
            truncated(placeholders[index], visible_characters)
        } else {
            truncated(&composed, visible_characters)
        };
        sugarloaf.text_mut().draw(
            fields[index].x + if tiny { 3.0 } else { 7.0 },
            fields[index].y + if tiny { 2.0 } else { 11.0 },
            &visible,
            if tiny { &small } else { &body },
        );
    }
    if !tiny {
        let fields_bottom = fields
            .iter()
            .map(|field| field.y + field.height)
            .fold(panel.y, f32::max);
        let message =
            diagnostic.unwrap_or("Local review only · nothing connects or saves");
        sugarloaf.text_mut().draw(
            panel.x + 14.0,
            fields_bottom + 12.0,
            &truncated(message, ((panel.width - 28.0) / 7.0).floor() as usize),
            if diagnostic.is_some() {
                &warning
            } else {
                &small
            },
        );
    }
}
fn render_tag_editor(
    sugarloaf: &mut Sugarloaf,
    panel: Rect,
    value: &str,
    ime_preedit: Option<&str>,
    diagnostic: Option<&str>,
    theme: &UiTheme,
) {
    rounded(sugarloaf, panel, theme.surface, 8.0);
    let heading = text(15.0, color_u8(theme.text), true);
    let body = text(13.0, color_u8(theme.text), false);
    let small = text(11.0, color_u8(theme.muted_text), false);
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + 16.0,
        "Edit public connection tags",
        &heading,
    );
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + 47.0,
        "Comma-separated tags; duplicates are removed case-insensitively.",
        &small,
    );
    let field = Rect {
        x: panel.x + 14.0,
        y: panel.y + 76.0,
        width: (panel.width - 28.0).max(1.0),
        height: 42.0,
    };
    rounded(sugarloaf, field, theme.background, 7.0);
    let composed = format!("{}{}", value, ime_preedit.unwrap_or_default());
    let visible = if composed.is_empty() {
        "No tags".to_owned()
    } else {
        truncated(&composed, 100)
    };
    sugarloaf
        .text_mut()
        .draw(field.x + 10.0, field.y + 11.0, &visible, &body);
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + 132.0,
        diagnostic.unwrap_or(
            "Enter reviews changes; Escape cancels. Keep credentials in your vault.",
        ),
        &small,
    );
}

fn render_metadata_review(
    sugarloaf: &mut Sugarloaf,
    panel: Rect,
    review: &MetadataChangeReview,
    theme: &UiTheme,
) {
    rounded(sugarloaf, panel, theme.surface, 8.0);
    let heading = text(15.0, color_u8(theme.text), true);
    let body = text(13.0, color_u8(theme.text), false);
    let small = text(11.0, color_u8(theme.muted_text), false);
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + 16.0,
        "Review public metadata change",
        &heading,
    );
    let favorite = format!(
        "Favorite  {} → {}",
        if review.before.favorite { "Yes" } else { "No" },
        if review.after.favorite { "Yes" } else { "No" }
    );
    let tags = format!(
        "Tags  {} → {}",
        display_tags(&review.before.tags),
        display_tags(&review.after.tags)
    );
    sugarloaf
        .text_mut()
        .draw(panel.x + 14.0, panel.y + 51.0, &favorite, &body);
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + 80.0,
        &truncated(&tags, 110),
        &body,
    );
    let revision = format!(
        "Expected metadata revision {} · compare-and-swap; conflicts reload current values.",
        review.expected_revision
    );
    sugarloaf
        .text_mut()
        .draw(panel.x + 14.0, panel.y + 116.0, &revision, &small);
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + 142.0,
        "Only favorite and tags can change. Recent history, credentials, auth, network, process, and PTY state stay untouched.",
        &small,
    );
}

fn display_tags(tags: &[String]) -> String {
    if tags.is_empty() {
        "None".into()
    } else {
        truncated(&tags.join(", "), 48)
    }
}

fn render_grant_review(
    sugarloaf: &mut Sugarloaf,
    panel: Rect,
    files: &[ReviewedGrantFile],
    selected: usize,
    theme: &UiTheme,
) {
    rounded(sugarloaf, panel, theme.surface, 8.0);
    let heading = text(14.0, color_u8(theme.text), true);
    let body = text(12.0, color_u8(theme.text), false);
    let small = text(11.0, color_u8(theme.muted_text), false);
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + 13.0,
        "Review every exact file before scanning",
        &heading,
    );
    let position = format!(
        "{} selected · reviewing {} of {}",
        files.len(),
        selected.saturating_add(1).min(files.len()),
        files.len()
    );
    sugarloaf
        .text_mut()
        .draw(panel.x + 14.0, panel.y + 37.0, &position, &small);
    let row_height = 30.0;
    let available = (panel.height - 92.0).max(row_height);
    let capacity = ((available / row_height).floor() as usize).clamp(1, 16);
    let selected = selected.min(files.len().saturating_sub(1));
    let start = selected
        .saturating_sub(capacity / 2)
        .min(files.len().saturating_sub(capacity));
    for (offset, file) in files.iter().skip(start).take(capacity).enumerate() {
        let index = start + offset;
        let row = Rect {
            x: panel.x + 10.0,
            y: panel.y + 60.0 + offset as f32 * row_height,
            width: panel.width - 20.0,
            height: row_height - 3.0,
        };
        rounded(
            sugarloaf,
            row,
            if index == selected {
                theme.raised
            } else {
                theme.background
            },
            5.0,
        );
        let kind = match file.kind {
            automexia_devops_ssh::GrantKind::User => "User",
            automexia_devops_ssh::GrantKind::System => "System",
        };
        let value = format!(
            "{}. [{}] {}",
            index.saturating_add(1),
            kind,
            truncated(&file.display_path, 110)
        );
        sugarloaf
            .text_mut()
            .draw(row.x + 8.0, row.y + 6.0, &value, &body);
    }
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + panel.height - 23.0,
        "↑/↓, Page Up/Down, Home/End to inspect · Enter confirms · Esc cancels",
        &small,
    );
}

/// What the last scan left out and why, one note per row. A long list is
/// walked with the cursor, like the file review, so a small card still reaches
/// every note.
fn render_scan_notes(
    sugarloaf: &mut Sugarloaf,
    panel: Rect,
    notes: &ScanNotes,
    cursor: usize,
    theme: &UiTheme,
) {
    rounded(sugarloaf, panel, theme.surface, 8.0);
    let heading = text(14.0, color_u8(theme.text), true);
    let body = text(12.0, color_u8(theme.text), false);
    let small = text(11.0, color_u8(theme.muted_text), false);
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + 13.0,
        "What the scan skipped",
        &heading,
    );
    let summary = format!(
        "{} item(s) left out on purpose · nothing was changed or run",
        notes.total
    );
    sugarloaf.text_mut().draw(
        panel.x + 14.0,
        panel.y + 37.0,
        &truncated(
            &summary,
            ((panel.width - 28.0) / 6.0).floor().max(8.0) as usize,
        ),
        &small,
    );
    let row_height = 40.0;
    let available = (panel.height - 124.0).max(row_height);
    let capacity = ((available / row_height).floor() as usize).clamp(1, 16);
    let selected = cursor.min(notes.notes.len().saturating_sub(1));
    let start = selected
        .saturating_sub(capacity / 2)
        .min(notes.notes.len().saturating_sub(capacity));
    let characters = ((panel.width - 36.0) / 7.0).floor().max(8.0) as usize;
    for (offset, note) in notes.notes.iter().skip(start).take(capacity).enumerate() {
        let index = start + offset;
        let row = Rect {
            x: panel.x + 10.0,
            y: panel.y + 60.0 + offset as f32 * row_height,
            width: (panel.width - 20.0).max(1.0),
            height: row_height - 4.0,
        };
        rounded(
            sugarloaf,
            row,
            if index == selected {
                theme.raised
            } else {
                theme.background
            },
            5.0,
        );
        sugarloaf.text_mut().draw(
            row.x + 8.0,
            row.y + 4.0,
            &truncated(&note.message, characters),
            &body,
        );
        let detail = format!(
            "{} · {} time{}",
            note.file,
            note.count,
            if note.count == 1 { "" } else { "s" }
        );
        sugarloaf.text_mut().draw(
            row.x + 8.0,
            row.y + 21.0,
            &truncated(&detail, characters),
            &small,
        );
    }
    if notes.omitted() > 0 {
        sugarloaf.text_mut().draw(
            panel.x + 14.0 + 110.0 + 12.0,
            panel.y + panel.height - 38.0,
            &truncated(
                &format!(
                    "{} more item(s) of other kinds are not listed",
                    notes.omitted()
                ),
                ((panel.width - 150.0) / 6.0).floor().max(8.0) as usize,
            ),
            &small,
        );
    }
}

fn bounded_to(rect: Rect, bounds: Rect) -> Rect {
    let width = rect.width.max(1.0).min(bounds.width.max(1.0));
    let height = rect.height.max(1.0).min(bounds.height.max(1.0));
    let maximum_x = bounds.x + bounds.width - width;
    let maximum_y = bounds.y + bounds.height - height;
    Rect {
        x: rect.x.clamp(bounds.x, maximum_x.max(bounds.x)),
        y: rect.y.clamp(bounds.y, maximum_y.max(bounds.y)),
        width,
        height,
    }
}

fn inset(rect: Rect, amount: f32) -> Rect {
    Rect {
        x: rect.x + amount,
        y: rect.y + amount,
        width: (rect.width - amount * 2.0).max(1.0),
        height: (rect.height - amount * 2.0).max(1.0),
    }
}

fn rounded(sugarloaf: &mut Sugarloaf, rect: Rect, color: [f32; 4], radius: f32) {
    sugarloaf.rounded_rect(
        None,
        rect.x,
        rect.y,
        rect.width,
        rect.height,
        color,
        0.1,
        radius,
        ORDER,
    );
}

fn text(font_size: f32, color: [u8; 4], bold: bool) -> DrawOpts {
    DrawOpts {
        font_size,
        color,
        bold,
        ..DrawOpts::default()
    }
}

#[derive(Clone, Copy)]
struct HubControlStyle<'a> {
    options: &'a DrawOpts,
    theme: &'a UiTheme,
}

fn filter_button(
    sugarloaf: &mut Sugarloaf,
    rect: Rect,
    label: &str,
    icon: HubIcon,
    icon_color: [f32; 4],
    active: bool,
    style: HubControlStyle<'_>,
) {
    let HubControlStyle { options, theme } = style;
    let fill = if active { theme.raised } else { theme.surface };
    rounded(sugarloaf, rect, fill, 8.0);
    let maximum = (((rect.width - 34.0) / 7.0).floor() as usize).max(3);
    let visible = truncated(label, maximum);
    let label_width = sugarloaf.text_mut().measure(&visible, options);
    let content_width = 22.0 + 7.0 + label_width;
    let start = rect.x + ((rect.width - content_width) * 0.5).max(5.0);
    draw_hub_icon(
        sugarloaf,
        icon,
        start,
        rect.y + (rect.height - 22.0) * 0.5,
        icon_color,
        fill,
    );
    sugarloaf.text_mut().draw(
        start + 29.0,
        rect.y + ((rect.height - options.font_size) * 0.5).max(3.0) - 1.0,
        &visible,
        options,
    );
}

fn action_button(
    sugarloaf: &mut Sugarloaf,
    rect: Rect,
    label: &str,
    icon: HubIcon,
    fill: [f32; 4],
    icon_color: [f32; 4],
    style: HubControlStyle<'_>,
) {
    let HubControlStyle { options, theme } = style;
    action_button_with_shortcut(
        sugarloaf,
        rect,
        (label, None),
        icon,
        fill,
        icon_color,
        HubControlStyle { options, theme },
    );
}

fn action_button_with_shortcut(
    sugarloaf: &mut Sugarloaf,
    rect: Rect,
    label: (&str, Option<&str>),
    icon: HubIcon,
    fill: [f32; 4],
    icon_color: [f32; 4],
    style: HubControlStyle<'_>,
) {
    let HubControlStyle { options, theme } = style;
    let (label, shortcut) = label;
    rounded(sugarloaf, rect, fill, 9.0);
    let shortcut_space = if shortcut.is_some() { 31.0 } else { 0.0 };
    let maximum = (((rect.width - 38.0 - shortcut_space) / 7.0).floor() as usize).max(1);
    let visible = truncated(label, maximum);
    let label_width = sugarloaf.text_mut().measure(&visible, options);
    let content_width = 22.0 + 8.0 + label_width;
    let available_width = (rect.width - shortcut_space).max(1.0);
    let start = rect.x + ((available_width - content_width) * 0.5).max(4.0);
    draw_hub_icon(
        sugarloaf,
        icon,
        start,
        rect.y + (rect.height - 22.0) * 0.5,
        icon_color,
        fill,
    );
    sugarloaf.text_mut().draw(
        start + 30.0,
        rect.y + ((rect.height - options.font_size) * 0.5).max(3.0) - 1.0,
        &visible,
        options,
    );
    if let Some(shortcut) = shortcut {
        let key = Rect {
            x: rect.x + rect.width - 27.0,
            y: rect.y + (rect.height - 20.0) * 0.5,
            width: 20.0,
            height: 20.0,
        };
        rounded(sugarloaf, key, theme.background, 6.0);
        let key_options = text(9.0, color_u8(theme.muted_text), true);
        let width = sugarloaf.text_mut().measure(shortcut, &key_options);
        sugarloaf.text_mut().draw(
            key.x + (key.width - width) * 0.5,
            key.y + 5.0,
            shortcut,
            &key_options,
        );
    }
}
fn section_tab(
    sugarloaf: &mut Sugarloaf,
    rect: Rect,
    label: &str,
    shortcut: &str,
    selected: bool,
    options: &DrawOpts,
    theme: &UiTheme,
) {
    let fill = if selected {
        theme.raised
    } else {
        theme.surface
    };
    rounded(sugarloaf, rect, fill, 10.0);
    let key_options = text(9.0, color_u8(theme.muted_text), true);
    let key_width = 20.0;
    let label_width = sugarloaf.text_mut().measure(label, options);
    let content_width = if label.is_empty() {
        key_width
    } else {
        label_width + 7.0 + key_width
    };
    let x = rect.x + ((rect.width - content_width) * 0.5).max(4.0);
    if !label.is_empty() {
        sugarloaf.text_mut().draw(
            x,
            rect.y + ((rect.height - options.font_size) * 0.5).max(3.0) - 1.0,
            label,
            options,
        );
    }
    let key = Rect {
        x: x + if label.is_empty() {
            0.0
        } else {
            label_width + 7.0
        },
        y: rect.y + (rect.height - 20.0) * 0.5,
        width: key_width,
        height: 20.0,
    };
    rounded(
        sugarloaf,
        key,
        if selected {
            theme.background
        } else {
            theme.raised
        },
        6.0,
    );
    let width = sugarloaf.text_mut().measure(shortcut, &key_options);
    sugarloaf.text_mut().draw(
        key.x + (key.width - width) * 0.5,
        key.y + 5.0,
        shortcut,
        &key_options,
    );
}

fn close_button(
    sugarloaf: &mut Sugarloaf,
    rect: Rect,
    options: &DrawOpts,
    theme: &UiTheme,
) {
    rounded(sugarloaf, rect, theme.surface, 10.0);
    let close = text(options.font_size, color_u8(theme.danger), true);
    let width = sugarloaf.text_mut().measure("×", &close);
    sugarloaf.text_mut().draw(
        rect.x + (rect.width - width) * 0.5,
        rect.y + ((rect.height - close.font_size) * 0.5).max(3.0) - 1.0,
        "×",
        &close,
    );
}

fn button(
    sugarloaf: &mut Sugarloaf,
    rect: Rect,
    label: &str,
    disabled: bool,
    options: &DrawOpts,
    theme: &UiTheme,
) {
    rounded(
        sugarloaf,
        rect,
        if disabled {
            theme.surface
        } else {
            theme.raised
        },
        7.0,
    );
    let width = sugarloaf.text_mut().measure(label, options);
    sugarloaf.text_mut().draw(
        rect.x + ((rect.width - width) * 0.5).max(4.0),
        rect.y + ((rect.height - options.font_size) * 0.5).max(3.0) - 1.0,
        label,
        options,
    );
}

fn wrap_without_truncation(value: &str, max_graphemes: usize) -> Vec<String> {
    let maximum = max_graphemes.max(1);
    if value.is_empty() {
        return vec![String::new()];
    }
    let mut remaining = value;
    let mut lines = Vec::new();
    while !remaining.is_empty() {
        let (mut prefix, mut rest) = split_grapheme_prefix(remaining, maximum);
        if !rest.is_empty() {
            // Keep words whole: take the spaces that follow a finished word
            // with it, or end the line after its last space when the cut would
            // split a word. A very long word is still split.
            if rest.starts_with(' ') {
                let spaces = rest.len() - rest.trim_start_matches(' ').len();
                prefix = &remaining[..prefix.len() + spaces];
                rest = &remaining[prefix.len()..];
            } else if !prefix.ends_with(' ') {
                if let Some(space) = prefix.rfind(' ') {
                    let head = &prefix[..=space];
                    if !split_grapheme_prefix(head, maximum / 2).1.is_empty() {
                        prefix = head;
                        rest = &remaining[head.len()..];
                    }
                }
            }
        }
        lines.push(prefix.to_owned());
        remaining = rest;
    }
    lines
}
fn truncated(value: &str, max_graphemes: usize) -> String {
    // Hub labels historically add the marker outside their retained-text
    // budget. Keep that policy separate from API label compaction.
    let (prefix, rest) = split_grapheme_prefix(value, max_graphemes);
    let mut result = prefix.to_owned();
    if !rest.is_empty() {
        result.push('…');
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automexia::connections::{
        HubLibrarySnapshot, HubMetadataChangeState, HubStoreState, PlatformFamily,
    };
    use automexia_ui_model::connection_hub::{
        project_connection_hub, HubContentState, HubFocus, HubProjectionRequest,
        HubRoute, HubVisualPreferences, Viewport as ModelViewport,
    };

    pub(super) fn presentation() -> HubControllerPresentation {
        let view = project_connection_hub(HubProjectionRequest {
            viewport: ModelViewport::new(1280.0, 720.0, 1.0),
            preferences: HubVisualPreferences::default(),
            content_state: HubContentState::InitialSetup,
            route: HubRoute::Results,
            connections: &[],
            selected_id: None,
            focus: HubFocus::Results,
            opener_id: "terminal-grid",
            live_announcement: None,
            literal_destination_entry: false,
            literal_destination_valid: false,
        });
        HubControllerPresentation {
            ssh_picker: false,
            profile_editor: None,
            credential_editor: None,
            view,
            query: String::new(),
            catalog_query: Default::default(),
            row_group_labels: Vec::new(),
            ime_preedit: None,
            literal_destination: None,
            literal_user: None,
            literal_port: None,
            literal_destination_diagnostic: None,
            literal_destination_valid: false,
            grant_review_offset: 0,
            metadata_review: None,
            tag_editor: None,
            selected_entry: None,
            direct_openssh_review: None,
            direct_openssh_diagnostic: None,
            grant_review: GrantReviewState::None,
            metadata_change: HubMetadataChangeState::Idle,
            library: HubLibrarySnapshot::default(),
            store_state: HubStoreState::Ready,
            setup_guidance: crate::automexia::connections::platform_setup_guidance(
                PlatformFamily::Windows,
            ),
            disabled_actions: Vec::new(),
            workspace_catalog: None,
            workspace_restore: None,
            provider_catalog: None,
            provider_review: None,
            rescan_file_count: 0,
            scan_note_count: 0,
            scan_notes: None,
            scan_notes_cursor: 0,
        }
    }

    #[test]
    fn ssh_picker_hides_unrelated_section_hit_targets_and_keeps_close() {
        for scale in [1.0, 1.5, 2.0] {
            let mut p = presentation();
            p.ssh_picker = true;
            let dimensions = (1280.0 * scale, 800.0 * scale, scale);
            let layout = ConnectionHub::layout(&p, dimensions);
            let mut hub = ConnectionHub::default();
            hub.set_presentation(Some(p));
            let tabs = hub_tabs(&layout);
            for rect in [tabs.0, tabs.1, tabs.2, tabs.3, tabs.4] {
                let hit = hub.hit_test(
                    rect.x + rect.width / 2.0,
                    rect.y + rect.height / 2.0,
                    dimensions,
                );
                assert!(!matches!(
                    hit,
                    Some(
                        ConnectionHubHit::OpenConnections
                            | ConnectionHubHit::OpenWorkspaces
                            | ConnectionHubHit::OpenProviders
                            | ConnectionHubHit::OpenCredentials
                            | ConnectionHubHit::OpenProfiles
                    )
                ));
            }
            let rect = layout.close;
            assert_eq!(
                hub.hit_test(
                    rect.x + rect.width / 2.0,
                    rect.y + rect.height / 2.0,
                    dimensions
                ),
                Some(ConnectionHubHit::Close)
            );
        }
    }

    fn review_presentation() -> HubControllerPresentation {
        let mut presentation = presentation();
        presentation.view.route = HubRoute::Review;
        presentation.view.content_state = HubContentState::Ready;
        presentation.direct_openssh_review =
            Some(automexia_ui_model::connection_hub::ConnectionReviewView {
                layout: HubLayout::Wide,
                sections: [
                    ("identity", "Identity readiness", "Verification pending"),
                    ("target", "Public target", "host.example.invalid"),
                    (
                        "transport",
                        "Transport and route",
                        "System OpenSSH · direct",
                    ),
                    ("executable", "Executable", "ssh · verification pending"),
                    ("host-trust", "Host trust policy", "Changed keys blocked"),
                    ("capabilities", "Exact capability", "session.launch"),
                    ("risk", "Environment risk", "Development"),
                    ("destination", "Open in", "Pane tab"),
                    ("argv", "Argument shape", "ssh <destination>"),
                ]
                .into_iter()
                .map(|(id, heading, summary)| {
                    automexia_ui_model::connection_hub::ReviewSectionView {
                        id: id.into(),
                        heading,
                        summary: summary.into(),
                        blocking: false,
                    }
                })
                .collect(),
                tunnels: Vec::new(),
                changed_fields: Vec::new(),
                warnings: Vec::new(),
                primary_label: "Check & allow once  [A / Enter]",
                execution_enabled: false,
                approval_action_enabled: true,
                allow_session_enabled: true,
                accessibility_tree: Vec::new(),
            });
        presentation
    }

    #[test]
    fn keyboard_reveal_hub_selected_result_is_painted_and_hit_testable() {
        for dimensions in [
            (1280.0, 720.0, 1.0),
            (1920.0, 1080.0, 1.5),
            (520.0, 650.0, 1.0),
        ] {
            for grouped in [false, true] {
                let mut p = presentation();
                p.view.content_state = HubContentState::Ready;
                p.view.rows = (0..20)
                    .map(
                        |index| automexia_ui_model::connection_hub::ConnectionRowView {
                            id: format!("shell-{index}"),
                            display_name: format!("Shell {index}"),
                            provider_label: "SSH",
                            target: "shell.example.test".into(),
                            identity: "System agent".into(),
                            environment: "Development".into(),
                            risk_label: "Low",
                            state_label: "Saved",
                            primary_action_label: "Review",
                            favorite: false,
                            selected: index == 19,
                            accessibility_label: format!("Shell {index}"),
                        },
                    )
                    .collect();
                p.row_group_labels = (0..20)
                    .map(|index| {
                        (grouped && index % 3 == 0).then(|| "Development".into())
                    })
                    .collect();
                let layout = ConnectionHub::layout(&p, dimensions);
                assert!(!layout.rows.is_empty());
                let mut hub = ConnectionHub::default();
                hub.set_presentation(Some(p));
                assert!(layout.rows.iter().any(|(row, _)| hub.hit_test(
                    row.x + 10.0, row.y + row.height * 0.5, dimensions)
                    == Some(ConnectionHubHit::SelectRow { visible_index: 19 })),
                    "the selected result must have visible geometry at {dimensions:?}, grouped={grouped}");
                for (index, (row, favorite)) in layout.rows.iter().enumerate() {
                    assert!(
                        row.y + row.height
                            <= layout.card.y + layout.card.height - 68.0 + 0.01
                    );
                    assert_eq!(
                        hub.hit_test(
                            favorite.x + favorite.width * 0.5,
                            favorite.y + favorite.height * 0.5,
                            dimensions
                        ),
                        Some(ConnectionHubHit::ToggleFavorite {
                            visible_index: layout.row_start + index
                        })
                    );
                }
            }
        }
    }

    #[test]
    fn populated_catalog_is_hidden_behind_editors_and_restored_after_cancel() {
        let mut original = presentation();
        original.view.content_state = HubContentState::Ready;
        original
            .view
            .rows
            .push(automexia_ui_model::connection_hub::ConnectionRowView {
                id: "saved-shell".into(),
                display_name: "Team shell".into(),
                provider_label: "SSH",
                target: "shell.example.test".into(),
                identity: "System agent".into(),
                environment: "Development".into(),
                risk_label: "Low",
                state_label: "Saved",
                primary_action_label: "Review",
                favorite: false,
                selected: true,
                accessibility_label: "Team shell".into(),
            });
        let dimensions = (1280.0, 720.0, 1.0);
        assert_eq!(ConnectionHub::layout(&original, dimensions).rows.len(), 1);
        for literal in [true, false] {
            let mut covered = original.clone();
            if literal {
                covered.literal_destination = Some(String::new());
            } else {
                covered.tag_editor = Some("development".into());
            }
            let layout = ConnectionHub::layout(&covered, dimensions);
            assert!(layout.overlay_panel.is_some());
            assert!(
                layout.rows.is_empty(),
                "catalog glyphs must not bleed through an editor"
            );
            assert!(layout.inspector.is_none());
            covered.literal_destination = None;
            covered.tag_editor = None;
            assert_eq!(ConnectionHub::layout(&covered, dimensions).rows.len(), 1);
        }
    }

    #[test]
    fn literal_destination_dialog_is_responsive_focusable_and_blocks_underlying_hits() {
        for dimensions in [
            (90.0, 70.0, 1.0),
            (640.0, 360.0, 2.0),
            (1280.0, 720.0, 1.0),
            (7680.0, 4320.0, 2.0),
        ] {
            let mut presentation = presentation();
            presentation.view.content_state = HubContentState::Ready;
            presentation.view.focus = HubFocus::LiteralDestination;
            presentation.literal_destination = Some("host.example.invalid".into());
            presentation.literal_user = Some("operator".into());
            presentation.literal_port = Some("2222".into());
            presentation.literal_destination_valid = true;
            let layout = ConnectionHub::layout(&presentation, dimensions);
            let panel = layout.overlay_panel.unwrap();
            let field = layout.literal_destination_field.unwrap();
            let user = layout.literal_user_field.unwrap();
            let port = layout.literal_port_field.unwrap();
            let confirm = layout.overlay_confirm.unwrap();
            let cancel = layout.overlay_cancel.unwrap();
            assert!(!layout.catalog_chrome_visible);
            assert!(layout.setup_panel.is_none());
            for rect in [
                panel,
                field,
                user,
                port,
                confirm,
                cancel,
                layout.review_host,
            ] {
                assert!(rect.x >= layout.card.x);
                assert!(rect.y >= layout.card.y);
                assert!(rect.x + rect.width <= layout.card.x + layout.card.width);
                assert!(rect.y + rect.height <= layout.card.y + layout.card.height);
            }

            let underlying = layout.filters[0];
            let mut hub = ConnectionHub::default();
            hub.set_presentation(Some(presentation));
            assert_ne!(
                hub.hit_test(
                    layout.close.x + layout.close.width * 0.5,
                    layout.close.y + layout.close.height * 0.5,
                    dimensions,
                ),
                Some(ConnectionHubHit::Close),
                "the nested host editor's Cancel action must replace the overlapping top-level close hit target",
            );
            assert_eq!(
                hub.hit_test(field.x + 1.0, field.y + 1.0, dimensions),
                Some(ConnectionHubHit::LiteralDestinationField)
            );
            assert_eq!(
                hub.hit_test(user.x + 1.0, user.y + 1.0, dimensions),
                Some(ConnectionHubHit::LiteralUserField)
            );
            assert_eq!(
                hub.hit_test(port.x + 1.0, port.y + 1.0, dimensions),
                Some(ConnectionHubHit::LiteralPortField)
            );
            assert_eq!(
                hub.hit_test(confirm.x + 1.0, confirm.y + 1.0, dimensions),
                Some(ConnectionHubHit::ConfirmLiteralDestination)
            );
            assert_eq!(
                hub.hit_test(cancel.x + 1.0, cancel.y + 1.0, dimensions),
                Some(ConnectionHubHit::CancelLiteralDestination)
            );
            if !panel.contains(underlying.x + 1.0, underlying.y + 1.0) {
                assert_eq!(
                    hub.hit_test(underlying.x + 1.0, underlying.y + 1.0, dimensions),
                    Some(ConnectionHubHit::Inert)
                );
            }
        }

        let mut invalid = presentation();
        invalid.literal_destination = Some(String::new());
        invalid.literal_destination_valid = false;
        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConnectionHub::layout(&invalid, dimensions);
        let confirm = layout.overlay_confirm.unwrap();
        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(invalid));
        assert_eq!(
            hub.hit_test(confirm.x + 1.0, confirm.y + 1.0, dimensions),
            Some(ConnectionHubHit::Inert)
        );
    }

    #[test]
    fn literal_destination_dialog_uses_a_focused_card_and_accessible_actions() {
        let mut presentation = presentation();
        presentation.view.content_state = HubContentState::Ready;
        presentation.view.focus = HubFocus::LiteralDestination;
        presentation.literal_destination = Some("host.example.invalid".into());
        presentation.literal_user = Some("operator".into());
        presentation.literal_port = Some("2222".into());
        presentation.literal_destination_valid = true;
        let dimensions = (1_600.0, 900.0, 1.0);
        let layout = ConnectionHub::layout(&presentation, dimensions);

        assert_eq!(layout.card.width, 840.0);
        assert_eq!(layout.card.height, 420.0);
        assert!(layout.overlay_panel.unwrap().height <= 280.0);
        for action in [
            layout.overlay_confirm.unwrap(),
            layout.overlay_cancel.unwrap(),
        ] {
            assert!(action.width >= 100.0);
            assert!(action.height >= 40.0);
        }

        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(presentation));
        assert_eq!(
            hub.hit_test(
                layout.close.x + layout.close.width * 0.5,
                layout.close.y + layout.close.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::CancelLiteralDestination)
        );
    }

    #[test]
    fn literal_destination_fields_stack_before_they_become_unusable() {
        let mut presentation = presentation();
        presentation.view.content_state = HubContentState::Ready;
        presentation.literal_destination = Some("host.example.invalid".into());
        presentation.literal_user = Some("operator".into());
        presentation.literal_port = Some("2222".into());
        presentation.literal_destination_valid = true;
        let layout = ConnectionHub::layout(&presentation, (560.0, 520.0, 1.0));
        let host = layout.literal_destination_field.unwrap();
        let user = layout.literal_user_field.unwrap();
        let port = layout.literal_port_field.unwrap();

        assert!(host.width >= 480.0);
        assert!(user.y > host.y);
        assert_eq!(port.y, user.y);
        for field in [host, user, port] {
            assert!(field.height >= 40.0);
        }
    }

    #[test]
    fn connection_review_is_responsive_and_exposes_all_pointer_decisions() {
        for dimensions in [
            (360.0, 280.0, 1.0),
            (1280.0, 720.0, 1.0),
            (7680.0, 4320.0, 2.0),
        ] {
            let presentation = review_presentation();
            let layout = ConnectionHub::layout(&presentation, dimensions);
            let panel = layout.connection_review_panel.unwrap();
            let back = layout.connection_review_back.unwrap();
            let insert = layout.connection_review_insert.unwrap();
            let copy = layout.connection_review_copy.unwrap();
            let primary = layout.connection_review_primary.unwrap();
            let session = layout.connection_review_session.unwrap();
            let deny = layout.connection_review_deny.unwrap();
            assert_eq!(layout.connection_review_cards.len(), 3);
            assert!(!layout.catalog_chrome_visible);
            assert!(layout.setup_panel.is_none());
            assert!(layout.rows.is_empty());
            assert_eq!(
                status_summary(&presentation, "ignored"),
                "Choose an approval · protected checks run before launch"
            );
            if dimensions == (360.0, 280.0, 1.0) {
                assert!(layout
                    .connection_review_cards
                    .iter()
                    .all(|card| card.height >= 20.0));
            }
            for rect in layout
                .connection_review_cards
                .iter()
                .copied()
                .chain([panel, back, insert, copy, primary, session, deny])
            {
                assert!(rect.x >= layout.card.x);
                assert!(rect.y >= layout.card.y);
                assert!(rect.x + rect.width <= layout.card.x + layout.card.width);
                assert!(rect.y + rect.height <= layout.card.y + layout.card.height);
            }
            // The five action targets share one row and never overlap.
            for (left, right) in [
                (insert, copy),
                (copy, primary),
                (primary, session),
                (session, deny),
            ] {
                assert!(left.x + left.width <= right.x);
                assert!(left.width >= 1.0 && right.width >= 1.0);
            }
            let mut hub = ConnectionHub::default();
            hub.set_presentation(Some(presentation));
            assert_eq!(
                hub.hit_test(back.x + 1.0, back.y + 1.0, dimensions),
                Some(ConnectionHubHit::BackToResults)
            );
            assert_eq!(
                hub.hit_test(insert.x + 1.0, insert.y + 1.0, dimensions),
                Some(ConnectionHubHit::InsertCommand)
            );
            assert_eq!(
                hub.hit_test(copy.x + 1.0, copy.y + 1.0, dimensions),
                Some(ConnectionHubHit::CopyCommand)
            );
            assert_eq!(
                hub.hit_test(primary.x + 1.0, primary.y + 1.0, dimensions),
                Some(ConnectionHubHit::ApproveOnce)
            );
            assert_eq!(
                hub.hit_test(session.x + 1.0, session.y + 1.0, dimensions),
                Some(ConnectionHubHit::ApproveSession)
            );
            assert_eq!(
                hub.hit_test(deny.x + 1.0, deny.y + 1.0, dimensions),
                Some(ConnectionHubHit::DenyManagedLaunch)
            );
        }
    }

    fn assert_hint_ladder(candidates: &[&str]) {
        assert!(!candidates.is_empty());
        assert!(
            candidates
                .windows(2)
                .all(|pair| pair[0].chars().count() >= pair[1].chars().count()),
            "candidates must run from most to least detailed: {candidates:?}"
        );
        assert!(
            candidates
                .last()
                .is_some_and(|last| last.contains("Esc") && last.chars().count() <= 40),
            "the shortest candidate must always leave a way out: {candidates:?}"
        );
    }

    #[test]
    fn footer_hint_lists_only_keys_the_current_view_accepts() {
        let mut p = presentation();
        let setup = footer_hint_candidates(&p);
        assert_hint_ladder(setup);
        assert_eq!(setup[0], "Esc / Backspace / Alt+Left: back");
        assert!(
            setup.iter().all(|hint| !hint.contains("G: group")),
            "filter keys are inert until there is a catalog"
        );

        p.view.content_state = HubContentState::Ready;
        let ready = footer_hint_candidates(&p);
        assert_hint_ladder(ready);
        for key in [
            "Enter: review",
            "Space: favorite",
            "/: search",
            "G: group",
            "V: favorites",
            "R: recent",
            "S: source",
            "T: tags",
            "X: clear",
        ] {
            assert!(ready[0].contains(key), "missing {key} in {:?}", ready[0]);
        }

        assert!(
            ready.iter().all(|hint| !hint.contains("U:")),
            "scan again is not advertised before any file was confirmed"
        );
        p.rescan_file_count = 1;
        let rescannable = footer_hint_candidates(&p);
        assert_hint_ladder(rescannable);
        assert!(rescannable[0].contains("U: scan again"));
        assert!(
            rescannable[..rescannable.len() - 1]
                .iter()
                .all(|hint| hint.contains("U: ")),
            "every detailed hint keeps the scan key once it is available"
        );
        p.rescan_file_count = 0;

        p.view.focus = HubFocus::Search;
        let searching = footer_hint_candidates(&p);
        assert_hint_ladder(searching);
        assert!(searching[0].starts_with("Type to filter"));
        assert!(
            searching.iter().all(|hint| !hint.contains("G: group")),
            "letters type into the search field instead of filtering"
        );

        p.view.focus = HubFocus::Results;
        for route in [HubRoute::Workspaces, HubRoute::Providers] {
            p.view.route = route;
            let hints = footer_hint_candidates(&p);
            assert_hint_ladder(hints);
            assert!(hints[0].starts_with("Up / Down: move | Enter: review"));
        }

        let mut p = presentation();
        p.literal_destination = Some(String::new());
        let literal = footer_hint_candidates(&p);
        assert_hint_ladder(literal);
        assert!(literal[0].starts_with("Tab: next field | Enter: review command"));

        let mut p = presentation();
        p.tag_editor = Some(String::new());
        let tags = footer_hint_candidates(&p);
        assert_hint_ladder(tags);
        assert!(tags[0].contains("Comma-separated tags"));

        let mut p = presentation();
        p.ssh_picker = true;
        let picker = footer_hint_candidates(&p);
        assert_hint_ladder(picker);
        assert!(picker[0].starts_with("Uses system OpenSSH | Enter: preview"));
    }

    #[test]
    fn review_footer_hint_never_advertises_a_disabled_approval() {
        let mut p = review_presentation();
        let enabled = footer_hint_candidates(&p);
        assert_hint_ladder(enabled);
        assert!(enabled[0].contains("Enter: allow once"));
        assert!(enabled[0].contains("I: insert command"));
        assert!(enabled[0].contains("C: copy command"));
        assert!(enabled[0].contains("D: deny"));

        let review = p.direct_openssh_review.as_mut().unwrap();
        review.approval_action_enabled = false;
        review.allow_session_enabled = false;
        let disabled = footer_hint_candidates(&p);
        assert_hint_ladder(disabled);
        assert!(disabled[0].starts_with("I: insert command | C: copy command"));
        assert!(disabled
            .iter()
            .all(|hint| !hint.contains("allow") && !hint.contains("D: deny")));

        p.direct_openssh_review = None;
        assert_hint_ladder(footer_hint_candidates(&p));
    }

    #[test]
    fn unavailable_connection_still_allows_cancel_and_reports_copy_truthfully() {
        let mut presentation = review_presentation();
        let review = presentation.direct_openssh_review.as_mut().unwrap();
        review.approval_action_enabled = false;
        review.allow_session_enabled = false;
        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConnectionHub::layout(&presentation, dimensions);
        let insert = layout.connection_review_insert.unwrap();
        let copy = layout.connection_review_copy.unwrap();
        let primary = layout.connection_review_primary.unwrap();
        let deny = layout.connection_review_deny.unwrap();
        assert_eq!(
            status_summary(&presentation, "ignored"),
            "Managed launch is unavailable · insert or copy the command and run it in your terminal"
        );
        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(presentation));
        // Managed approval is unavailable, but the reviewed command can still
        // be inserted or copied with the pointer, exactly as with the I and C keys.
        assert_eq!(
            hub.hit_test(insert.x + 1.0, insert.y + 1.0, dimensions),
            Some(ConnectionHubHit::InsertCommand)
        );
        assert_eq!(
            hub.hit_test(copy.x + 1.0, copy.y + 1.0, dimensions),
            Some(ConnectionHubHit::CopyCommand)
        );
        assert_eq!(
            hub.hit_test(primary.x + 1.0, primary.y + 1.0, dimensions),
            Some(ConnectionHubHit::Inert)
        );
        assert_eq!(
            hub.hit_test(deny.x + 1.0, deny.y + 1.0, dimensions),
            Some(ConnectionHubHit::DenyManagedLaunch)
        );
        assert_eq!(
            managed_launch_recovery("connection-trust-command-copied"),
            "Command copied; paste and review it in your terminal"
        );
        assert_eq!(
            managed_launch_recovery("connection-trust-copy-failed"),
            "Clipboard unavailable; nothing was copied"
        );
        assert_eq!(
            managed_launch_recovery("connection-insert-terminal-busy"),
            "A full-screen program owns the terminal; nothing was inserted"
        );
        assert_eq!(
            managed_launch_recovery("connection-insert-failed"),
            "The terminal is no longer available; nothing was inserted"
        );
    }

    #[test]
    fn insert_and_copy_are_inert_while_no_connection_is_prepared() {
        let mut presentation = review_presentation();
        presentation.direct_openssh_review = None;
        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConnectionHub::layout(&presentation, dimensions);
        let insert = layout.connection_review_insert.unwrap();
        let copy = layout.connection_review_copy.unwrap();
        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(presentation));
        for target in [insert, copy] {
            assert_eq!(
                hub.hit_test(target.x + 1.0, target.y + 1.0, dimensions),
                Some(ConnectionHubHit::Inert)
            );
        }
    }

    #[test]
    fn pending_security_review_points_to_the_copy_action() {
        assert_eq!(
            managed_launch_recovery("connection-launch-protected-review-pending"),
            "Managed launch is pending security review · use Insert or Copy command"
        );
    }

    #[test]
    fn strong_tunnel_is_colored_and_session_approval_is_inert() {
        let mut presentation = review_presentation();
        {
            let review = presentation.direct_openssh_review.as_mut().unwrap();
            review.allow_session_enabled = false;
            review.tunnels.push(TunnelReviewView {
                id: "admin-forward".into(),
                semantic_icon: "remote-forward".into(),
                kind_label: "Remote".into(),
                listen_endpoint: "0.0.0.0:8443".into(),
                target_endpoint: Some("127.0.0.1:443".into()),
                state_label: "Planned".into(),
                owner_label: "OpenSSH session".into(),
                confirmation_label: "Strong every use".into(),
                blocking: true,
            });
            let tunnel = &review.tunnels[0];
            assert_eq!(
                tunnel_review_summary(tunnel),
                "Remote · 0.0.0.0:8443 → 127.0.0.1:443 · Planned"
            );
            assert_eq!(
                tunnel_review_color(
                    tunnel,
                    &UiTheme::from_colors(&rio_backend::config::colors::Colors::default())
                ),
                UiTheme::from_colors(&rio_backend::config::colors::Colors::default())
                    .warning
            );
        }
        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConnectionHub::layout(&presentation, dimensions);
        let session = layout.connection_review_session.unwrap();

        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(presentation));
        assert_eq!(
            hub.hit_test(session.x + 1.0, session.y + 1.0, dimensions),
            Some(ConnectionHubHit::Inert)
        );
    }

    #[test]
    fn strong_tunnel_recovery_is_actionable_and_fixed() {
        assert_eq!(
            managed_launch_recovery("connection-launch-tunnel-allow-once-required"),
            "This tunnel requires a fresh Allow once decision"
        );
    }

    #[test]
    fn layout_and_hit_targets_stay_inside_extreme_viewports() {
        let presentation = presentation();
        for dimensions in [
            (90.0, 70.0, 1.0),
            (640.0, 360.0, 2.0),
            (7680.0, 4320.0, 2.0),
        ] {
            let viewport =
                Viewport::from_physical(dimensions.0, dimensions.1, dimensions.2);
            let layout = ConnectionHub::layout(&presentation, dimensions);
            assert!(layout.card.x >= 0.0 && layout.card.y >= 0.0);
            assert!(layout.card.x + layout.card.width <= viewport.width + f32::EPSILON);
            assert!(layout.card.y + layout.card.height <= viewport.height + f32::EPSILON);
            for rect in [
                layout.search,
                layout.review_files,
                layout.close,
                layout.filters[0],
                layout.filters[1],
                layout.filters[2],
                layout.filters[3],
                layout.filters[4],
            ] {
                assert!(rect.x >= layout.card.x);
                assert!(rect.y >= layout.card.y);
                assert!(rect.x + rect.width <= layout.card.x + layout.card.width);
                assert!(rect.y + rect.height <= layout.card.y + layout.card.height);
            }
        }
    }

    #[test]
    fn review_overlay_geometry_is_bounded_and_makes_underlying_controls_inert() {
        let mut presentation = presentation();
        presentation.tag_editor = Some("prod, team-a".into());
        for dimensions in [
            (90.0, 70.0, 1.0),
            (640.0, 360.0, 2.0),
            (7680.0, 4320.0, 2.0),
        ] {
            let layout = ConnectionHub::layout(&presentation, dimensions);
            for rect in [
                layout.overlay_panel.unwrap(),
                layout.overlay_confirm.unwrap(),
                layout.overlay_cancel.unwrap(),
            ] {
                assert!(rect.x >= layout.card.x);
                assert!(rect.y >= layout.card.y);
                assert!(rect.x + rect.width <= layout.card.x + layout.card.width);
                assert!(rect.y + rect.height <= layout.card.y + layout.card.height);
            }
        }

        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConnectionHub::layout(&presentation, dimensions);
        let confirm = layout.overlay_confirm.unwrap();
        let underlying_filter = layout.filters[0];
        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(presentation));
        assert_eq!(
            hub.hit_test(
                confirm.x + confirm.width * 0.5,
                confirm.y + confirm.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::ConfirmMetadataChange)
        );
        assert_eq!(
            hub.hit_test(
                underlying_filter.x + underlying_filter.width * 0.5,
                underlying_filter.y + underlying_filter.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::Inert)
        );
    }

    #[test]
    fn every_visible_filter_has_a_distinct_pointer_action() {
        let mut presentation = presentation();
        presentation.view.content_state = HubContentState::Ready;
        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConnectionHub::layout(&presentation, dimensions);
        let expected = [
            ConnectionHubHit::CycleGrouping,
            ConnectionHubHit::ToggleFavoritesFilter,
            ConnectionHubHit::ToggleRecentFilter,
            ConnectionHubHit::CycleSourceFilter,
        ];
        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(presentation.clone()));
        for (rect, expected) in layout.filters.into_iter().take(4).zip(expected) {
            assert_eq!(
                hub.hit_test(
                    rect.x + rect.width * 0.5,
                    rect.y + rect.height * 0.5,
                    dimensions,
                ),
                Some(expected)
            );
        }
        let clear = layout.filters[4];
        assert_eq!(
            hub.hit_test(
                clear.x + clear.width * 0.5,
                clear.y + clear.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::Inert)
        );

        presentation.query = "alpha".into();
        hub.set_presentation(Some(presentation));
        assert_eq!(
            hub.hit_test(
                clear.x + clear.width * 0.5,
                clear.y + clear.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::ClearFilters)
        );
    }

    #[test]
    fn scan_again_is_a_distinct_footer_target_only_when_files_can_be_read_again() {
        for dimensions in [
            (1280.0, 720.0, 1.0),
            (1920.0, 1080.0, 1.5),
            (520.0, 650.0, 1.0),
            (640.0, 360.0, 2.0),
        ] {
            let mut presentation = presentation();
            presentation.view.content_state = HubContentState::Ready;
            assert!(
                ConnectionHub::layout(&presentation, dimensions)
                    .rescan
                    .is_none(),
                "nothing confirmed, nothing to scan again at {dimensions:?}"
            );

            presentation.rescan_file_count = 2;
            let layout = ConnectionHub::layout(&presentation, dimensions);
            if dimensions.0 / dimensions.2 < 400.0 {
                // A card this small has no room for a footer button; the key
                // still works and nothing is covered.
                assert!(layout.rescan.is_none());
                continue;
            }
            let rescan = layout.rescan.expect("the button is offered");
            assert!(rescan.width >= 40.0 && rescan.height >= 20.0);
            assert!(rescan.x >= layout.card.x);
            assert!(rescan.y >= layout.card.y);
            assert!(rescan.x + rescan.width <= layout.card.x + layout.card.width);
            assert!(rescan.y + rescan.height <= layout.card.y + layout.card.height);
            // It lives in the footer, below every list row and control.
            for row in &layout.rows {
                assert!(rescan.y >= row.0.y + row.0.height - 0.01);
            }
            for control in [layout.search, layout.review_files, layout.close] {
                let apart = rescan.y >= control.y + control.height
                    || rescan.x >= control.x + control.width
                    || rescan.x + rescan.width <= control.x;
                assert!(apart, "the button must not cover {control:?}");
            }

            let mut hub = ConnectionHub::default();
            hub.set_presentation(Some(presentation.clone()));
            assert_eq!(
                hub.hit_test(
                    rescan.x + rescan.width * 0.5,
                    rescan.y + rescan.height * 0.5,
                    dimensions,
                ),
                Some(ConnectionHubHit::RescanFiles)
            );
            assert_ne!(
                hub.hit_test(rescan.x - 4.0, rescan.y + rescan.height * 0.5, dimensions),
                Some(ConnectionHubHit::RescanFiles),
                "only the button itself scans again"
            );

            // Anything else that owns the card takes the button away.
            let mut typing = presentation.clone();
            typing.literal_destination = Some(String::new());
            let mut tagging = presentation.clone();
            tagging.tag_editor = Some(String::new());
            let mut picker = presentation.clone();
            picker.ssh_picker = true;
            let mut review = presentation.clone();
            review.view.route = HubRoute::Review;
            let mut workspaces = presentation.clone();
            workspaces.view.route = HubRoute::Workspaces;
            let mut setup = presentation.clone();
            setup.view.content_state = HubContentState::InitialSetup;
            for (name, other) in [
                ("host entry", typing),
                ("tag editor", tagging),
                ("picker", picker),
                ("review", review),
                ("workspaces", workspaces),
                ("setup", setup),
            ] {
                assert!(
                    ConnectionHub::layout(&other, dimensions).rescan.is_none(),
                    "{name} must not offer scan again at {dimensions:?}"
                );
                let mut hub = ConnectionHub::default();
                hub.set_presentation(Some(other));
                assert_ne!(
                    hub.hit_test(
                        rescan.x + rescan.width * 0.5,
                        rescan.y + rescan.height * 0.5,
                        dimensions,
                    ),
                    Some(ConnectionHubHit::RescanFiles),
                    "{name} must not scan again by click at {dimensions:?}"
                );
            }
        }
    }

    fn sample_scan_notes() -> std::sync::Arc<ScanNotes> {
        std::sync::Arc::new(ScanNotes {
            notes: vec![
                crate::automexia::connections::ScanNote {
                    file: ".ssh/config".into(),
                    message: "conditional Match block excluded from static inventory".into(),
                    count: 2,
                },
                crate::automexia::connections::ScanNote {
                    file: ".ssh/config".into(),
                    message: "proxycommand excluded; Automexia never evaluates executable SSH directives".into(),
                    count: 1,
                },
            ],
            total: 3,
        })
    }

    #[test]
    fn scan_notes_button_is_a_distinct_footer_target_beside_scan_again() {
        for dimensions in [
            (1280.0, 720.0, 1.0),
            (1920.0, 1080.0, 1.5),
            (520.0, 650.0, 1.0),
            (640.0, 360.0, 2.0),
        ] {
            let mut presentation = presentation();
            presentation.view.content_state = HubContentState::Ready;
            assert!(ConnectionHub::layout(&presentation, dimensions)
                .notes_button
                .is_none());

            presentation.scan_note_count = 12;
            let layout = ConnectionHub::layout(&presentation, dimensions);
            if dimensions.0 / dimensions.2 < 400.0 {
                assert!(layout.notes_button.is_none());
                continue;
            }
            let notes = layout.notes_button.expect("the button is offered");
            assert!(notes.x >= layout.card.x && notes.y >= layout.card.y);
            assert!(notes.x + notes.width <= layout.card.x + layout.card.width);
            assert!(notes.y + notes.height <= layout.card.y + layout.card.height);
            let mut hub = ConnectionHub::default();
            hub.set_presentation(Some(presentation.clone()));
            let centre =
                |rect: Rect| (rect.x + rect.width * 0.5, rect.y + rect.height * 0.5);
            let (x, y) = centre(notes);
            assert_eq!(
                hub.hit_test(x, y, dimensions),
                Some(ConnectionHubHit::OpenScanNotes)
            );

            // Beside "Scan again": two separate targets that never overlap.
            presentation.rescan_file_count = 2;
            let both = ConnectionHub::layout(&presentation, dimensions);
            let (notes, rescan) = (both.notes_button.unwrap(), both.rescan.unwrap());
            assert!(rects_apart(notes, rescan), "{notes:?} {rescan:?}");
            hub.set_presentation(Some(presentation.clone()));
            let (x, y) = centre(notes);
            assert_eq!(
                hub.hit_test(x, y, dimensions),
                Some(ConnectionHubHit::OpenScanNotes)
            );
            let (x, y) = centre(rescan);
            assert_eq!(
                hub.hit_test(x, y, dimensions),
                Some(ConnectionHubHit::RescanFiles)
            );

            // Anything else that owns the card takes the button away.
            let mut typing = presentation.clone();
            typing.literal_destination = Some(String::new());
            let mut tagging = presentation.clone();
            tagging.tag_editor = Some(String::new());
            let mut picker = presentation.clone();
            picker.ssh_picker = true;
            let mut review = presentation.clone();
            review.view.route = HubRoute::Review;
            let mut workspaces = presentation.clone();
            workspaces.view.route = HubRoute::Workspaces;
            let mut setup = presentation.clone();
            setup.view.content_state = HubContentState::InitialSetup;
            let mut open = presentation.clone();
            open.scan_notes = Some(sample_scan_notes());
            for (name, other) in [
                ("host entry", typing),
                ("tag editor", tagging),
                ("picker", picker),
                ("review", review),
                ("workspaces", workspaces),
                ("setup", setup),
                ("open panel", open),
            ] {
                let layout = ConnectionHub::layout(&other, dimensions);
                assert!(layout.notes_button.is_none(), "{name} at {dimensions:?}");
                let mut hub = ConnectionHub::default();
                hub.set_presentation(Some(other));
                let (x, y) = centre(notes);
                assert_ne!(
                    hub.hit_test(x, y, dimensions),
                    Some(ConnectionHubHit::OpenScanNotes),
                    "{name} must not open the notes by click at {dimensions:?}"
                );
            }
        }
    }

    #[test]
    fn scan_notes_panel_is_modal_with_one_way_out() {
        for dimensions in [
            (1280.0, 720.0, 1.0),
            (1920.0, 1080.0, 1.5),
            (520.0, 650.0, 1.0),
        ] {
            let mut presentation = presentation();
            presentation.view.content_state = HubContentState::Ready;
            presentation.scan_note_count = 0;
            presentation.scan_notes = Some(sample_scan_notes());
            let layout = ConnectionHub::layout(&presentation, dimensions);
            let panel = layout.overlay_panel.expect("the panel is shown");
            let close = layout.notes_close.expect("it can be closed");
            assert!(layout.overlay_confirm.is_none() && layout.overlay_cancel.is_none());
            assert!(layout.rows.is_empty(), "no list text under the panel");
            assert!(close.x >= panel.x && close.y >= panel.y);
            assert!(close.x + close.width <= panel.x + panel.width);
            assert!(close.y + close.height <= panel.y + panel.height);

            let mut hub = ConnectionHub::default();
            hub.set_presentation(Some(presentation.clone()));
            assert_eq!(
                hub.hit_test(
                    close.x + close.width * 0.5,
                    close.y + close.height * 0.5,
                    dimensions
                ),
                Some(ConnectionHubHit::CloseScanNotes)
            );
            // The controls under the panel are inert while it is open.
            for rect in [layout.search, layout.review_files, layout.filters[0]] {
                assert_eq!(
                    hub.hit_test(
                        rect.x + rect.width * 0.5,
                        rect.y + rect.height * 0.5,
                        dimensions
                    ),
                    Some(ConnectionHubHit::Inert),
                    "{rect:?} at {dimensions:?}"
                );
            }
            // Without the panel there is no close target at all.
            presentation.scan_notes = None;
            assert!(ConnectionHub::layout(&presentation, dimensions)
                .notes_close
                .is_none());
        }
    }

    #[test]
    fn scan_notes_summary_and_hints_name_only_keys_that_work() {
        let mut p = presentation();
        p.view.content_state = HubContentState::Ready;
        assert!(!status_summary(&p, "").contains("skipped"));
        p.scan_note_count = 3;
        assert!(status_summary(&p, "").ends_with("scan skipped 3 item(s)"));

        for (rescan, notes) in [(0, 0), (1, 0), (0, 3), (1, 3)] {
            p.rescan_file_count = rescan;
            p.scan_note_count = notes;
            let hints = footer_hint_candidates(&p);
            assert_hint_ladder(hints);
            assert_eq!(hints[0].contains("D: scan notes"), notes > 0, "{hints:?}");
            assert_eq!(hints[0].contains("U: scan again"), rescan > 0, "{hints:?}");
            for hint in &hints[..hints.len() - 1] {
                assert_eq!(hint.contains("D: "), notes > 0, "{hint}");
                assert_eq!(hint.contains("U: "), rescan > 0, "{hint}");
            }
        }

        p.scan_notes = Some(sample_scan_notes());
        let open = footer_hint_candidates(&p);
        assert_hint_ladder(open);
        assert!(open[0].contains("Enter / Esc / D: close"));
        assert!(open.iter().all(|hint| !hint.contains("G: group")));
    }

    #[test]
    fn initial_setup_centers_two_clear_choices_without_catalog_hit_targets() {
        let presentation = presentation();
        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConnectionHub::layout(&presentation, dimensions);
        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(presentation));

        assert_eq!(layout.card.width, 840.0);
        assert_eq!(layout.card.height, 500.0);
        assert!(layout.review_host.width >= 220.0);
        assert!(layout.review_host.height >= 44.0);
        assert_eq!(layout.review_host.width, layout.review_files.width);
        let tabs = hub_tabs(&layout);
        for tab in [tabs.0, tabs.1, tabs.2, tabs.3, tabs.4] {
            assert!(tab.width >= 40.0);
            assert!(tab.height >= 40.0);
        }
        assert!(tabs.0.x + tabs.0.width < tabs.1.x);
        assert!(tabs.4.x + tabs.4.width < tabs.0.x);
        assert!(tabs.1.x + tabs.1.width < tabs.2.x);
        assert!(tabs.2.x + tabs.2.width < tabs.3.x);
        assert!(tabs.3.x + tabs.3.width < layout.close.x);
        let actions_center =
            (layout.review_host.x + layout.review_files.x + layout.review_files.width)
                * 0.5;
        assert!(
            (actions_center - (layout.card.x + layout.card.width * 0.5)).abs() <= 1.0
        );
        assert_eq!(
            hub.hit_test(
                layout.review_host.x + layout.review_host.width * 0.5,
                layout.review_host.y + layout.review_host.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::BeginLiteralDestination)
        );
        assert_eq!(
            hub.hit_test(
                layout.review_files.x + layout.review_files.width * 0.5,
                layout.review_files.y + layout.review_files.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::ReviewFiles)
        );
        assert_eq!(
            hub.hit_test(
                layout.search.x + layout.search.width * 0.5,
                layout.search.y + layout.search.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::Inert)
        );
        for filter in layout.filters {
            assert_eq!(
                hub.hit_test(
                    filter.x + filter.width * 0.5,
                    filter.y + filter.height * 0.5,
                    dimensions,
                ),
                Some(ConnectionHubHit::Inert)
            );
        }
    }

    #[test]
    fn initial_setup_copy_is_minimal_actionable_and_safety_copy_is_not_repeated() {
        let presentation = presentation();
        let copy = setup_copy(&presentation, "ignored status");

        assert_eq!(copy.title, "Add a connection");
        assert_eq!(
            copy.description,
            "Review one host or choose SSH config files."
        );
        assert_eq!(copy.action, "Choose files");
        assert!(!copy.description.contains("Typical location"));
        assert!(!copy.description.contains("inventory"));
    }

    #[test]
    fn connection_hub_brand_text_and_keycaps_meet_contrast_floor() {
        use automexia_ui_model::{contrast_ratio, MIN_TEXT_CONTRAST};

        for entry in crate::automexia::theme_gallery::builtins() {
            let theme = UiTheme::from_colors(&entry.theme.unwrap().colors);
            for background in [theme.background, theme.surface, theme.raised] {
                for foreground in
                    [theme.text, theme.muted_text, theme.accent, theme.danger]
                {
                    assert!(contrast_ratio(foreground, background) >= MIN_TEXT_CONTRAST);
                }
            }
        }
    }

    #[test]
    fn hub_text_keeps_legacy_whitespace_and_extra_ellipsis_contract() {
        for (value, limit, expected) in [
            ("", 0, ""),
            ("abc", 0, "…"),
            ("abc", 1, "a…"),
            ("abc", 3, "abc"),
            ("  a  ", 3, "  a…"),
            ("  a  ", usize::MAX, "  a  "),
        ] {
            assert_eq!(truncated(value, limit), expected);
        }
        assert_eq!(wrap_without_truncation("", 0), vec![""]);
        assert_eq!(wrap_without_truncation("abc", 0), vec!["a", "b", "c"]);
        assert_eq!(wrap_without_truncation(" ab ", 2), vec![" a", "b "]);
        assert_eq!(wrap_without_truncation(" ab ", usize::MAX), vec![" ab "]);
    }

    #[test]
    fn hub_text_compaction_keeps_entire_unicode_clusters() {
        // Literal clusters are the oracle, independent of the segmentation
        // helper and its implementation of the grapheme boundary rule.
        let clusters = ["a\u{301}", "👩🏽‍💻", "文", "🇫🇷", "z"];
        let value = clusters.concat();
        for limit in 0..=clusters.len() + 1 {
            let expected = if limit < clusters.len() {
                format!("{}…", clusters[..limit].concat())
            } else {
                value.clone()
            };
            assert_eq!(truncated(&value, limit), expected);
        }
    }

    #[test]
    fn hub_text_wrapping_keeps_entire_clusters_and_exact_source_bytes() {
        let clusters = ["a\u{301}", "👩🏽‍💻", "文", "🇫🇷", "z"];
        let value = clusters.concat();
        for limit in 0..=clusters.len() + 1 {
            let expected_lines = clusters
                .chunks(limit.max(1))
                .map(|chunk| chunk.concat())
                .collect::<Vec<_>>();
            let lines = wrap_without_truncation(&value, limit);
            assert_eq!(lines, expected_lines);
            assert_eq!(lines.concat(), value);
        }
    }

    fn workspace_presentation() -> HubControllerPresentation {
        let mut presentation = presentation();
        presentation.view.route = HubRoute::Workspaces;
        presentation.workspace_catalog =
            Some(automexia_ui_model::connection_hub::WorkspaceCatalogView {
                layout: HubLayout::Wide,
                total_workspaces: 1,
                visible_range: 0..1,
                rows: vec![
                    automexia_ui_model::connection_hub::WorkspaceCatalogRowView {
                        id: "production-ops".into(),
                        display_name: "Production operations".into(),
                        description: "Reviewed layout".into(),
                        environment: "Production".into(),
                        risk_label: "Production".into(),
                        window_count: 2,
                        connection_count: 3,
                        selected: true,
                        accessibility_label: "Production operations".into(),
                    },
                ],
                execution_enabled: false,
                pty_input_requested: false,
                accessibility_tree: Vec::new(),
            });
        presentation
    }

    #[test]
    fn footer_status_describes_workspaces_and_providers_not_the_ssh_inventory() {
        let mut p = presentation();
        assert_eq!(route_status_summary(&p), None);
        p.view.content_state = HubContentState::Ready;
        assert!(status_summary(&p, "").contains("connection(s) shown"));

        let mut workspaces = workspace_presentation();
        workspaces.view.content_state = HubContentState::Ready;
        let summary = status_summary(&workspaces, "");
        assert_eq!(summary, "1 saved workspace(s) · review only");
        workspaces
            .workspace_catalog
            .as_mut()
            .unwrap()
            .total_workspaces = 0;
        assert_eq!(
            status_summary(&workspaces, ""),
            "No saved workspaces yet · review only"
        );
        workspaces.view.route = HubRoute::WorkspaceReview;
        assert!(status_summary(&workspaces, "").starts_with("Review only"));

        let mut providers = provider_presentation();
        providers.view.content_state = HubContentState::Ready;
        let summary = status_summary(&providers, "");
        assert!(summary.starts_with("1 provider tool(s) · review only"));
        assert!(!summary.contains("connection(s)"));
        providers.view.route = HubRoute::ProviderReview;
        assert!(status_summary(&providers, "").contains("no provider process"));
    }

    #[test]
    fn workspace_tabs_rows_and_review_action_have_distinct_pointer_targets() {
        let presentation = workspace_presentation();
        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConnectionHub::layout(&presentation, dimensions);
        let (connections_tab, workspaces_tab, providers_tab, _, _) = hub_tabs(&layout);
        let workspace = workspace_layout(&presentation, &layout);
        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(presentation));

        assert!(connections_tab.x + connections_tab.width < workspaces_tab.x);
        assert!(workspaces_tab.x + workspaces_tab.width < providers_tab.x);
        assert!(providers_tab.x + providers_tab.width < layout.close.x);
        assert_eq!(
            hub.hit_test(
                connections_tab.x + connections_tab.width * 0.5,
                connections_tab.y + connections_tab.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::OpenConnections)
        );
        assert_eq!(
            hub.hit_test(
                providers_tab.x + providers_tab.width * 0.5,
                providers_tab.y + providers_tab.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::OpenProviders)
        );
        let row = workspace.rows[0];
        assert_eq!(
            hub.hit_test(
                row.x + row.width * 0.5,
                row.y + row.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::SelectWorkspace { visible_index: 0 })
        );
        let primary = workspace.primary.unwrap();
        assert_eq!(
            hub.hit_test(
                primary.x + primary.width * 0.5,
                primary.y + primary.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::ReviewWorkspace)
        );
    }

    fn provider_presentation() -> HubControllerPresentation {
        let mut presentation = presentation();
        presentation.view.route = HubRoute::Providers;
        presentation.provider_catalog =
            Some(automexia_ui_model::connection_hub::ProviderCatalogView {
                layout: HubLayout::Wide,
                total_providers: 1,
                visible_range: 0..1,
                rows: vec![automexia_ui_model::connection_hub::ProviderCatalogRowView {
                    provider: automexia_connectivity::connections::ProviderKind::Aws,
                    provider_label: "AWS".into(),
                    semantic_icon: "AWS".into(),
                    public_identity: "account 123456789012".into(),
                    scope_summary: "region eu-west-1".into(),
                    freshness_label: "Current".into(),
                    auth_label: "Available".into(),
                    recovery_label: "Refresh".into(),
                    risk_label: "Production".into(),
                    configured: true,
                    selected: true,
                    tone: automexia_ui_model::connection_hub::SemanticTone::Success,
                    accessibility_label: "AWS production account".into(),
                }],
                execution_enabled: false,
                pty_input_requested: false,
                accessibility_tree: Vec::new(),
            });
        presentation
    }

    #[test]
    fn keyboard_reveal_hub_workspace_and_provider_selection_survives_resize() {
        for provider in [false, true] {
            for selected in [0, 7, 19] {
                let mut p = if provider {
                    provider_presentation()
                } else {
                    workspace_presentation()
                };
                if let Some(catalog) = p.provider_catalog.as_mut() {
                    let template = catalog.rows[0].clone();
                    catalog.rows = (0..20)
                        .map(|index| {
                            let mut row = template.clone();
                            row.public_identity = format!("Example {index}");
                            row.selected = index == selected;
                            row
                        })
                        .collect();
                }
                if let Some(catalog) = p.workspace_catalog.as_mut() {
                    let template = catalog.rows[0].clone();
                    catalog.rows = (0..20)
                        .map(|index| {
                            let mut row = template.clone();
                            row.id = format!("workspace-{index}");
                            row.selected = index == selected;
                            row
                        })
                        .collect();
                }
                let mut hub = ConnectionHub::default();
                hub.set_presentation(Some(p.clone()));
                for dimensions in [
                    (1280.0, 720.0, 1.0),
                    (1920.0, 1080.0, 1.5),
                    (520.0, 650.0, 1.0),
                ] {
                    let layout = ConnectionHub::layout(&p, dimensions);
                    let list = if provider {
                        provider_layout(&p, &layout)
                    } else {
                        workspace_layout(&p, &layout)
                    };
                    let selected_rect = list
                        .rows
                        .get(selected - list.row_start)
                        .expect("selected row is painted");
                    assert!(
                        selected_rect.y >= list.panel.y
                            && selected_rect.y + selected_rect.height
                                <= list.panel.y + list.panel.height - 52.0 + 0.01
                    );
                    for (offset, row) in list.rows.iter().enumerate() {
                        let expected_index = list.row_start + offset;
                        let expected = if provider {
                            ConnectionHubHit::SelectProvider {
                                visible_index: expected_index,
                            }
                        } else {
                            ConnectionHubHit::SelectWorkspace {
                                visible_index: expected_index,
                            }
                        };
                        assert_eq!(
                            hub.hit_test(
                                row.x + 10.0,
                                row.y + row.height * 0.5,
                                dimensions
                            ),
                            Some(expected)
                        );
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "same-host hub layout/hit-test benchmark; run explicitly"]
    fn keyboard_reveal_hub_layout_benchmark() {
        let mut p = workspace_presentation();
        let catalog = p.workspace_catalog.as_mut().unwrap();
        let template = catalog.rows[0].clone();
        catalog.rows = (0..20)
            .map(|index| {
                let mut row = template.clone();
                row.id = format!("workspace-{index}");
                row.selected = index == 19;
                row
            })
            .collect();
        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(p.clone()));
        for dimensions in [(1280.0, 720.0, 1.0), (520.0, 650.0, 1.0)] {
            let mut samples = Vec::new();
            for iteration in 0..220 {
                let start = std::time::Instant::now();
                let layout = ConnectionHub::layout(std::hint::black_box(&p), dimensions);
                let list = workspace_layout(&p, &layout);
                let row = list.rows.last().unwrap();
                let hit =
                    hub.hit_test(row.x + 10.0, row.y + row.height * 0.5, dimensions);
                let elapsed = start.elapsed().as_nanos();
                assert_eq!(
                    hit,
                    Some(ConnectionHubHit::SelectWorkspace { visible_index: 19 })
                );
                assert!(list.rows.len() <= 20);
                if iteration >= 20 {
                    samples.push(elapsed);
                }
            }
            samples.sort_unstable();
            println!(
                "{}",
                serde_json::json!({"benchmark":"keyboard_reveal_hub_layout",
                "viewport":[dimensions.0,dimensions.1], "samples":200,
                "p50_ns":samples[99], "p95_ns":samples[189],
                "excludes":["text shaping","GPU","presentation"]})
            );
        }
    }

    #[test]
    fn provider_rows_review_action_and_tab_have_distinct_pointer_targets() {
        let presentation = provider_presentation();
        let dimensions = (1280.0, 720.0, 1.0);
        let layout = ConnectionHub::layout(&presentation, dimensions);
        let (_, _, providers_tab, _, _) = hub_tabs(&layout);
        let provider = provider_layout(&presentation, &layout);
        let row = provider.rows[0];
        let primary = provider.primary.unwrap();
        let mut hub = ConnectionHub::default();
        hub.set_presentation(Some(presentation));
        assert_eq!(
            hub.hit_test(
                providers_tab.x + providers_tab.width * 0.5,
                providers_tab.y + providers_tab.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::OpenProviders)
        );
        assert_eq!(
            hub.hit_test(
                row.x + row.width * 0.5,
                row.y + row.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::SelectProvider { visible_index: 0 })
        );
        assert_eq!(
            hub.hit_test(
                primary.x + primary.width * 0.5,
                primary.y + primary.height * 0.5,
                dimensions,
            ),
            Some(ConnectionHubHit::ReviewProvider)
        );
        assert!(row.y + row.height < primary.y);
    }
    #[test]
    fn workspace_review_is_bounded_back_navigable_and_cannot_execute() {
        let mut presentation = workspace_presentation();
        presentation.view.route = HubRoute::WorkspaceReview;
        presentation.workspace_catalog = None;
        presentation.workspace_restore =
            Some(automexia_ui_model::connection_hub::WorkspaceRestoreView {
                layout: HubLayout::Wide,
                title: "Restore workspace",
                icon: "workspace",
                tone: automexia_ui_model::connection_hub::SemanticTone::Accent,
                summary: "3 connections · 2 windows".into(),
                targets: Vec::new(),
                review_required: true,
                automatic_reconnect: false,
                resume_interrupted_actions: false,
                execution_enabled: false,
                primary_label: "Review restore",
                restore_focus_to: "workspace-row-production-ops".into(),
                accessibility_tree: Vec::new(),
            });
        for dimensions in [
            (320.0, 240.0, 1.0),
            (1280.0, 720.0, 1.0),
            (5120.0, 2880.0, 2.0),
        ] {
            let layout = ConnectionHub::layout(&presentation, dimensions);
            let workspace = workspace_layout(&presentation, &layout);
            let mut hub = ConnectionHub::default();
            hub.set_presentation(Some(presentation.clone()));
            assert!(workspace.panel.x >= layout.card.x);
            assert!(workspace.panel.y >= layout.card.y);
            assert!(
                workspace.panel.x + workspace.panel.width
                    <= layout.card.x + layout.card.width
            );
            assert!(
                workspace.panel.y + workspace.panel.height
                    <= layout.card.y + layout.card.height
            );
            let back = workspace.back.unwrap();
            assert_eq!(
                hub.hit_test(back.x + 1.0, back.y + 1.0, dimensions),
                Some(ConnectionHubHit::BackToWorkspaces)
            );
            let primary = workspace.primary.unwrap();
            assert_eq!(
                hub.hit_test(primary.x + 1.0, primary.y + 1.0, dimensions),
                Some(ConnectionHubHit::Inert)
            );
        }
    }

    #[test]
    fn inactive_surface_has_no_pointer_authority() {
        let hub = ConnectionHub::default();
        assert_eq!(hub.hit_test(10.0, 10.0, (1280.0, 720.0, 1.0)), None);
    }
    #[test]
    fn the_review_draws_no_catalog_rows_under_itself_and_cannot_be_clicked_through() {
        for dimensions in [(1280.0, 720.0, 1.0), (1920.0, 1080.0, 1.5)] {
            let mut p = review_presentation();
            p.view.rows = (0..3)
                .map(
                    |index| automexia_ui_model::connection_hub::ConnectionRowView {
                        id: format!("shell-{index}"),
                        display_name: format!("Shell {index}"),
                        provider_label: "SSH",
                        target: "shell.example.test".into(),
                        identity: "System agent".into(),
                        environment: "Development".into(),
                        risk_label: "Low",
                        state_label: "Saved",
                        primary_action_label: "Review",
                        favorite: false,
                        selected: index == 0,
                        accessibility_label: format!("Shell {index}"),
                    },
                )
                .collect();
            let layout = ConnectionHub::layout(&p, dimensions);
            assert!(layout.rows.is_empty(), "rows would paint over the review");
            let panel = layout.connection_review_panel.unwrap();
            let mut hub = ConnectionHub::default();
            hub.set_presentation(Some(p.clone()));
            for step in 0..20 {
                let hit = hub.hit_test(
                    panel.x + panel.width * 0.2,
                    panel.y + panel.height * step as f32 / 20.0,
                    dimensions,
                );
                assert!(!matches!(
                    hit,
                    Some(
                        ConnectionHubHit::SelectRow { .. }
                            | ConnectionHubHit::ToggleFavorite { .. }
                    )
                ));
            }
        }
    }

    #[test]
    fn review_cards_end_above_the_launch_diagnostic() {
        for dimensions in [(1280.0, 720.0, 1.0), (1920.0, 1080.0, 1.5)] {
            let mut p = review_presentation();
            p.direct_openssh_diagnostic = Some("managed-launch-pending-review");
            let layout = ConnectionHub::layout(&p, dimensions);
            let copy = layout.connection_review_copy.unwrap();
            for card in &layout.connection_review_cards {
                // The status line is drawn 19 px above the action row.
                assert!(card.y + card.height <= copy.y - 19.0, "{dimensions:?}");
            }
        }
    }

    #[test]
    fn header_tabs_fit_beside_each_other_and_show_names_only_when_there_is_room() {
        for (dimensions, named) in [
            ((1280.0, 720.0, 1.0), true),
            ((900.0, 700.0, 1.0), true),
            ((760.0, 600.0, 1.0), false),
            ((700.0, 500.0, 1.0), false),
            ((360.0, 280.0, 1.0), false),
        ] {
            let mut p = presentation();
            p.view.content_state = HubContentState::Ready;
            let layout = ConnectionHub::layout(&p, dimensions);
            assert_eq!(tabs_show_labels(&layout), named, "{dimensions:?}");
            let (connections, workspaces, providers, vaults, saved) = hub_tabs(&layout);
            let ordered = [saved, connections, workspaces, providers, vaults];
            for pair in ordered.windows(2) {
                assert!(
                    pair[0].x + pair[0].width <= pair[1].x,
                    "tabs overlap at {dimensions:?}"
                );
            }
            assert!(vaults.x + vaults.width <= layout.close.x);
            if named {
                // The longest names get the widest tabs, each wide enough for
                // the name, its key and padding at about 7 px per letter.
                for (tab, name) in [
                    (saved, "Saved"),
                    (connections, "Connections"),
                    (workspaces, "Workspaces"),
                    (providers, "Providers"),
                    (vaults, "Vaults"),
                ] {
                    assert!(tab.width >= name.len() as f32 * 7.0 + 33.0, "{name}");
                }
            }
        }
    }

    #[test]
    fn hub_text_wraps_between_words_and_keeps_every_character() {
        for (value, limit, expected) in [
            ("alpha beta gamma", 11, vec!["alpha beta ", "gamma"]),
            ("alpha beta gamma", 12, vec!["alpha beta ", "gamma"]),
            ("alpha beta", 5, vec!["alpha ", "beta"]),
            // A word longer than the line is split, not dropped.
            ("alphabetagamma", 5, vec!["alpha", "betag", "amma"]),
            // A break that would leave a nearly empty line is not taken.
            ("a bcdefghij", 8, vec!["a bcdefg", "hij"]),
        ] {
            let lines = wrap_without_truncation(value, limit);
            assert_eq!(lines, expected, "{value:?} at {limit}");
            assert_eq!(lines.concat(), value);
        }
    }

    #[test]
    fn text_that_does_not_fit_its_lines_says_so() {
        assert_eq!(fitted_lines("alpha beta", 6, 5), ["alpha ", "beta"]);
        assert_eq!(fitted_lines("alpha beta gamma", 6, 1), ["alpha…"]);
        assert!(fitted_lines("alpha", 6, 0).is_empty());
        assert_eq!(fitted_lines("", 6, 2), [""]);
    }
}
