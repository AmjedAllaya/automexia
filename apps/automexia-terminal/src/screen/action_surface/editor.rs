//! Visual editing composes the existing validated model and asynchronous store.
use super::*;
use crate::automexia::quick_actions::{
    resolve_transfer_path, ActionMutation, HostStanding, ImportPreview, SshHosts,
    TransferError, TransferReport, TransferRequest, DEFAULT_EXPORT_FILE_NAME,
};
use automexia_command_productivity::actions::{
    materialize_pack_action, validate_quick_actions, ActionProvenance, ActionScope,
    ActionTemplate, QuickActionDocument, QuickActionError, ValidationCode,
    WorkflowCompletion, WorkflowStep, WorkingDirectoryPolicy, MAX_STRING_BYTES,
    MAX_WORKFLOW_STEPS, QUICK_ACTION_SCHEMA_VERSION, WORKFLOW_VERSION,
};
use automexia_ui_model::action_values::ValueStep;
use automexia_ui_model::quick_action_manager::is_editable;
use automexia_ui_model::quick_actions::{
    blank_question_label, blanks_summary, column_for, column_name_problem,
    command_display_rows, command_with_blanks_line, export_done_controls, find_starter,
    help_controls, hidden_after_save, import_done_controls, import_listing_controls,
    import_review_controls, is_starter_copy, new_draft_hint, parse_command_with_blanks,
    parse_required_columns, preview_body, preview_controls, prune_table_row, risk_hint,
    risk_label, sample_value, save_problem_message, saved_controls, share_menu_controls,
    shell_hint, shell_name, ssh_host_editor_controls, starter_action_controls,
    starter_added_line, starter_pack_controls, starter_review_controls,
    table_row_controls, table_row_summary, template_command_preview, with_column,
    wrap_guidance, ExportSummary, ImportItem, ImportSummary, NewActionKind, PreviewInput,
    QuickActionControl as Control, BACK_TO_LIST_CONTROL_ID, BLANK_QUESTION_PREFIX,
    CREATE_SSH_CONTROL_ID, CREATE_STEPS_CONTROL_ID, HELP_CONTROL_ID, HELP_PAGE_TITLE,
    PREVIEW_CONTROL_ID, PREVIEW_PAGE_TITLE, SAMPLE_VALUE_PREFIX, SAVED_PAGE_TITLE,
    SHARE_APPLY_CONTROL_ID, SHARE_CONTROL_ID, SHARE_EXPORT_CONTROL_ID,
    SHARE_IMPORT_CONTROL_ID, SHARE_MENU_CONTROL_ID, SHARE_PAGE_TITLE,
    SHARE_REPLACE_CONTROL_ID, SSH_HOST_ASK_CONTROL_ID, SSH_HOST_CONTROL_ID,
    SSH_HOST_PAGE_TITLE, SSH_HOST_PICK_PREFIX, SSH_HOST_USE_PREFIX, STARTERS_CONTROL_ID,
    STARTERS_PAGE_TITLE, STARTER_ACTION_PREFIX, STARTER_ADD_PREFIX, STARTER_COPY_HINT,
    STARTER_PACK_PREFIX, STARTER_UP_CONTROL_ID, TABLE_COLUMN_PREFIX,
    TABLE_OFF_CONTROL_ID, TABLE_REQUIRES_CONTROL_ID, TABLE_ROW_CONTROL_ID,
    TABLE_ROW_PAGE_TITLE,
};
use automexia_ui_model::quick_actions::{SshHostChoice, SshHostSelection};
use automexia_ui_model::quick_save::ACCEPT_TEXT_CONTROL_ID;
use automexia_ui_model::quick_use::{
    COPY_CONTROL_ID, NOT_PINNABLE_NOTICE, USE_CONTROL_ID,
};

pub(super) mod manager;
mod quick_save;

#[derive(Default)]
pub(super) struct Editor {
    draft: Option<QuickAction>,
    revision: u64,
    existing: bool,
    field: Option<Field>,
    step: Option<usize>,
    pending: Option<(usize, u64)>,
    notice: String,
    confirming: bool,
    /// Control to highlight after the next redraw, so toggles keep the user's place.
    focus: Option<String>,
    /// Where the person is inside the starter library, if they are browsing it.
    starter: Option<StarterView>,
    /// A typed command the last edit refused, offered again so it can be fixed
    /// instead of retyped.
    retry_line: Option<String>,
    /// Whether the preview page is the one being shown for this draft.
    preview: bool,
    /// Example values the person typed in the preview, by blank name.
    samples: Vec<(String, String)>,
    /// Where the person is in import and export, if they are using it.
    share: Option<Share>,
    /// The action as it was saved or first drafted, so leaving can tell whether
    /// anything changed and only ask about a draft that did.
    original: Option<QuickAction>,
    /// Whether the page that connects blanks to table columns is being shown.
    table: bool,
    /// Whether the page that picks a saved SSH host is being shown.
    hosts: bool,
    /// The pack and action of a starter being added, so the pack's page is
    /// shown again once it is saved, or when saving it failed.
    starter_return: Option<(String, String)>,
    /// Whether the pending change removes the action instead of saving it.
    deleting: bool,
    /// The command being saved in two steps, if this is that and not the editor.
    quick: Option<quick_save::QuickSave>,
}

/// Import and export state. Only the view and the file the person chose are
/// kept; every page is rebuilt from them.
struct Share {
    view: ShareView,
    /// The file being exported to or imported from.
    file: Option<std::path::PathBuf>,
    /// The saved-actions revision a previewed import was checked against.
    revision: u64,
}

enum ShareView {
    /// The first page, with why the last try failed, if it did.
    Menu(Option<String>),
    /// A previewed import file.
    Import(ImportPreview),
    ImportDone(ImportPreview),
    ExportDone(crate::automexia::quick_actions::ExportPreview),
}

/// A page of the starter library. Only identifiers are kept; every page is
/// rebuilt from the static registry and the current saved actions.
#[derive(Clone, Debug, PartialEq, Eq)]
enum StarterView {
    Packs,
    Pack(String),
    Action(String),
}

impl Editor {
    /// Leaves the starter library and import/export, used whenever the action
    /// list is shown again.
    pub(super) fn clear_guides(&mut self) {
        self.starter = None;
        self.share = None;
    }
}

#[derive(Clone, Copy)]
enum Field {
    Name,
    Description,
    Command,
    Timeout,
    Executable,
    Argument(usize),
    AddArgument,
    /// The question asked for the blank at this position.
    BlankQuestion(usize),
    /// The example value tried for the blank at this position in the preview.
    SampleValue(usize),
    /// Where to save an export.
    ExportPath,
    /// Which file to import.
    ImportPath,
    /// The table column that fills the blank at this position.
    TableColumn(usize),
    /// Further columns a table must have before the action is offered on it.
    TableRequires,
    /// The command, then the name, of a command saved in two steps.
    QuickCommand,
    QuickName,
}

impl Field {
    /// Identifier of the editor control that opens this field.
    fn control_id(self) -> String {
        match self {
            Self::Name => "name".into(),
            Self::Description => "description".into(),
            Self::Command => "command".into(),
            Self::Timeout => "timeout".into(),
            Self::Executable => "executable".into(),
            Self::Argument(index) => format!("argument:{index}"),
            Self::AddArgument => "add-argument".into(),
            Self::BlankQuestion(index) => format!("{BLANK_QUESTION_PREFIX}{index}"),
            Self::SampleValue(index) => format!("{SAMPLE_VALUE_PREFIX}{index}"),
            Self::ExportPath => SHARE_EXPORT_CONTROL_ID.into(),
            Self::ImportPath => SHARE_IMPORT_CONTROL_ID.into(),
            Self::TableColumn(index) => format!("{TABLE_COLUMN_PREFIX}{index}"),
            Self::TableRequires => TABLE_REQUIRES_CONTROL_ID.into(),
            Self::QuickCommand | Self::QuickName => ACCEPT_TEXT_CONTROL_ID.into(),
        }
    }
}

fn fresh_id() -> String {
    static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    format!(
        "action-{:x}-{:x}",
        current_time_ms(),
        SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    )
}

/// A new action of the person's own, with the settings every new one starts with.
fn fresh_action(
    template: ActionTemplate,
    shells: Vec<ShellKind>,
    execution: ExecutionMode,
) -> QuickAction {
    QuickAction {
        id: fresh_id(),
        display_name: String::new(),
        description: String::new(),
        tags: vec![],
        scope: ActionScope::GlobalUser,
        shells,
        template,
        placeholders: vec![],
        working_directory_policy: WorkingDirectoryPolicy::Inherit,
        risk: RiskClass::Mutating,
        execution,
        provenance: ActionProvenance::User,
        enabled: true,
        alias_projection: None,
        table_row: None,
    }
}

pub(super) fn shell_label(shell: ShellKind) -> &'static str {
    shell_name(shell)
}
/// A command with blanks is quoted per shell when it is used, so it can be
/// offered in every shell. A new one starts that way.
const EVERY_SHELL: [ShellKind; 5] = [
    ShellKind::Powershell,
    ShellKind::Bash,
    ShellKind::Zsh,
    ShellKind::Fish,
    ShellKind::Cmd,
];

fn next_shell(shell: ShellKind) -> ShellKind {
    match shell {
        ShellKind::Powershell => ShellKind::Cmd,
        ShellKind::Cmd => ShellKind::Bash,
        ShellKind::Bash => ShellKind::Zsh,
        ShellKind::Zsh => ShellKind::Fish,
        ShellKind::Fish => ShellKind::Powershell,
    }
}
fn completion_label(value: WorkflowCompletion) -> &'static str {
    match value {
        WorkflowCompletion::Success => "Wait for successful completion",
        WorkflowCompletion::NewShell => "Wait for a new integrated shell (SSH)",
        WorkflowCompletion::Pause => "Pause after successful completion",
    }
}

/// What would stop this draft from saving, worded for people, and the control
/// to look at. The preview shows the same sentence the save would.
fn draft_problem(
    action: &QuickAction,
    revision: u64,
) -> Option<(String, Option<&'static str>)> {
    let error = validate_quick_actions(QuickActionDocument {
        schema_version: QUICK_ACTION_SCHEMA_VERSION,
        revision,
        actions: vec![action.clone()],
    })
    .err()?;
    let missing_command = matches!(
        (&action.template, &error),
        (
            ActionTemplate::TypedArgv { executable_id, .. },
            QuickActionError::Validation(problem),
        ) if executable_id.is_empty()
            && problem.code == ValidationCode::InvalidExecutableId
    );
    Some(if missing_command {
        (
            "Command is empty. Fill it in, then Save.".into(),
            Some("command"),
        )
    } else {
        let focus = match &error {
            QuickActionError::Validation(problem) => {
                problem_control(action, problem.field)
            }
            _ => None,
        };
        (save_problem_message(&error), focus)
    })
}

/// The editor control that fixes a problem in `field`, so a refused save leaves
/// the highlight on the row to change instead of somewhere above it. Rows that
/// the editor does not show for this kind of action are never named.
fn problem_control(action: &QuickAction, field: &str) -> Option<&'static str> {
    let line_form = command_with_blanks_line(&action.template).is_some();
    let typed = matches!(action.template, ActionTemplate::TypedArgv { .. });
    let workflow = matches!(action.template, ActionTemplate::Workflow { .. });
    let ssh = matches!(action.template, ActionTemplate::SshHost { .. });
    match field {
        "template.host" if ssh => Some(SSH_HOST_CONTROL_ID),
        "template.remote_command" if ssh => Some("command"),
        "shells" if ssh => Some("works-in"),
        "display_name" => Some("name"),
        "description" => Some("description"),
        "template.text" if !workflow => Some("command"),
        "template.executable_id" if typed => {
            Some(if line_form { "command" } else { "executable" })
        }
        "template.arguments" | "template.arguments.value" | "template.arguments.name"
            if typed && line_form =>
        {
            Some("command")
        }
        "shells" | "template.shell" if typed => Some("works-in"),
        "shells" | "template.shell" if !workflow => Some("shell"),
        field if field.starts_with("table_row") && typed => Some(TABLE_ROW_CONTROL_ID),
        _ => None,
    }
}

/// A setting that each choice moves to its next value, saying so.
fn toggle_row(id: &str, label: &str, value: &str) -> Control {
    Control::new(id, format!("{label}: {value}"), "click to change")
}

/// The word for how many shells an action is offered in.
fn works_in_label(shells: &[ShellKind]) -> &'static str {
    match shells {
        [shell] => shell_label(*shell),
        _ => "Every shell",
    }
}

/// A notice as rows of readable length, because the palette shows one line per
/// row and cuts what does not fit.
fn notice_rows(notice: &str) -> Vec<Control> {
    wrap_guidance(notice)
        .into_iter()
        .map(|line| Control::new("", line, ""))
        .collect()
}

/// Whether the editor offers to fill this command from a table row: it has
/// blanks, and is the person's own command that only inserts or copies. A
/// command that already has columns always shows the row, so they can be cleared.
fn offers_table_row(action: &QuickAction) -> bool {
    action.table_row.is_some()
        || (!action.placeholders.is_empty()
            && matches!(action.template, ActionTemplate::TypedArgv { .. })
            && matches!(
                action.provenance,
                ActionProvenance::User | ActionProvenance::Imported { .. }
            )
            && matches!(
                action.execution,
                ExecutionMode::Insert | ExecutionMode::Copy
            )
            && action.alias_projection.is_none())
}

/// Controls that change a saved action. A starter's commands are reviewed and
/// fixed, so these are refused for one even if something names them.
fn changes_content(control: &str) -> bool {
    matches!(
        control,
        "name"
            | "description"
            | "command"
            | "timeout"
            | "executable"
            | "add-argument"
            | "risk"
            | "shell"
            | "works-in"
            | "completion"
            | "add-step"
            | "remove-step"
            | "move-up"
            | "move-down"
            | SSH_HOST_CONTROL_ID
            | SSH_HOST_ASK_CONTROL_ID
            | TABLE_ROW_CONTROL_ID
            | TABLE_REQUIRES_CONTROL_ID
            | TABLE_OFF_CONTROL_ID
    ) || [
        "argument:",
        "remove-argument:",
        "blank:",
        "step:",
        TABLE_COLUMN_PREFIX,
        SSH_HOST_PICK_PREFIX,
    ]
    .iter()
    .any(|prefix| control.starts_with(prefix))
}

impl Screen<'_> {
    pub(super) fn reopen_action_editor(&mut self) -> bool {
        if self.action_surface.editor.pending.is_some() {
            self.renderer.command_palette.enter_action_page(
                "Saving Quick Actions…".into(),
                vec![Control::new("", "Saving…", "Please wait")],
            );
            true
        } else if self.action_surface.editor.draft.is_some() {
            self.action_surface.editor.field = None;
            self.show_current_draft_page();
            true
        } else if self.action_surface.editor.quick.is_some() {
            self.show_quick_save();
            true
        } else {
            false
        }
    }

    pub(crate) fn quick_action_control(&mut self, control: &str) {
        if self.action_surface.editor.pending.is_some() {
            return;
        }
        if let Some(workflow) = self.action_surface.workflow.as_mut() {
            workflow.panel_open = false;
        }
        let editor = &self.action_surface.editor;
        if editor.existing
            && editor.draft.as_ref().is_some_and(is_starter_copy)
            && changes_content(control)
        {
            return;
        }
        if self.manager_control(control) || self.quick_save_control(control) {
            self.mark_dirty();
            return;
        }
        match control {
            HELP_CONTROL_ID => self.show_quick_action_help(),
            BACK_TO_LIST_CONTROL_ID => self.return_to_action_center(),
            USE_CONTROL_ID => self.use_managed_action(ActionUse::Insert),
            COPY_CONTROL_ID => self.use_managed_action(ActionUse::Copy),
            STARTERS_CONTROL_ID => self.show_starter_packs(),
            STARTER_UP_CONTROL_ID => self.starter_up(),
            CREATE_STEPS_CONTROL_ID | "new-workflow" => {
                self.new_quick_action(NewActionKind::Steps)
            }
            CREATE_SSH_CONTROL_ID => self.new_quick_action(NewActionKind::SshHost),
            SSH_HOST_CONTROL_ID => self.show_ssh_host_choices(),
            SSH_HOST_ASK_CONTROL_ID => self.choose_ssh_host(None),
            "save" => self.save_quick_action(false),
            "delete" => {
                self.action_surface.editor.confirming = true;
                self.renderer.command_palette.enter_action_page(
                    "Delete this saved action?".into(),
                    vec![
                        Control::new("editor", "Cancel", "Esc"),
                        Control::new(
                            "confirm-delete",
                            "Delete action",
                            if self.action_surface.manager.is_open() {
                                "Undo is offered next"
                            } else {
                                "Permanent after save"
                            },
                        )
                        .danger(),
                    ],
                );
            }
            "confirm-delete" => self.save_quick_action(true),
            "discard" => {
                self.action_surface.editor = Editor::default();
                self.finish_flow();
            }
            "cancel-edit" => self.confirm_discard_action(),
            "editor" => {
                let editor = &mut self.action_surface.editor;
                if editor.preview {
                    editor.focus = Some(PREVIEW_CONTROL_ID.into());
                }
                if editor.table {
                    editor.focus = Some(TABLE_ROW_CONTROL_ID.into());
                    editor.notice.clear();
                }
                if editor.hosts {
                    editor.focus = Some(SSH_HOST_CONTROL_ID.into());
                }
                editor.confirming = false;
                editor.preview = false;
                editor.table = false;
                editor.hosts = false;
                editor.step = None;
                self.show_quick_action_editor();
            }
            PREVIEW_CONTROL_ID => self.show_preview(),
            TABLE_ROW_CONTROL_ID => self.show_table_row(),
            TABLE_REQUIRES_CONTROL_ID => self.edit_action_field(Field::TableRequires),
            TABLE_OFF_CONTROL_ID => {
                if let Some(draft) = self.action_surface.editor.draft.as_mut() {
                    draft.table_row = None;
                }
                self.action_surface.editor.focus =
                    Some(format!("{TABLE_COLUMN_PREFIX}0"));
                self.show_table_row();
            }
            SHARE_CONTROL_ID | SHARE_MENU_CONTROL_ID => {
                self.show_share(ShareView::Menu(None))
            }
            SHARE_EXPORT_CONTROL_ID => self.ask_share_path(true),
            SHARE_IMPORT_CONTROL_ID => self.ask_share_path(false),
            SHARE_APPLY_CONTROL_ID => self.apply_share_import(false),
            SHARE_REPLACE_CONTROL_ID => self.apply_share_import(true),
            "name" => self.edit_action_field(Field::Name),
            "description" => self.edit_action_field(Field::Description),
            "command" => self.edit_action_field(Field::Command),
            "timeout" => self.edit_action_field(Field::Timeout),
            "executable" => self.edit_action_field(Field::Executable),
            "add-argument" => self.edit_action_field(Field::AddArgument),
            "duplicate" => {
                // A copy is a new record. Refresh its revision so a conflicting
                // edit can be preserved without overwriting the other window.
                self.action_surface.editor.revision = self
                    .action_surface
                    .runtime
                    .service()
                    .map_or(0, |s| s.snapshot().revision());
                self.action_surface.editor.notice.clear();
                if let Some(draft) = self.action_surface.editor.draft.as_mut() {
                    draft.id = fresh_id();
                    draft.display_name = format!("{} copy", draft.display_name);
                    draft.provenance = ActionProvenance::User;
                    draft.scope = ActionScope::GlobalUser;
                    draft.alias_projection = None;
                    let editor = &mut self.action_surface.editor;
                    editor.existing = false;
                    editor.step = None;
                    // It is a new action now: leaving it unsaved loses it, so
                    // leaving asks, and it is shown as a draft to change.
                    editor.original = None;
                    editor.notice = "Copied as a new draft. Change it, then Save.".into();
                    editor.focus = Some("name".into());
                }
                self.show_quick_action_editor();
            }
            "enabled" => {
                let editor = &mut self.action_surface.editor;
                if let Some(draft) = editor.draft.as_mut() {
                    draft.enabled = !draft.enabled;
                }
                editor.focus = Some("enabled".into());
                self.show_quick_action_editor();
            }
            "risk" => {
                let editor = &mut self.action_surface.editor;
                if let Some(draft) = editor.draft.as_mut() {
                    draft.risk = match draft.risk {
                        RiskClass::ReadOnly => RiskClass::Mutating,
                        RiskClass::Mutating => RiskClass::Destructive,
                        RiskClass::Destructive => RiskClass::Privileged,
                        RiskClass::Privileged => RiskClass::ReadOnly,
                    };
                    editor.notice = risk_hint(risk(draft.risk)).into();
                }
                editor.focus = Some("risk".into());
                self.show_quick_action_editor();
            }
            "shell" => {
                let editor = &mut self.action_surface.editor;
                let index = editor.step;
                let mut chosen = None;
                if let Some(draft) = editor.draft.as_mut() {
                    match &mut draft.template {
                        ActionTemplate::Workflow { steps, .. } => {
                            if let Some(step) = index.and_then(|i| steps.get_mut(i)) {
                                step.shell = next_shell(step.shell);
                                chosen = Some(step.shell);
                            }
                            if let Some(step) = steps.first() {
                                draft.shells = vec![step.shell];
                            }
                        }
                        ActionTemplate::RawInsertOnly { shell, .. } => {
                            *shell = next_shell(*shell);
                            draft.shells = vec![*shell];
                            chosen = Some(*shell);
                        }
                        ActionTemplate::TypedArgv { .. } => {
                            let next = next_shell(
                                draft.shells.first().copied().unwrap_or(ShellKind::Bash),
                            );
                            draft.shells = vec![next];
                            chosen = Some(next);
                        }
                        // Its command is quoted for whichever shell it is used in.
                        ActionTemplate::SshHost { .. } => {}
                    }
                }
                if let Some(shell) = chosen {
                    editor.notice = shell_hint(shell_label(shell));
                }
                editor.focus = Some("shell".into());
                self.show_quick_action_editor();
            }
            "works-in" => {
                let current = self.current_action_context().shell;
                let editor = &mut self.action_surface.editor;
                if let Some(draft) = editor.draft.as_mut() {
                    draft.shells = if draft.shells.len() > 1 {
                        vec![current]
                    } else {
                        EVERY_SHELL.to_vec()
                    };
                    editor.notice = if draft.shells.len() > 1 {
                        "Shown in every shell, quoted for each.".into()
                    } else {
                        shell_hint(shell_label(current))
                    };
                }
                editor.focus = Some("works-in".into());
                self.show_quick_action_editor();
            }
            "completion" => {
                if let Some(step) = self.editing_workflow_step() {
                    step.completion = match step.completion {
                        WorkflowCompletion::Success => WorkflowCompletion::NewShell,
                        WorkflowCompletion::NewShell => WorkflowCompletion::Pause,
                        WorkflowCompletion::Pause => WorkflowCompletion::Success,
                    };
                }
                self.action_surface.editor.focus = Some("completion".into());
                self.show_quick_action_editor();
            }
            "add-step" | "remove-step" | "move-up" | "move-down" => {
                let editor = &mut self.action_surface.editor;
                if let Some(QuickAction {
                    template: ActionTemplate::Workflow { steps, .. },
                    ..
                }) = editor.draft.as_mut()
                {
                    match control {
                        "add-step" if steps.len() < MAX_WORKFLOW_STEPS => {
                            let shell = steps.last().map_or(ShellKind::Bash, |s| s.shell);
                            steps.push(WorkflowStep {
                                command: String::new(),
                                shell,
                                completion: WorkflowCompletion::Success,
                                timeout_seconds: 300,
                            });
                            editor.step = Some(steps.len() - 1);
                        }
                        "remove-step" => {
                            if let Some(index) = editor.step.filter(|i| *i < steps.len())
                            {
                                steps.remove(index);
                                editor.step = None;
                            }
                        }
                        "move-up" => {
                            if let Some(index) =
                                editor.step.filter(|i| *i > 0 && *i < steps.len())
                            {
                                steps.swap(index, index - 1);
                                editor.step = Some(index - 1);
                            }
                        }
                        "move-down" => {
                            if let Some(index) =
                                editor.step.filter(|i| i.saturating_add(1) < steps.len())
                            {
                                steps.swap(index, index + 1);
                                editor.step = Some(index + 1);
                            }
                        }
                        _ => {}
                    }
                }
                self.show_quick_action_editor();
            }
            "review-workflow" => self.review_action_workflow(),
            "progress" | "run-workflow" | "pause-workflow" | "resume-workflow"
            | "cancel-workflow" => self.workflow_control(control),
            _ => {
                if let Some(index) = control
                    .strip_prefix("inspect-workflow:")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    self.inspect_workflow_command(index);
                } else if let Some(index) = control
                    .strip_prefix(SAMPLE_VALUE_PREFIX)
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    self.edit_action_field(Field::SampleValue(index));
                } else if let Some(index) = control
                    .strip_prefix(TABLE_COLUMN_PREFIX)
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    self.edit_action_field(Field::TableColumn(index));
                } else if let Some(index) = control
                    .strip_prefix(BLANK_QUESTION_PREFIX)
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    self.edit_action_field(Field::BlankQuestion(index));
                } else if let Some(id) = control.strip_prefix(SSH_HOST_PICK_PREFIX) {
                    self.choose_ssh_host(Some(id.to_owned()));
                } else if let Some(id) = control.strip_prefix(SSH_HOST_USE_PREFIX) {
                    self.use_ssh_host(id);
                } else if let Some(id) = control.strip_prefix(STARTER_PACK_PREFIX) {
                    self.show_starter_pack(id);
                } else if let Some(id) = control.strip_prefix(STARTER_ACTION_PREFIX) {
                    self.show_starter_review(id);
                } else if let Some(id) = control.strip_prefix(STARTER_ADD_PREFIX) {
                    self.add_starter(id);
                } else if let Some(index) = control
                    .strip_prefix("step:")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    self.action_surface.editor.step = Some(index);
                    self.show_quick_action_editor();
                } else if let Some(index) = control
                    .strip_prefix("argument:")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    self.edit_action_field(Field::Argument(index));
                } else if let Some(index) = control
                    .strip_prefix("remove-argument:")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if let Some(QuickAction {
                        template: ActionTemplate::TypedArgv { arguments, .. },
                        placeholders,
                        table_row,
                        ..
                    }) = self.action_surface.editor.draft.as_mut()
                    {
                        if index < arguments.len() {
                            arguments.remove(index);
                        }
                        // A parameter nobody uses any more must not be asked for.
                        placeholders.retain(|placeholder| {
                            arguments.iter().any(|argument| {
                                matches!(argument, automexia_command_productivity::actions::ArgumentToken::Placeholder { name } if *name == placeholder.name)
                            })
                        });
                        *table_row = prune_table_row(table_row.take(), placeholders);
                    }
                    self.show_quick_action_editor();
                }
            }
        }
        self.mark_dirty();
    }

    pub(crate) fn action_palette_shortcut(
        &mut self,
        key: &rio_window::keyboard::Key,
        modifiers: rio_window::keyboard::ModifiersState,
        repeat: bool,
        clipboard: &mut Clipboard,
    ) -> bool {
        use rio_window::keyboard::{Key, ModifiersState, NamedKey};
        let in_list = self.renderer.command_palette.is_action_search();
        if *key == Key::Named(NamedKey::ArrowRight) && modifiers.is_empty() && in_list {
            return repeat || self.show_highlighted_action();
        }
        if self.renderer.command_palette.is_action_values() {
            match key {
                Key::Named(NamedKey::Tab) if modifiers.is_empty() => {
                    return repeat || self.step_action_value(ValueStep::Next);
                }
                Key::Named(NamedKey::Tab) if modifiers == ModifiersState::SHIFT => {
                    return repeat || self.step_action_value(ValueStep::Previous);
                }
                Key::Named(NamedKey::ArrowRight) if modifiers.is_empty() => {
                    self.edit_suggested_value();
                    return true;
                }
                _ => {}
            }
        }
        let command = modifiers
            .intersects(ModifiersState::CONTROL | ModifiersState::SUPER)
            && !modifiers.alt_key();
        let Key::Character(value) = key else {
            return false;
        };
        if command
            && value.eq_ignore_ascii_case("a")
            && self.renderer.command_palette.takes_action_text()
        {
            self.renderer.command_palette.select_action_query();
            return true;
        }
        if command
            && value.eq_ignore_ascii_case("n")
            && self.renderer.command_palette.is_action_search()
        {
            if !repeat {
                if modifiers.shift_key() {
                    self.new_quick_action(NewActionKind::Steps);
                } else {
                    self.quick_action_control("new-action");
                }
            }
            return true;
        }
        if command && !modifiers.shift_key() && in_list {
            if value.eq_ignore_ascii_case("e") {
                if !repeat {
                    self.edit_highlighted_action();
                }
                return true;
            }
            if value.eq_ignore_ascii_case("p") {
                if !repeat {
                    self.pin_highlighted_action();
                }
                return true;
            }
            if value.eq_ignore_ascii_case("c") {
                let id = self.renderer.command_palette.get_selected_action_item_id();
                if let Some(id) = id.filter(|_| !repeat) {
                    self.use_action(&id, ActionUse::Copy);
                    self.finish_action_copy(clipboard);
                }
                return true;
            }
        }
        if command
            && value.eq_ignore_ascii_case("s")
            && self.renderer.command_palette.is_action_text()
            && self.action_surface.editor.quick.is_some()
        {
            // The same as Enter: go on from the command, save from the name.
            if !repeat {
                let typed = self.renderer.command_palette.query.clone();
                self.submit_action_field(typed);
                self.mark_dirty();
            }
            return true;
        }
        if command
            && value.eq_ignore_ascii_case("s")
            && self.renderer.command_palette.is_action_page()
            && self.action_surface.editor.draft.is_some()
        {
            if !repeat && self.action_surface.editor.pending.is_none() {
                self.save_quick_action(false);
            }
            return true;
        }
        false
    }

    fn new_quick_action(&mut self, kind: NewActionKind) {
        let ssh = kind == NewActionKind::SshHost;
        let shell = self.current_action_context().shell;
        let revision = self
            .action_surface
            .runtime
            .service()
            .map_or(0, |s| s.snapshot().revision());
        let draft = match kind {
            NewActionKind::Steps => fresh_action(
                ActionTemplate::Workflow {
                    version: WORKFLOW_VERSION,
                    steps: vec![WorkflowStep {
                        command: String::new(),
                        shell,
                        completion: WorkflowCompletion::Success,
                        timeout_seconds: 300,
                    }],
                },
                vec![shell],
                ExecutionMode::RunWorkflow,
            ),
            NewActionKind::SshHost => fresh_action(
                ActionTemplate::SshHost {
                    host: None,
                    remote_command: None,
                },
                EVERY_SHELL.to_vec(),
                ExecutionMode::Insert,
            ),
        };
        self.action_surface.editor = Editor {
            revision,
            // The host page shows no hint of its own; the editor shows it after a pick.
            notice: if ssh {
                String::new()
            } else {
                new_draft_hint(kind).into()
            },
            original: Some(draft.clone()),
            draft: Some(draft),
            ..Editor::default()
        };
        if ssh {
            // A shortcut is nothing without its host, so ask for it first. Escape
            // leaves a draft that asks for the host each time.
            self.show_ssh_host_choices();
        } else {
            self.show_quick_action_editor();
        }
    }

    /// Opens a saved action in the editor, or, with `copy`, an editable copy of it.
    fn load_action_editor(&mut self, id: &str, copy: bool) {
        let Some(snapshot) = self.action_surface.runtime.service().map(|s| s.snapshot())
        else {
            return;
        };
        let Some(action) = snapshot
            .actions()
            .document()
            .actions
            .iter()
            .find(|a| a.id == id)
            .cloned()
        else {
            return;
        };
        // A starter's commands are reviewed and fixed, so it opens as itself
        // (turn it off, delete it, or copy it to change it). Any other action
        // that is not the person's own, such as a workspace task, opens as a
        // copy because it cannot be saved over.
        let editable = matches!(
            action.provenance,
            ActionProvenance::User | ActionProvenance::Imported { .. }
        ) || is_starter_copy(&action);
        self.action_surface.editor = Editor {
            revision: snapshot.revision(),
            original: Some(action.clone()),
            draft: Some(action),
            existing: true,
            ..Editor::default()
        };
        if editable && !copy {
            self.show_quick_action_editor();
        } else {
            self.quick_action_control("duplicate");
        }
    }

    fn editing_workflow_step(&mut self) -> Option<&mut WorkflowStep> {
        let editor = &mut self.action_surface.editor;
        match &mut editor.draft.as_mut()?.template {
            ActionTemplate::Workflow { steps, .. } => steps.get_mut(editor.step?),
            _ => None,
        }
    }

    fn show_quick_action_editor(&mut self) {
        let host_value = self.ssh_host_value();
        let editor = &mut self.action_surface.editor;
        // From here the draft is an ordinary one: leaving it asks first.
        editor.quick = None;
        let Some(action) = editor.draft.as_mut() else {
            self.open_manager();
            return;
        };
        if editor.existing && is_starter_copy(action) {
            self.show_starter_copy();
            return;
        }
        if let ActionTemplate::Workflow { steps, .. } = &action.template {
            if let Some(step) = steps.first() {
                action.shells = vec![step.shell];
            }
        }
        let mut controls = notice_rows(&editor.notice);
        let title;
        if let Some(step) = editor.step.and_then(|i| match &action.template {
            ActionTemplate::Workflow { steps, .. } => steps.get(i),
            _ => None,
        }) {
            title = format!("Workflow step {}", editor.step.unwrap_or(0) + 1);
            controls.extend([
                Control::new(
                    "command",
                    "Command",
                    if step.command.is_empty() {
                        "Enter a command"
                    } else {
                        &step.command
                    },
                ),
                Control::new("editor", "Done", "Esc").primary(),
                Control::heading("More options"),
                toggle_row("shell", "Shell", shell_label(step.shell)),
                toggle_row(
                    "completion",
                    "After this command",
                    completion_label(step.completion),
                ),
                Control::new(
                    "timeout",
                    "Timeout",
                    format!("{} seconds", step.timeout_seconds),
                ),
                Control::new("move-up", "Move earlier", ""),
                Control::new("move-down", "Move later", ""),
                Control::new("remove-step", "Remove step", "Draft only").danger(),
            ]);
        } else {
            editor.step = None;
            title = match (&action.template, editor.existing) {
                (ActionTemplate::Workflow { .. }, true) => "Edit workflow",
                (ActionTemplate::Workflow { .. }, false) => "New workflow",
                (_, true) => "Edit Quick Action",
                (_, false) => "New Quick Action",
            }
            .into();
            // What the action is and does comes first, then Save, then the
            // settings most people never need.
            controls.push(Control::new(
                "name",
                "Name",
                if action.display_name.is_empty() {
                    "Required"
                } else {
                    &action.display_name
                },
            ));
            match &action.template {
                ActionTemplate::RawInsertOnly { text, .. } => {
                    controls.push(Control::new(
                        "command",
                        "Command",
                        if text.is_empty() { "Required" } else { text },
                    ));
                }
                ActionTemplate::TypedArgv {
                    executable_id,
                    arguments,
                } => {
                    if let Some(line) = command_with_blanks_line(&action.template) {
                        controls.push(Control::new(
                            "command",
                            "Command",
                            if line.is_empty() { "Required" } else { &line },
                        ));
                        for (i, placeholder) in action.placeholders.iter().enumerate() {
                            controls.push(Control::new(
                                format!("{BLANK_QUESTION_PREFIX}{i}"),
                                blank_question_label(&placeholder.name),
                                &placeholder.prompt,
                            ));
                        }
                    } else {
                        // A word that cannot be written on one line (for example it
                        // holds a space) keeps the argument-by-argument editor.
                        controls.push(Control::new(
                            "executable",
                            "Executable",
                            executable_id,
                        ));
                        for (i, argument) in arguments.iter().enumerate() {
                            match argument {
                                automexia_command_productivity::actions::ArgumentToken::Literal { value } => controls.push(Control::new(format!("argument:{i}"), format!("Argument {}", i + 1), value)),
                                automexia_command_productivity::actions::ArgumentToken::Placeholder { name } => controls.push(Control::new("", format!("Parameter {}", i + 1), name)),
                            }
                            controls.push(Control::new(
                                format!("remove-argument:{i}"),
                                format!("Remove argument {}", i + 1),
                                "Draft only",
                            ));
                        }
                        controls.push(Control::new(
                            "add-argument",
                            "Add argument",
                            "Exact value; no shell parsing",
                        ));
                    }
                }
                ActionTemplate::SshHost { remote_command, .. } => {
                    controls.push(Control::new(
                        SSH_HOST_CONTROL_ID,
                        "Host",
                        host_value.unwrap_or_default(),
                    ));
                    controls.push(Control::new(
                        "command",
                        "Command on the host",
                        remote_command.as_deref().unwrap_or("Just log in"),
                    ));
                }
                ActionTemplate::Workflow { steps, .. } => {
                    for (i, step) in steps.iter().enumerate() {
                        controls.push(Control::new(
                            format!("step:{i}"),
                            format!(
                                "Step {} · {}",
                                i + 1,
                                if step.command.is_empty() {
                                    "Add command"
                                } else {
                                    &step.command
                                }
                            ),
                            shell_label(step.shell),
                        ));
                    }
                    if steps.len() < MAX_WORKFLOW_STEPS {
                        controls.push(Control::new("add-step", "Add step", "Up to 32"));
                    }
                }
            }
            controls.push(Control::new("save", "Save", "Ctrl+S").primary());
            controls.push(Control::heading("More options"));
            controls.push(Control::new(
                "description",
                "Description",
                if action.description.is_empty() {
                    "Optional"
                } else {
                    &action.description
                },
            ));
            match &action.template {
                ActionTemplate::RawInsertOnly { shell, .. } => {
                    controls.push(toggle_row("shell", "Shell", shell_label(*shell)));
                }
                ActionTemplate::TypedArgv { .. }
                    if command_with_blanks_line(&action.template).is_some() =>
                {
                    controls.push(toggle_row(
                        "works-in",
                        "Works in",
                        works_in_label(&action.shells),
                    ));
                    if offers_table_row(action) {
                        controls.push(Control::new(
                            TABLE_ROW_CONTROL_ID,
                            TABLE_ROW_PAGE_TITLE,
                            table_row_summary(action.table_row.as_ref()),
                        ));
                    }
                }
                ActionTemplate::SshHost { .. } => {
                    controls.push(toggle_row(
                        "works-in",
                        "Works in",
                        works_in_label(&action.shells),
                    ));
                }
                ActionTemplate::TypedArgv { .. } | ActionTemplate::Workflow { .. } => {}
            }
            controls.extend([
                toggle_row("risk", "Risk level", risk_label(risk(action.risk))),
                toggle_row(
                    "enabled",
                    "Enabled",
                    if action.enabled { "On" } else { "Off" },
                ),
                Control::new(PREVIEW_CONTROL_ID, "Preview", "Nothing runs"),
                Control::new("duplicate", "Duplicate", "Creates a separate draft"),
            ]);
            if editor.existing {
                controls.push(
                    Control::new(
                        "delete",
                        "Delete saved action…",
                        "Confirmation required",
                    )
                    .danger(),
                );
            }
            controls.push(Control::new("cancel-edit", "Cancel editing", "Esc"));
        }
        self.renderer
            .command_palette
            .enter_action_page(title, controls);
        let focus = self.action_surface.editor.focus.take();
        self.renderer
            .command_palette
            .focus_action_control(focus.as_deref());
    }

    /// Shows whichever page of the draft the person is on: the editor, or the
    /// preview they opened from it.
    fn show_current_draft_page(&mut self) {
        if self.action_surface.editor.quick.is_some() {
            self.show_quick_save();
        } else if self.action_surface.editor.share.is_some() {
            self.show_share_page();
        } else if self.action_surface.editor.preview {
            self.show_preview();
        } else if self.action_surface.editor.table {
            self.show_table_row();
        } else if self.action_surface.editor.hosts {
            self.show_ssh_host_choices();
        } else {
            self.show_quick_action_editor();
        }
    }

    /// The page for a starter that was added to the person's actions. Its
    /// commands are reviewed and fixed, so it can be turned off, deleted or
    /// copied, but not changed in place.
    fn show_starter_copy(&mut self) {
        let editor = &mut self.action_surface.editor;
        let Some(action) = editor.draft.as_ref() else {
            return;
        };
        let changed = editor.original.as_ref() != Some(action);
        let mut controls = notice_rows(&editor.notice);
        controls.push(Control::new(
            "",
            &action.display_name,
            risk_label(risk(action.risk)),
        ));
        controls.push(Control::heading("Command"));
        controls.extend(
            command_display_rows(&template_command_preview(&action.template))
                .into_iter()
                .map(Control::code),
        );
        controls.extend(notice_rows(risk_hint(risk(action.risk))));
        controls.extend(notice_rows(STARTER_COPY_HINT));
        controls.push(toggle_row(
            "enabled",
            "Enabled",
            if action.enabled { "On" } else { "Off" },
        ));
        controls.push(Control::new(
            "duplicate",
            "Duplicate to change it",
            "Makes your own copy",
        ));
        if changed {
            controls.push(Control::new("save", "Save", "Ctrl+S").primary());
        }
        controls.push(
            Control::new("delete", "Delete saved action…", "Confirmation required")
                .danger(),
        );
        controls.push(Control::new("cancel-edit", "Back", "Esc"));
        let focus = editor.focus.take();
        self.renderer
            .command_palette
            .enter_action_page("Ready-made action".into(), controls);
        self.renderer
            .command_palette
            .focus_action_control(focus.as_deref());
    }

    /// The read-only view of the hosts saved in the SSH manager. Quick Actions
    /// never adds, changes or removes a host; the manager owns them.
    pub(super) fn ssh_hosts(&self) -> SshHosts {
        SshHosts::new(self.connection_hub.runtime().clone())
    }

    /// What the Host row of the editor says: the saved host's name, that the
    /// host is asked for each time, or that it is no longer saved. `None` when
    /// the draft is not an SSH shortcut.
    fn ssh_host_value(&self) -> Option<String> {
        let ActionTemplate::SshHost { host, .. } =
            &self.action_surface.editor.draft.as_ref()?.template
        else {
            return None;
        };
        Some(match host {
            None => "Asked each time".to_owned(),
            Some(id) => match self.ssh_hosts().standing(id) {
                HostStanding::Saved(name) => name,
                HostStanding::NotSaved => "No longer saved · pick another".to_owned(),
                HostStanding::Unknown => "Not loaded yet".to_owned(),
            },
        })
    }

    /// The page that picks the host of an SSH shortcut from the SSH manager.
    fn show_ssh_host_choices(&mut self) {
        let hosts = self.ssh_hosts().hosts();
        let editor = &mut self.action_surface.editor;
        let Some(ActionTemplate::SshHost { host, .. }) =
            editor.draft.as_ref().map(|action| &action.template)
        else {
            self.open_manager();
            return;
        };
        editor.hosts = true;
        let choices: Vec<SshHostChoice> = hosts
            .into_iter()
            .map(|saved| SshHostChoice {
                id: saved.id,
                name: saved.name,
                target: saved.target,
                favorite: saved.favorite,
                production: saved.production,
            })
            .collect();
        let selection = match host.as_deref() {
            Some(id) => SshHostSelection::Host(id),
            None => SshHostSelection::AskEachTime,
        };
        let mut controls = notice_rows(&editor.notice);
        controls.extend(ssh_host_editor_controls(&choices, selection));
        // The page opens on the host the shortcut has now, so changing it is one
        // key from where it is, and a new shortcut starts on the first host.
        let current = match selection {
            SshHostSelection::Host(id) if choices.iter().any(|host| host.id == id) => {
                Some(format!("{SSH_HOST_PICK_PREFIX}{id}"))
            }
            _ => None,
        };
        let focus = editor.focus.take().or(current);
        self.renderer
            .command_palette
            .enter_action_page(SSH_HOST_PAGE_TITLE.into(), controls);
        self.renderer
            .command_palette
            .focus_action_control(focus.as_deref());
    }

    /// Points the draft at a saved host, or at none so it is asked each time,
    /// and gives a new shortcut a name from the host.
    fn choose_ssh_host(&mut self, chosen: Option<String>) {
        let name = chosen
            .as_deref()
            .and_then(|id| self.ssh_hosts().name_of(id));
        let editor = &mut self.action_surface.editor;
        editor.hosts = false;
        editor.notice.clear();
        let new_draft = !editor.existing;
        if let Some(draft) = editor.draft.as_mut() {
            if let ActionTemplate::SshHost { host, .. } = &mut draft.template {
                // A host that is not in the manager cannot be picked; the page only
                // offers saved ones, so this is the manager changing under it.
                if chosen.is_none() || name.is_some() {
                    *host = chosen;
                    if draft.display_name.trim().is_empty() {
                        draft.display_name = match &name {
                            Some(name) => format!(
                                "Connect to {}",
                                automexia_ui_model::quick_action_manager::short_name(
                                    name
                                )
                            ),
                            None => "Connect to a host".to_owned(),
                        };
                    }
                    if new_draft {
                        editor.notice = new_draft_hint(NewActionKind::SshHost).into();
                    }
                } else {
                    editor.notice = "That host is no longer saved. Pick another.".into();
                    editor.hosts = true;
                }
            }
        }
        if editor.hosts {
            self.show_ssh_host_choices();
        } else {
            self.action_surface.editor.focus = Some(SSH_HOST_CONTROL_ID.into());
            self.show_quick_action_editor();
        }
    }

    /// The page that connects the blanks of a command to table columns, so the
    /// command is offered for a row picked in a table and filled from its cells.
    fn show_table_row(&mut self) {
        let editor = &mut self.action_surface.editor;
        let Some(action) = editor.draft.as_ref() else {
            self.open_manager();
            return;
        };
        editor.table = true;
        let mut controls = notice_rows(&editor.notice);
        controls.extend(table_row_controls(
            &action.placeholders,
            action.table_row.as_ref(),
        ));
        let focus = editor.focus.take();
        self.renderer
            .command_palette
            .enter_action_page(TABLE_ROW_PAGE_TITLE.into(), controls);
        self.renderer
            .command_palette
            .focus_action_control(focus.as_deref());
    }

    /// The exact command a draft would insert for example values, and whether it
    /// can be saved yet. Nothing is run, saved or sent to the terminal.
    fn show_preview(&mut self) {
        let current = self.current_action_context().shell;
        let editor = &mut self.action_surface.editor;
        let Some(action) = editor.draft.clone() else {
            self.open_manager();
            return;
        };
        editor.preview = true;
        editor.notice.clear();
        let shell = if action.shells.contains(&current) {
            current
        } else {
            action.shells.first().copied().unwrap_or(current)
        };
        let body = preview_body(&action, shell, shell_label(shell), &editor.samples);
        let controls = preview_controls(&PreviewInput {
            problem: draft_problem(&action, editor.revision).map(|(message, _)| message),
            shell: shell_label(shell),
            turned_off: !action.enabled,
            body,
        });
        let focus = editor.focus.take();
        self.renderer
            .command_palette
            .enter_action_page(PREVIEW_PAGE_TITLE.into(), controls);
        self.renderer
            .command_palette
            .focus_action_control(focus.as_deref());
    }

    fn show_share(&mut self, view: ShareView) {
        let editor = &mut self.action_surface.editor;
        let (file, revision) = editor
            .share
            .take()
            .map_or((None, 0), |share| (share.file, share.revision));
        editor.share = Some(Share {
            view,
            file,
            revision,
        });
        self.show_share_page();
    }

    fn show_share_page(&mut self) {
        let editor = &mut self.action_surface.editor;
        let Some(share) = editor.share.as_ref() else {
            return;
        };
        let file = share
            .file
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let controls = match &share.view {
            ShareView::Menu(notice) => share_menu_controls(notice.as_deref()),
            ShareView::Import(preview) => {
                let mut controls = import_review_controls(ImportSummary {
                    actions: preview.imported_actions,
                    existing: preview.conflicts.len(),
                });
                // Name what would arrive before the choice to import it.
                let items: Vec<ImportItem> = preview
                    .entries
                    .iter()
                    .map(|entry| ImportItem {
                        name: entry.name.clone(),
                        risk: risk(entry.risk),
                        replaces: entry.replaces,
                    })
                    .collect();
                let at = controls
                    .iter()
                    .position(|row| !row.id.is_empty())
                    .unwrap_or(controls.len());
                controls.splice(at..at, import_listing_controls(&items));
                controls
            }
            ShareView::ImportDone(preview) => {
                import_done_controls(preview.imported_actions)
            }
            ShareView::ExportDone(preview) => export_done_controls(
                ExportSummary {
                    exported: preview.exported_actions,
                    not_shareable: preview.excluded_session_or_builtin,
                    tied_to_a_folder: preview.excluded_machine_paths,
                    tied_to_a_host: preview.excluded_saved_hosts,
                },
                &file,
            ),
        };
        let focus = editor.focus.take();
        self.renderer
            .command_palette
            .enter_action_page(SHARE_PAGE_TITLE.into(), controls);
        self.renderer
            .command_palette
            .focus_action_control(focus.as_deref());
    }

    /// The terminal's folder when it is a local one, which is where a relative
    /// path or the suggested export name belongs. A remote session's folder is
    /// not a folder on this computer, so it is never used.
    fn local_action_directory(&self) -> Option<std::path::PathBuf> {
        let current = self.context_manager.current();
        (!current.terminal.lock().integration_scope_active())
            .then(|| current.renderable_content.current_directory.clone())
            .flatten()
    }

    /// Asks which file to export to, or import from.
    fn ask_share_path(&mut self, export: bool) {
        let suggested = if export {
            self.local_action_directory()
                .filter(|directory| directory.is_absolute())
                .map(|directory| directory.join(DEFAULT_EXPORT_FILE_NAME))
                .map(|path| path.display().to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let field = if export {
            Field::ExportPath
        } else {
            Field::ImportPath
        };
        let editor = &mut self.action_surface.editor;
        editor.field = Some(field);
        editor.focus = Some(field.control_id());
        self.renderer.command_palette.enter_action_text(
            if export {
                "Save to · full path of a new file"
            } else {
                "Import from · full path of the file"
            }
            .into(),
            suggested,
        );
    }

    fn submit_share_path(&mut self, export: bool, value: String) {
        let home = value
            .trim_start()
            .starts_with('~')
            .then(dirs::home_dir)
            .flatten();
        let directory = self.local_action_directory();
        let path =
            match resolve_transfer_path(&value, home.as_deref(), directory.as_deref()) {
                Ok(path) => path,
                Err(problem) => {
                    self.show_share(ShareView::Menu(Some(problem.into())));
                    return;
                }
            };
        let request = if export {
            TransferRequest::Export {
                destination: path.clone(),
            }
        } else {
            TransferRequest::PreviewImport {
                source: path.clone(),
            }
        };
        self.start_share_transfer(path, request);
    }

    fn apply_share_import(&mut self, replace_conflicts: bool) {
        let Some(file) = self
            .action_surface
            .editor
            .share
            .as_ref()
            .and_then(|share| share.file.clone())
        else {
            self.show_share(ShareView::Menu(None));
            return;
        };
        self.start_share_transfer(
            file.clone(),
            TransferRequest::ApplyImport {
                source: file,
                replace_conflicts,
            },
        );
    }

    /// Queues a transfer on the Quick Actions worker. File work never runs on
    /// the terminal's own threads, and nothing in an imported file is executed.
    fn start_share_transfer(
        &mut self,
        file: std::path::PathBuf,
        request: TransferRequest,
    ) {
        let previewed_revision = self
            .action_surface
            .editor
            .share
            .as_ref()
            .map_or(0, |share| share.revision);
        // A preview or export reads the current actions. Applying a previewed
        // import must find them unchanged, so it keeps the previewed revision.
        let revision = if matches!(request, TransferRequest::ApplyImport { .. }) {
            previewed_revision
        } else {
            self.action_surface
                .runtime
                .service()
                .map_or(0, |service| service.snapshot().revision())
        };
        let route = self.context_manager.current().route_id;
        let wake = self.context_manager.devops_refresh_completion(route);
        match self.action_surface.runtime.submit_mutation(
            route,
            revision,
            ActionMutation::Transfer(request),
            wake,
        ) {
            Ok(id) => {
                let editor = &mut self.action_surface.editor;
                editor.pending = Some((route, id));
                let view = editor
                    .share
                    .take()
                    .map_or(ShareView::Menu(None), |share| share.view);
                editor.share = Some(Share {
                    view,
                    file: Some(file),
                    revision,
                });
                self.renderer.command_palette.enter_action_page(
                    SHARE_PAGE_TITLE.into(),
                    vec![Control::new("", "Working…", "Please wait")],
                );
            }
            Err(message) => self.show_share(ShareView::Menu(Some(message.into()))),
        }
    }

    fn finish_share(&mut self, transfer: Result<TransferReport, TransferError>) {
        if self.action_surface.editor.share.is_none() {
            // The person left import and export while it worked.
            if self.renderer.command_palette.is_action_page() {
                self.finish_flow();
            }
            return;
        }
        let view = match transfer {
            Ok(TransferReport::Exported(preview)) => ShareView::ExportDone(preview),
            Ok(TransferReport::Previewed(preview)) => ShareView::Import(preview),
            Ok(TransferReport::Imported(preview)) => ShareView::ImportDone(preview),
            Err(error) => ShareView::Menu(Some(error.advice().into())),
        };
        // Land on the choice that goes ahead, except when going ahead would
        // replace the person's actions: then the safe row has the highlight.
        self.action_surface.editor.focus = match &view {
            ShareView::Import(preview) if !preview.conflicts.is_empty() => {
                Some(SHARE_MENU_CONTROL_ID.into())
            }
            _ => None,
        };
        if self.renderer.command_palette.is_action_page() {
            self.show_share(view);
        }
    }

    fn show_quick_action_help(&mut self) {
        self.renderer
            .command_palette
            .enter_action_page(HELP_PAGE_TITLE.into(), help_controls());
    }

    fn saved_action_ids(&self) -> std::collections::HashSet<String> {
        self.action_surface
            .runtime
            .service()
            .map(|service| {
                service
                    .snapshot()
                    .actions()
                    .document()
                    .actions
                    .iter()
                    .map(|action| action.id.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    fn show_starter_packs(&mut self) {
        self.action_surface.editor.starter = Some(StarterView::Packs);
        self.renderer
            .command_palette
            .enter_action_page(STARTERS_PAGE_TITLE.into(), starter_pack_controls());
        self.renderer.command_palette.focus_action_control(None);
    }

    fn show_starter_pack(&mut self, pack_id: &str) {
        self.show_starter_pack_with(pack_id, None, None);
    }

    /// A pack's page, optionally leading with what just happened and with the
    /// highlight on the action it happened to.
    fn show_starter_pack_with(
        &mut self,
        pack_id: &str,
        notice: Option<String>,
        focus_action: Option<String>,
    ) {
        let Some(pack) = automexia_command_productivity::actions::builtin_pack(pack_id)
        else {
            self.show_starter_packs();
            return;
        };
        self.action_surface.editor.starter = Some(StarterView::Pack(pack.id.clone()));
        let saved = self.saved_action_ids();
        let mut controls = notice.as_deref().map(notice_rows).unwrap_or_default();
        controls.extend(starter_action_controls(pack, &|id| saved.contains(id)));
        self.renderer
            .command_palette
            .enter_action_page(pack.display_name.clone(), controls);
        let focus = focus_action.map(|id| format!("{STARTER_ACTION_PREFIX}{id}"));
        self.renderer
            .command_palette
            .focus_action_control(focus.as_deref());
    }

    fn show_starter_review(&mut self, action_id: &str) {
        let Some((_, entry)) = find_starter(action_id) else {
            self.show_starter_packs();
            return;
        };
        self.action_surface.editor.starter =
            Some(StarterView::Action(entry.action.id.clone()));
        let added = self.saved_action_ids().contains(action_id);
        self.renderer.command_palette.enter_action_page(
            entry.action.display_name.clone(),
            starter_review_controls(entry, added),
        );
        self.renderer.command_palette.focus_action_control(None);
    }

    /// Goes up one level in the starter library, or back to the list from its top.
    fn starter_up(&mut self) {
        match self.action_surface.editor.starter.take() {
            Some(StarterView::Action(id)) => match find_starter(&id) {
                Some((pack, _)) => self.show_starter_pack(&pack.id),
                None => self.show_starter_packs(),
            },
            Some(StarterView::Pack(_)) => self.show_starter_packs(),
            Some(StarterView::Packs) | None => self.finish_flow(),
        }
    }

    /// Saves a reviewed starter as the person's own action. This is the same
    /// validated, compare-and-swap save as the editor, and it never runs anything.
    fn add_starter(&mut self, action_id: &str) {
        let Some((pack, _)) = find_starter(action_id) else {
            return;
        };
        let Ok(action) = materialize_pack_action(&pack.id, action_id) else {
            self.show_starter_packs();
            return;
        };
        let revision = self
            .action_surface
            .runtime
            .service()
            .map_or(0, |service| service.snapshot().revision());
        // Saving returns to the pack's page, which says what happened.
        self.action_surface.editor = Editor {
            revision,
            starter_return: Some((pack.id.clone(), action_id.to_owned())),
            draft: Some(action),
            ..Editor::default()
        };
        self.save_quick_action(false);
    }

    fn edit_action_field(&mut self, field: Field) {
        let editor = &mut self.action_surface.editor;
        let Some(action) = editor.draft.as_ref() else {
            return;
        };
        let (label, value) = match field {
            Field::Name => ("Action name", action.display_name.clone()),
            Field::Description => ("Description (optional)", action.description.clone()),
            Field::Executable => match &action.template {
                ActionTemplate::TypedArgv { executable_id, .. } => {
                    ("Executable name", executable_id.clone())
                }
                _ => return,
            },
            Field::Argument(i) => match &action.template {
                ActionTemplate::TypedArgv { arguments, .. } => match arguments.get(i) {
                    Some(
                        automexia_command_productivity::actions::ArgumentToken::Literal {
                            value,
                        },
                    ) => ("Argument value", value.clone()),
                    _ => return,
                },
                _ => return,
            },
            Field::AddArgument => ("New argument value", String::new()),
            Field::ExportPath
            | Field::ImportPath
            | Field::QuickCommand
            | Field::QuickName => return,
            Field::TableColumn(i) => match action.placeholders.get(i) {
                Some(placeholder) => (
                    "Table column name · empty to ask each time",
                    column_for(action.table_row.as_ref(), &placeholder.name)
                        .unwrap_or_default()
                        .to_owned(),
                ),
                None => return,
            },
            Field::TableRequires => match action.table_row.as_ref() {
                Some(binding) => (
                    "Columns the table must have · A, B, C",
                    binding.requires.join(", "),
                ),
                None => return,
            },
            Field::SampleValue(i) => match action.placeholders.get(i) {
                Some(placeholder) => (
                    "Example value to try",
                    editor
                        .samples
                        .iter()
                        .find(|(name, _)| *name == placeholder.name)
                        .map_or_else(|| sample_value(placeholder), |(_, v)| v.clone()),
                ),
                None => return,
            },
            Field::BlankQuestion(i) => match action.placeholders.get(i) {
                Some(placeholder) => {
                    ("Question to ask for this blank", placeholder.prompt.clone())
                }
                None => return,
            },
            Field::Command | Field::Timeout => match &action.template {
                ActionTemplate::RawInsertOnly { text, .. } => {
                    ("Command · no passwords or tokens", text.clone())
                }
                ActionTemplate::TypedArgv { .. } => (
                    "Command · write {name} where a value goes",
                    editor
                        .retry_line
                        .take()
                        .or_else(|| command_with_blanks_line(&action.template))
                        .unwrap_or_default(),
                ),
                ActionTemplate::SshHost { remote_command, .. } => {
                    if matches!(field, Field::Timeout) {
                        return;
                    }
                    (
                        "Run on the host · empty to just log in",
                        remote_command.clone().unwrap_or_default(),
                    )
                }
                ActionTemplate::Workflow { steps, .. } => {
                    let Some(step) = editor.step.and_then(|i| steps.get(i)) else {
                        return;
                    };
                    if matches!(field, Field::Timeout) {
                        (
                            "Timeout in seconds (1–3600)",
                            step.timeout_seconds.to_string(),
                        )
                    } else {
                        ("Command · no passwords or tokens", step.command.clone())
                    }
                }
            },
        };
        editor.field = Some(field);
        // Accepting or cancelling the edit returns to the same control, so a person
        // filling in fields can keep moving down the list.
        editor.focus = Some(field.control_id());
        self.renderer
            .command_palette
            .enter_action_text(label.into(), value);
    }

    pub(crate) fn submit_action_field(&mut self, value: String) {
        let editor = &mut self.action_surface.editor;
        if value.len() > MAX_STRING_BYTES || value.chars().any(char::is_control) {
            return;
        }
        let Some(field) = editor.field else {
            return;
        };
        if matches!(field, Field::ExportPath | Field::ImportPath) {
            editor.field = None;
            self.submit_share_path(matches!(field, Field::ExportPath), value);
            return;
        }
        match field {
            Field::QuickCommand => return self.submit_quick_command(value),
            Field::QuickName => return self.submit_quick_name(value),
            _ => {}
        }
        let Some(action) = editor.draft.as_mut() else {
            return;
        };
        editor.notice.clear();
        match field {
            Field::Name => action.display_name = value,
            Field::Description => action.description = value,
            Field::Executable => {
                if let ActionTemplate::TypedArgv { executable_id, .. } =
                    &mut action.template
                {
                    *executable_id = value;
                }
            }
            Field::Argument(i) => {
                if let ActionTemplate::TypedArgv { arguments, .. } = &mut action.template
                {
                    if let Some(argument) = arguments.get_mut(i) {
                        *argument = automexia_command_productivity::actions::ArgumentToken::Literal { value };
                    }
                }
            }
            Field::AddArgument => {
                if let ActionTemplate::TypedArgv { arguments, .. } = &mut action.template
                {
                    if arguments.len() < automexia_command_productivity::actions::MAX_ARGUMENTS_PER_ACTION { arguments.push(automexia_command_productivity::actions::ArgumentToken::Literal { value }); }
                }
            }
            Field::BlankQuestion(i) => {
                if let Some(placeholder) = action.placeholders.get_mut(i) {
                    placeholder.prompt = value;
                }
            }
            Field::ExportPath
            | Field::ImportPath
            | Field::QuickCommand
            | Field::QuickName => {}
            Field::TableColumn(i) => {
                if let Some(name) = action.placeholders.get(i).map(|p| p.name.clone()) {
                    if let Some(problem) = column_name_problem(&value) {
                        editor.notice = problem;
                    } else {
                        action.table_row =
                            with_column(action.table_row.take(), &name, &value);
                    }
                }
            }
            Field::TableRequires => {
                let names = parse_required_columns(&value);
                match names.iter().find_map(|name| column_name_problem(name)) {
                    Some(problem) => editor.notice = problem,
                    None => {
                        if let Some(binding) = action.table_row.as_mut() {
                            binding.requires = names;
                        }
                    }
                }
            }
            Field::SampleValue(i) => {
                if let Some(name) = action.placeholders.get(i).map(|p| p.name.clone()) {
                    match editor.samples.iter_mut().find(|(known, _)| *known == name) {
                        Some((_, existing)) => *existing = value,
                        None => editor.samples.push((name, value)),
                    }
                }
            }
            Field::Command => match &mut action.template {
                ActionTemplate::RawInsertOnly { text, .. } => *text = value,
                ActionTemplate::TypedArgv { .. } => {
                    match parse_command_with_blanks(&value) {
                        Ok(parsed) => {
                            let (template, placeholders) =
                                parsed.into_template(&action.placeholders);
                            action.template = template;
                            editor.notice = blanks_summary(placeholders.len());
                            // A column for a blank that is gone would stop the
                            // action from saving, so it goes with the blank.
                            action.table_row =
                                prune_table_row(action.table_row.take(), &placeholders);
                            action.placeholders = placeholders;
                            if action.display_name.trim().is_empty() {
                                // The next thing a new action needs is its name.
                                editor.focus = Some("name".into());
                            }
                        }
                        Err(problem) => {
                            // Keep what was typed so it can be fixed in place.
                            editor.retry_line = Some(value);
                            editor.notice = problem.message().into();
                        }
                    }
                }
                ActionTemplate::SshHost { remote_command, .. } => {
                    // Nothing, or only blanks, means to just log in.
                    *remote_command = Some(value.trim().to_owned())
                        .filter(|command| !command.is_empty());
                    if action.display_name.trim().is_empty() {
                        editor.focus = Some("name".into());
                    }
                }
                ActionTemplate::Workflow { steps, .. } => {
                    if let Some(step) = editor.step.and_then(|i| steps.get_mut(i)) {
                        step.command = value;
                    }
                }
            },
            Field::Timeout => {
                if let Some(timeout) =
                    value.parse::<u32>().ok().filter(|n| (1..=3600).contains(n))
                {
                    if let ActionTemplate::Workflow { steps, .. } = &mut action.template {
                        if let Some(step) = editor.step.and_then(|i| steps.get_mut(i)) {
                            step.timeout_seconds = timeout;
                        }
                    }
                } else {
                    editor.notice =
                        "Timeout must be 1–3600 seconds. Previous value kept.".into();
                }
            }
        }
        editor.field = None;
        self.show_current_draft_page();
    }

    fn save_quick_action(&mut self, delete: bool) {
        let editor = &mut self.action_surface.editor;
        let Some(action) = editor.draft.clone() else {
            return;
        };
        if !delete {
            if let Some((message, focus)) = draft_problem(&action, editor.revision) {
                editor.notice = message;
                if let Some(control) = focus {
                    editor.focus = Some(control.into());
                }
                self.show_quick_action_editor();
                return;
            }
        }
        let operation = if delete {
            ActionMutation::Delete(action.id)
        } else if editor.existing {
            ActionMutation::Update(action)
        } else {
            ActionMutation::Create(action)
        };
        let route = self.context_manager.current().route_id;
        let wake = self.context_manager.devops_refresh_completion(route);
        match self.action_surface.runtime.submit_mutation(
            route,
            editor.revision,
            operation,
            wake,
        ) {
            Ok(id) => {
                editor.pending = Some((route, id));
                editor.deleting = delete;
                self.renderer.command_palette.enter_action_page(
                    "Saving Quick Actions…".into(),
                    vec![Control::new("", "Saving…", "Please wait")],
                );
            }
            Err(error) => {
                editor.notice = error.into();
                editor.confirming = false;
                self.show_quick_action_editor();
            }
        }
    }

    pub(super) fn sync_action_editor(&mut self) {
        let Some((route, id)) = self.action_surface.editor.pending else {
            return;
        };
        let Some(result) = self.action_surface.runtime.take_mutation_result(route, id)
        else {
            return;
        };
        self.action_surface.editor.pending = None;
        if self.action_surface.manager.is_saving() {
            // A change the manager queued: it takes the answer.
            self.finish_manager_change(result);
            return;
        }
        if let Some(transfer) = result.transfer {
            self.finish_share(transfer);
            return;
        }
        let deleting = std::mem::take(&mut self.action_surface.editor.deleting);
        let starter = self.action_surface.editor.starter_return.take();
        match result.result {
            Ok(_) => {
                let saved = self.action_surface.editor.draft.take();
                let original = self.action_surface.editor.original.take();
                let quick = self.action_surface.editor.quick.take();
                self.action_surface.editor = Editor::default();
                if !self.renderer.command_palette.is_action_page() {
                    return;
                }
                if starter.is_none() && self.action_surface.manager.is_open() {
                    // The manager opened this editor, so it shows what happened.
                    self.manager_after_edit(saved, original, deleting);
                    return;
                }
                if let (Some(quick), Some(saved)) = (&quick, &saved) {
                    self.finish_quick_save(quick, saved);
                    return;
                }
                // Saved actions show only for the shell they are for and while
                // they are on, so say so instead of leaving the list without it.
                let current = self.current_action_context().shell;
                let hidden = saved.as_ref().filter(|_| !deleting).and_then(|saved| {
                    hidden_after_save(saved.enabled, &saved.shells, current)
                        .map(|reasons| (saved.display_name.clone(), reasons))
                });
                match (starter, hidden, saved) {
                    (Some((pack, action)), hidden, Some(saved)) => {
                        let mut line = starter_added_line(&saved.display_name);
                        if let Some((_, reasons)) = hidden {
                            line = format!("{line} {}", reasons.join(" "));
                        }
                        self.show_starter_pack_with(&pack, Some(line), Some(action));
                    }
                    (None, Some((name, reasons)), _) => {
                        self.renderer.command_palette.enter_action_page(
                            SAVED_PAGE_TITLE.into(),
                            saved_controls(&name, &reasons),
                        );
                        self.renderer.command_palette.focus_action_control(None);
                    }
                    _ => self.return_to_action_center(),
                }
            }
            Err(code) => {
                let editor = &mut self.action_surface.editor;
                if let Some((pack, _)) = starter {
                    // Nothing was kept of a starter that could not be saved:
                    // it is added again from its page.
                    let notice = format!("Not added. {}", code.advice());
                    *editor = Editor::default();
                    if self.renderer.command_palette.is_action_page() {
                        self.show_starter_pack_with(&pack, Some(notice), None);
                    }
                    return;
                }
                editor.confirming = false;
                editor.notice = if deleting {
                    format!(
                        "Not deleted. {} Go back and open it again to retry.",
                        code.advice()
                    )
                } else {
                    format!(
                        "Not saved. {} Your changes are kept here; Duplicate saves them as a copy.",
                        code.advice()
                    )
                };
                if self.renderer.command_palette.is_action_page() {
                    self.show_quick_action_editor();
                }
            }
        }
    }

    fn confirm_discard_action(&mut self) {
        let editor = &self.action_surface.editor;
        if editor.original.is_some() && editor.original == editor.draft {
            // Nothing was changed, so there is nothing to lose and nothing to ask.
            self.action_surface.editor = Editor::default();
            self.finish_flow();
            return;
        }
        self.action_surface.editor.confirming = true;
        self.renderer.command_palette.enter_action_page(
            "Discard this draft?".into(),
            vec![
                Control::new("editor", "Keep editing", "Esc"),
                Control::new(
                    "discard",
                    "Discard changes",
                    "Saved action stays unchanged",
                )
                .danger(),
            ],
        );
    }

    pub(super) fn leave_action_editor(&mut self) -> bool {
        if self.action_surface.state.inspecting_workflow {
            self.review_action_workflow();
            return true;
        }
        if self.renderer.command_palette.is_action_text() {
            self.action_surface.editor.field = None;
            if let Some(quick) = self.action_surface.editor.quick.take() {
                self.leave_quick_save(quick);
            } else {
                self.show_current_draft_page();
            }
            return true;
        }
        if !self.renderer.command_palette.is_action_page() {
            return false;
        }
        if self.action_surface.editor.pending.is_some() {
            return true;
        }
        if self.action_surface.editor.starter.is_some() {
            self.starter_up();
            return true;
        }
        if let Some(share) = &self.action_surface.editor.share {
            if matches!(share.view, ShareView::Menu(_)) {
                self.finish_flow();
            } else {
                self.show_share(ShareView::Menu(None));
            }
            return true;
        }
        if self.action_surface.editor.preview {
            self.action_surface.editor.preview = false;
            self.action_surface.editor.focus = Some(PREVIEW_CONTROL_ID.into());
            self.show_quick_action_editor();
            return true;
        }
        if self.action_surface.editor.table {
            let editor = &mut self.action_surface.editor;
            editor.table = false;
            editor.notice.clear();
            editor.focus = Some(TABLE_ROW_CONTROL_ID.into());
            self.show_quick_action_editor();
            return true;
        }
        if self.action_surface.editor.hosts {
            let editor = &mut self.action_surface.editor;
            editor.hosts = false;
            editor.notice.clear();
            editor.focus = Some(SSH_HOST_CONTROL_ID.into());
            self.show_quick_action_editor();
            return true;
        }
        if self.action_surface.editor.confirming {
            self.action_surface.editor.confirming = false;
            self.show_quick_action_editor();
            return true;
        }
        if self.action_surface.editor.step.take().is_some() {
            self.show_quick_action_editor();
        } else if self.action_surface.editor.draft.is_some() {
            self.confirm_discard_action();
        } else if !self.manager_escape() {
            self.return_to_action_center();
        }
        true
    }

    fn return_to_action_center(&mut self) {
        let parent = self.renderer.command_palette.take_menu_origin();
        let place = self.action_surface.place.take();
        self.open_action_center();
        self.renderer.command_palette.remember_menu_origin(parent);
        if let Some(place) = place {
            if !place.query.is_empty() {
                self.set_action_query(place.query);
            }
            self.action_surface.state.focus_action = Some(place.id);
        }
    }

    /// Opens the editor for the highlighted action, or the page that says how to
    /// change one that is not the person's own. Saving or leaving comes back here.
    fn edit_highlighted_action(&mut self) {
        let Some(id) = self.renderer.command_palette.get_selected_action_item_id() else {
            return;
        };
        if self
            .saved_action(&id)
            .is_some_and(|action| is_editable(&action))
        {
            self.keep_list_place(&id);
            self.load_action_editor(&id, false);
        } else {
            self.show_highlighted_action();
        }
    }

    /// Keeps the highlighted action at the top of the list, or lets it go back to
    /// its place. The highlight stays on it.
    fn pin_highlighted_action(&mut self) {
        let Some(id) = self.renderer.command_palette.get_selected_action_item_id() else {
            return;
        };
        if self.saved_action(&id).is_none() {
            let route = self.context_manager.current().route_id;
            self.renderer
                .session_footer
                .show_notice(route, NOT_PINNABLE_NOTICE.to_owned());
            return;
        }
        let runtime = &self.action_surface.runtime;
        runtime.set_pinned(&id, !runtime.is_pinned(&id));
        self.action_surface.state.focus_action = Some(id);
        self.submit_action_search(self.action_surface.state.search_query.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_returns_to_the_control_that_opened_it() {
        for (field, id) in [
            (Field::Name, "name"),
            (Field::Description, "description"),
            (Field::Command, "command"),
            (Field::Timeout, "timeout"),
            (Field::Executable, "executable"),
            (Field::Argument(3), "argument:3"),
            (Field::AddArgument, "add-argument"),
            (Field::BlankQuestion(2), "blank:2"),
            (Field::SampleValue(1), "try:1"),
            (Field::TableColumn(1), "column:1"),
            (Field::TableRequires, "table-requires"),
        ] {
            assert_eq!(field.control_id(), id);
        }
    }

    fn blanks_draft() -> QuickAction {
        let parsed = parse_command_with_blanks("kubectl logs {pod}").expect("parses");
        let (template, placeholders) = parsed.into_template(&[]);
        QuickAction {
            id: "t-1".into(),
            display_name: "Show logs".into(),
            description: String::new(),
            tags: vec![],
            scope: ActionScope::GlobalUser,
            shells: vec![ShellKind::Bash],
            template,
            placeholders,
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
    fn a_refused_save_highlights_the_row_that_fixes_it() {
        let focus = |action: &QuickAction| draft_problem(action, 0).and_then(|p| p.1);

        let mut action = blanks_draft();
        assert!(draft_problem(&action, 0).is_none(), "the fixture is valid");

        action.display_name.clear();
        assert_eq!(focus(&action), Some("name"));

        let mut action = blanks_draft();
        action.description = "d".repeat(MAX_STRING_BYTES + 1);
        assert_eq!(focus(&action), Some("description"));

        let mut action = blanks_draft();
        action.shells.clear();
        assert_eq!(focus(&action), Some("works-in"));

        let mut action = blanks_draft();
        if let ActionTemplate::TypedArgv { executable_id, .. } = &mut action.template {
            executable_id.clear();
        }
        assert_eq!(focus(&action), Some("command"));

        let mut action = blanks_draft();
        action.table_row = with_column(None, "unknown", "Name");
        let problem = draft_problem(&action, 0).expect("a stray column is refused");
        assert_eq!(problem.1, Some(TABLE_ROW_CONTROL_ID));
        assert!(problem.0.chars().count() <= 60, "{}", problem.0);
        assert!(!problem.0.contains("table_row"));
    }

    #[test]
    fn a_refused_raw_command_highlights_the_command_and_shell_rows() {
        let mut action = blanks_draft();
        action.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: String::new(),
        };
        assert_eq!(
            draft_problem(&action, 0).and_then(|problem| problem.1),
            Some("command")
        );
        action.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: "echo hi".into(),
        };
        action.shells = vec![ShellKind::Zsh];
        assert_eq!(
            draft_problem(&action, 0).and_then(|problem| problem.1),
            Some("shell")
        );
    }

    fn ssh_draft() -> QuickAction {
        QuickAction {
            id: "t-ssh".into(),
            display_name: "Connect to web-01".into(),
            template: ActionTemplate::SshHost {
                host: Some("saved-profile-3f9a".into()),
                remote_command: Some("uptime".into()),
            },
            placeholders: vec![],
            shells: EVERY_SHELL.to_vec(),
            risk: RiskClass::Mutating,
            ..blanks_draft()
        }
    }

    #[test]
    fn a_refused_shortcut_highlights_the_row_that_fixes_it() {
        let focus = |action: &QuickAction| draft_problem(action, 0).and_then(|p| p.1);
        assert!(
            draft_problem(&ssh_draft(), 0).is_none(),
            "the fixture is valid"
        );

        let mut action = ssh_draft();
        action.display_name.clear();
        assert_eq!(focus(&action), Some("name"));

        let mut action = ssh_draft();
        action.template = ActionTemplate::SshHost {
            host: Some("not a host".into()),
            remote_command: None,
        };
        let problem = draft_problem(&action, 0).expect("a stray host is refused");
        assert_eq!(problem.1, Some(SSH_HOST_CONTROL_ID));
        assert!(problem.0.chars().count() <= 60, "{}", problem.0);
        assert!(!problem.0.contains("not a host"));

        let mut action = ssh_draft();
        action.template = ActionTemplate::SshHost {
            host: None,
            remote_command: Some("uptime\nreboot".into()),
        };
        assert_eq!(focus(&action), Some("command"));

        let mut action = ssh_draft();
        action.shells.clear();
        assert_eq!(focus(&action), Some("works-in"));
    }

    #[test]
    fn a_starter_cannot_be_given_a_host_but_a_shortcut_can_be_edited() {
        for control in [
            SSH_HOST_CONTROL_ID,
            SSH_HOST_ASK_CONTROL_ID,
            "ssh-pick:saved-profile-3f9a",
        ] {
            assert!(changes_content(control), "{control}");
        }
        // Using a host from the list is not a change to a saved action.
        assert!(!changes_content("ssh-use:saved-profile-3f9a"));
    }

    #[test]
    fn the_host_pages_are_not_a_starter_page_or_an_import_page() {
        // The editor's page flags are independent, so leaving one page never
        // lands on another by accident.
        let editor = Editor::default();
        assert!(!editor.hosts && !editor.table && !editor.preview);
    }

    #[test]
    fn the_table_row_is_offered_only_where_it_can_be_saved() {
        let action = blanks_draft();
        assert!(offers_table_row(&action));

        let mut none = blanks_draft();
        none.placeholders.clear();
        assert!(!offers_table_row(&none), "nothing to fill");

        let mut starter = blanks_draft();
        starter.provenance = ActionProvenance::BuiltIn {
            pack_id: "p".into(),
            version: "1".into(),
        };
        assert!(!offers_table_row(&starter));

        let mut exact = blanks_draft();
        exact.execution = ExecutionMode::ExactLaunch;
        assert!(!offers_table_row(&exact));

        let mut raw = blanks_draft();
        raw.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: "echo".into(),
        };
        assert!(!offers_table_row(&raw));

        // Columns that exist can always be reached to be cleared.
        let mut bound = blanks_draft();
        bound.table_row = with_column(None, "pod", "Name");
        bound.placeholders.clear();
        assert!(offers_table_row(&bound));
    }

    #[test]
    fn a_starter_copy_refuses_every_control_that_changes_its_commands() {
        for control in [
            "name",
            "description",
            "command",
            "executable",
            "add-argument",
            "risk",
            "shell",
            "works-in",
            "add-step",
            "remove-step",
            "argument:2",
            "remove-argument:0",
            "blank:0",
            "step:1",
            "column:0",
            TABLE_ROW_CONTROL_ID,
            TABLE_REQUIRES_CONTROL_ID,
            TABLE_OFF_CONTROL_ID,
        ] {
            assert!(changes_content(control), "{control}");
        }
        // Turning it off, deleting it and copying it stay possible.
        for control in [
            "enabled",
            "duplicate",
            "save",
            "delete",
            "confirm-delete",
            "cancel-edit",
            "discard",
            "editor",
            BACK_TO_LIST_CONTROL_ID,
            "manage",
        ] {
            assert!(!changes_content(control), "{control}");
        }
    }

    #[test]
    fn a_notice_becomes_rows_that_each_fit_the_palette() {
        let notice = "Not saved. Another window changed your actions. Your changes are kept here; Duplicate saves them as a copy.";
        let rows = notice_rows(notice);
        assert!(rows.len() >= 2);
        assert!(rows.iter().all(|row| row.id.is_empty()));
        assert!(rows.iter().all(|row| row.label.chars().count() <= 60));
        let joined: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(joined.join(" "), notice);
        assert!(notice_rows("").is_empty());
    }
}
