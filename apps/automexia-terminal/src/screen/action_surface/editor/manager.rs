//! The Quick Actions manager: where saved actions are looked after.
//!
//! The pages and the changes they make come from
//! `automexia_ui_model::quick_action_manager`, which holds no state. This
//! module owns which page is shown and sends each change to the Quick Actions
//! worker, the same one-at-a-time, revision-checked path as the editor, so a
//! change never runs on the input thread and never overwrites another window's.
use super::*;
use crate::automexia::quick_actions::{
    BulkChange, HostStanding, MutationResult, StoreErrorCode,
};
use automexia_ui_model::quick_action_manager::{
    manager_bulk, manager_bulk_confirm_delete, manager_confirm_delete, manager_detail,
    manager_list, manager_shown, plan_delete, plan_enabled, short_name, ManagerChange,
    ManagerFilter, ManagerListInput, ManagerPlan, SshHostStatus, MANAGER_BACK_CONTROL_ID,
    MANAGER_BULK_CONFIRM_DELETE_CONTROL_ID, MANAGER_BULK_CONTROL_ID,
    MANAGER_BULK_DELETE_CONTROL_ID, MANAGER_BULK_OFF_CONTROL_ID,
    MANAGER_BULK_ON_CONTROL_ID, MANAGER_CONFIRM_DELETE_CONTROL_ID,
    MANAGER_DELETE_CONTROL_ID, MANAGER_DUPLICATE_CONTROL_ID, MANAGER_EDIT_CONTROL_ID,
    MANAGER_FILTER_CONTROL_ID, MANAGER_OPEN_PREFIX, MANAGER_PAGE_TITLE,
    MANAGER_PIN_CONTROL_ID, MANAGER_TOGGLE_CONTROL_ID, MANAGER_UNDO_CONTROL_ID,
};

/// The page of the manager that is open. Only identifiers are kept; every page
/// is rebuilt from the saved actions, so it cannot show what is no longer there.
#[derive(Clone, Debug, PartialEq, Eq)]
enum View {
    List,
    Detail(String),
    ConfirmDelete(String),
    Bulk,
    BulkConfirmDelete,
}

/// The last change, ready to be taken back.
struct Undo {
    change: ManagerChange,
    /// What taking it back does, shown on the Undo row.
    label: String,
    /// What is said once it is taken back.
    done: String,
}

/// The change the worker is saving.
enum Inflight {
    Change(ManagerPlan),
    Undo(Undo),
}

/// What the manager remembers while it is open. Nothing here is saved: leaving
/// it forgets the page, the notice and Undo, and a new one starts on the list.
#[derive(Default)]
pub(in super::super) struct Manager {
    /// The page the person is on. `None` when the manager is not open.
    view: Option<View>,
    /// Whether a manager page is what the palette shows now, as opposed to a
    /// page the manager opened (the kinds of action to make).
    showing: bool,
    filter: ManagerFilter,
    /// The row to highlight on the next page, so the person keeps their place.
    focus: Option<String>,
    /// What the last change did, or why it did not happen.
    notice: String,
    undo: Option<Undo>,
    inflight: Option<Inflight>,
    /// The revision of the saved actions the page on screen was drawn from. A
    /// change is checked against it, so it only ever changes what the person
    /// was shown: if another window saved since, the change is refused.
    revision: u64,
    /// Whether the page was opened from the action list, so Back leads there
    /// and not to the manager's own list.
    from_list: bool,
}

impl Manager {
    /// Whether the manager is open, so work that was started from it returns to
    /// it instead of to the action center.
    pub(in super::super) fn is_open(&self) -> bool {
        self.view.is_some()
    }

    /// Whether a change the manager queued is still being saved.
    pub(in super::super) fn is_saving(&self) -> bool {
        self.inflight.is_some()
    }

    /// Closes the manager and forgets Undo. The filter is kept for next time.
    pub(in super::super) fn reset(&mut self) {
        *self = Self {
            filter: self.filter,
            ..Self::default()
        };
    }

    /// Goes up one page. `false` when it is already on the list, which is left
    /// for the action center.
    fn up(&mut self) -> bool {
        self.notice.clear();
        match self.view.clone() {
            Some(View::Detail(_)) if self.from_list => return false,
            Some(View::Detail(id)) => {
                self.focus = Some(format!("{MANAGER_OPEN_PREFIX}{id}"));
                self.view = Some(View::List);
            }
            Some(View::ConfirmDelete(id)) => {
                self.focus = Some(MANAGER_DELETE_CONTROL_ID.into());
                self.view = Some(View::Detail(id));
            }
            Some(View::Bulk) => {
                self.focus = Some(MANAGER_BULK_CONTROL_ID.into());
                self.view = Some(View::List);
            }
            Some(View::BulkConfirmDelete) => {
                self.focus = Some(MANAGER_BULK_DELETE_CONTROL_ID.into());
                self.view = Some(View::Bulk);
            }
            Some(View::List) | None => return false,
        }
        true
    }

    /// Takes in what the worker answered to the change that was queued.
    fn finish(&mut self, result: Result<u64, StoreErrorCode>, inflight: Inflight) {
        match (result, inflight) {
            (Ok(_), Inflight::Change(plan)) => {
                // One action turned on or off stays on its page; everything
                // else ends on the list, where the change shows.
                let stays = matches!(self.view, Some(View::Detail(_)))
                    && matches!(plan.change, ManagerChange::SetEnabled { .. });
                if !stays {
                    self.view = Some(View::List);
                }
                self.notice = plan.done;
                self.undo = Some(Undo {
                    change: plan.undo,
                    label: plan.undo_label,
                    done: plan.undone,
                });
                // The highlight goes to Undo, so the result and the way back
                // from it are both in view.
                self.focus = Some(MANAGER_UNDO_CONTROL_ID.into());
            }
            (Ok(_), Inflight::Undo(undo)) => {
                self.notice = undo.done;
                self.undo = None;
                self.focus = None;
            }
            (Err(code), inflight) => {
                self.notice = refusal(code);
                if let Inflight::Undo(undo) = inflight {
                    // Another window changed things, or the save was busy: the
                    // page is drawn again from what is saved now and Undo can
                    // be tried again. Any other refusal would refuse again.
                    if matches!(
                        code,
                        StoreErrorCode::StaleRevision | StoreErrorCode::Busy
                    ) {
                        self.undo = Some(undo);
                    }
                }
                self.view = match self.view.take() {
                    Some(View::ConfirmDelete(id)) => Some(View::Detail(id)),
                    Some(View::Bulk | View::BulkConfirmDelete) => Some(View::List),
                    other => other,
                };
            }
        }
    }

    /// Takes in a save or delete made in the editor the manager opened: the
    /// saved action's page, or the list after a delete.
    fn edited(
        &mut self,
        saved: Option<QuickAction>,
        original: Option<QuickAction>,
        deleting: bool,
    ) {
        self.undo = None;
        if deleting {
            self.view = Some(View::List);
            if let Some(original) = original {
                let ids = [original.id.clone()];
                if let Some(plan) = plan_delete(std::slice::from_ref(&original), &ids) {
                    self.notice = plan.done;
                    self.undo = Some(Undo {
                        change: plan.undo,
                        label: plan.undo_label,
                        done: plan.undone,
                    });
                    self.focus = Some(MANAGER_UNDO_CONTROL_ID.into());
                }
            }
        } else if let Some(saved) = saved {
            self.notice = format!("Saved {}.", short_name(&saved.display_name));
            self.focus = None;
            self.view = Some(View::Detail(saved.id));
        }
    }

    /// Called when the manager hands over to another page, such as the editor.
    /// What was done before is not offered again on the way back.
    fn hand_over(&mut self) {
        self.undo = None;
        self.notice.clear();
        self.showing = false;
    }
}

/// The store's form of a change.
fn bulk_change(change: ManagerChange) -> BulkChange {
    match change {
        ManagerChange::SetEnabled { ids, enabled } => {
            BulkChange::SetEnabled { ids, enabled }
        }
        ManagerChange::Delete { ids } => BulkChange::Delete { ids },
        ManagerChange::Restore { actions } => BulkChange::Restore { actions },
    }
}

/// Why a change was refused, in one or two short sentences.
fn refusal(code: StoreErrorCode) -> String {
    let retry = match code {
        StoreErrorCode::StaleRevision | StoreErrorCode::Busy => " Try again.",
        _ => "",
    };
    format!("Not changed. {}{retry}", code.advice())
}

impl Screen<'_> {
    /// Handles the manager's own controls. Returns `false` for any other
    /// control, which the editor handles.
    pub(super) fn manager_control(&mut self, control: &str) -> bool {
        if control == "manage" {
            self.open_manager();
            return true;
        }
        if !control.starts_with("manager-") && !control.starts_with(MANAGER_OPEN_PREFIX) {
            return false;
        }
        if !self.action_surface.manager.is_open() {
            // A press that arrives after the manager was left does nothing.
            return true;
        }
        if let Some(id) = control.strip_prefix(MANAGER_OPEN_PREFIX) {
            let manager = &mut self.action_surface.manager;
            manager.notice.clear();
            manager.view = Some(View::Detail(id.to_owned()));
            self.show_manager();
            return true;
        }
        match control {
            MANAGER_FILTER_CONTROL_ID => self.cycle_manager_filter(),
            MANAGER_BACK_CONTROL_ID => self.manager_up(),
            MANAGER_UNDO_CONTROL_ID => self.manager_undo(),
            MANAGER_EDIT_CONTROL_ID => self.manager_edit(false),
            MANAGER_DUPLICATE_CONTROL_ID => self.manager_edit(true),
            MANAGER_PIN_CONTROL_ID => self.manager_pin(),
            MANAGER_TOGGLE_CONTROL_ID => self.manager_toggle(),
            MANAGER_DELETE_CONTROL_ID => {
                if let Some(View::Detail(id)) = self.action_surface.manager.view.clone() {
                    self.action_surface.manager.view = Some(View::ConfirmDelete(id));
                    self.show_manager();
                }
            }
            MANAGER_CONFIRM_DELETE_CONTROL_ID => self.manager_delete_one(),
            MANAGER_BULK_CONTROL_ID => self.manager_go(View::Bulk),
            MANAGER_BULK_OFF_CONTROL_ID => self.manager_toggle_shown(false),
            MANAGER_BULK_ON_CONTROL_ID => self.manager_toggle_shown(true),
            MANAGER_BULK_DELETE_CONTROL_ID => self.manager_go(View::BulkConfirmDelete),
            MANAGER_BULK_CONFIRM_DELETE_CONTROL_ID => self.manager_delete_shown(),
            _ => {}
        }
        true
    }

    /// Opens an action's page from the action list. Back from it returns there.
    pub(in crate::screen::action_surface) fn manage_listed_action(&mut self, id: &str) {
        let manager = &mut self.action_surface.manager;
        manager.reset();
        manager.view = Some(View::Detail(id.to_owned()));
        manager.focus = Some(USE_CONTROL_ID.into());
        manager.from_list = true;
        self.show_manager();
    }

    /// Uses the action whose page is open.
    pub(super) fn use_managed_action(&mut self, wanted: ActionUse) {
        if let Some(View::Detail(id)) = self.action_surface.manager.view.clone() {
            self.action_surface.manager.reset();
            self.action_surface.place = None;
            self.use_action(&id, wanted);
        }
    }

    /// Opens the page of the action under review, to change or delete it.
    pub(in crate::screen) fn manage_reviewed_action(&mut self, id: &str) {
        self.leave_action_detail();
        let manager = &mut self.action_surface.manager;
        manager.reset();
        manager.view = Some(View::Detail(id.to_owned()));
        self.show_manager();
    }

    /// Opens the manager on its list, as it is opened from the action center.
    pub(super) fn open_manager(&mut self) {
        let manager = &mut self.action_surface.manager;
        manager.reset();
        manager.view = Some(View::List);
        self.show_manager();
    }

    /// Where finished or abandoned work ends: the manager if it was started
    /// from there, the action center otherwise.
    pub(super) fn finish_flow(&mut self) {
        if self.action_surface.manager.is_open() {
            self.show_manager();
        } else {
            self.return_to_action_center();
        }
    }

    /// Escape on a page the editor does not own. Inside the manager it goes up
    /// one page, and from a page the manager opened it comes back. `false` when
    /// the manager is not open.
    pub(super) fn manager_escape(&mut self) -> bool {
        if !self.action_surface.manager.is_open() {
            return false;
        }
        if self.action_surface.manager.showing {
            self.manager_up();
        } else {
            self.show_manager();
        }
        true
    }

    fn manager_go(&mut self, view: View) {
        self.action_surface.manager.notice.clear();
        self.action_surface.manager.view = Some(view);
        self.show_manager();
    }

    fn manager_up(&mut self) {
        if self.action_surface.manager.up() {
            self.show_manager();
        } else {
            self.return_to_action_center();
        }
    }

    fn cycle_manager_filter(&mut self) {
        let current = self.current_action_context().shell;
        let Some(service) = self.action_surface.runtime.service() else {
            return;
        };
        let snapshot = service.snapshot();
        let manager = &mut self.action_surface.manager;
        manager.filter = manager
            .filter
            .next(&snapshot.actions().document().actions, current);
        manager.notice.clear();
        manager.focus = Some(MANAGER_FILTER_CONTROL_ID.into());
        self.show_manager();
    }

    /// Draws the page the manager is on.
    pub(super) fn show_manager(&mut self) {
        // A manager page means no starter or import page is open any more, so
        // Escape on it must not be taken by one that was.
        self.action_surface.editor.clear_guides();
        let current = self.current_action_context().shell;
        let Some(service) = self.action_surface.runtime.service() else {
            self.renderer.command_palette.enter_action_page(
                MANAGER_PAGE_TITLE.into(),
                vec![
                    Control::new("", "Quick Actions is unavailable.", ""),
                    Control::new(BACK_TO_LIST_CONTROL_ID, "Back to Quick Actions", "Esc"),
                ],
            );
            self.renderer.command_palette.focus_action_control(None);
            return;
        };
        let snapshot = service.snapshot();
        let actions = snapshot.actions().document().actions.as_slice();
        let hosts = self.ssh_hosts();
        let manager = &mut self.action_surface.manager;
        manager.revision = snapshot.revision();
        let find = |id: &str| actions.iter().find(|action| action.id == id);
        // A page about an action that is gone, or about a filter that holds
        // nothing any more, becomes the list.
        let undo = manager.undo.as_ref().map(|undo| undo.label.clone());
        let notice = manager.notice.clone();
        let nothing_shown = !actions
            .iter()
            .any(|action| manager.filter.matches(action, current));
        let (view, page, default_focus) = match manager.view.take().unwrap_or(View::List)
        {
            View::Detail(id) if find(&id).is_some() => {
                let page = find(&id).map(|action| {
                    let standing = match &action.template {
                        ActionTemplate::SshHost { host: Some(id), .. } => {
                            Some(hosts.standing(id))
                        }
                        _ => None,
                    };
                    manager_detail(
                        action,
                        actions,
                        current,
                        &notice,
                        undo.as_deref(),
                        ssh_host_status(action, standing.as_ref()),
                        self.action_surface.runtime.is_pinned(&id),
                    )
                });
                (View::Detail(id), page, None)
            }
            View::ConfirmDelete(id) if find(&id).is_some() => {
                let page = find(&id).map(manager_confirm_delete);
                (View::ConfirmDelete(id), page, Some(MANAGER_BACK_CONTROL_ID))
            }
            View::Bulk if !nothing_shown => (
                View::Bulk,
                Some(manager_bulk(actions, manager.filter, current)),
                None,
            ),
            View::BulkConfirmDelete if !nothing_shown => (
                View::BulkConfirmDelete,
                Some(manager_bulk_confirm_delete(
                    actions,
                    manager.filter,
                    current,
                )),
                Some(MANAGER_BACK_CONTROL_ID),
            ),
            _ => (View::List, None, None),
        };
        let page = page.unwrap_or_else(|| {
            let list = manager_list(&ManagerListInput {
                actions,
                filter: manager.filter,
                current_shell: current,
                notice: &notice,
                undo: undo.as_deref(),
            });
            manager.filter = list.filter;
            list.page
        });
        // The highlight goes to the row just used, else to what a person came
        // for: the first action on the list, Edit or Duplicate on an action.
        let first_open = || {
            page.controls
                .iter()
                .find(|row| row.id.starts_with(MANAGER_OPEN_PREFIX))
                .map(|row| row.id.clone())
        };
        let first_use = || {
            [MANAGER_EDIT_CONTROL_ID, MANAGER_DUPLICATE_CONTROL_ID]
                .into_iter()
                .find(|wanted| page.controls.iter().any(|row| row.id == *wanted))
                .map(str::to_owned)
        };
        let focus = manager
            .focus
            .take()
            .or_else(|| default_focus.map(str::to_owned))
            .or_else(|| match &view {
                View::List => first_open(),
                View::Detail(_) => first_use(),
                _ => None,
            });
        // Once the manager's own list was shown, its pages lead back to it.
        manager.from_list &= view != View::List;
        manager.view = Some(view);
        manager.showing = true;
        self.renderer
            .command_palette
            .enter_action_page(page.title, page.controls);
        self.renderer
            .command_palette
            .focus_action_control(focus.as_deref());
    }

    /// The saved actions and their revision, now. A change is checked against
    /// the revision it was made from, so another window's save is never lost.
    fn manager_snapshot(
        &self,
    ) -> Option<std::sync::Arc<crate::automexia::quick_actions::QuickActionSnapshot>>
    {
        self.action_surface
            .runtime
            .service()
            .map(|service| service.snapshot())
    }

    /// Keeps the action being looked at at the top of the list, or lets it go.
    fn manager_pin(&mut self) {
        let Some(View::Detail(id)) = self.action_surface.manager.view.clone() else {
            return;
        };
        let runtime = &self.action_surface.runtime;
        runtime.set_pinned(&id, !runtime.is_pinned(&id));
        let manager = &mut self.action_surface.manager;
        manager.notice.clear();
        manager.focus = Some(MANAGER_PIN_CONTROL_ID.into());
        self.show_manager();
    }

    fn manager_toggle(&mut self) {
        let Some(View::Detail(id)) = self.action_surface.manager.view.clone() else {
            return;
        };
        let Some(snapshot) = self.manager_snapshot() else {
            return;
        };
        let actions = &snapshot.actions().document().actions;
        let Some(action) = actions.iter().find(|action| action.id == id) else {
            self.show_manager();
            return;
        };
        match plan_enabled(actions, &[id], !action.enabled) {
            Some(plan) => self.submit_manager(Inflight::Change(plan)),
            None => self.show_manager(),
        }
    }

    fn manager_delete_one(&mut self) {
        let Some(View::ConfirmDelete(id)) = self.action_surface.manager.view.clone()
        else {
            return;
        };
        let Some(snapshot) = self.manager_snapshot() else {
            return;
        };
        match plan_delete(&snapshot.actions().document().actions, &[id]) {
            Some(plan) => self.submit_manager(Inflight::Change(plan)),
            None => self.show_manager(),
        }
    }

    fn shown_ids(&self, actions: &[QuickAction]) -> Vec<String> {
        let current = self.current_action_context().shell;
        manager_shown(actions, self.action_surface.manager.filter, current)
            .into_iter()
            .map(|action| action.id.clone())
            .collect()
    }

    fn manager_toggle_shown(&mut self, enabled: bool) {
        if self.action_surface.manager.view != Some(View::Bulk) {
            return;
        }
        let Some(snapshot) = self.manager_snapshot() else {
            return;
        };
        let actions = &snapshot.actions().document().actions;
        let ids = self.shown_ids(actions);
        match plan_enabled(actions, &ids, enabled) {
            Some(plan) => self.submit_manager(Inflight::Change(plan)),
            None => self.show_manager(),
        }
    }

    fn manager_delete_shown(&mut self) {
        if self.action_surface.manager.view != Some(View::BulkConfirmDelete) {
            return;
        }
        let Some(snapshot) = self.manager_snapshot() else {
            return;
        };
        let actions = &snapshot.actions().document().actions;
        let ids = self.shown_ids(actions);
        match plan_delete(actions, &ids) {
            Some(plan) => self.submit_manager(Inflight::Change(plan)),
            None => self.show_manager(),
        }
    }

    fn manager_undo(&mut self) {
        let Some(undo) = self.action_surface.manager.undo.take() else {
            self.show_manager();
            return;
        };
        self.submit_manager(Inflight::Undo(undo));
    }

    /// Queues one change on the worker and waits for it on the "Saving" page.
    /// The editor's pending marker is shared, so no other control works until
    /// the worker has answered.
    fn submit_manager(&mut self, inflight: Inflight) {
        let revision = self.action_surface.manager.revision;
        let change = match &inflight {
            Inflight::Change(plan) => plan.change.clone(),
            Inflight::Undo(undo) => undo.change.clone(),
        };
        let route = self.context_manager.current().route_id;
        let wake = self.context_manager.devops_refresh_completion(route);
        match self.action_surface.runtime.submit_mutation(
            route,
            revision,
            ActionMutation::Bulk(bulk_change(change)),
            wake,
        ) {
            Ok(id) => {
                self.action_surface.editor.pending = Some((route, id));
                self.action_surface.manager.inflight = Some(inflight);
                self.renderer.command_palette.enter_action_page(
                    "Saving Quick Actions…".into(),
                    vec![Control::new("", "Saving…", "Please wait")],
                );
            }
            Err(error) => {
                let manager = &mut self.action_surface.manager;
                if let Inflight::Undo(undo) = inflight {
                    manager.undo = Some(undo);
                }
                manager.notice = format!("Not changed. {error}");
                self.show_manager();
            }
        }
    }

    /// Takes the worker's answer to a change the manager queued.
    pub(super) fn finish_manager_change(&mut self, result: MutationResult) {
        let Some(inflight) = self.action_surface.manager.inflight.take() else {
            return;
        };
        if !self.renderer.command_palette.is_action_page() {
            // The palette was closed while the change was saved.
            self.action_surface.manager.reset();
            return;
        }
        self.action_surface.manager.finish(result.result, inflight);
        self.show_manager();
    }

    /// Opens the editor for the action on the page, or an editable copy of it.
    fn manager_edit(&mut self, copy: bool) {
        let Some(View::Detail(id)) = self.action_surface.manager.view.clone() else {
            return;
        };
        self.action_surface.manager.hand_over();
        self.load_action_editor(&id, copy);
    }

    /// What follows a save or delete made in the editor when the manager opened
    /// it: the page of the action that was saved, or the list after a delete.
    pub(super) fn manager_after_edit(
        &mut self,
        saved: Option<QuickAction>,
        original: Option<QuickAction>,
        deleting: bool,
    ) {
        self.action_surface
            .manager
            .edited(saved, original, deleting);
        self.show_manager();
    }

    /// Called by the editor's own "new action" page so the manager forgets what
    /// it did before and remembers that it is not the page shown.
    pub(super) fn manager_hands_over(&mut self) {
        if self.action_surface.manager.is_open() {
            self.action_surface.manager.hand_over();
        }
    }
}

/// Where an SSH shortcut's host stands, for its page. `None` for any other action.
fn ssh_host_status<'a>(
    action: &QuickAction,
    standing: Option<&'a HostStanding>,
) -> Option<SshHostStatus<'a>> {
    match (&action.template, standing) {
        (ActionTemplate::SshHost { host: None, .. }, _) => {
            Some(SshHostStatus::AskEachTime)
        }
        (ActionTemplate::SshHost { .. }, Some(HostStanding::Saved(name))) => {
            Some(SshHostStatus::Saved(name))
        }
        (ActionTemplate::SshHost { .. }, Some(HostStanding::NotSaved)) => {
            Some(SshHostStatus::NotSaved)
        }
        (ActionTemplate::SshHost { .. }, _) => Some(SshHostStatus::Unknown),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use automexia_command_productivity::actions::{
        ActionProvenance, ActionTemplate, ExecutionMode, ShellKind,
    };

    #[test]
    fn a_manager_change_becomes_the_matching_bulk_change() {
        let ids = vec!["act-a".to_owned(), "act-b".to_owned()];
        assert_eq!(
            bulk_change(ManagerChange::SetEnabled {
                ids: ids.clone(),
                enabled: false
            }),
            BulkChange::SetEnabled {
                ids: ids.clone(),
                enabled: false
            }
        );
        assert_eq!(
            bulk_change(ManagerChange::Delete { ids: ids.clone() }),
            BulkChange::Delete { ids }
        );
        assert_eq!(
            bulk_change(ManagerChange::Restore { actions: vec![] }),
            BulkChange::Restore { actions: vec![] }
        );
    }

    #[test]
    fn a_refusal_says_nothing_changed_and_when_trying_again_helps() {
        let stale = refusal(StoreErrorCode::StaleRevision);
        assert!(stale.starts_with("Not changed. "));
        assert!(stale.ends_with("Try again."));
        let missing = refusal(StoreErrorCode::ActionNotFound);
        assert!(missing.starts_with("Not changed. "));
        assert!(!missing.contains("Try again"));
        // Each refusal is read as rows, so none may be longer than a few.
        for code in [
            StoreErrorCode::StaleRevision,
            StoreErrorCode::ActionAlreadyExists,
            StoreErrorCode::ActionNotFound,
            StoreErrorCode::Busy,
            StoreErrorCode::ModelRejected,
            StoreErrorCode::SourceTooLarge,
            StoreErrorCode::RecoveryRequired,
            StoreErrorCode::Io,
        ] {
            assert!(notice_rows(&refusal(code)).len() <= 3, "{code:?}");
        }
    }

    #[test]
    fn leaving_the_manager_forgets_everything_but_the_filter() {
        let mut manager = Manager {
            view: Some(View::Bulk),
            showing: true,
            filter: ManagerFilter::Off,
            focus: Some("x".into()),
            notice: "Deleted one.".into(),
            undo: Some(Undo {
                change: ManagerChange::Delete { ids: vec![] },
                label: "Bring back one".into(),
                done: "Brought back one.".into(),
            }),
            inflight: None,
            revision: 4,
            from_list: true,
        };
        assert!(manager.is_open());
        manager.reset();
        assert!(!manager.is_open() && !manager.from_list);
        assert!(manager.undo.is_none() && manager.notice.is_empty());
        assert_eq!(manager.filter, ManagerFilter::Off);
    }

    fn user_action(id: &str, name: &str) -> QuickAction {
        use automexia_command_productivity::actions::{
            ActionScope, RiskClass, WorkingDirectoryPolicy,
        };
        QuickAction {
            id: id.into(),
            display_name: name.into(),
            description: String::new(),
            tags: vec![],
            scope: ActionScope::GlobalUser,
            shells: vec![ShellKind::Bash],
            template: ActionTemplate::RawInsertOnly {
                shell: ShellKind::Bash,
                text: "echo hi".into(),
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

    fn open_at(view: View) -> Manager {
        Manager {
            view: Some(view),
            showing: true,
            ..Manager::default()
        }
    }

    #[test]
    fn escape_goes_up_one_page_and_remembers_where_the_person_was() {
        let mut manager = open_at(View::BulkConfirmDelete);
        assert!(manager.up());
        assert_eq!(manager.view, Some(View::Bulk));
        assert_eq!(
            manager.focus.as_deref(),
            Some(MANAGER_BULK_DELETE_CONTROL_ID)
        );
        assert!(manager.up());
        assert_eq!(manager.view, Some(View::List));
        assert_eq!(manager.focus.as_deref(), Some(MANAGER_BULK_CONTROL_ID));
        // The list is the top: leaving it is the caller's business.
        assert!(!manager.up());
        assert_eq!(manager.view, Some(View::List));

        let mut manager = open_at(View::ConfirmDelete("act-a".into()));
        assert!(manager.up());
        assert_eq!(manager.view, Some(View::Detail("act-a".into())));
        assert_eq!(manager.focus.as_deref(), Some(MANAGER_DELETE_CONTROL_ID));
        assert!(manager.up());
        assert_eq!(manager.view, Some(View::List));
        assert_eq!(manager.focus.as_deref(), Some("manage-open:act-a"));
    }

    fn plan_off(name: &str) -> ManagerPlan {
        let action = user_action("act-a", name);
        plan_enabled(&[action], &["act-a".into()], false).unwrap()
    }

    #[test]
    fn turning_one_action_off_stays_on_its_page_and_offers_undo() {
        let mut manager = open_at(View::Detail("act-a".into()));
        manager.finish(Ok(7), Inflight::Change(plan_off("Show logs")));
        assert_eq!(manager.view, Some(View::Detail("act-a".into())));
        assert_eq!(manager.focus.as_deref(), Some(MANAGER_UNDO_CONTROL_ID));
        assert_eq!(manager.notice, "Turned off Show logs.");
        let undo = manager.undo.as_ref().expect("a change can be taken back");
        assert_eq!(undo.label, "Turn Show logs back on");
        assert_eq!(
            undo.change,
            ManagerChange::SetEnabled {
                ids: vec!["act-a".into()],
                enabled: true
            }
        );
    }

    #[test]
    fn a_change_to_many_or_a_delete_ends_on_the_list() {
        let mut manager = open_at(View::Bulk);
        manager.finish(Ok(7), Inflight::Change(plan_off("Show logs")));
        assert_eq!(manager.view, Some(View::List));

        let action = user_action("act-a", "Show logs");
        let delete = plan_delete(&[action], &["act-a".into()]).unwrap();
        let mut manager = open_at(View::ConfirmDelete("act-a".into()));
        manager.finish(Ok(8), Inflight::Change(delete));
        assert_eq!(manager.view, Some(View::List));
        assert_eq!(manager.notice, "Deleted Show logs.");
        assert!(matches!(
            manager.undo.as_ref().map(|undo| &undo.change),
            Some(ManagerChange::Restore { .. })
        ));
    }

    #[test]
    fn taking_a_change_back_says_so_and_leaves_nothing_to_undo_again() {
        let mut manager = open_at(View::List);
        let plan = plan_off("Show logs");
        manager.undo = Some(Undo {
            change: plan.undo,
            label: plan.undo_label,
            done: plan.undone,
        });
        let undo = manager.undo.take().unwrap();
        manager.finish(Ok(9), Inflight::Undo(undo));
        assert_eq!(manager.notice, "Turned Show logs back on.");
        assert!(manager.undo.is_none());
        assert_eq!(manager.focus, None, "the page picks its own first row");
    }

    #[test]
    fn a_refused_change_keeps_the_page_and_says_why() {
        // A refused delete returns to the action, where the reason is shown.
        let action = user_action("act-a", "Show logs");
        let delete = plan_delete(&[action], &["act-a".into()]).unwrap();
        let mut manager = open_at(View::ConfirmDelete("act-a".into()));
        manager.finish(
            Err(StoreErrorCode::StaleRevision),
            Inflight::Change(delete.clone()),
        );
        assert_eq!(manager.view, Some(View::Detail("act-a".into())));
        assert!(manager.notice.starts_with("Not changed. "));
        assert!(manager.undo.is_none());

        // A refused change to many returns to the list.
        let mut manager = open_at(View::BulkConfirmDelete);
        manager.finish(Err(StoreErrorCode::Io), Inflight::Change(delete.clone()));
        assert_eq!(manager.view, Some(View::List));

        // A refused undo cannot be retried, so it is dropped.
        let mut manager = open_at(View::List);
        manager.finish(
            Err(StoreErrorCode::ActionAlreadyExists),
            Inflight::Undo(Undo {
                change: delete.undo,
                label: delete.undo_label,
                done: delete.undone,
            }),
        );
        assert!(manager.undo.is_none());
        assert!(manager.notice.starts_with("Not changed. "));

        // An undo that another window's save got in the way of can be tried
        // again from the page that is drawn next.
        let mut manager = open_at(View::List);
        let retry =
            plan_delete(&[user_action("act-a", "Show logs")], &["act-a".into()]).unwrap();
        manager.finish(
            Err(StoreErrorCode::StaleRevision),
            Inflight::Undo(Undo {
                change: retry.undo,
                label: retry.undo_label,
                done: retry.undone,
            }),
        );
        assert!(manager.undo.is_some());
        assert!(manager.notice.ends_with("Try again."));
    }

    #[test]
    fn an_edit_from_the_manager_lands_on_the_action_or_on_the_list_after_a_delete() {
        let mut manager = open_at(View::Detail("act-a".into()));
        manager.undo = Some(Undo {
            change: ManagerChange::Delete { ids: vec![] },
            label: "old".into(),
            done: "old".into(),
        });
        let saved = user_action("act-b", "Saved copy");
        manager.edited(Some(saved), None, false);
        assert_eq!(manager.view, Some(View::Detail("act-b".into())));
        assert_eq!(manager.notice, "Saved Saved copy.");
        assert!(
            manager.undo.is_none(),
            "an older undo is not offered after an edit"
        );

        let original = user_action("act-b", "Saved copy");
        manager.edited(Some(original.clone()), Some(original), true);
        assert_eq!(manager.view, Some(View::List));
        assert_eq!(manager.notice, "Deleted Saved copy.");
        assert!(
            manager.undo.is_some(),
            "a delete in the editor can be undone"
        );
    }

    #[test]
    fn handing_over_to_another_page_forgets_the_last_change() {
        let mut manager = Manager {
            view: Some(View::List),
            showing: true,
            notice: "Turned off one.".into(),
            undo: Some(Undo {
                change: ManagerChange::Delete { ids: vec![] },
                label: "Turn one back on".into(),
                done: "Done.".into(),
            }),
            ..Manager::default()
        };
        manager.hand_over();
        assert!(manager.is_open(), "the manager is still where to return");
        assert!(!manager.showing);
        assert!(manager.undo.is_none() && manager.notice.is_empty());
    }
}
