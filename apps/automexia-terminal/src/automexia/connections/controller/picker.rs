//! What the SSH picker adds to the Hub: the typed server's row, and opening the
//! saved-connection form for one server.
use super::*;
use crate::automexia::connections::typed_server::{self, TypedServer, TYPED_SERVER_ID};
use crate::automexia::connections::{ProfileDraftSeed, ProfileEditor};
use automexia_ui_model::connection_hub::{
    project_ssh_connection_picker, AccessibilityNode, HubCatalogError,
};

/// What the search field stands for besides a search.
#[derive(Default)]
pub(super) struct Typed {
    /// The server and its place in the list.
    row: Option<(usize, TypedServer)>,
    problem: Option<&'static str>,
}

impl Typed {
    pub(super) fn server(&self) -> Option<&TypedServer> {
        self.row.as_ref().map(|(_, server)| server)
    }

    pub(super) const fn problem(&self) -> Option<&'static str> {
        self.problem
    }

    pub(super) fn add_row(&self, rows: &mut Vec<ConnectionSummary>) {
        if let Some((index, server)) = &self.row {
            rows.insert((*index).min(rows.len()), server.summary());
        }
    }

    /// Which projected connection a row shows; `None` for the typed server.
    pub(super) fn connection_index(&self, row: usize) -> Option<usize> {
        match &self.row {
            Some((typed, _)) if row == *typed => None,
            Some((typed, _)) if row > *typed => Some(row - 1),
            _ => Some(row),
        }
    }
}

/// Search the connections, and read the same text as a server.
pub(super) fn project(
    catalog: &[ConnectionCatalogEntry],
    query: &ConnectionCatalogQuery,
) -> Result<(ConnectionCatalogProjection, Typed), HubCatalogError> {
    let (server, problem) = match typed_server::read(&query.text) {
        Some(Ok(server)) => (Some(server), None),
        Some(Err(error)) => (None, Some(error.diagnostic())),
        None => (None, None),
    };
    // A pasted command finds the saved connection it would reach.
    let by_address = server
        .as_ref()
        .filter(|server| server.leads())
        .map(|server| ConnectionCatalogQuery {
            text: server.address().to_owned(),
            ..query.clone()
        });
    let projection =
        project_ssh_connection_picker(catalog, by_address.as_ref().unwrap_or(query))?;
    let row = server.and_then(|server| {
        let known = projection
            .indices
            .iter()
            .any(|index| server.is(&catalog[*index].summary));
        let count = projection.indices.len();
        if known {
            None
        } else if server.leads() || count == 0 {
            Some((0, server))
        } else if server.address().contains('.') {
            // A full host name is likely meant as one, but a match may be too.
            Some((count, server))
        } else {
            None
        }
    });
    Ok((projection, Typed { row, problem }))
}

impl ConnectionHubController {
    pub(super) fn highlighted_typed_server(&self) -> Option<&TypedServer> {
        self.typed
            .row
            .as_ref()
            .filter(|(index, _)| *index == self.interaction.selected_index)
            .map(|(_, server)| server)
    }

    pub(super) fn row_id(&self, index: usize) -> Option<String> {
        self.projected_summaries
            .get(index)
            .map(|summary| summary.id.clone())
    }

    /// Where the keyboard belongs while the list shows. The picker keeps it in
    /// the search field, so more letters always narrow the list.
    pub(super) fn list_focus(&self) -> HubFocus {
        if self.is_ssh_picker() {
            HubFocus::Search
        } else {
            HubFocus::Results
        }
    }

    /// Whether Enter in the picker opens the details before anything else.
    pub fn enter_shows_details(&self) -> bool {
        self.is_ssh_picker()
            && self
                .selected_entry()
                .is_some_and(|entry| entry.summary.is_production())
    }

    /// Remember that the highlighted connection's command was put at a prompt,
    /// so the connections in use come first. A typed server has no record.
    pub fn record_selected_use(&self, now_ms: u64, wake: CompletionWake) {
        // A host entered field by field is reviewed over an unrelated row.
        if self.interaction.route == HubRoute::Review
            && self.direct_openssh_preparation_origin
                == Some(DirectOpenSshPreparationOrigin::Literal)
        {
            return;
        }
        if let Some(entry) = self.selected_entry() {
            self.runtime.record_use(entry, now_ms, wake);
        }
    }

    /// Whether the keys for a new server and for changing one apply here: a list
    /// is showing, also an empty one, and the saved connections have been read.
    pub fn can_open_server_form(&self) -> bool {
        self.can_begin_literal_destination_entry()
            && !self.scan_notes_open
            && !matches!(
                self.runtime_snapshot.state,
                HubRuntimeState::Initializing | HubRuntimeState::Shutdown
            )
    }

    /// Open the form for a new connection. It starts with the typed server, or
    /// with a search that found nothing as its name.
    pub fn begin_new_server(&mut self) -> bool {
        if !self.can_open_server_form() {
            return false;
        }
        let seed = match self.typed.server() {
            Some(server) => ProfileDraftSeed::Server(server.line().clone()),
            None if self.projected_summaries.is_empty() => {
                ProfileDraftSeed::Name(self.query.text.trim().to_owned())
            }
            None => ProfileDraftSeed::Name(String::new()),
        };
        self.open_form(ProfileEditor::for_new(&self.runtime_snapshot.library, seed))
    }

    /// Open the form for the highlighted connection when it is a saved one.
    pub fn begin_selected_server_edit(&mut self) -> bool {
        if !self.can_open_server_form() {
            return false;
        }
        if self.highlighted_typed_server().is_some() {
            return self.begin_new_server();
        }
        let Some(id) = self.row_id(self.interaction.selected_index) else {
            return false;
        };
        match ProfileEditor::for_saved(&self.runtime_snapshot.library, &id) {
            Ok(editor) => self.open_form(editor),
            Err(diagnostic) => {
                self.direct_openssh_diagnostic = Some(diagnostic);
                false
            }
        }
    }

    fn open_form(&mut self, editor: ProfileEditor) -> bool {
        self.clear_direct_openssh_preparation();
        self.ime_preedit = None;
        self.profile_editor = Some(editor);
        true
    }

    /// Bring an open form up to date. Returns the connection it just saved.
    pub(super) fn sync_server_form(
        &mut self,
        next: &HubRuntimeSnapshot,
    ) -> Option<String> {
        let editor = self.profile_editor.as_mut()?;
        editor.sync(&next.library, &next.library_change);
        editor.take_finished()
    }

    /// The form is done: back to the list, on the connection it saved.
    pub(super) fn show_saved_server(&mut self, id: &str) {
        self.profile_editor = None;
        self.query.text.clear();
        self.refresh_projection();
        if let Some(index) = self
            .projected_summaries
            .iter()
            .position(|summary| summary.id == id)
        {
            self.select_projected_index(index);
        }
        self.direct_openssh_diagnostic = Some("connection-saved");
    }

    pub(super) fn describe_picker(&self, tree: &mut [AccessibilityNode]) {
        let typed_row = format!("connection-row-{TYPED_SERVER_ID}");
        for node in tree {
            if node.id == "connection-hub" || node.id == "connection-hub-title" {
                node.name = "Connect…".into();
                node.description = "Uses system OpenSSH. Recent hosts first. Enter puts the command at the prompt and Right shows its details; authentication, keys, agents and host-key policy stay with OpenSSH.".into();
            } else if node.id == "connection-search" {
                node.name =
                    "Search saved connections, or type or paste an address".into();
            } else if node.id == typed_row {
                if let Some(server) = self.typed.server() {
                    node.name = format!("{}, not saved", server.address());
                    let mut said = Vec::new();
                    if !server.jumps().is_empty() {
                        said.push(format!("Goes through {}", server.jumps().join(", ")));
                    }
                    let left_out = server.left_out();
                    if !left_out.is_empty() {
                        said.push(format!(
                            "Left out of the command: {}",
                            left_out.join(", ")
                        ));
                    }
                    node.description = said.join(". ");
                    node.actions.retain(|action| action != "toggle-favorite");
                }
            }
        }
    }
}
