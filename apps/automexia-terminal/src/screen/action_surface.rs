//! Narrow screen-side adapter for Quick Action interaction.
//!
//! Ordinary actions use the existing clipboard or paste paths, without Enter. One
//! with something to check is shown first (ADR 0136). The workflow adapter separately submits approved
//! steps through the same route-owned input writer. Neither path launches a
//! process or accesses the network; terminal readiness belongs to the VT owner.

use std::sync::Arc;

use crate::automexia::quick_actions::HostLookup;
use automexia_command_productivity::actions::{
    environment_risk_label, expand_ssh_host, ActionSearchHit, ActionTemplate,
    ExecutionMode, ExpandedAction, PlaceholderBindings, PlaceholderSensitivity,
    ProviderActionBinding, ProviderActionDecision, ProviderActionReview, QuickAction,
    RiskClass, SearchContext, ShellKind, MAX_QUERY_BYTES, MAX_STRING_BYTES,
};
use automexia_ui_model::quick_actions::{
    empty_list_notice, review_problem, template_command_preview, value_prompt,
    EmptyListReason, QuickActionListItem, QuickActionMode, QuickActionReviewView,
    QuickActionRisk,
};
use automexia_ui_model::quick_use::{copied_notice, review_reason, ActionUse, UseFacts};
use rio_backend::clipboard::{Clipboard, ClipboardType};
use rio_backend::crosswords::Mode;

use super::Screen;
use crate::renderer::command_palette::{HomeState, PaletteAction};
mod editor;
mod table_rows;
mod workflow;

pub(crate) struct Controller {
    runtime: crate::automexia::quick_actions::QuickActionRuntime,
    provider_publisher: crate::automexia::quick_actions::ProviderActionPublisher,
    state: State,
    editor: editor::Editor,
    manager: editor::manager::Manager,
    workflow: Option<workflow::ActiveWorkflow>,
    /// Where to go back to in the list from an action's own page or editor.
    place: Option<ListPlace>,
}

impl Controller {
    pub(crate) fn new(
        runtime: crate::automexia::quick_actions::QuickActionRuntime,
    ) -> Self {
        Self {
            provider_publisher:
                crate::automexia::quick_actions::ProviderActionPublisher::new(
                    runtime.clone(),
                ),
            runtime,
            state: State::default(),
            editor: editor::Editor::default(),
            manager: editor::manager::Manager::default(),
            workflow: None,
            place: None,
        }
    }
}

impl Drop for Screen<'_> {
    fn drop(&mut self) {
        for route_id in self.context_manager.route_ids() {
            self.action_surface.runtime.forget_route(route_id);
        }
    }
}

/// What was shown for an SSH shortcut when it was reviewed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct SshReviewed {
    command: String,
    host_name: String,
    production: bool,
}

#[derive(Default)]
struct State {
    last_request: u64,
    /// Whether the list shows the answer to the latest search, not to an older one.
    answered: bool,
    search_scope: Option<(usize, u64)>,
    review_scope: Option<(usize, u64)>,
    search_query: String,
    hits: Vec<ActionSearchHit>,
    selected: Option<Arc<QuickAction>>,
    selected_provider: Option<Arc<ProviderActionBinding>>,
    provider_review: Option<ProviderActionReview>,
    bindings: PlaceholderBindings,
    placeholder_index: usize,
    expanded: Option<ExpandedAction>,
    requires_second_confirmation: bool,
    confirmation_armed: bool,
    runtime_status: Option<crate::automexia::quick_actions::QuickActionRuntimeStatus>,
    provider_publication_notice: Option<String>,
    inspecting_workflow: bool,
    /// Set when the list was opened from the table viewer for one row.
    table_row: Option<table_rows::TableRow>,
    /// The saved SSH host picked for this review, for a shortcut that asks.
    ssh_host: Option<String>,
    /// The SSH host as it was reviewed, so a change made in the SSH manager before
    /// inserting is noticed and the second confirmation names the same host.
    ssh_reviewed: Option<SshReviewed>,
    /// The action to highlight once the list shows it, after it was saved.
    focus_action: Option<String>,
    /// What the person asked to do with the selected action.
    wanted: ActionUse,
    /// Whether the command is ready to be copied. Whoever holds the clipboard
    /// then copies it, before anything is drawn.
    copy_ready: bool,
}

/// Where the person was in the list when they opened an action's own page.
struct ListPlace {
    query: String,
    id: String,
}

impl Screen<'_> {
    /// List the Quick Actions that apply to the row a table viewer just
    /// handed over. They are the user's own typed actions whose `table_row`
    /// binding matches the table's header; choosing one starts its review with
    /// the row's cells filled in.
    pub fn open_row_actions(&mut self, context: automexia_ui_model::tables::RowContext) {
        let scope = self.action_scope_identity();
        self.open_action_center();
        // An action being edited reopens its editor instead of the list.
        if !self.renderer.command_palette.is_action_search() {
            return;
        }
        self.action_surface.state.table_row =
            Some(table_rows::TableRow::new(context, scope));
        // The search the list just queued is replaced by the filtered one;
        // the worker publishes only the newest request of a route.
        self.submit_action_search(String::new());
        self.mark_dirty();
    }

    pub fn open_action_center(&mut self) {
        self.action_surface.editor.clear_guides();
        self.close_settings_view();
        self.search_state.dfas = None;
        self.exit_search();
        self.stop_hint_mode_if_active();
        self.dismiss_image_preview();
        self.table_view.close();
        if self.reopen_action_editor() {
            self.mark_dirty();
            return;
        }
        // The action center is not the manager, so what the manager remembers
        // (its page and what can be undone) is forgotten here.
        self.action_surface.manager.reset();
        self.action_surface.place = None;
        if let Some(workflow) = self.action_surface.workflow.as_mut() {
            workflow.panel_open = false;
        }
        self.dismiss_suggestions(
            crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
        );
        let provider_publication_notice = self.sync_provider_actions_for_current_route();
        self.action_surface.state = State {
            provider_publication_notice,
            ..State::default()
        };
        self.renderer.command_palette.set_enabled(true);
        self.renderer
            .command_palette
            .enter_action_search(Vec::new(), String::new());
        self.sync_action_home();
        self.submit_action_search(String::new());
        self.mark_dirty();
    }

    pub fn set_action_query(&mut self, query: String) {
        if query.len() > MAX_QUERY_BYTES || query.chars().any(char::is_control) {
            return;
        }
        self.renderer.command_palette.set_query(query.clone());
        self.submit_action_search(query);
    }

    pub fn leave_action_detail(&mut self) -> bool {
        if self.leave_action_editor() {
            return true;
        }
        if !self.renderer.command_palette.is_action_placeholder()
            && !self.renderer.command_palette.is_action_review()
        {
            return false;
        }
        let used = self.action_surface.state.selected.take();
        self.action_surface.state.selected_provider = None;
        self.action_surface.state.provider_review = None;
        self.action_surface.state.expanded = None;
        self.action_surface.state.bindings = PlaceholderBindings::default();
        self.action_surface.state.placeholder_index = 0;
        self.action_surface.state.confirmation_armed = false;
        self.action_surface.state.ssh_host = None;
        self.action_surface.state.ssh_reviewed = None;
        let hosts = self.ssh_hosts();
        self.renderer.command_palette.enter_action_search(
            list_items(
                &self.action_surface.state.hits,
                self.action_surface.state.runtime_status,
                &hosts,
            ),
            self.action_surface.state.search_query.clone(),
        );
        if let Some(action) = used {
            self.renderer.command_palette.focus_action_item(&action.id);
        }
        self.sync_action_home();
        true
    }

    /// All menu Back keys use the same workflow/editor cancellation owner.
    pub(crate) fn back_from_palette(&mut self) {
        if self.leave_action_detail() {
            return;
        }
        if self.renderer.command_palette.is_action_search()
            && self.renderer.command_palette.resume_menu_parent()
        {
            return;
        }
        if !self.renderer.command_palette.go_back() {
            self.renderer.command_palette.set_enabled(false);
        }
    }

    /// Shows the review page. An action the person saved can be changed from it.
    fn show_action_review(&mut self, mut view: QuickActionReviewView) {
        use automexia_command_productivity::actions::ActionScope;
        let state = &self.action_surface.state;
        view.manageable = state.selected_provider.is_none()
            && state.selected.as_ref().is_some_and(|action| {
                matches!(
                    action.scope,
                    ActionScope::GlobalUser | ActionScope::ShellUser
                )
            });
        self.renderer.command_palette.enter_action_review(view);
    }

    /// Tells the list which of its other choices have something to do.
    fn sync_action_home(&mut self) {
        let has_saved = self
            .action_surface
            .runtime
            .service()
            .is_some_and(|service| {
                !service.snapshot().actions().document().actions.is_empty()
            });
        let has_run = self.action_surface.workflow.is_some();
        let has_last_command = self.context_manager.current().command_target().is_some();
        self.renderer.command_palette.set_home_state(HomeState {
            has_saved,
            has_run,
            has_last_command,
        });
    }

    /// Does what the person asked with an action: puts its command on the prompt
    /// or copies it, asking for its values first. A command with something to
    /// check is shown before that.
    pub fn use_action(&mut self, action_id: &str, wanted: ActionUse) {
        let listed = self
            .action_surface
            .state
            .hits
            .iter()
            .find(|hit| hit.action.id == action_id)
            .map(|hit| {
                (
                    Arc::clone(&hit.action),
                    hit.provider.as_ref().map(Arc::clone),
                )
            });
        // An action's own page can be open without the list having shown it.
        let Some((action, provider)) =
            listed.or_else(|| Some((Arc::new(self.saved_action(action_id)?), None)))
        else {
            return;
        };
        self.action_surface.state.wanted = wanted;
        self.action_surface.state.copy_ready = false;
        let from_row = self
            .action_surface
            .state
            .table_row
            .as_ref()
            .map(|row| row.bindings_for(&action));
        self.action_surface.state.selected = Some(action);
        self.action_surface.state.review_scope = Some(self.action_scope_identity());
        self.action_surface.state.selected_provider = provider;
        self.action_surface.state.provider_review = None;
        self.action_surface.state.bindings = PlaceholderBindings::default();
        self.action_surface.state.placeholder_index = 0;
        self.action_surface.state.expanded = None;
        self.action_surface.state.confirmation_armed = false;
        self.action_surface.state.ssh_host = None;
        match from_row {
            Some(Ok(bindings)) => self.action_surface.state.bindings = bindings,
            Some(Err(error)) => {
                // The list only offers actions that match, so this is the
                // table having changed under the review; say so, insert nothing.
                if let Some(action) = self.action_surface.state.selected.as_ref() {
                    let view = QuickActionReviewView::new(
                        action.id.clone(),
                        action.display_name.clone(),
                        format!("This row no longer fits the action: {error}."),
                        risk(action.risk),
                        QuickActionMode::Unavailable,
                    );
                    self.show_action_review(view);
                }
                return;
            }
            None => (),
        }
        self.continue_action_review();
    }

    /// The saved action `id`, as it is now.
    fn saved_action(&self, id: &str) -> Option<QuickAction> {
        let snapshot = self.action_surface.runtime.service()?.snapshot();
        let actions = &snapshot.actions().document().actions;
        actions.iter().find(|action| action.id == id).cloned()
    }

    /// Opens the page of the highlighted action: what it does, and everything
    /// that can be done with it. One that is not saved here, such as a cloud
    /// action, shows its exact command instead.
    pub(super) fn show_highlighted_action(&mut self) -> bool {
        let Some(id) = self.renderer.command_palette.get_selected_action_item_id() else {
            return false;
        };
        if self.saved_action(&id).is_some() && !self.choosing_for_a_table_row() {
            self.keep_list_place(&id);
            self.manage_listed_action(&id);
        } else {
            self.use_action(&id, ActionUse::Review);
        }
        true
    }

    /// Whether the list offers actions for a row of a table. Its values come from
    /// that row, so the exact command is what there is to see.
    fn choosing_for_a_table_row(&self) -> bool {
        self.action_surface.state.table_row.is_some()
    }

    fn keep_list_place(&mut self, id: &str) {
        self.action_surface.place = Some(ListPlace {
            query: self.action_surface.state.search_query.clone(),
            id: id.to_owned(),
        });
    }

    /// The exact command is known: does what was asked with it, or shows it first
    /// when there is something to check.
    fn use_ready_command(
        &mut self,
        expanded: ExpandedAction,
        view: QuickActionReviewView,
    ) {
        let wanted = if expanded.mode == ExecutionMode::Copy
            && self.action_surface.state.wanted == ActionUse::Insert
        {
            // What the action does when it is chosen is copy its command.
            ActionUse::Copy
        } else {
            self.action_surface.state.wanted
        };
        let reason = review_reason(wanted, self.use_facts());
        self.action_surface.state.confirmation_armed = false;
        self.action_surface.state.expanded = Some(expanded);
        match (wanted, reason) {
            (ActionUse::Insert, None) => self.insert_ready_command(),
            (ActionUse::Copy, None) => self.action_surface.state.copy_ready = true,
            _ => {
                // From here the person has seen it: if it changes before they
                // choose, it is shown again instead of being used.
                self.action_surface.state.wanted = ActionUse::Review;
                self.show_action_review(view.with_reason(reason));
            }
        }
    }

    fn use_facts(&self) -> UseFacts {
        use automexia_command_productivity::actions::ActionScope;
        let state = &self.action_surface.state;
        UseFacts {
            asks_twice: state.requires_second_confirmation,
            from_provider: state.selected_provider.is_some(),
            from_workspace: state.selected.as_ref().is_some_and(|action| {
                !matches!(
                    action.scope,
                    ActionScope::GlobalUser | ActionScope::ShellUser
                )
            }),
            from_table: self.choosing_for_a_table_row(),
            full_screen: self
                .context_manager
                .current()
                .terminal
                .lock()
                .mode()
                .contains(Mode::ALT_SCREEN),
        }
    }

    /// Copies a command that is ready for it. Called by whoever holds the
    /// clipboard, right after the person's key or click was handled.
    pub(super) fn finish_action_copy(&mut self, clipboard: &mut Clipboard) {
        if !std::mem::take(&mut self.action_surface.state.copy_ready) {
            return;
        }
        let Some(expanded) = self.checked_command() else {
            return;
        };
        let copied = clipboard.try_set(ClipboardType::Clipboard, expanded.command);
        if copied.is_ok() {
            let route = self.context_manager.current().route_id;
            self.renderer
                .session_footer
                .show_notice(route, copied_notice(&expanded.display_name));
        }
        self.finish_action_use(
            copied.map_err(|_| "Clipboard unavailable. Nothing was copied."),
        );
    }

    pub fn submit_action_placeholder(&mut self, value: String) {
        let Some(action) = self.action_surface.state.selected.as_ref() else {
            return;
        };
        let Some(placeholder) = action
            .placeholders
            .get(self.action_surface.state.placeholder_index)
        else {
            return;
        };
        // A refused value is asked for again with the reason, so pressing Enter
        // never looks like nothing happened.
        let shell = self.current_action_context().shell;
        let placeholder_note =
            if value.len() > MAX_STRING_BYTES || value.chars().any(char::is_control) {
                Some("Too long, or has hidden characters".to_owned())
            } else if value.is_empty()
                && placeholder.required
                && placeholder.default.is_none()
            {
                Some("A value is needed".to_owned())
            } else if !value.is_empty()
                && automexia_command_productivity::actions::check_value_for_shell(
                    shell, &value,
                )
                .is_err()
            {
                Some(format!("Not usable in {}", editor::shell_label(shell)))
            } else {
                None
            };
        if let Some(note) = placeholder_note {
            self.renderer
                .command_palette
                .enter_action_placeholder(value_prompt(placeholder, Some(&note)));
            return;
        }
        if !value.is_empty() {
            self.action_surface
                .state
                .bindings
                .insert(placeholder.name.clone(), value);
        }
        self.action_surface.state.placeholder_index += 1;
        self.continue_action_review();
    }

    pub fn apply_reviewed_action(
        &mut self,
        choice: crate::renderer::command_palette::QuickActionReviewChoice,
        clipboard: &mut Clipboard,
    ) {
        let Some(expanded) = self.checked_command() else {
            return;
        };
        if self.action_surface.state.requires_second_confirmation
            && !self.action_surface.state.confirmation_armed
        {
            self.action_surface.state.confirmation_armed = true;
            let mut view = review_view(
                &expanded,
                self.action_surface.state.selected_provider.as_deref(),
                self.action_surface.state.provider_review.as_ref(),
            );
            // The confirmation names the host as the review did.
            if let Some(reviewed) = self.action_surface.state.ssh_reviewed.as_ref() {
                view = view.with_ssh_host(&reviewed.host_name, reviewed.production);
            }
            view.title = format!("Confirm {}", view.title);
            view.confirming = true;
            view.accessibility_label = final_confirmation_accessibility_label(
                &expanded.display_name,
                &view.command_context_label,
            );
            self.show_action_review(view);
            return;
        }
        let result = match choice {
            crate::renderer::command_palette::QuickActionReviewChoice::Insert => {
                match expanded.mode {
                    ExecutionMode::Insert => self.deliver_command(&expanded),
                    ExecutionMode::Copy => clipboard
                        .try_set(ClipboardType::Clipboard, expanded.command)
                        .map_err(|_| "Clipboard unavailable. Nothing was copied."),
                    ExecutionMode::ExactLaunch | ExecutionMode::RunWorkflow => return,
                }
            }
            crate::renderer::command_palette::QuickActionReviewChoice::Copy => clipboard
                .try_set(ClipboardType::Clipboard, expanded.command)
                .map_err(|_| "Clipboard unavailable. Nothing was copied."),
        };
        self.finish_action_use(result);
    }

    /// The command that is ready to be used, once everything it depends on was
    /// checked again. What changed is said on the page instead.
    fn checked_command(&mut self) -> Option<ExpandedAction> {
        let unchanged = self.ensure_action_scope_authorized()
            && self.ensure_selected_provider_action_authorized()
            && self.ensure_selected_workspace_action_authorized()
            && self.ensure_saved_action_unchanged()
            && self.ensure_ssh_host_unchanged();
        unchanged
            .then(|| self.action_surface.state.expanded.clone())
            .flatten()
    }

    fn insert_ready_command(&mut self) {
        if let Some(expanded) = self.checked_command() {
            let result = self.deliver_command(&expanded);
            self.finish_action_use(result);
        }
    }

    /// Types the command at the prompt without Enter. The palette is still a modal
    /// here and Screen::paste correctly rejects modal input, so this uses the
    /// route-owned delivery boundary. Call it after [`Self::checked_command`].
    fn deliver_command(&mut self, expanded: &ExpandedAction) -> Result<(), &'static str> {
        let target = self.context_manager.current().paste_target();
        self.context_manager
            .deliver_action_insert(target, &expanded.command)
            .map(|_| ())
            .map_err(|_| "The terminal is no longer available. Nothing was inserted.")
    }

    /// Ends the use of an action: back at the terminal, or on a page that says
    /// what went wrong.
    fn finish_action_use(&mut self, result: Result<(), &'static str>) {
        if let Err(message) = result {
            let action = self.action_surface.state.selected.as_ref();
            if let Some(action) = action {
                self.show_action_review(QuickActionReviewView::new(
                    action.id.clone(),
                    action.display_name.clone(),
                    message.into(),
                    risk(action.risk),
                    QuickActionMode::Unavailable,
                ));
            }
            return;
        }
        self.record_action_use();
        self.renderer.command_palette.set_enabled(false);
        self.action_surface.state = State::default();
    }

    /// Remembers that the chosen action was used, so what a person uses most comes
    /// first. One made from a cloud context is not theirs and is not kept.
    fn record_action_use(&self) {
        let state = &self.action_surface.state;
        if let (Some(action), None) = (&state.selected, &state.selected_provider) {
            self.action_surface.runtime.record_use(&action.id);
        }
    }

    pub(super) fn sync_action_surface(&mut self) {
        self.sync_action_editor();
        self.sync_action_workflow();
        if !self.renderer.command_palette.is_action_search() {
            return;
        }
        if self.action_surface.state.search_scope != Some(self.action_scope_identity()) {
            // Cells read from one pane are never offered to another.
            if self
                .action_surface
                .state
                .table_row
                .as_ref()
                .is_some_and(|row| row.scope != self.action_scope_identity())
            {
                self.action_surface.state.table_row = None;
            }
            self.action_surface.state.hits.clear();
            self.renderer.command_palette.update_action_items(
                Vec::new(),
                "Session changed; refreshing actions".into(),
            );
            self.sync_provider_actions_for_current_route();
            self.submit_action_search(self.action_surface.state.search_query.clone());
            return;
        }
        let route_id = self.context_manager.current().route_id;
        let Some(result) = self
            .action_surface
            .runtime
            .take_result(route_id, self.action_surface.state.last_request)
        else {
            return;
        };
        if result.query != self.action_surface.state.search_query {
            return;
        }
        self.action_surface.state.answered = true;
        self.action_surface.state.runtime_status = Some(result.status);
        self.action_surface.state.hits = result.hits;
        let (remote, known) = {
            let terminal = self.context_manager.current().terminal.lock();
            (
                terminal.integration_scope_active(),
                known_remote_action_shell(
                    terminal
                        .integration_scope()
                        .map(|scope| scope.shell.as_str()),
                ),
            )
        };
        if remote {
            self.action_surface.state.hits.retain(|hit| {
                known && remote_action_available(&hit.action, hit.provider.is_some())
            });
        }
        let empty_reason = self.empty_list_reason();
        let notice = self
            .action_surface
            .state
            .provider_publication_notice
            .clone()
            .unwrap_or_else(|| {
                action_notice(
                    self.action_surface.state.runtime_status,
                    empty_reason,
                    self.action_surface.state.table_row.is_some()
                        && self.action_surface.state.search_query.is_empty(),
                )
            });
        let hosts = self.ssh_hosts();
        self.sync_action_home();
        self.renderer.command_palette.update_action_items(
            list_items(
                &self.action_surface.state.hits,
                self.action_surface.state.runtime_status,
                &hosts,
            ),
            notice,
        );
        if let Some(id) = self.action_surface.state.focus_action.take() {
            self.renderer.command_palette.focus_action_item(&id);
        }
    }

    /// Why the list is empty, so the notice can teach instead of only reporting.
    /// Cheap: it reads the immutable published snapshot and does no I/O.
    fn empty_list_reason(&self) -> Option<EmptyListReason<'static>> {
        let state = &self.action_surface.state;
        if !state.hits.is_empty() {
            return None;
        }
        if !state.search_query.is_empty() {
            return Some(EmptyListReason::NoMatches);
        }
        let shell = self.current_action_context().shell;
        let (saved, for_shell) = self
            .action_surface
            .runtime
            .service()
            .map(|service| {
                let snapshot = service.snapshot();
                let actions = &snapshot.actions().document().actions;
                (
                    actions.len(),
                    actions.iter().filter(|a| a.shells.contains(&shell)).count(),
                )
            })
            .unwrap_or((0, 0));
        Some(if saved == 0 {
            EmptyListReason::NothingSaved
        } else if for_shell == 0 {
            EmptyListReason::OtherShells {
                saved,
                shell: editor::shell_label(shell),
            }
        } else {
            EmptyListReason::NoMatches
        })
    }

    fn submit_action_search(&mut self, query: String) {
        self.action_surface.state.search_query = query.clone();
        self.action_surface.state.answered = false;
        self.action_surface.state.search_scope = Some(self.action_scope_identity());
        let (route_id, workspace_path) = {
            let current = self.context_manager.current();
            (
                current.route_id,
                (!current.terminal.lock().integration_scope_active())
                    .then(|| current.renderable_content.current_directory.clone())
                    .flatten(),
            )
        };
        let context = self.current_action_context();
        let wake = self.context_manager.devops_refresh_completion(route_id);
        let submission = match self.action_surface.state.table_row.as_ref() {
            Some(row) => self.action_surface.runtime.submit_for_table(
                route_id,
                query,
                context,
                workspace_path,
                Arc::clone(&row.header),
                wake,
            ),
            None => self.action_surface.runtime.submit_for_workspace(
                route_id,
                query,
                context,
                workspace_path,
                wake,
            ),
        };
        match submission {
            crate::automexia::quick_actions::SearchSubmission::Queued { request_id } => {
                self.action_surface.state.last_request = request_id
            }
            crate::automexia::quick_actions::SearchSubmission::Disabled { error } => {
                tracing::warn!("Quick Action search disabled: {error}");
                self.action_surface.state.answered = true;
                self.renderer.command_palette.update_action_items(
                    Vec::new(),
                    format!("Quick Actions unavailable ({error})"),
                );
            }
        }
    }

    fn continue_action_review(&mut self) {
        if !self.ensure_action_scope_authorized()
            || !self.ensure_selected_provider_action_authorized()
            || !self.ensure_selected_workspace_action_authorized()
        {
            return;
        }
        let Some(action) = self.action_surface.state.selected.as_ref() else {
            return;
        };
        if matches!(
            action.template,
            automexia_command_productivity::actions::ActionTemplate::Workflow { .. }
        ) {
            self.review_action_workflow();
            return;
        }
        if matches!(action.template, ActionTemplate::SshHost { .. }) {
            self.continue_ssh_review();
            return;
        }
        if let Some(reason) = unavailable_before_placeholder(action) {
            let view = QuickActionReviewView::new(
                action.id.clone(),
                action.display_name.clone(),
                reason.into(),
                risk(action.risk),
                QuickActionMode::Unavailable,
            );
            self.action_surface.state.expanded = None;
            self.show_action_review(view);
            return;
        }
        self.action_surface.state.placeholder_index = table_rows::first_unfilled(
            action,
            &self.action_surface.state.bindings,
            self.action_surface.state.placeholder_index,
        );
        if let Some(placeholder) = action
            .placeholders
            .get(self.action_surface.state.placeholder_index)
        {
            self.renderer
                .command_palette
                .enter_action_placeholder(value_prompt(placeholder, None));
            return;
        }

        let shell = self.current_action_context().shell;
        match automexia_command_productivity::actions::expand_for_shell(
            action,
            shell,
            &self.action_surface.state.bindings,
        ) {
            Ok(expanded) => {
                self.action_surface.state.requires_second_confirmation = matches!(
                    expanded.risk,
                    RiskClass::Destructive | RiskClass::Privileged
                ) || self
                    .action_surface
                    .state
                    .provider_review
                    .as_ref()
                    .is_some_and(ProviderActionReview::requires_production_confirmation);
                let view = review_view(
                    &expanded,
                    self.action_surface.state.selected_provider.as_deref(),
                    self.action_surface.state.provider_review.as_ref(),
                );
                self.use_ready_command(expanded, view);
            }
            Err(error) => {
                let view = QuickActionReviewView::new(
                    action.id.clone(),
                    action.display_name.clone(),
                    review_problem(&error, editor::shell_label(shell)),
                    risk(action.risk),
                    QuickActionMode::Unavailable,
                );
                self.action_surface.state.expanded = None;
                self.show_action_review(view);
            }
        }
    }

    /// Reviews a shortcut to a saved SSH host: finds the host in the SSH manager,
    /// builds the exact command it would insert, and shows it. A shortcut that
    /// asks for its host first asks. Nothing is inserted, copied or sent here.
    fn continue_ssh_review(&mut self) {
        let Some(action) = self.action_surface.state.selected.clone() else {
            return;
        };
        let ActionTemplate::SshHost { host, .. } = &action.template else {
            return;
        };
        let Some(id) = host
            .clone()
            .or_else(|| self.action_surface.state.ssh_host.clone())
        else {
            self.show_ssh_host_use_choices();
            return;
        };
        let shell = self.current_action_context().shell;
        let lookup = self.ssh_hosts().lookup(&id);
        let outcome = match lookup {
            HostLookup::Ready(ready) => expand_ssh_host(&action, shell, &ready.host)
                .map(|expanded| (expanded, ready))
                .map_err(|error| review_problem(&error, editor::shell_label(shell))),
            other => Err(ssh_unavailable_reason(&other).to_owned()),
        };
        match outcome {
            Ok((expanded, ready)) => {
                self.action_surface.state.requires_second_confirmation = matches!(
                    expanded.risk,
                    RiskClass::Destructive | RiskClass::Privileged
                ) || ready
                    .production;
                let view = review_view(&expanded, None, None)
                    .with_ssh_host(&ready.host.display_name, ready.production);
                self.action_surface.state.ssh_reviewed = Some(SshReviewed {
                    command: expanded.command.clone(),
                    host_name: ready.host.display_name.clone(),
                    production: ready.production,
                });
                self.use_ready_command(expanded, view);
            }
            Err(reason) => {
                // A host chosen just now that cannot be used is chosen again, so a
                // shortcut that asks never leaves the person at a dead end.
                self.action_surface.state.ssh_host = None;
                self.action_surface.state.ssh_reviewed = None;
                self.action_surface.state.expanded = None;
                let view = QuickActionReviewView::new(
                    action.id.clone(),
                    action.display_name.clone(),
                    reason,
                    risk(action.risk),
                    QuickActionMode::Unavailable,
                );
                self.show_action_review(view);
            }
        }
    }

    /// Lists the saved hosts for a shortcut that asks which host to open.
    fn show_ssh_host_use_choices(&mut self) {
        use automexia_ui_model::quick_actions::{
            ssh_host_use_controls, SshHostChoice, SSH_HOST_USE_PAGE_TITLE,
        };
        let choices: Vec<SshHostChoice> = self
            .ssh_hosts()
            .hosts()
            .into_iter()
            .map(|saved| SshHostChoice {
                id: saved.id,
                name: saved.name,
                target: saved.target,
                favorite: saved.favorite,
                production: saved.production,
            })
            .collect();
        self.action_surface.state.expanded = None;
        self.renderer.command_palette.enter_action_page(
            SSH_HOST_USE_PAGE_TITLE.into(),
            ssh_host_use_controls(&choices),
        );
        self.renderer.command_palette.focus_action_control(None);
    }

    /// Takes the host picked for a shortcut that asks, and reviews the command.
    pub(super) fn use_ssh_host(&mut self, id: &str) {
        if self.action_surface.state.selected.is_none() {
            return;
        }
        self.action_surface.state.ssh_host = Some(id.to_owned());
        self.continue_action_review();
    }

    /// Checks that the host a reviewed shortcut opens is still the one reviewed,
    /// so the command that is inserted is the command that was read. A host that
    /// changed or went away shows the new command, or why there is none.
    fn ensure_ssh_host_unchanged(&mut self) -> bool {
        let Some(action) = self.action_surface.state.selected.clone() else {
            return true;
        };
        let ActionTemplate::SshHost { host, .. } = &action.template else {
            return true;
        };
        let Some(id) = host
            .clone()
            .or_else(|| self.action_surface.state.ssh_host.clone())
        else {
            return false;
        };
        let shell = self.current_action_context().shell;
        let current = match self.ssh_hosts().lookup(&id) {
            HostLookup::Ready(ready) => expand_ssh_host(&action, shell, &ready.host)
                .ok()
                .map(|expanded| SshReviewed {
                    command: expanded.command,
                    host_name: ready.host.display_name,
                    production: ready.production,
                }),
            _ => None,
        };
        let unchanged = current.is_some()
            && current == self.action_surface.state.ssh_reviewed
            && self.action_surface.state.expanded.is_some();
        if !unchanged {
            self.continue_ssh_review();
        }
        unchanged
    }

    fn ensure_selected_provider_action_authorized(&mut self) -> bool {
        let Some(binding) = self.action_surface.state.selected_provider.clone() else {
            self.action_surface.state.provider_review = None;
            return true;
        };
        let Some(action) = self.action_surface.state.selected.clone() else {
            return false;
        };
        let provider_publication_notice = self.sync_provider_actions_for_current_route();
        self.action_surface.state.provider_publication_notice =
            provider_publication_notice.clone();
        if let Some(reason) = provider_publication_notice {
            self.action_surface.state.provider_review = None;
            self.action_surface.state.expanded = None;
            self.action_surface.state.confirmation_armed = false;
            self.show_action_review(provider_unavailable_view(
                &action,
                &binding,
                ProviderActionDecision::Replaced,
                &reason,
                false,
            ));
            return false;
        }
        let route_id = self.context_manager.current().route_id;
        let context = self.current_action_context();
        let review = self.action_surface.runtime.revalidate_provider_binding(
            route_id,
            context.session_id,
            context.capsule_revision,
            &binding,
            current_time_ms(),
        );
        let Some(review) = review else {
            self.action_surface.state.provider_review = None;
            self.action_surface.state.expanded = None;
            self.action_surface.state.confirmation_armed = false;
            self.show_action_review(provider_unavailable_view(
                &action,
                &binding,
                ProviderActionDecision::Replaced,
                "Provider context was revoked; refresh and review again",
                false,
            ));
            return false;
        };
        self.action_surface.state.provider_review = Some(review.clone());
        if review.decision().can_insert() {
            return true;
        }
        self.action_surface.state.expanded = None;
        self.action_surface.state.confirmation_armed = false;
        self.show_action_review(provider_unavailable_view(
            &action,
            &binding,
            review.decision(),
            provider_unavailable_reason(review.decision()),
            review.requires_production_confirmation(),
        ));
        false
    }
    fn ensure_saved_action_unchanged(&mut self) -> bool {
        let Some(action) = self.action_surface.state.selected.as_ref() else {
            return false;
        };
        let snapshot = self.action_surface.runtime.service().map(|s| s.snapshot());
        let unchanged = saved_action_is_current(
            action,
            snapshot
                .as_ref()
                .map(|s| s.actions().document().actions.as_slice()),
        );
        if !unchanged {
            self.action_surface.state.expanded = None;
            self.action_surface.state.confirmation_armed = false;
            self.show_action_review(QuickActionReviewView::new(
                action.id.clone(),
                action.display_name.clone(),
                "Saved action changed. Reopen and review it again.".into(),
                risk(action.risk),
                QuickActionMode::Unavailable,
            ));
        }
        unchanged
    }
    fn ensure_selected_workspace_action_authorized(&mut self) -> bool {
        let Some(action) = self.action_surface.state.selected.clone() else {
            return true;
        };
        let (route_id, workspace_path) = {
            let current = self.context_manager.current();
            (
                current.route_id,
                (!current.terminal.lock().integration_scope_active())
                    .then(|| current.renderable_content.current_directory.clone())
                    .flatten(),
            )
        };
        if self.action_surface.runtime.workspace_action_is_authorized(
            route_id,
            workspace_path.as_deref(),
            &action,
        ) {
            return true;
        }
        self.action_surface.state.expanded = None;
        self.action_surface.state.confirmation_armed = false;
        self.show_action_review(QuickActionReviewView::new(
            action.id.clone(),
            action.display_name.clone(),
            "Workspace trust changed or expired; refresh and review again".into(),
            risk(action.risk),
            QuickActionMode::Unavailable,
        ));
        false
    }

    fn sync_provider_actions_for_current_route(&mut self) -> Option<String> {
        if self
            .context_manager
            .current()
            .terminal
            .lock()
            .integration_scope_active()
        {
            self.action_surface
                .runtime
                .clear_provider_snapshot(self.context_manager.current().route_id);
            return Some(
                "Local workspace and provider actions are hidden over SSH".into(),
            );
        }
        self.connection_hub.sync();
        let publication = self.connection_hub.provider_action_publication();
        let route_id = self.context_manager.current().route_id;
        let context = self.current_action_context();
        self.action_surface
            .provider_publisher
            .sync_route(
                route_id,
                context.session_id,
                context.capsule_revision,
                publication.as_ref(),
                current_time_ms(),
            )
            .err()
            .map(provider_publication_notice)
    }

    fn current_action_context(&self) -> SearchContext {
        let current = self.context_manager.current();
        let terminal = current.terminal.lock();
        let remote_shell = terminal
            .integration_scope()
            .map(|scope| scope.shell.as_str());
        let shell_name = current
            .renderable_content
            .shell_name
            .as_deref()
            .or_else(|| current.launch_descriptor.profile_identity())
            .or_else(|| current.launch_descriptor.program())
            .unwrap_or("");
        SearchContext {
            session_id: current.environment_capsule.session_id.get(),
            capsule_revision: current.environment_capsule.revision,
            workspace_identity: None,
            workspace_trusted: false,
            shell: remote_shell.map_or_else(
                || shell_kind(shell_name, current.launch_descriptor.wsl_distro()),
                |shell| shell_kind(shell, None),
            ),
        }
    }

    fn action_scope_identity(&self) -> (usize, u64) {
        let current = self.context_manager.current();
        (
            current.route_id,
            current.terminal.lock().integration_scope_revision(),
        )
    }

    fn ensure_action_scope_authorized(&mut self) -> bool {
        let Some(action) = self.action_surface.state.selected.as_ref() else {
            return false;
        };
        let (remote, known) = {
            let terminal = self.context_manager.current().terminal.lock();
            (
                terminal.integration_scope_active(),
                known_remote_action_shell(
                    terminal
                        .integration_scope()
                        .map(|scope| scope.shell.as_str()),
                ),
            )
        };
        let unchanged =
            self.action_surface.state.review_scope == Some(self.action_scope_identity());
        if unchanged
            && (!remote
                || (known
                    && remote_action_available(
                        action,
                        self.action_surface.state.selected_provider.is_some(),
                    )))
        {
            return true;
        }
        let view = QuickActionReviewView::new(action.id.clone(), action.display_name.clone(),
            "Session changed or this action belongs to the local session. Review an available action again.".into(),
            risk(action.risk), QuickActionMode::Unavailable);
        self.action_surface.state.expanded = None;
        self.action_surface.state.confirmation_armed = false;
        self.show_action_review(view);
        false
    }
}

fn known_remote_action_shell(shell: Option<&str>) -> bool {
    matches!(shell, Some("bash" | "zsh" | "fish" | "powershell" | "pwsh"))
}

fn remote_action_available(action: &QuickAction, provider: bool) -> bool {
    use automexia_command_productivity::actions::{
        ActionProvenance, ActionScope, WorkingDirectoryPolicy,
    };
    !provider
        && action.scope == ActionScope::GlobalUser
        && !matches!(action.provenance, ActionProvenance::WorkspaceTask { .. })
        && action.working_directory_policy == WorkingDirectoryPolicy::Inherit
        && action.execution != ExecutionMode::ExactLaunch
        // The saved hosts and their keys are on this machine, not on the one the
        // shell is connected to.
        && !matches!(
            action.template,
            automexia_command_productivity::actions::ActionTemplate::SshHost { .. }
        )
}

/// What the list says about the host of an SSH shortcut: its name, or why there
/// is none to show.
fn ssh_row_summary(
    host: Option<&str>,
    hosts: &crate::automexia::quick_actions::SshHosts,
) -> String {
    use crate::automexia::quick_actions::HostStanding;
    let Some(id) = host else {
        return "asks which host".to_owned();
    };
    match hosts.standing(id) {
        HostStanding::Saved(name) => {
            automexia_ui_model::quick_action_manager::short_name(&name)
        }
        HostStanding::NotSaved => "host no longer saved".to_owned(),
        HostStanding::Unknown => "loading hosts".to_owned(),
    }
}

/// Why a saved SSH host cannot be used right now, in a sentence a person can act on.
fn ssh_unavailable_reason(lookup: &HostLookup) -> &'static str {
    match lookup {
        HostLookup::Ready(_) => "",
        HostLookup::Missing => {
            "This host is no longer saved. Edit the shortcut to pick another."
        }
        HostLookup::Unsupported => {
            "This host signs in in a way a command cannot show. Open it from the Connection Hub."
        }
        HostLookup::NotReady => "Saved hosts are still loading. Try again in a moment.",
        HostLookup::Unavailable => {
            "Saved hosts cannot be read. Open the Connection Hub to see why."
        }
    }
}

fn list_items(
    hits: &[ActionSearchHit],
    status: Option<crate::automexia::quick_actions::QuickActionRuntimeStatus>,
    hosts: &crate::automexia::quick_actions::SshHosts,
) -> Vec<QuickActionListItem> {
    let health = action_health(status);
    hits.iter()
        .map(|hit| {
            let item = QuickActionListItem::new(
                hit.action.id.clone(),
                hit.action.display_name.clone(),
                hit.action.description.clone(),
                hit.source.to_owned(),
                risk(hit.action.risk),
                hit.shadowed_count,
            );
            let item = match &hit.action.template {
                ActionTemplate::SshHost { host, .. } => {
                    item.with_ssh_host(&ssh_row_summary(host.as_deref(), hosts))
                }
                ActionTemplate::Workflow { steps, .. } => {
                    item.with_command(&match steps.len() {
                        1 => "1 step".to_owned(),
                        count => format!("{count} steps"),
                    })
                }
                template => item.with_command(&template_command_preview(template)),
            };
            let item = item.with_pin(hit.standing.pinned);
            let item = match &hit.provider {
                Some(binding) => item.with_provider_context(binding.presentation_label()),
                None => item,
            };
            match health {
                Some(health) => item.with_health(health),
                None => item,
            }
        })
        .collect()
}

fn saved_action_is_current(action: &QuickAction, saved: Option<&[QuickAction]>) -> bool {
    use automexia_command_productivity::actions::ActionScope;
    // Provider and workspace actions have their own live authorization above;
    // they are not records in the user actions store.
    !matches!(
        action.scope,
        ActionScope::GlobalUser | ActionScope::ShellUser
    ) || saved
        .is_some_and(|items| items.iter().any(|item| item == action && item.enabled))
}

fn unavailable_before_placeholder(action: &QuickAction) -> Option<&'static str> {
    if action.working_directory_policy
        != automexia_command_productivity::actions::WorkingDirectoryPolicy::Inherit
    {
        return Some("This action needs another folder. Change folder in the shell, or use an action that runs where you are.");
    }
    if action.execution == ExecutionMode::ExactLaunch {
        return Some(
            "Running a command directly is not available yet. Use Insert or Copy.",
        );
    }
    action
        .placeholders
        .iter()
        .any(|placeholder| {
            placeholder.sensitivity == PlaceholderSensitivity::SecretReference
        })
        .then_some("Secret values are not available yet, so this action cannot be used.")
}

fn action_health(
    status: Option<crate::automexia::quick_actions::QuickActionRuntimeStatus>,
) -> Option<&'static str> {
    use crate::automexia::quick_actions::QuickActionRuntimeStatus;
    match status {
        Some(QuickActionRuntimeStatus::Recovered { .. }) => Some("Recovered"),
        Some(QuickActionRuntimeStatus::Stale { .. }) => Some("Last-known-good"),
        Some(QuickActionRuntimeStatus::Ready { .. })
        | Some(QuickActionRuntimeStatus::Disabled { .. })
        | None => None,
    }
}

fn action_notice(
    status: Option<crate::automexia::quick_actions::QuickActionRuntimeStatus>,
    empty: Option<EmptyListReason<'_>>,
    for_table_row: bool,
) -> String {
    use crate::automexia::quick_actions::QuickActionRuntimeStatus;
    match status {
        Some(QuickActionRuntimeStatus::Recovered { .. }) => {
            "Using recovered Quick Actions".into()
        }
        Some(QuickActionRuntimeStatus::Stale { error, .. }) => {
            format!("Using last-known-good Quick Actions ({})", error.as_str())
        }
        Some(QuickActionRuntimeStatus::Disabled { error }) => {
            format!("Quick Actions unavailable ({error})")
        }
        // A table's list is empty because no action fits its columns, so the
        // first-run and other-shell wording would mislead; say how to get one.
        Some(QuickActionRuntimeStatus::Ready { .. }) | None
            if for_table_row && empty.is_some() =>
        {
            table_rows::NO_ACTIONS_NOTICE.into()
        }
        Some(QuickActionRuntimeStatus::Ready { .. }) | None => {
            empty.map(empty_list_notice).unwrap_or_default()
        }
    }
}

fn provider_publication_notice(
    error: crate::automexia::quick_actions::ProviderActionRouteError,
) -> String {
    provider_publication_notice_for_code(error.code()).into()
}

const fn provider_publication_notice_for_code(
    code: crate::automexia::quick_actions::ProviderActionRouteErrorCode,
) -> &'static str {
    use crate::automexia::quick_actions::ProviderActionRouteErrorCode;
    match code {
        ProviderActionRouteErrorCode::InvalidRoute => {
            "Provider actions are unavailable for this pane"
        }
        ProviderActionRouteErrorCode::BindingMismatch => {
            "Provider context changed; refresh it before using provider actions"
        }
        ProviderActionRouteErrorCode::CompositionRejected => {
            "Provider actions are unavailable; review the cached provider context"
        }
        ProviderActionRouteErrorCode::RuntimeUnavailable => {
            "Provider actions are unavailable; Quick Actions needs attention"
        }
    }
}
const fn risk(value: RiskClass) -> QuickActionRisk {
    match value {
        RiskClass::ReadOnly => QuickActionRisk::ReadOnly,
        RiskClass::Mutating => QuickActionRisk::Mutating,
        RiskClass::Destructive => QuickActionRisk::Destructive,
        RiskClass::Privileged => QuickActionRisk::Privileged,
    }
}

fn review_view(
    expanded: &ExpandedAction,
    provider: Option<&ProviderActionBinding>,
    provider_review: Option<&ProviderActionReview>,
) -> QuickActionReviewView {
    let mode = match expanded.mode {
        ExecutionMode::Insert => QuickActionMode::Insert,
        ExecutionMode::Copy => QuickActionMode::Copy,
        ExecutionMode::ExactLaunch | ExecutionMode::RunWorkflow => {
            QuickActionMode::Unavailable
        }
    };
    let view = QuickActionReviewView::new(
        expanded.action_id.clone(),
        expanded.display_name.clone(),
        expanded.command.clone(),
        risk(expanded.risk),
        mode,
    );
    match (provider, provider_review) {
        (Some(binding), Some(review)) => view.with_provider_context(
            provider_context_label(binding, review.decision()),
            review.requires_production_confirmation(),
        ),
        _ => view,
    }
}

fn final_confirmation_accessibility_label(display_name: &str, context: &str) -> String {
    format!(
        "Final confirmation for {display_name}. Context: {context}. The command remains unexecuted."
    )
}

fn provider_unavailable_view(
    action: &QuickAction,
    binding: &ProviderActionBinding,
    decision: ProviderActionDecision,
    reason: &str,
    requires_production_confirmation: bool,
) -> QuickActionReviewView {
    QuickActionReviewView::new(
        action.id.clone(),
        action.display_name.clone(),
        reason.into(),
        risk(action.risk),
        QuickActionMode::Unavailable,
    )
    .with_provider_context(
        provider_context_label(binding, decision),
        requires_production_confirmation,
    )
}

fn provider_context_label(
    binding: &ProviderActionBinding,
    decision: ProviderActionDecision,
) -> String {
    format!(
        "{} · {} {} · {} · {}",
        binding.provider_label(),
        binding.target_kind(),
        binding.exact_target(),
        decision.status_label(),
        environment_risk_label(binding.environment_risk()),
    )
}

const fn provider_unavailable_reason(decision: ProviderActionDecision) -> &'static str {
    match decision {
        ProviderActionDecision::BrokerRequired => {
            "Reviewed provider broker is required; ambient context is not allowed"
        }
        ProviderActionDecision::Refreshing => {
            "Provider context is refreshing; wait for a complete snapshot"
        }
        ProviderActionDecision::Stale => {
            "Provider context is stale; refresh and review again"
        }
        ProviderActionDecision::Expired => {
            "Provider context expired; refresh and review again"
        }
        ProviderActionDecision::Offline => {
            "Provider is offline; restore connectivity and refresh"
        }
        ProviderActionDecision::Unavailable => {
            "Provider context is unavailable; refresh and review again"
        }
        ProviderActionDecision::Error => {
            "Provider refresh failed; inspect the provider status and retry"
        }
        ProviderActionDecision::Replaced => {
            "Provider context changed; refresh and review again"
        }
        ProviderActionDecision::InsertWithoutEnter => "Provider action is ready",
    }
}

fn current_time_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| u64::try_from(duration.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

fn shell_kind(identity: &str, wsl_distro: Option<&str>) -> ShellKind {
    let normalized = identity
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(identity)
        .to_ascii_lowercase();
    let normalized = normalized.trim_end_matches(".exe");
    if normalized.contains("powershell") || normalized == "pwsh" {
        ShellKind::Powershell
    } else if normalized == "cmd" {
        ShellKind::Cmd
    } else if normalized == "zsh" {
        ShellKind::Zsh
    } else if normalized == "fish" {
        ShellKind::Fish
    } else if normalized == "bash" || wsl_distro.is_some() {
        ShellKind::Bash
    } else if cfg!(windows) {
        ShellKind::Powershell
    } else {
        ShellKind::Bash
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_command_productivity::actions::{
        ActionProvenance, ActionScope, ActionTemplate, Placeholder, RiskClass,
        WorkingDirectoryPolicy,
    };

    fn action_for_preflight() -> QuickAction {
        QuickAction {
            id: "test.action".into(),
            display_name: "Test action".into(),
            description: String::new(),
            tags: Vec::new(),
            scope: ActionScope::GlobalUser,
            shells: vec![ShellKind::Bash],
            template: ActionTemplate::TypedArgv {
                executable_id: "printf".into(),
                arguments: Vec::new(),
            },
            placeholders: vec![Placeholder {
                name: "target".into(),
                prompt: "Target".into(),
                sensitivity: PlaceholderSensitivity::Public,
                required: true,
                default: None,
            }],
            working_directory_policy: WorkingDirectoryPolicy::Inherit,
            risk: RiskClass::ReadOnly,
            execution: ExecutionMode::Insert,
            provenance: ActionProvenance::User,
            enabled: true,
            alias_projection: None,
            table_row: None,
        }
    }

    #[test]
    fn quick_action_freshness_distinguishes_saved_records_from_provider_actions() {
        let mut action = action_for_preflight();
        for scope in [ActionScope::GlobalUser, ActionScope::ShellUser] {
            action.scope = scope;
            let stored = [action.clone()];
            assert!(saved_action_is_current(&action, Some(&stored)));
            assert!(!saved_action_is_current(&action, None));
            assert!(!saved_action_is_current(&action, Some(&[])));
            let mut changed = action.clone();
            changed.display_name = "Changed action".into();
            assert!(!saved_action_is_current(&action, Some(&[changed])));
            let mut disabled = action.clone();
            disabled.enabled = false;
            assert!(!saved_action_is_current(&action, Some(&[disabled])));
        }
        // These sources are revalidated by their live provider/workspace owners,
        // even though provider templates have Imported provenance.
        action.provenance = ActionProvenance::Imported {
            source_digest: "fixture-provider".into(),
        };
        for scope in [ActionScope::Capsule, ActionScope::TrustedWorkspace] {
            action.scope = scope;
            assert!(saved_action_is_current(&action, None));
        }
    }

    #[test]
    fn ssh_scope_quick_actions_keep_global_insert_and_reject_local_authority() {
        for shell in [None, Some("unknown"), Some("cmd"), Some("unrecognized")] {
            assert!(!known_remote_action_shell(shell));
        }
        for shell in ["bash", "zsh", "fish", "powershell", "pwsh"] {
            assert!(known_remote_action_shell(Some(shell)));
        }
        let mut action = action_for_preflight();
        assert!(remote_action_available(&action, false));
        assert!(!remote_action_available(&action, true));
        for scope in [
            ActionScope::Session,
            ActionScope::Capsule,
            ActionScope::TrustedWorkspace,
            ActionScope::ShellUser,
            ActionScope::BuiltinDisabled,
        ] {
            action.scope = scope;
            assert!(!remote_action_available(&action, false));
        }
        action.scope = ActionScope::GlobalUser;
        action.execution = ExecutionMode::ExactLaunch;
        assert!(!remote_action_available(&action, false));
        action.execution = ExecutionMode::Copy;
        assert!(remote_action_available(&action, false));
        assert_eq!(shell_kind("powershell", None), ShellKind::Powershell);
        assert_eq!(shell_kind("pwsh", None), ShellKind::Powershell);
        assert_eq!(shell_kind("bash", None), ShellKind::Bash);
        assert_eq!(shell_kind("zsh", None), ShellKind::Zsh);
        assert_eq!(shell_kind("fish", None), ShellKind::Fish);
    }

    fn ssh_shortcut(host: Option<&str>) -> QuickAction {
        QuickAction {
            id: "ssh.web-01".into(),
            display_name: "Connect to web-01".into(),
            template: ActionTemplate::SshHost {
                host: host.map(str::to_owned),
                remote_command: None,
            },
            placeholders: Vec::new(),
            shells: vec![ShellKind::Bash],
            risk: RiskClass::Mutating,
            ..action_for_preflight()
        }
    }

    fn hit(action: QuickAction) -> ActionSearchHit {
        ActionSearchHit {
            action: Arc::new(action),
            provider: None,
            source: "User",
            source_revision: 1,
            score: 0,
            shadowed_count: 0,
            standing: Default::default(),
        }
    }

    #[test]
    fn ssh_shortcuts_are_never_offered_inside_a_remote_session() {
        // The saved hosts and their keys are on this computer, not on the one a
        // remote shell is connected to, so the shortcut would not mean the same.
        for host in [None, Some("saved-profile-a")] {
            assert!(!remote_action_available(&ssh_shortcut(host), false));
        }
        assert!(remote_action_available(&action_for_preflight(), false));
    }

    #[test]
    fn every_reason_a_host_cannot_be_used_is_a_distinct_sentence_a_person_can_act_on() {
        use crate::automexia::quick_actions::HostLookup;
        let reasons: Vec<&str> = [
            HostLookup::Missing,
            HostLookup::Unsupported,
            HostLookup::NotReady,
            HostLookup::Unavailable,
        ]
        .iter()
        .map(ssh_unavailable_reason)
        .collect();
        for reason in &reasons {
            assert!(!reason.is_empty());
            assert!(reason.ends_with('.'), "{reason}");
            // None of them shows a code, a path or an identifier.
            assert!(!reason.contains("saved-profile") && !reason.contains("::"));
        }
        let mut unique = reasons.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), reasons.len());
        assert!(reasons[0].contains("pick another"));
        assert!(reasons[1].contains("Connection Hub"));
    }

    #[test]
    fn list_rows_say_which_host_a_shortcut_opens_or_that_it_asks() {
        use crate::automexia::connections::ConnectionHubRuntime;
        use crate::automexia::quick_actions::SshHosts;
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(std::time::Duration::from_secs(5)));
        let hosts = SshHosts::new(runtime);
        let items = list_items(
            &[
                hit(ssh_shortcut(None)),
                hit(ssh_shortcut(Some("saved-profile-gone"))),
                hit(action_for_preflight()),
            ],
            None,
            &hosts,
        );
        assert_eq!(
            items[0].metadata_label,
            "Changes things · SSH · asks which host"
        );
        assert_eq!(
            items[1].metadata_label,
            "Changes things · SSH · host no longer saved"
        );
        assert!(items[0].ssh_host && items[1].ssh_host);
        // An ordinary action shows what it types, which tells it apart.
        assert!(!items[2].ssh_host);
        assert_eq!(items[2].metadata_label, "printf");
        // No row shows the identifier the shortcut keeps.
        assert!(items
            .iter()
            .all(|item| !item.metadata_label.contains("saved-profile")));
    }

    #[test]
    fn shell_detection_covers_every_supported_editor() {
        assert_eq!(
            shell_kind(r"C:\\Program Files\\PowerShell\\7\\pwsh.exe", None),
            ShellKind::Powershell
        );
        assert_eq!(shell_kind("CMD.EXE", None), ShellKind::Cmd);
        assert_eq!(shell_kind("/usr/bin/bash", None), ShellKind::Bash);
        assert_eq!(shell_kind("/bin/zsh", None), ShellKind::Zsh);
        assert_eq!(shell_kind("fish", None), ShellKind::Fish);
        assert_eq!(shell_kind("wsl.exe", Some("Ubuntu-24.04")), ShellKind::Bash);
    }

    #[test]
    fn secret_and_exact_actions_are_rejected_before_placeholder_collection() {
        let mut action = action_for_preflight();
        action.placeholders[0].sensitivity = PlaceholderSensitivity::SecretReference;
        assert!(unavailable_before_placeholder(&action)
            .unwrap()
            .contains("Secret values"));

        action.placeholders[0].sensitivity = PlaceholderSensitivity::Public;
        action.execution = ExecutionMode::ExactLaunch;
        assert!(unavailable_before_placeholder(&action)
            .unwrap()
            .contains("directly"));
    }

    #[test]
    fn final_confirmation_keeps_exact_provider_context_accessible() {
        let label = final_confirmation_accessibility_label(
            "Show AWS identity",
            "AWS · Account 123456789012 · Current · Production",
        );
        assert!(label.contains("AWS · Account 123456789012"));
        assert!(label.contains("Production"));
        assert!(label.ends_with("The command remains unexecuted."));
    }

    #[test]
    fn provider_failure_states_are_actionable_and_never_claim_execution() {
        for decision in [
            ProviderActionDecision::BrokerRequired,
            ProviderActionDecision::Refreshing,
            ProviderActionDecision::Stale,
            ProviderActionDecision::Expired,
            ProviderActionDecision::Offline,
            ProviderActionDecision::Unavailable,
            ProviderActionDecision::Error,
            ProviderActionDecision::Replaced,
        ] {
            let reason = provider_unavailable_reason(decision);
            assert!(!reason.is_empty());
            assert!(!reason.to_ascii_lowercase().contains("executed"));
        }
        assert!(
            provider_unavailable_reason(ProviderActionDecision::BrokerRequired)
                .contains("ambient context is not allowed")
        );
    }

    #[test]
    fn provider_publication_notices_are_accessible_and_actionable() {
        use crate::automexia::quick_actions::ProviderActionRouteErrorCode;
        assert_eq!(
            provider_publication_notice_for_code(
                ProviderActionRouteErrorCode::InvalidRoute,
            ),
            "Provider actions are unavailable for this pane"
        );
        assert_eq!(
            provider_publication_notice_for_code(
                ProviderActionRouteErrorCode::BindingMismatch,
            ),
            "Provider context changed; refresh it before using provider actions"
        );
        assert_eq!(
            provider_publication_notice_for_code(
                ProviderActionRouteErrorCode::CompositionRejected,
            ),
            "Provider actions are unavailable; review the cached provider context"
        );
        assert_eq!(
            provider_publication_notice_for_code(
                ProviderActionRouteErrorCode::RuntimeUnavailable,
            ),
            "Provider actions are unavailable; Quick Actions needs attention"
        );
    }

    #[test]
    fn status_notices_are_redacted_and_health_is_visible() {
        use crate::automexia::quick_actions::{QuickActionRuntimeStatus, StoreErrorCode};
        let stale = QuickActionRuntimeStatus::Stale {
            revision: 4,
            error: StoreErrorCode::ModelRejected,
        };
        assert_eq!(action_health(Some(stale)), Some("Last-known-good"));
        assert_eq!(
            action_notice(Some(stale), Some(EmptyListReason::NoMatches), false),
            "Using last-known-good Quick Actions (model-rejected)"
        );
        let ready = Some(QuickActionRuntimeStatus::Ready { revision: 5 });
        assert_eq!(
            action_notice(ready, Some(EmptyListReason::NoMatches), false),
            "No matching Quick Actions"
        );
        assert_eq!(action_notice(ready, None, false), "");
        let first_run = action_notice(ready, Some(EmptyListReason::NothingSaved), false);
        assert!(first_run.contains("Save a command once"), "{first_run}");
        // A table with no action says how to get one, whatever the reason the
        // generic list would give (first run and other shells would mislead
        // there); a populated list, a runtime that needs attention and a typed
        // query that finds nothing (not a table notice) are unchanged.
        for reason in [
            EmptyListReason::NoMatches,
            EmptyListReason::NothingSaved,
            EmptyListReason::OtherShells {
                saved: 2,
                shell: "bash",
            },
        ] {
            assert_eq!(
                action_notice(ready, Some(reason), true),
                table_rows::NO_ACTIONS_NOTICE
            );
        }
        assert_eq!(action_notice(ready, None, true), "");
        assert_eq!(
            action_notice(Some(stale), Some(EmptyListReason::NoMatches), true),
            "Using last-known-good Quick Actions (model-rejected)"
        );
        // The notice speaks in what a person sees, not in the file's field names,
        // and every line fits a palette row.
        assert!(!table_rows::NO_ACTIONS_NOTICE.contains("table_row"));
        assert!(table_rows::NO_ACTIONS_NOTICE.lines().count() >= 2);
        assert!(table_rows::NO_ACTIONS_NOTICE
            .lines()
            .all(|line| line.chars().count()
                <= automexia_ui_model::quick_actions::MAX_GUIDANCE_LINE_CHARS));
    }
}
