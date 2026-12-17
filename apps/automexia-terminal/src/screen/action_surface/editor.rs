//! Visual editing composes the existing validated model and asynchronous store.
use super::*;
use crate::automexia::quick_actions::{
    resolve_transfer_path, ActionMutation, ImportPreview, TransferError, TransferReport,
    TransferRequest, DEFAULT_EXPORT_FILE_NAME,
};
use automexia_command_productivity::actions::{
    materialize_pack_action, validate_quick_actions, ActionProvenance, ActionScope,
    ActionTemplate, QuickActionDocument, QuickActionError, ValidationCode,
    WorkflowCompletion, WorkflowStep, WorkingDirectoryPolicy, MAX_WORKFLOW_STEPS,
    QUICK_ACTION_SCHEMA_VERSION, WORKFLOW_VERSION,
};
use automexia_ui_model::quick_actions::{
    blank_question_label, blanks_summary, command_with_blanks_line,
    create_choice_controls, export_done_controls, find_starter, help_controls,
    import_done_controls, import_review_controls, new_draft_hint,
    parse_command_with_blanks, preview_body, preview_controls, risk_hint, risk_label,
    sample_value, save_problem_message, share_menu_controls, shell_hint,
    starter_action_controls, starter_pack_controls, starter_review_controls,
    ExportSummary, ImportSummary, NewActionKind, PreviewInput,
    QuickActionControl as Control, BACK_TO_LIST_CONTROL_ID, BLANK_QUESTION_PREFIX,
    CREATE_BLANKS_CONTROL_ID, CREATE_COMMAND_CONTROL_ID, CREATE_PAGE_TITLE,
    CREATE_STEPS_CONTROL_ID, HELP_CONTROL_ID, HELP_PAGE_TITLE, PREVIEW_CONTROL_ID,
    PREVIEW_PAGE_TITLE, SAMPLE_VALUE_PREFIX, SHARE_APPLY_CONTROL_ID, SHARE_CONTROL_ID,
    SHARE_EXPORT_CONTROL_ID, SHARE_IMPORT_CONTROL_ID, SHARE_MENU_CONTROL_ID,
    SHARE_PAGE_TITLE, SHARE_REPLACE_CONTROL_ID, STARTERS_CONTROL_ID, STARTERS_PAGE_TITLE,
    STARTER_ACTION_PREFIX, STARTER_ADD_PREFIX, STARTER_PACK_PREFIX,
    STARTER_UP_CONTROL_ID,
};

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
pub(super) fn shell_label(shell: ShellKind) -> &'static str {
    match shell {
        ShellKind::Powershell => "PowerShell",
        ShellKind::Cmd => "CMD",
        ShellKind::Bash => "Bash",
        ShellKind::Zsh => "Zsh",
        ShellKind::Fish => "Fish",
    }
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
        (save_problem_message(&error), None)
    })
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
            self.show_quick_action_editor();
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
        match control {
            HELP_CONTROL_ID => self.show_quick_action_help(),
            BACK_TO_LIST_CONTROL_ID => self.return_to_action_center(),
            STARTERS_CONTROL_ID => self.show_starter_packs(),
            STARTER_UP_CONTROL_ID => self.starter_up(),
            "new-action" => self.show_create_choices(),
            CREATE_COMMAND_CONTROL_ID => self.new_quick_action(NewActionKind::Command),
            CREATE_BLANKS_CONTROL_ID => self.new_quick_action(NewActionKind::Blanks),
            CREATE_STEPS_CONTROL_ID | "new-workflow" => {
                self.new_quick_action(NewActionKind::Steps)
            }
            "manage" => self.manage_quick_actions(),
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
                            "Permanent after save",
                        ),
                    ],
                );
            }
            "confirm-delete" => self.save_quick_action(true),
            "discard" => {
                self.action_surface.editor = Editor::default();
                self.return_to_action_center();
            }
            "cancel-edit" => self.confirm_discard_action(),
            "editor" => {
                let editor = &mut self.action_surface.editor;
                if editor.preview {
                    editor.focus = Some(PREVIEW_CONTROL_ID.into());
                }
                editor.confirming = false;
                editor.preview = false;
                editor.step = None;
                self.show_quick_action_editor();
            }
            PREVIEW_CONTROL_ID => self.show_preview(),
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
                    self.action_surface.editor.existing = false;
                    self.action_surface.editor.step = None;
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
                    .strip_prefix(BLANK_QUESTION_PREFIX)
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    self.edit_action_field(Field::BlankQuestion(index));
                } else if let Some(id) = control.strip_prefix(STARTER_PACK_PREFIX) {
                    self.show_starter_pack(id);
                } else if let Some(id) = control.strip_prefix(STARTER_ACTION_PREFIX) {
                    self.show_starter_review(id);
                } else if let Some(id) = control.strip_prefix(STARTER_ADD_PREFIX) {
                    self.add_starter(id);
                } else if let Some(id) = control.strip_prefix("edit:") {
                    self.load_action_editor(id);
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
    ) -> bool {
        use rio_window::keyboard::{Key, ModifiersState};
        let command = modifiers
            .intersects(ModifiersState::CONTROL | ModifiersState::SUPER)
            && !modifiers.alt_key();
        let Key::Character(value) = key else {
            return false;
        };
        if command
            && value.eq_ignore_ascii_case("a")
            && self.renderer.command_palette.is_action_text()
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
                    self.show_create_choices();
                }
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

    /// Asks what to make before opening an editor, so every kind of Quick Action
    /// is one step away and each is explained where it is chosen.
    fn show_create_choices(&mut self) {
        self.action_surface.editor = Editor::default();
        self.renderer
            .command_palette
            .enter_action_page(CREATE_PAGE_TITLE.into(), create_choice_controls());
        self.renderer.command_palette.focus_action_control(None);
    }

    fn new_quick_action(&mut self, kind: NewActionKind) {
        let workflow = kind == NewActionKind::Steps;
        let blanks = kind == NewActionKind::Blanks;
        let shell = self.current_action_context().shell;
        let revision = self
            .action_surface
            .runtime
            .service()
            .map_or(0, |s| s.snapshot().revision());
        self.action_surface.editor = Editor {
            revision,
            notice: new_draft_hint(kind).into(),
            draft: Some(QuickAction {
                id: fresh_id(),
                display_name: String::new(),
                description: String::new(),
                tags: vec![],
                scope: ActionScope::GlobalUser,
                shells: if blanks {
                    EVERY_SHELL.to_vec()
                } else {
                    vec![shell]
                },
                template: if workflow {
                    ActionTemplate::Workflow {
                        version: WORKFLOW_VERSION,
                        steps: vec![WorkflowStep {
                            command: String::new(),
                            shell,
                            completion: WorkflowCompletion::Success,
                            timeout_seconds: 300,
                        }],
                    }
                } else if blanks {
                    ActionTemplate::TypedArgv {
                        executable_id: String::new(),
                        arguments: vec![],
                    }
                } else {
                    ActionTemplate::RawInsertOnly {
                        shell,
                        text: String::new(),
                    }
                },
                placeholders: vec![],
                working_directory_policy: WorkingDirectoryPolicy::Inherit,
                risk: RiskClass::Mutating,
                execution: if workflow {
                    ExecutionMode::RunWorkflow
                } else {
                    ExecutionMode::Insert
                },
                provenance: ActionProvenance::User,
                enabled: true,
                alias_projection: None,
                table_row: None,
            }),
            ..Editor::default()
        };
        if blanks {
            // A command with blanks is nothing without its command, so ask for it
            // first. Escape leaves a draft that still shows what is missing.
            self.edit_action_field(Field::Command);
        } else {
            self.show_quick_action_editor();
        }
    }

    fn load_action_editor(&mut self, id: &str) {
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
        let user_owned = matches!(
            action.provenance,
            ActionProvenance::User | ActionProvenance::Imported { .. }
        );
        self.action_surface.editor = Editor {
            revision: snapshot.revision(),
            draft: Some(action),
            existing: true,
            ..Editor::default()
        };
        if !user_owned {
            self.quick_action_control("duplicate");
        } else {
            self.show_quick_action_editor();
        }
    }

    fn manage_quick_actions(&mut self) {
        let mut controls = vec![
            Control::new("new-action", "New Quick Action", "Choose a kind"),
            Control::new("new-workflow", "New workflow", "Several steps"),
        ];
        if let Some(service) = self.action_surface.runtime.service() {
            controls.extend(service.snapshot().actions().document().actions.iter().map(
                |a| {
                    Control::new(
                        format!("edit:{}", a.id),
                        a.display_name.clone(),
                        if a.enabled {
                            "Edit / duplicate"
                        } else {
                            "Disabled · Edit / duplicate"
                        },
                    )
                },
            ));
        }
        self.renderer
            .command_palette
            .enter_action_page("Manage Quick Actions".into(), controls);
    }

    fn editing_workflow_step(&mut self) -> Option<&mut WorkflowStep> {
        let editor = &mut self.action_surface.editor;
        match &mut editor.draft.as_mut()?.template {
            ActionTemplate::Workflow { steps, .. } => steps.get_mut(editor.step?),
            _ => None,
        }
    }

    fn show_quick_action_editor(&mut self) {
        let editor = &mut self.action_surface.editor;
        let Some(action) = editor.draft.as_mut() else {
            self.manage_quick_actions();
            return;
        };
        if let ActionTemplate::Workflow { steps, .. } = &action.template {
            if let Some(step) = steps.first() {
                action.shells = vec![step.shell];
            }
        }
        let mut controls = Vec::new();
        if !editor.notice.is_empty() {
            controls.push(Control::new("", &editor.notice, ""));
        }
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
                Control::new("shell", "Shell", shell_label(step.shell)),
                Control::new(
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
                Control::new("remove-step", "Remove step", "Draft only"),
                Control::new("editor", "Back to workflow", "Esc"),
            ]);
        } else {
            editor.step = None;
            title = if matches!(action.template, ActionTemplate::Workflow { .. }) {
                "Edit workflow"
            } else {
                "Edit Quick Action"
            }
            .into();
            controls.extend([
                Control::new(
                    "name",
                    "Name",
                    if action.display_name.is_empty() {
                        "Required"
                    } else {
                        &action.display_name
                    },
                ),
                Control::new("description", "Description", &action.description),
            ]);
            match &action.template {
                ActionTemplate::RawInsertOnly { text, shell } => controls.extend([
                    Control::new(
                        "command",
                        "Command",
                        if text.is_empty() { "Required" } else { text },
                    ),
                    Control::new("shell", "Shell", shell_label(*shell)),
                ]),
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
                        controls.push(Control::new(
                            "works-in",
                            "Works in",
                            match action.shells.as_slice() {
                                [shell] => shell_label(*shell),
                                _ => "Every shell",
                            },
                        ));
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
            controls.extend([
                Control::new("risk", "Risk level", risk_label(risk(action.risk))),
                Control::new(
                    "enabled",
                    "Enabled",
                    if action.enabled { "On" } else { "Off" },
                ),
                Control::new(PREVIEW_CONTROL_ID, "Preview", "Nothing runs"),
                Control::new("save", "Save", "Ctrl+S"),
                Control::new("duplicate", "Duplicate", "Creates a separate draft"),
            ]);
            if editor.existing {
                controls.push(Control::new(
                    "delete",
                    "Delete saved action…",
                    "Confirmation required",
                ));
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
        if self.action_surface.editor.share.is_some() {
            self.show_share_page();
        } else if self.action_surface.editor.preview {
            self.show_preview();
        } else {
            self.show_quick_action_editor();
        }
    }

    /// The exact command a draft would insert for example values, and whether it
    /// can be saved yet. Nothing is run, saved or sent to the terminal.
    fn show_preview(&mut self) {
        let current = self.current_action_context().shell;
        let editor = &mut self.action_surface.editor;
        let Some(action) = editor.draft.clone() else {
            self.manage_quick_actions();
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
            ShareView::Import(preview) => import_review_controls(ImportSummary {
                actions: preview.imported_actions,
                existing: preview.conflicts.len(),
            }),
            ShareView::ImportDone(preview) => {
                import_done_controls(preview.imported_actions)
            }
            ShareView::ExportDone(preview) => export_done_controls(
                ExportSummary {
                    exported: preview.exported_actions,
                    not_shareable: preview.excluded_session_or_builtin,
                    tied_to_a_folder: preview.excluded_machine_paths,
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
                self.return_to_action_center();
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
        self.renderer
            .command_palette
            .focus_action_control(Some(BACK_TO_LIST_CONTROL_ID));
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
        let Some(pack) = automexia_command_productivity::actions::builtin_pack(pack_id)
        else {
            self.show_starter_packs();
            return;
        };
        self.action_surface.editor.starter = Some(StarterView::Pack(pack.id.clone()));
        let saved = self.saved_action_ids();
        self.renderer.command_palette.enter_action_page(
            pack.display_name.clone(),
            starter_action_controls(pack, &|id| saved.contains(id)),
        );
        self.renderer.command_palette.focus_action_control(None);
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
            Some(StarterView::Packs) | None => self.return_to_action_center(),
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
        // A failed save lands in the ordinary editor with the draft retained.
        self.action_surface.editor = Editor {
            revision,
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
            Field::ExportPath | Field::ImportPath => return,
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
            Field::ExportPath | Field::ImportPath => {}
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
                self.renderer.command_palette.enter_action_page(
                    "Saving Quick Actions…".into(),
                    vec![Control::new("", "Saving…", "Please wait")],
                );
            }
            Err(error) => {
                editor.notice = error.into();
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
        if let Some(transfer) = result.transfer {
            self.finish_share(transfer);
            return;
        }
        match result.result {
            Ok(_) => {
                self.action_surface.editor = Editor::default();
                if self.renderer.command_palette.is_action_page() {
                    self.return_to_action_center();
                }
            }
            Err(_) => {
                self.action_surface.editor.notice = "Save failed or another window changed the actions. Draft retained: Duplicate to save a copy, or discard and reopen.".into();
                if self.renderer.command_palette.is_action_page() {
                    self.show_quick_action_editor();
                }
            }
        }
    }

    fn confirm_discard_action(&mut self) {
        self.action_surface.editor.confirming = true;
        self.renderer.command_palette.enter_action_page(
            "Discard this draft?".into(),
            vec![
                Control::new("editor", "Keep editing", "Esc"),
                Control::new(
                    "discard",
                    "Discard changes",
                    "Saved action stays unchanged",
                ),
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
            self.show_current_draft_page();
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
                self.return_to_action_center();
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
        if self.action_surface.editor.confirming {
            self.action_surface.editor.confirming = false;
            self.show_quick_action_editor();
            return true;
        }
        if self.action_surface.editor.step.take().is_some() {
            self.show_quick_action_editor();
        } else if self.action_surface.editor.draft.is_some() {
            self.confirm_discard_action();
        } else {
            self.return_to_action_center();
        }
        true
    }

    fn return_to_action_center(&mut self) {
        let parent = self.renderer.command_palette.take_menu_origin();
        self.open_action_center();
        self.renderer.command_palette.remember_menu_origin(parent);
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
        ] {
            assert_eq!(field.control_id(), id);
        }
    }
}
