//! Renderer-independent Quick Action list, review, and responsive semantics.

use automexia_command_productivity::actions::{
    QuickActionError, ValidationCode, ValidationError,
};

pub const MIN_ACTION_SURFACE_WIDTH: f32 = 280.0;
pub const COMPACT_ACTION_SURFACE_BREAKPOINT: f32 = 700.0;
pub const MAX_ACTION_ROWS: usize = 10;

/// A native palette control. An empty ID denotes explanatory, non-actionable text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickActionControl {
    pub id: String,
    pub label: String,
    pub detail: String,
}

impl QuickActionControl {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            detail: detail.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActionSurfaceLayout {
    Compact,
    Wide,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickActionRisk {
    ReadOnly,
    Mutating,
    Destructive,
    Privileged,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickActionMode {
    Insert,
    Copy,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickActionListItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub source: String,
    pub risk: QuickActionRisk,
    pub shadowed_count: usize,
    pub metadata_label: String,
    pub accessibility_label: String,
    pub provider_context: bool,
}

impl QuickActionListItem {
    pub fn new(
        id: String,
        name: String,
        description: String,
        source: String,
        risk: QuickActionRisk,
        shadowed_count: usize,
    ) -> Self {
        let risk_name = risk_label(risk);
        let conflict = if shadowed_count == 0 {
            String::new()
        } else {
            format!(", shadows {shadowed_count} lower-priority definition(s)")
        };
        let visible_conflict = if shadowed_count == 0 {
            String::new()
        } else {
            format!(" · {shadowed_count} conflict(s)")
        };
        Self {
            accessibility_label: format!(
                "{name}, {risk_name} risk, source {source}{conflict}"
            ),
            metadata_label: format!("{risk_name} · {source}{visible_conflict}"),
            id,
            name,
            description,
            source,
            risk,
            shadowed_count,
            provider_context: false,
        }
    }

    pub fn with_provider_context(mut self, label: String) -> Self {
        self.metadata_label = label.clone();
        self.accessibility_label.push_str(", provider context ");
        self.accessibility_label.push_str(&label);
        self.provider_context = true;
        self
    }
    pub fn with_health(mut self, health: &'static str) -> Self {
        self.metadata_label.push_str(" · ");
        self.metadata_label.push_str(health);
        self.accessibility_label.push_str(", status ");
        self.accessibility_label.push_str(health);
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickActionReviewView {
    pub action_id: String,
    pub title: String,
    pub command_preview: String,
    pub command_context_label: String,
    pub risk_label: &'static str,
    pub risk: QuickActionRisk,
    pub primary_label: &'static str,
    pub copy_allowed: bool,
    pub requires_second_confirmation: bool,
    pub accessibility_label: String,
    pub provider_context: bool,
}

impl QuickActionReviewView {
    pub fn new(
        action_id: String,
        title: String,
        command_preview: String,
        risk: QuickActionRisk,
        mode: QuickActionMode,
    ) -> Self {
        let primary_label = match mode {
            QuickActionMode::Copy => "Copy command",
            QuickActionMode::Insert => "Insert without Enter",
            QuickActionMode::Unavailable => "Unavailable",
        };
        let risk_name = risk_label(risk);
        let requires_second_confirmation = matches!(
            risk,
            QuickActionRisk::Destructive | QuickActionRisk::Privileged
        );
        Self {
            action_id,
            title: title.clone(),
            command_preview,
            command_context_label: "Exact command".into(),
            risk_label: risk_name,
            risk,
            primary_label,
            copy_allowed: mode != QuickActionMode::Unavailable,
            requires_second_confirmation,
            accessibility_label: format!(
                "Review {title}, {risk_name} risk. {primary_label}. Command remains unexecuted."
            ),
            provider_context: false,
        }
    }

    pub fn with_provider_context(
        mut self,
        label: String,
        requires_production_confirmation: bool,
    ) -> Self {
        self.command_context_label = label.clone();
        self.accessibility_label.push_str(" Provider context ");
        self.accessibility_label.push_str(&label);
        self.accessibility_label.push('.');
        self.requires_second_confirmation |= requires_production_confirmation;
        self.provider_context = true;
        self
    }
}

pub fn action_surface_layout(logical_width: f32, text_scale: f32) -> ActionSurfaceLayout {
    let effective_width = logical_width / text_scale.max(1.0);
    if effective_width < COMPACT_ACTION_SURFACE_BREAKPOINT {
        ActionSurfaceLayout::Compact
    } else {
        ActionSurfaceLayout::Wide
    }
}

pub fn visible_action_rows(
    logical_height: f32,
    row_height: f32,
    text_scale: f32,
) -> usize {
    if !logical_height.is_finite()
        || !row_height.is_finite()
        || logical_height <= 0.0
        || row_height <= 0.0
    {
        return 1;
    }
    ((logical_height / (row_height * text_scale.max(1.0))).floor() as usize)
        .clamp(1, MAX_ACTION_ROWS)
}

pub const fn risk_label(risk: QuickActionRisk) -> &'static str {
    match risk {
        QuickActionRisk::ReadOnly => "Read-only",
        QuickActionRisk::Mutating => "Mutating",
        QuickActionRisk::Destructive => "Destructive",
        QuickActionRisk::Privileged => "Privileged",
    }
}

/// Longest guidance line this module promises to produce for ordinary input.
/// The palette elides anything longer, so tests hold the wording to this bound.
pub const MAX_GUIDANCE_LINE_CHARS: usize = 60;

/// Title of the in-app explanation page.
pub const HELP_PAGE_TITLE: &str = "How Quick Actions work";

/// Control identifier that opens the explanation page.
pub const HELP_CONTROL_ID: &str = "help";

/// Control identifier that leaves the explanation page.
pub const HELP_BACK_CONTROL_ID: &str = "help-back";

/// Why the list shows no actions. The wording differs because the next step
/// differs: a fresh install needs onboarding, a shell mismatch needs a hint, and
/// a search miss just needs a different search.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyListReason<'a> {
    /// A search or filter matched nothing.
    NoMatches,
    /// Nothing has ever been saved or enabled.
    NothingSaved,
    /// Actions exist, but none are written for the terminal's current shell.
    OtherShells { saved: usize, shell: &'a str },
}

/// Newline-separated notice lines for an empty list. The first line is the
/// headline; each further line is a short next step.
pub fn empty_list_notice(reason: EmptyListReason<'_>) -> String {
    match reason {
        EmptyListReason::NoMatches => "No matching Quick Actions".into(),
        EmptyListReason::NothingSaved => [
            "A Quick Action is a saved command you review before use.",
            "Choose New Quick Action to save your first one.",
            "Choose How Quick Actions work to learn more.",
        ]
        .join("\n"),
        EmptyListReason::OtherShells { saved, shell } => {
            let second = if saved == 1 {
                "1 saved for another shell; it shows only there.".to_owned()
            } else {
                format!("{saved} saved for other shells; they show only there.")
            };
            [
                format!("No saved actions for {shell}."),
                second,
                "Manage saved actions lists them all.".into(),
            ]
            .join("\n")
        }
    }
}

/// One sentence describing what a risk level means in practice.
pub const fn risk_hint(risk: QuickActionRisk) -> &'static str {
    match risk {
        QuickActionRisk::ReadOnly => "Read-only: only shows information.",
        QuickActionRisk::Mutating => "Mutating: changes something. Review before Enter.",
        QuickActionRisk::Destructive => {
            "Destructive: can delete or overwrite. Asks twice."
        }
        QuickActionRisk::Privileged => "Privileged: needs elevated rights. Asks twice.",
    }
}

/// Explains why the shell choice matters, naming the selected shell.
pub fn shell_hint(shell: &str) -> String {
    format!("Shown only in {shell} terminals.")
}

/// First hint shown on a brand-new draft.
pub const fn new_draft_hint(workflow: bool) -> &'static str {
    if workflow {
        "Name it, add steps, then Save. You approve Run later."
    } else {
        "Name it, add the command, then Save. Saving never runs it."
    }
}

/// Rows for the in-app explanation page. Rows with an empty identifier are
/// explanatory text; the last row returns to the list.
pub fn help_controls() -> Vec<QuickActionControl> {
    let text = |label: &str, detail: &str| QuickActionControl::new("", label, detail);
    vec![
        text("A Quick Action is a saved command", "You choose when"),
        text("Pick one to see the exact command first", "Review"),
        text(
            "Insert without Enter puts it on your prompt",
            "You press Enter",
        ),
        text("Copy puts the command on the clipboard", ""),
        text("Destructive and privileged ask twice", ""),
        text("A workflow runs several steps in order", "Review, then Run"),
        text("Actions show only in terminals using their shell", ""),
        text("Saved in actions/actions.toml in your config folder", ""),
        QuickActionControl::new(HELP_BACK_CONTROL_ID, "Back to Quick Actions", "Esc"),
    ]
}

/// A short, actionable sentence for a rejected save. The validator's stable
/// code stays available to scripts; people get the field and what to do.
pub fn save_problem_message(error: &QuickActionError) -> String {
    match error {
        QuickActionError::Validation(problem) => validation_message(problem),
        QuickActionError::SourceTooLarge { .. } => {
            "Too much saved text. Remove some actions or steps.".into()
        }
        QuickActionError::Decode(_) | QuickActionError::Encode(_) => {
            "These details cannot be saved. Check each field.".into()
        }
    }
}

fn validation_message(problem: &ValidationError) -> String {
    let field = field_label(problem.field);
    match problem.code {
        ValidationCode::EmptyText => format!("{field} is empty. Fill it in, then Save."),
        ValidationCode::StringTooLong => format!("{field} is too long. Shorten it."),
        ValidationCode::InvalidExecutableId => {
            "Executable must be a name like git, not a path.".into()
        }
        ValidationCode::MissingPlaceholder => {
            "An argument uses a parameter that is not defined.".into()
        }
        ValidationCode::TooManyArguments => "Too many arguments. Remove some.".into(),
        ValidationCode::RawInsertShellMismatch => {
            "The command and the action use different shells.".into()
        }
        ValidationCode::EmptyShellSet => "Choose a shell for this action.".into(),
        ValidationCode::UnsafeText if problem.field == "template.text" => {
            if problem.detail.contains("one line") {
                "A saved command is one line. Use a workflow for several.".into()
            } else {
                format!("{field} has a hidden control character. Remove it.")
            }
        }
        ValidationCode::UnsafeText if problem.field == "template.steps" => {
            workflow_step_message(&problem.detail)
        }
        ValidationCode::UnsafeText
            if problem.field == "template" && problem.detail.starts_with("workflow") =>
        {
            "A workflow needs at least one step.".into()
        }
        ValidationCode::UnsafeText if problem.detail.contains("control") => {
            format!("{field} has a hidden control character. Remove it.")
        }
        _ => format!("{field}: {}", problem.detail),
    }
}

fn workflow_step_message(detail: &str) -> String {
    if detail.contains("timeout") {
        "A step timeout must be 1 to 3600 seconds.".into()
    } else if detail.contains("steps") && detail.contains("between 1 and") {
        "A workflow needs 1 to 32 steps.".into()
    } else if detail.contains("command line") {
        "A workflow step has no command. Add one or remove it.".into()
    } else {
        format!("Workflow steps: {detail}")
    }
}

fn field_label(field: &str) -> &'static str {
    match field {
        "display_name" => "Name",
        "description" => "Description",
        "template.text" => "Command",
        "template.steps" => "Workflow steps",
        "template.executable_id" => "Executable",
        "template.arguments" | "template.arguments.value" | "template.arguments.name" => {
            "Arguments"
        }
        "placeholders"
        | "placeholders.name"
        | "placeholders.prompt"
        | "placeholders.default" => "Parameters",
        "tags" => "Tags",
        "shells" | "template.shell" => "Shell",
        "working_directory_policy.path" => "Directory",
        "id" => "Identifier",
        _ => "This action",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accessible_row_names_risk_source_and_conflict_without_color() {
        let item = QuickActionListItem::new(
            "test.action".into(),
            "Inspect cluster".into(),
            "Read current state".into(),
            "User".into(),
            QuickActionRisk::Mutating,
            1,
        );
        assert_eq!(item.accessibility_label, "Inspect cluster, Mutating risk, source User, shadows 1 lower-priority definition(s)");
        assert_eq!(item.metadata_label, "Mutating · User · 1 conflict(s)");
        let stale = item.with_health("Last-known-good");
        assert!(stale.metadata_label.ends_with(" · Last-known-good"));
        assert!(stale
            .accessibility_label
            .ends_with(", status Last-known-good"));
    }

    #[test]
    fn provider_context_is_concise_visible_accessible_and_production_confirmed() {
        let item = QuickActionListItem::new(
            "provider.aws.identity".into(),
            "Show AWS identity".into(),
            "Inspect identity".into(),
            "Environment capsule".into(),
            QuickActionRisk::ReadOnly,
            0,
        )
        .with_provider_context(
            "AWS · Account 123456789012 · Current · Production".into(),
        );
        assert!(item.provider_context);
        assert_eq!(
            item.metadata_label,
            "AWS · Account 123456789012 · Current · Production"
        );
        assert!(item.accessibility_label.contains("Read-only risk"));
        assert!(item.accessibility_label.contains("provider context AWS"));

        let review = QuickActionReviewView::new(
            item.id,
            item.name,
            "aws sts get-caller-identity".into(),
            QuickActionRisk::ReadOnly,
            QuickActionMode::Insert,
        )
        .with_provider_context(item.metadata_label, true);
        assert!(review.provider_context);
        assert!(review.requires_second_confirmation);
        assert_eq!(review.primary_label, "Insert without Enter");
        assert!(review.accessibility_label.contains("Production"));
    }

    #[test]
    fn responsive_layout_drills_in_instead_of_shrinking_text() {
        assert_eq!(
            action_surface_layout(1_200.0, 1.0),
            ActionSurfaceLayout::Wide
        );
        assert_eq!(
            action_surface_layout(1_200.0, 4.0),
            ActionSurfaceLayout::Compact
        );
        assert_eq!(visible_action_rows(120.0, 44.0, 4.0), 1);
        assert_eq!(visible_action_rows(2_000.0, 44.0, 1.0), MAX_ACTION_ROWS);
    }

    #[test]
    fn destructive_review_never_looks_like_direct_execution() {
        let view = QuickActionReviewView::new(
            "danger.action".into(),
            "Danger".into(),
            "tool 'target'".into(),
            QuickActionRisk::Destructive,
            QuickActionMode::Insert,
        );
        assert!(view.requires_second_confirmation);
        assert_eq!(view.primary_label, "Insert without Enter");
        assert!(view.accessibility_label.contains("remains unexecuted"));
    }
}

#[cfg(test)]
mod guidance_tests {
    use super::*;
    use automexia_command_productivity::actions::{
        validate_quick_actions, ActionProvenance, ActionScope, ActionTemplate,
        ExecutionMode, QuickAction, QuickActionDocument, RiskClass, ShellKind,
        WorkflowCompletion, WorkflowStep, WorkingDirectoryPolicy,
        QUICK_ACTION_SCHEMA_VERSION, WORKFLOW_VERSION,
    };

    fn draft() -> QuickAction {
        QuickAction {
            id: "action-1-1".into(),
            display_name: "Show status".into(),
            description: String::new(),
            tags: vec![],
            scope: ActionScope::GlobalUser,
            shells: vec![ShellKind::Bash],
            template: ActionTemplate::RawInsertOnly {
                shell: ShellKind::Bash,
                text: "echo ready".into(),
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

    fn rejection(action: QuickAction) -> String {
        let error = validate_quick_actions(QuickActionDocument {
            schema_version: QUICK_ACTION_SCHEMA_VERSION,
            revision: 0,
            actions: vec![action],
        })
        .expect_err("fixture must be rejected");
        save_problem_message(&error)
    }

    fn workflow(command: &str, timeout_seconds: u32) -> QuickAction {
        let mut action = draft();
        action.template = ActionTemplate::Workflow {
            version: WORKFLOW_VERSION,
            steps: vec![WorkflowStep {
                command: command.into(),
                shell: ShellKind::Bash,
                completion: WorkflowCompletion::Success,
                timeout_seconds,
            }],
        };
        action.execution = ExecutionMode::RunWorkflow;
        action
    }

    #[test]
    fn fixture_drafts_are_valid_so_each_rejection_below_is_deliberate() {
        let mut second = workflow("echo ready", 30);
        second.id = "action-2-1".into();
        validate_quick_actions(QuickActionDocument {
            schema_version: QUICK_ACTION_SCHEMA_VERSION,
            revision: 0,
            actions: vec![draft(), second],
        })
        .expect("distinct valid drafts are accepted");
    }

    #[test]
    fn save_errors_name_the_field_and_the_fix_not_a_code() {
        let mut no_name = draft();
        no_name.display_name = "  ".into();
        assert_eq!(rejection(no_name), "Name is empty. Fill it in, then Save.");

        let mut no_command = draft();
        no_command.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: String::new(),
        };
        assert_eq!(
            rejection(no_command),
            "Command is empty. Fill it in, then Save."
        );

        let mut multi_line = draft();
        multi_line.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: "echo one\necho two".into(),
        };
        assert_eq!(
            rejection(multi_line),
            "A saved command is one line. Use a workflow for several."
        );

        let mut long_description = draft();
        long_description.description = "x".repeat(5_000);
        assert_eq!(
            rejection(long_description),
            "Description is too long. Shorten it."
        );
    }

    #[test]
    fn workflow_problems_are_specific_and_short() {
        assert_eq!(
            rejection(workflow("  ", 30)),
            "A workflow step has no command. Add one or remove it."
        );
        assert_eq!(
            rejection(workflow("echo ready", 0)),
            "A step timeout must be 1 to 3600 seconds."
        );
        let mut empty = workflow("echo ready", 30);
        empty.template = ActionTemplate::Workflow {
            version: WORKFLOW_VERSION,
            steps: vec![],
        };
        assert_eq!(rejection(empty), "A workflow needs at least one step.");
    }

    #[test]
    fn unknown_fields_fall_back_to_the_validators_own_sentence() {
        let message = validation_message(&ValidationError {
            code: ValidationCode::AliasScopeDenied,
            action_id: None,
            field: "alias_projection",
            detail: "aliases need a user scope".into(),
        });
        assert_eq!(message, "This action: aliases need a user scope");
    }

    #[test]
    fn guidance_lines_fit_a_single_palette_row() {
        let lines: Vec<String> = [
            empty_list_notice(EmptyListReason::NoMatches),
            empty_list_notice(EmptyListReason::NothingSaved),
            empty_list_notice(EmptyListReason::OtherShells {
                saved: 999,
                shell: "PowerShell",
            }),
            empty_list_notice(EmptyListReason::OtherShells {
                saved: 1,
                shell: "PowerShell",
            }),
            new_draft_hint(false).into(),
            new_draft_hint(true).into(),
            shell_hint("PowerShell"),
            risk_hint(QuickActionRisk::ReadOnly).into(),
            risk_hint(QuickActionRisk::Mutating).into(),
            risk_hint(QuickActionRisk::Destructive).into(),
            risk_hint(QuickActionRisk::Privileged).into(),
        ]
        .into_iter()
        .flat_map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
        .chain(help_controls().into_iter().map(|row| row.label))
        .collect();
        for line in lines {
            assert!(
                line.chars().count() <= MAX_GUIDANCE_LINE_CHARS,
                "{line:?} is {} characters",
                line.chars().count()
            );
        }
    }

    #[test]
    fn empty_list_wording_matches_the_reason() {
        assert_eq!(
            empty_list_notice(EmptyListReason::NoMatches),
            "No matching Quick Actions"
        );
        let first_run = empty_list_notice(EmptyListReason::NothingSaved);
        assert!(first_run.lines().next().unwrap().contains("saved command"));
        assert!(first_run.contains("New Quick Action"));
        assert!(first_run.contains("How Quick Actions work"));

        let one = empty_list_notice(EmptyListReason::OtherShells {
            saved: 1,
            shell: "Bash",
        });
        assert_eq!(
            one,
            "No saved actions for Bash.\n1 saved for another shell; it shows only there.\nManage saved actions lists them all."
        );
        let many = empty_list_notice(EmptyListReason::OtherShells {
            saved: 3,
            shell: "Zsh",
        });
        assert!(many.contains("3 saved for other shells; they show only there."));
    }

    #[test]
    fn help_page_is_text_followed_by_one_way_back() {
        let rows = help_controls();
        let (back, text) = rows.split_last().expect("help page has rows");
        assert_eq!(back.id, HELP_BACK_CONTROL_ID);
        assert!(text.iter().all(|row| row.id.is_empty()));
        assert!(text.len() >= 6);
    }

    #[test]
    fn risk_hints_never_read_as_execution() {
        for risk in [
            QuickActionRisk::ReadOnly,
            QuickActionRisk::Mutating,
            QuickActionRisk::Destructive,
            QuickActionRisk::Privileged,
        ] {
            let hint = risk_hint(risk);
            assert!(hint.starts_with(risk_label(risk)), "{hint}");
            assert!(!hint.to_lowercase().contains("runs "), "{hint}");
        }
    }
}
