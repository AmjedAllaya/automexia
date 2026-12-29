//! Renderer-independent Quick Action list, review, and responsive semantics.

use automexia_command_productivity::actions::{
    builtin_packs, expand_for_shell, expand_ssh_host, normalize_column_name,
    ActionProvenance, ActionTemplate, ArgumentToken, ColumnBinding, ExpansionError,
    PackAction, PackManifest, Placeholder, PlaceholderBindings, PlaceholderSensitivity,
    QuickAction, QuickActionError, ResolvedSshHost, RiskClass, ShellKind,
    TableRowBinding, ValidationCode, ValidationError, MAX_ARGUMENTS_PER_ACTION,
    MAX_PLACEHOLDERS_PER_ACTION, MAX_TABLE_COLUMN_NAME_BYTES, MAX_TABLE_REQUIRED_COLUMNS,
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
    pub style: RowStyle,
}

/// How a row reads, so a person can tell at a glance what can be clicked. A row
/// without an identifier is never interactive: it is drawn as text, never
/// highlighted and never takes the keyboard focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowStyle {
    /// Something that can be chosen.
    Button,
    /// The main thing to do on the page.
    Primary,
    /// A choice that removes something.
    Danger,
    /// The label of a group of rows.
    Heading,
    /// An explanation or a property of the thing on the page.
    Text,
    /// A command exactly as it is typed.
    Code,
}

impl QuickActionControl {
    pub fn new(
        id: impl Into<String>,
        label: impl Into<String>,
        detail: impl Into<String>,
    ) -> Self {
        let id = id.into();
        let style = if id.is_empty() {
            RowStyle::Text
        } else {
            RowStyle::Button
        };
        Self {
            id,
            label: label.into(),
            detail: detail.into(),
            style,
        }
    }

    /// The label above a group of rows.
    pub fn heading(label: impl Into<String>) -> Self {
        Self {
            style: RowStyle::Heading,
            ..Self::new("", label, "")
        }
    }

    /// A line of a command.
    pub fn code(label: impl Into<String>) -> Self {
        Self {
            style: RowStyle::Code,
            ..Self::new("", label, "")
        }
    }

    /// Marks the main choice of a page.
    pub fn primary(mut self) -> Self {
        self.style = RowStyle::Primary;
        self
    }

    /// Marks a choice that removes something.
    pub fn danger(mut self) -> Self {
        self.style = RowStyle::Danger;
        self
    }

    /// Whether choosing the row does anything.
    pub fn is_interactive(&self) -> bool {
        !self.id.is_empty()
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
    /// Whether the row opens a saved SSH host, so it can be told apart at a glance.
    pub ssh_host: bool,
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
                "{name}, {risk_name}, source {source}{conflict}"
            ),
            metadata_label: format!("{risk_name} · {source}{visible_conflict}"),
            id,
            name,
            description,
            source,
            risk,
            shadowed_count,
            provider_context: false,
            ssh_host: false,
        }
    }

    /// Marks the row as a shortcut to an SSH host. `summary` says which: the
    /// host's name as the SSH manager shows it, or why there is none to show.
    pub fn with_ssh_host(mut self, summary: &str) -> Self {
        let risk_name = risk_label(self.risk);
        let (conflict, visible_conflict) = if self.shadowed_count == 0 {
            (String::new(), String::new())
        } else {
            (
                format!(
                    ", shadows {} lower-priority definition(s)",
                    self.shadowed_count
                ),
                format!(" · {} conflict(s)", self.shadowed_count),
            )
        };
        self.metadata_label = format!("{risk_name} · SSH · {summary}{visible_conflict}");
        self.accessibility_label = format!(
            "{}, {risk_name}, SSH shortcut, {summary}{conflict}",
            self.name
        );
        self.ssh_host = true;
        self
    }

    /// Shows what the action types, since that is what tells saved actions
    /// apart. A risk worth a warning, or a workspace origin, stays in front.
    pub fn with_command(mut self, command: &str) -> Self {
        let mut parts = Vec::new();
        if matches!(
            self.risk,
            QuickActionRisk::Destructive | QuickActionRisk::Privileged
        ) {
            parts.push(risk_label(self.risk).to_owned());
        }
        if self.source == "Trusted workspace" {
            parts.push("Workspace".to_owned());
        }
        let mut lines = command.lines();
        let first: String = lines
            .next()
            .unwrap_or_default()
            .chars()
            .map(|character| {
                if character.is_control() {
                    ' '
                } else {
                    character
                }
            })
            .collect();
        if !first.is_empty() {
            let more = if lines.next().is_some() { " …" } else { "" };
            parts.push(format!("{first}{more}"));
        }
        if self.shadowed_count != 0 {
            parts.push(format!("{} conflict(s)", self.shadowed_count));
        }
        self.metadata_label = parts.join(" · ");
        self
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
    /// The exact command cut into display rows, or, when the action cannot be
    /// used, the reason cut into lines. The palette shows one row per line and
    /// elides what does not fit, so nothing to be read may stay in one long line.
    pub command_lines: Vec<String>,
    pub command_context_label: String,
    pub risk_label: &'static str,
    pub risk: QuickActionRisk,
    pub primary_label: &'static str,
    pub copy_allowed: bool,
    pub requires_second_confirmation: bool,
    pub accessibility_label: String,
    pub provider_context: bool,
    /// Whether the action is one the person saved, so it can be changed here.
    pub manageable: bool,
    /// Whether the person chose once and is being asked to choose again.
    pub confirming: bool,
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
            QuickActionMode::Insert => "Insert into terminal",
            QuickActionMode::Unavailable => "Unavailable",
        };
        let risk_name = risk_label(risk);
        let requires_second_confirmation = matches!(
            risk,
            QuickActionRisk::Destructive | QuickActionRisk::Privileged
        );
        let command_lines = if mode == QuickActionMode::Unavailable {
            wrap_guidance(&command_preview)
        } else {
            command_display_rows(&command_preview)
        };
        Self {
            action_id,
            title: title.clone(),
            command_preview,
            command_lines,
            command_context_label: "Exact command".into(),
            risk_label: risk_name,
            risk,
            primary_label,
            copy_allowed: mode != QuickActionMode::Unavailable,
            requires_second_confirmation,
            accessibility_label: format!(
                "Review {title}, {risk_name}. {primary_label}. Command remains unexecuted."
            ),
            provider_context: false,
            manageable: false,
            confirming: false,
        }
    }

    /// One line under the command saying what choosing the button does.
    pub fn guidance(&self) -> &'static str {
        if self.confirming {
            "This can change or delete data. Choose again to confirm."
        } else if self.requires_second_confirmation {
            "Check it carefully. You will be asked to confirm."
        } else if self.primary_label == "Copy command" {
            "Copies it to your clipboard. Nothing runs."
        } else {
            "Nothing runs until you press Enter yourself."
        }
    }

    /// Names the SSH host a shortcut opens, in the place the exact command is
    /// labelled, and asks for a second confirmation for a production host.
    pub fn with_ssh_host(mut self, host: &str, production: bool) -> Self {
        self.command_context_label = if production {
            format!("SSH · {host} · Production")
        } else {
            format!("SSH · {host}")
        };
        self.accessibility_label.push_str(" Opens the SSH host ");
        self.accessibility_label.push_str(host);
        self.accessibility_label.push_str(if production {
            ", marked production."
        } else {
            "."
        });
        self.requires_second_confirmation |= production;
        self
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
        QuickActionRisk::Mutating => "Changes things",
        QuickActionRisk::Destructive => "Can delete data",
        QuickActionRisk::Privileged => "Needs admin",
    }
}

/// Longest guidance line this module promises to produce for ordinary input.
/// The palette elides anything longer, so tests hold the wording to this bound.
pub const MAX_GUIDANCE_LINE_CHARS: usize = 60;

/// Width that wrapped text is cut to. It is a little narrower than
/// [`MAX_GUIDANCE_LINE_CHARS`] because a page long enough to scroll shows a
/// scrollbar, which takes the room of a few characters from every row.
pub const WRAP_GUIDANCE_CHARS: usize = 54;

/// Breaks `text` into lines of at most [`WRAP_GUIDANCE_CHARS`] characters at
/// word boundaries. The palette shows one line per row and elides what does not
/// fit, so a sentence that a person has to read must arrive as short lines.
/// Existing line breaks are kept, and a word longer than a line is cut.
pub fn wrap_guidance(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for paragraph in text.lines() {
        let mut current = String::new();
        for word in paragraph.split_whitespace() {
            let mut word = word;
            loop {
                let separator = usize::from(!current.is_empty());
                if current.chars().count() + separator + word.chars().count()
                    <= WRAP_GUIDANCE_CHARS
                {
                    if separator == 1 {
                        current.push(' ');
                    }
                    current.push_str(word);
                    break;
                }
                if !current.is_empty() {
                    lines.push(std::mem::take(&mut current));
                    continue;
                }
                // The word alone is longer than a line: cut it and go on.
                let cut = word
                    .char_indices()
                    .nth(WRAP_GUIDANCE_CHARS)
                    .map_or(word.len(), |(index, _)| index);
                lines.push(word[..cut].to_owned());
                word = &word[cut..];
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    lines
}

/// The whole command cut into rows of [`PREVIEW_ROW_CHARS`] characters, with no
/// character left out. The review of a command must show all of it: a person
/// who cannot read the end of a command cannot decide whether to use it. A cut
/// can fall inside a word, so a row never adds or drops a character.
pub fn command_display_rows(command: &str) -> Vec<String> {
    let chars: Vec<char> = command.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    chars
        .chunks(PREVIEW_ROW_CHARS)
        .map(|chunk| chunk.iter().collect())
        .collect()
}

/// What a pasted block becomes in a one-line field. A command copied from a page
/// or a terminal usually ends with a line break, and tabs are common, so those
/// are tidied instead of refusing the whole paste. Text of more than one line, or
/// with any other control character, is refused (`None`) because a saved command
/// and a value are one line.
pub fn single_line_paste(text: &str) -> Option<String> {
    let text = text.trim_matches(['\r', '\n']);
    if text.contains(['\r', '\n']) {
        return None;
    }
    let tidied: String = text
        .chars()
        .map(|character| if character == '\t' { ' ' } else { character })
        .collect();
    (!tidied.chars().any(char::is_control)).then_some(tidied)
}

/// Name of a shell as people write it.
pub const fn shell_name(shell: ShellKind) -> &'static str {
    match shell {
        ShellKind::Powershell => "PowerShell",
        ShellKind::Cmd => "CMD",
        ShellKind::Bash => "Bash",
        ShellKind::Zsh => "Zsh",
        ShellKind::Fish => "Fish",
    }
}

/// Title of the in-app explanation page.
pub const HELP_PAGE_TITLE: &str = "How Quick Actions work";

/// Control identifier that opens the explanation page.
pub const HELP_CONTROL_ID: &str = "help";

/// Control identifier that returns from a guidance page to the action list.
pub const BACK_TO_LIST_CONTROL_ID: &str = "back-to-list";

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
            "Save a command once, then use it with two clicks.",
            "Nothing runs until you press Enter yourself.",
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
                "Edit or delete actions lists them all.".into(),
            ]
            .join("\n")
        }
    }
}

/// One sentence describing what a risk level means in practice.
pub const fn risk_hint(risk: QuickActionRisk) -> &'static str {
    match risk {
        QuickActionRisk::ReadOnly => "Read-only: only shows information.",
        QuickActionRisk::Mutating => "Changes things: check it before you press Enter.",
        QuickActionRisk::Destructive => "Can delete data: it can overwrite. Asks twice.",
        QuickActionRisk::Privileged => "Needs admin: uses elevated rights. Asks twice.",
    }
}

/// Explains why the shell choice matters, naming the selected shell.
pub fn shell_hint(shell: &str) -> String {
    format!("Shown only in {shell} terminals.")
}

/// The kinds of Quick Action the guided "New" flow can start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewActionKind {
    /// One saved line, inserted as written.
    Command,
    /// A program with `{blank}` words that are asked for each time.
    Blanks,
    /// Several commands that run one after another after review.
    Steps,
    /// A shortcut to a host saved in the SSH manager.
    SshHost,
}

/// First hint shown on a brand-new draft.
pub const fn new_draft_hint(kind: NewActionKind) -> &'static str {
    match kind {
        NewActionKind::Command => "Name it, add the command, then Save. Nothing runs.",
        NewActionKind::Blanks => "Name it, then Save. Blanks are asked each time.",
        NewActionKind::Steps => "Name it, add steps, then Save. You approve Run later.",
        NewActionKind::SshHost => "Name it, then Save. Saving never connects.",
    }
}

/// Rows for the in-app explanation page. Rows with an empty identifier are
/// explanatory text; the last row returns to the list.
pub fn help_controls() -> Vec<QuickActionControl> {
    let text = |label: &str| QuickActionControl::new("", label, "");
    vec![
        QuickActionControl::heading("Use an action"),
        text("1. Pick an action from the list."),
        text("2. Check the command, then Insert into terminal."),
        text("3. Press Enter in the terminal to run it."),
        QuickActionControl::heading("Add an action"),
        text("Add ready-made actions, or make a new one."),
        text("A {blank} in a command is asked each time."),
        QuickActionControl::heading("Good to know"),
        text("Deleting data or using admin rights asks twice."),
        text("An action shows only in terminals using its shell."),
        text("Saved in actions/actions.toml in your config folder."),
        QuickActionControl::new(BACK_TO_LIST_CONTROL_ID, "Back to Quick Actions", "Esc"),
    ]
}

/// Control identifier that opens the starter library.
pub const STARTERS_CONTROL_ID: &str = "starters";

/// Title of the starter library page.
pub const STARTERS_PAGE_TITLE: &str = "Ready-made actions";

/// Prefix of a control that opens one pack of starter actions.
pub const STARTER_PACK_PREFIX: &str = "starter-pack:";

/// Prefix of a control that opens one starter action for review.
pub const STARTER_ACTION_PREFIX: &str = "starter-action:";

/// Prefix of the control that adds one starter action to the person's actions.
pub const STARTER_ADD_PREFIX: &str = "starter-add:";

/// Control identifier that goes up one level inside the starter library.
pub const STARTER_UP_CONTROL_ID: &str = "starter-up";

impl From<RiskClass> for QuickActionRisk {
    fn from(value: RiskClass) -> Self {
        match value {
            RiskClass::ReadOnly => Self::ReadOnly,
            RiskClass::Mutating => Self::Mutating,
            RiskClass::Destructive => Self::Destructive,
            RiskClass::Privileged => Self::Privileged,
        }
    }
}

/// Finds a reviewed starter action, and the pack that owns it, by action
/// identifier. The registry is static: no tool is probed and nothing is run.
pub fn find_starter(
    action_id: &str,
) -> Option<(&'static PackManifest, &'static PackAction)> {
    builtin_packs().iter().find_map(|pack| {
        pack.actions
            .iter()
            .find(|entry| entry.action.id == action_id)
            .map(|entry| (pack, entry))
    })
}

/// The command a starter would insert, shown before anything is saved.
/// Parameters appear as `<name>`; exact quoting is shown at review time.
pub fn starter_command_preview(entry: &PackAction) -> String {
    template_command_preview(&entry.action.template)
}

/// A template's command as words, with each parameter shown as `<name>`. It is
/// for reading a saved action; the exact, quoted command is built at review.
pub fn template_command_preview(template: &ActionTemplate) -> String {
    match template {
        ActionTemplate::TypedArgv {
            executable_id,
            arguments,
        } => std::iter::once(executable_id.clone())
            .chain(arguments.iter().map(|argument| match argument {
                ArgumentToken::Literal { value } => value.clone(),
                ArgumentToken::Placeholder { name } => format!("<{name}>"),
            }))
            .collect::<Vec<_>>()
            .join(" "),
        ActionTemplate::RawInsertOnly { text, .. } => text.clone(),
        ActionTemplate::SshHost { remote_command, .. } => match remote_command {
            Some(command) => format!("{SSH_HOST_WORDS} {command}"),
            None => SSH_HOST_WORDS.to_owned(),
        },
        ActionTemplate::Workflow { .. } => String::new(),
    }
}

/// How an SSH shortcut reads in words, before the saved host is looked up. The
/// host's own details are never kept in the action, so they cannot appear here.
pub const SSH_HOST_WORDS: &str = "ssh <saved host>";

/// What stands for the host in a preview, so the quoting of the rest is real.
const SSH_HOST_PLACEHOLDER: &str = "<saved host>";

fn plural_actions(count: usize) -> String {
    if count == 1 {
        "1 action".into()
    } else {
        format!("{count} actions")
    }
}

fn up_row(label: &str) -> QuickActionControl {
    QuickActionControl::new(STARTER_UP_CONTROL_ID, label, "Esc")
}

/// Rows for the page that lists every reviewed pack.
pub fn starter_pack_controls() -> Vec<QuickActionControl> {
    let mut rows = vec![QuickActionControl::new(
        "",
        "Ready-made commands. Adding one only saves it.",
        "",
    )];
    rows.extend(builtin_packs().iter().map(|pack| {
        QuickActionControl::new(
            format!("{STARTER_PACK_PREFIX}{}", pack.id),
            pack.display_name.clone(),
            plural_actions(pack.actions.len()),
        )
    }));
    rows.push(QuickActionControl::new(
        BACK_TO_LIST_CONTROL_ID,
        "Back to Quick Actions",
        "Esc",
    ));
    rows
}

/// Rows for one pack. `is_added` says whether the person already has an action.
pub fn starter_action_controls(
    pack: &PackManifest,
    is_added: &dyn Fn(&str) -> bool,
) -> Vec<QuickActionControl> {
    let mut rows = vec![QuickActionControl::new(
        "",
        format!("Uses the {} command in your terminal.", pack.executable_id),
        "",
    )];
    rows.extend(pack.actions.iter().map(|entry| {
        let detail = if is_added(&entry.action.id) {
            "Added"
        } else {
            risk_label(entry.action.risk.into())
        };
        QuickActionControl::new(
            format!("{STARTER_ACTION_PREFIX}{}", entry.action.id),
            entry.action.display_name.clone(),
            detail,
        )
    }));
    rows.push(up_row("Back to ready-made actions"));
    rows
}

/// Rows for reviewing one starter before adding it.
pub fn starter_review_controls(
    entry: &PackAction,
    already_added: bool,
) -> Vec<QuickActionControl> {
    let text = |label: String| QuickActionControl::new("", label, "");
    let mut rows: Vec<QuickActionControl> = wrap_guidance(&entry.action.description)
        .into_iter()
        .map(text)
        .collect();
    // The whole command is shown, because a row is cut at the palette's width.
    rows.push(QuickActionControl::heading("Command"));
    rows.extend(
        command_display_rows(&starter_command_preview(entry))
            .into_iter()
            .map(QuickActionControl::code),
    );
    rows.extend(
        wrap_guidance(risk_hint(entry.action.risk.into()))
            .into_iter()
            .map(text),
    );
    if !entry.action.placeholders.is_empty() {
        let names: Vec<&str> = entry
            .action
            .placeholders
            .iter()
            .map(|placeholder| placeholder.name.as_str())
            .collect();
        rows.push(text(format!("You are asked for: {}", names.join(", "))));
    }
    if already_added {
        rows.push(text("Already in your Quick Actions.".into()));
    } else {
        rows.push(
            QuickActionControl::new(
                format!("{STARTER_ADD_PREFIX}{}", entry.action.id),
                "Add to my Quick Actions",
                "Saves it; never runs it",
            )
            .primary(),
        );
    }
    rows.push(up_row("Back"));
    rows
}

/// Title of the page that asks what kind of Quick Action to make.
pub const CREATE_PAGE_TITLE: &str = "What do you want to make?";

/// Control that starts a single saved command.
pub const CREATE_COMMAND_CONTROL_ID: &str = "create-command";

/// Control that starts a command with `{blank}` words.
pub const CREATE_BLANKS_CONTROL_ID: &str = "create-blanks";

/// Control that starts a workflow of several steps.
pub const CREATE_STEPS_CONTROL_ID: &str = "create-steps";

/// Control that starts a shortcut to a saved SSH host.
pub const CREATE_SSH_CONTROL_ID: &str = "create-ssh";

/// Prefix of the control that edits the question asked for one blank.
pub const BLANK_QUESTION_PREFIX: &str = "blank:";

/// Rows for the page that asks what to make. Text rows explain; the options
/// start the matching editor, and the last row returns to the list. The
/// first option is the plain single command, so choosing New and pressing
/// Enter behaves as New always has.
pub fn create_choice_controls() -> Vec<QuickActionControl> {
    let text = |label: &str| QuickActionControl::new("", label, "");
    vec![
        text("Pick a kind. You review it before anything runs."),
        text("A {blank} is a value you are asked for each time."),
        QuickActionControl::new(
            CREATE_COMMAND_CONTROL_ID,
            "One command",
            "A line you type often",
        ),
        QuickActionControl::new(
            CREATE_BLANKS_CONTROL_ID,
            "Command with blanks",
            "Asks for values",
        ),
        QuickActionControl::new(CREATE_STEPS_CONTROL_ID, "Several steps", "Run in order"),
        QuickActionControl::new(
            CREATE_SSH_CONTROL_ID,
            "Connect to a saved host",
            "From the SSH manager",
        ),
        QuickActionControl::new(
            STARTERS_CONTROL_ID,
            "Start from a ready-made one",
            "Git, Docker…",
        ),
        QuickActionControl::new(BACK_TO_LIST_CONTROL_ID, "Back to Quick Actions", "Esc"),
    ]
}

/// Control in the editor that opens the host chooser.
pub const SSH_HOST_CONTROL_ID: &str = "ssh-host";

/// Prefix of the control that picks one saved host in the editor. The rest of the
/// identifier is the manager's own opaque identifier for the host.
pub const SSH_HOST_PICK_PREFIX: &str = "ssh-pick:";

/// Control that makes a shortcut ask for the host each time it is used.
pub const SSH_HOST_ASK_CONTROL_ID: &str = "ssh-ask";

/// Prefix of the control that picks the host while using a shortcut that asks.
pub const SSH_HOST_USE_PREFIX: &str = "ssh-use:";

/// Title of the page that picks a host for a shortcut being edited.
pub const SSH_HOST_PAGE_TITLE: &str = "Choose a host";

/// Title of the page that picks the host while using a shortcut that asks.
pub const SSH_HOST_USE_PAGE_TITLE: &str = "Connect to which host?";

/// Most hosts one page lists. Further hosts are counted, not listed.
pub const MAX_SSH_HOST_CHOICES: usize = 100;

/// How a shortcut names its host while it is being edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshHostSelection<'a> {
    /// The host is asked for each time.
    AskEachTime,
    /// The host with this identifier in the SSH manager.
    Host(&'a str),
}

/// A host saved in the SSH manager, as a person picks it. Only what is needed
/// to tell hosts apart is shown; the manager owns everything else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshHostChoice {
    /// The manager's opaque identifier, which a shortcut stores.
    pub id: String,
    pub name: String,
    /// The destination as the manager shows it.
    pub target: String,
    pub favorite: bool,
    /// Whether the manager marks the host as production.
    pub production: bool,
}

/// The short words under a host's name, most telling first. The destination
/// comes last because it is the longest and the first to be cut.
fn host_detail(host: &SshHostChoice, selected: bool) -> String {
    let mut parts = Vec::new();
    if selected {
        parts.push("Selected");
    }
    if host.production {
        parts.push("Production");
    }
    if host.favorite {
        parts.push("Favorite");
    }
    parts.push(host.target.as_str());
    parts.join(" · ")
}

fn host_rows(
    hosts: &[SshHostChoice],
    prefix: &str,
    selected: Option<&str>,
) -> Vec<QuickActionControl> {
    let mut rows: Vec<QuickActionControl> = hosts
        .iter()
        .take(MAX_SSH_HOST_CHOICES)
        .map(|host| {
            QuickActionControl::new(
                format!("{prefix}{}", host.id),
                &host.name,
                host_detail(host, selected == Some(host.id.as_str())),
            )
        })
        .collect();
    if hosts.len() > MAX_SSH_HOST_CHOICES {
        rows.push(QuickActionControl::new(
            "",
            format!(
                "Showing {MAX_SSH_HOST_CHOICES} of {} hosts. Favorites come first.",
                hosts.len()
            ),
            "",
        ));
    }
    rows
}

/// What to tell a person who has no saved hosts yet. Quick Actions never adds a
/// host, so the way to get one is the SSH manager.
fn no_hosts_rows() -> Vec<QuickActionControl> {
    let text = |label: &str| QuickActionControl::new("", label, "");
    vec![
        text("No hosts are saved yet."),
        text("Save one in the Connection Hub, under Saved."),
    ]
}

/// Rows for the page that picks the host of a shortcut being edited. `current`
/// is what the shortcut has now, so the page marks it, and says so when that
/// host is no longer saved.
pub fn ssh_host_editor_controls(
    hosts: &[SshHostChoice],
    current: SshHostSelection<'_>,
) -> Vec<QuickActionControl> {
    let text = |label: &str| QuickActionControl::new("", label, "");
    let selected = match current {
        SshHostSelection::Host(id) => Some(id),
        SshHostSelection::AskEachTime => None,
    };
    let mut rows = Vec::new();
    if hosts.is_empty() {
        rows.extend(no_hosts_rows());
    } else {
        rows.push(text("Hosts come from the Connection Hub."));
        rows.push(text("The shortcut keeps which host, not its address."));
    }
    if let Some(id) = selected {
        if !hosts.iter().any(|host| host.id == id) {
            rows.push(text("The chosen host is no longer saved. Pick another."));
        }
    }
    rows.extend(host_rows(hosts, SSH_HOST_PICK_PREFIX, selected));
    rows.push(QuickActionControl::new(
        SSH_HOST_ASK_CONTROL_ID,
        "Ask me each time",
        if current == SshHostSelection::AskEachTime {
            "Selected · pick when you use it"
        } else {
            "Pick when you use it"
        },
    ));
    rows.push(QuickActionControl::new("editor", "Back", "Esc"));
    rows
}

/// Rows for the page that asks which host a shortcut should open, while the
/// shortcut is being used. Nothing is sent to the terminal from here.
pub fn ssh_host_use_controls(hosts: &[SshHostChoice]) -> Vec<QuickActionControl> {
    let text = |label: &str| QuickActionControl::new("", label, "");
    let mut rows = Vec::new();
    if hosts.is_empty() {
        rows.extend(no_hosts_rows());
    } else {
        rows.push(text("Pick a host. You review the command next."));
        rows.extend(host_rows(hosts, SSH_HOST_USE_PREFIX, None));
    }
    rows.push(QuickActionControl::new(
        BACK_TO_LIST_CONTROL_ID,
        "Back to Quick Actions",
        "Esc",
    ));
    rows
}

/// Why a command with blanks cannot be used as written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlanksProblem {
    /// Nothing was typed.
    Empty,
    /// The first word is a blank, but it must be the program.
    ProgramIsBlank,
    /// The program is a path or has characters a program name cannot have.
    ProgramNotAName,
    /// A word has braces that do not form a valid `{name}`.
    BadBlank,
    /// A word uses shell syntax, which is passed as written and never expanded.
    ShellSyntax,
    /// More words than one action can hold.
    TooManyWords,
    /// More distinct blanks than one action can hold.
    TooManyBlanks,
}

impl BlanksProblem {
    /// One short sentence naming the problem and the fix.
    pub const fn message(self) -> &'static str {
        match self {
            Self::Empty => "Type a command first, like: git switch {branch}",
            Self::ProgramIsBlank => {
                "Start with the program, like git. Blanks come after."
            }
            Self::ProgramNotAName => {
                "A program is a name like git, not a path. Use One command."
            }
            Self::BadBlank => "Write a blank as its own word, like {branch}.",
            Self::ShellSyntax => "Quotes, pipes and $ are not expanded. Use One command.",
            Self::TooManyWords => "Too many words. Use a workflow for long commands.",
            Self::TooManyBlanks => "Too many blanks. Use 32 or fewer.",
        }
    }
}

/// A command written the way it is typed, with each `{name}` word a blank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandWithBlanks {
    pub executable: String,
    pub arguments: Vec<ArgumentToken>,
    /// Each distinct blank once, in the order it first appears.
    pub blanks: Vec<String>,
}

/// Characters a shell would act on if typed unquoted. A command with blanks
/// passes every word exactly as written, so these would silently do nothing
/// and are refused with a pointer to a single command instead.
fn is_shell_syntax(character: char) -> bool {
    matches!(
        character,
        '|' | '&' | ';' | '<' | '>' | '$' | '`' | '\'' | '"' | '\\' | '(' | ')'
    )
}

/// A portable program name, the form the saved action accepts: letters, digits
/// and `.`, `_`, `+`, `-`, starting with a letter or digit. A path such as
/// `./deploy.sh` would be refused when saving, so it is refused as soon as it is typed.
fn is_program_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.is_ascii()
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'+' | b'-')
        })
}

fn is_blank_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name.is_ascii()
        && name.as_bytes()[0].is_ascii_lowercase()
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase()
                || byte.is_ascii_digit()
                || matches!(byte, b'_' | b'-')
        })
}

/// Splits a typed command into a program, literal words and blanks. Words are
/// separated by whitespace and kept exactly, so nothing here is evaluated.
pub fn parse_command_with_blanks(line: &str) -> Result<CommandWithBlanks, BlanksProblem> {
    let mut words = line.split_whitespace();
    let Some(program) = words.next() else {
        return Err(BlanksProblem::Empty);
    };
    if program.contains(is_shell_syntax) {
        return Err(BlanksProblem::ShellSyntax);
    }
    if program.contains(['{', '}']) {
        return Err(BlanksProblem::ProgramIsBlank);
    }
    if !is_program_name(program) {
        return Err(BlanksProblem::ProgramNotAName);
    }
    let mut arguments = Vec::new();
    let mut blanks: Vec<String> = Vec::new();
    for word in words {
        if word.contains(is_shell_syntax) {
            return Err(BlanksProblem::ShellSyntax);
        }
        if word.contains(['{', '}']) {
            let name = word
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
                .filter(|name| is_blank_name(name))
                .ok_or(BlanksProblem::BadBlank)?;
            if !blanks.iter().any(|known| known == name) {
                if blanks.len() >= MAX_PLACEHOLDERS_PER_ACTION {
                    return Err(BlanksProblem::TooManyBlanks);
                }
                blanks.push(name.to_owned());
            }
            arguments.push(ArgumentToken::Placeholder {
                name: name.to_owned(),
            });
        } else {
            arguments.push(ArgumentToken::Literal {
                value: word.to_owned(),
            });
        }
        if arguments.len() > MAX_ARGUMENTS_PER_ACTION {
            return Err(BlanksProblem::TooManyWords);
        }
    }
    Ok(CommandWithBlanks {
        executable: program.to_owned(),
        arguments,
        blanks,
    })
}

impl CommandWithBlanks {
    /// The stored form: a typed template and one declared parameter per blank.
    /// A blank that already exists keeps its question, so editing the command
    /// never throws away wording the person wrote.
    pub fn into_template(
        self,
        existing: &[Placeholder],
    ) -> (ActionTemplate, Vec<Placeholder>) {
        let placeholders = self
            .blanks
            .iter()
            .map(|name| {
                existing
                    .iter()
                    .find(|known| &known.name == name)
                    .cloned()
                    .unwrap_or_else(|| Placeholder {
                        name: name.clone(),
                        prompt: format!("Enter {name}"),
                        sensitivity: PlaceholderSensitivity::Public,
                        required: true,
                        default: None,
                    })
            })
            .collect();
        (
            ActionTemplate::TypedArgv {
                executable_id: self.executable,
                arguments: self.arguments,
            },
            placeholders,
        )
    }
}

/// The command as it would be typed, with `{name}` for each blank, when every
/// word reads back unchanged. `None` means a word cannot be written on one line
/// (for example it contains a space), so the editor lists arguments one by one.
pub fn command_with_blanks_line(template: &ActionTemplate) -> Option<String> {
    let ActionTemplate::TypedArgv {
        executable_id,
        arguments,
    } = template
    else {
        return None;
    };
    if executable_id.is_empty() && arguments.is_empty() {
        return Some(String::new());
    }
    let plain = |word: &str| {
        !word.is_empty()
            && !word.contains(char::is_whitespace)
            && !word.contains(['{', '}'])
            && !word.contains(is_shell_syntax)
    };
    if !plain(executable_id) {
        return None;
    }
    let mut words = vec![executable_id.clone()];
    for argument in arguments {
        match argument {
            ArgumentToken::Literal { value } if plain(value) => words.push(value.clone()),
            ArgumentToken::Placeholder { name } => words.push(format!("{{{name}}}")),
            ArgumentToken::Literal { .. } => return None,
        }
    }
    Some(words.join(" "))
}

/// What an accepted command asks for, so the person sees the result of the
/// blanks they wrote (or did not write) before moving on.
pub fn blanks_summary(count: usize) -> String {
    match count {
        0 => "No blanks: inserted as typed. Add {name} for values.".into(),
        1 => "1 blank is asked each time you use it.".into(),
        many => format!("{many} blanks are asked each time you use it."),
    }
}

/// Label of the row that edits the question asked for one blank.
pub fn blank_question_label(name: &str) -> String {
    format!("Question for {{{name}}}")
}

/// Control in the Quick Actions list that opens import and export.
pub const SHARE_CONTROL_ID: &str = "share";

/// Title of the import and export pages.
pub const SHARE_PAGE_TITLE: &str = "Import and export";

/// Control that asks where to save an export.
pub const SHARE_EXPORT_CONTROL_ID: &str = "share-export";

/// Control that asks which file to import (also "choose another file").
pub const SHARE_IMPORT_CONTROL_ID: &str = "share-import";

/// Control that imports a previewed file.
pub const SHARE_APPLY_CONTROL_ID: &str = "share-apply";

/// Control that imports a previewed file, replacing actions with the same ID.
pub const SHARE_REPLACE_CONTROL_ID: &str = "share-replace";

/// Control that returns to the import and export page.
pub const SHARE_MENU_CONTROL_ID: &str = "share-menu";

fn share_back_rows() -> [QuickActionControl; 1] {
    [QuickActionControl::new(
        SHARE_MENU_CONTROL_ID,
        "Back to import and export",
        "Esc",
    )]
}

/// The first import and export page. `notice` is why the last try failed.
pub fn share_menu_controls(notice: Option<&str>) -> Vec<QuickActionControl> {
    let text = |label: &str| QuickActionControl::new("", label, "");
    let mut rows = Vec::new();
    if let Some(notice) = notice {
        rows.push(text(notice));
    }
    rows.extend([
        text("Export saves your own actions to a file to share."),
        text("Import shows a file's actions before adding any."),
        QuickActionControl::new(
            SHARE_EXPORT_CONTROL_ID,
            "Export my actions",
            "To a new file",
        ),
        QuickActionControl::new(
            SHARE_IMPORT_CONTROL_ID,
            "Import actions from a file",
            "Preview first",
        ),
        QuickActionControl::new(BACK_TO_LIST_CONTROL_ID, "Back to Quick Actions", "Esc"),
    ]);
    rows
}

/// What an export wrote and what it left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportSummary {
    pub exported: usize,
    /// Built-in and session actions, which belong to Automexia or one window.
    pub not_shareable: usize,
    /// Actions with a fixed working folder, which only mean something here.
    pub tied_to_a_folder: usize,
    /// Shortcuts to a host saved in the SSH manager, which only this computer knows.
    pub tied_to_a_host: usize,
}

/// Rows shown after an export. `file` is the path the person chose.
pub fn export_done_controls(
    summary: ExportSummary,
    file: &str,
) -> Vec<QuickActionControl> {
    let text = |label: String| QuickActionControl::new("", label, "");
    let mut rows = vec![text(if summary.exported == 0 {
        "None of your actions are saved yet, so the file is empty.".to_owned()
    } else {
        format!("Saved {} to the file.", plural_actions(summary.exported))
    })];
    rows.push(text(format!("File: {file}")));
    if summary.not_shareable > 0 {
        rows.push(text(format!(
            "{} built-in or session are not included.",
            summary.not_shareable
        )));
    }
    if summary.tied_to_a_folder > 0 {
        rows.push(text(format!(
            "{} tied to a folder are left out.",
            summary.tied_to_a_folder
        )));
    }
    if summary.tied_to_a_host > 0 {
        rows.push(text(format!(
            "{} tied to a saved host are left out.",
            summary.tied_to_a_host
        )));
    }
    rows.extend(share_back_rows());
    rows
}

/// What a previewed import file holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ImportSummary {
    pub actions: usize,
    /// Actions in the file whose ID is already saved here.
    pub existing: usize,
}

/// Rows shown after previewing an import file: what is in it, what importing
/// would replace, and the one choice that goes ahead.
pub fn import_review_controls(summary: ImportSummary) -> Vec<QuickActionControl> {
    let text = |label: String| QuickActionControl::new("", label, "");
    let mut rows = Vec::new();
    if summary.actions == 0 {
        rows.push(text("The file has no actions to import.".into()));
    } else {
        rows.push(text(format!(
            "{} in the file.",
            plural_actions(summary.actions)
        )));
        if summary.existing > 0 {
            rows.push(text(format!(
                "{} already saved here and would be replaced.",
                summary.existing
            )));
        }
        rows.push(text("Imported actions are saved, never run.".into()));
        rows.push(if summary.existing > 0 {
            QuickActionControl::new(
                SHARE_REPLACE_CONTROL_ID,
                format!("Replace {} and import", summary.existing),
                "Overwrites yours",
            )
            .danger()
        } else {
            QuickActionControl::new(
                SHARE_APPLY_CONTROL_ID,
                format!("Import {}", plural_actions(summary.actions)),
                "Saves them",
            )
            .primary()
        });
    }
    rows.push(QuickActionControl::new(
        SHARE_IMPORT_CONTROL_ID,
        "Choose another file",
        "",
    ));
    rows.extend(share_back_rows());
    rows
}

/// Rows shown after an import was applied.
pub fn import_done_controls(actions: usize) -> Vec<QuickActionControl> {
    let text = |label: String| QuickActionControl::new("", label, "");
    let mut rows = vec![
        text(format!("Imported {}.", plural_actions(actions))),
        text("Review each one before you use it.".into()),
    ];
    // The new actions are in the list, so that is where the highlight goes.
    rows.push(QuickActionControl::new(
        BACK_TO_LIST_CONTROL_ID,
        "Back to Quick Actions",
        "Esc",
    ));
    rows.extend(share_back_rows());
    rows
}

/// One action of a previewed import file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportItem {
    pub name: String,
    pub risk: QuickActionRisk,
    /// Whether importing it would replace an action that is already saved.
    pub replaces: bool,
}

/// Most imported actions named on the review page before the rest are counted.
pub const MAX_LISTED_IMPORTS: usize = 6;

/// Rows that name what a previewed file holds, so a person can see which actions
/// would arrive, how risky they are and which of their own they would replace,
/// before choosing to import. Shown between the counts and the import choice.
pub fn import_listing_controls(items: &[ImportItem]) -> Vec<QuickActionControl> {
    let mut rows: Vec<QuickActionControl> = items
        .iter()
        .take(MAX_LISTED_IMPORTS)
        .map(|item| {
            let risk = risk_label(item.risk);
            QuickActionControl::new(
                "",
                item.name.clone(),
                if item.replaces {
                    format!("{risk} · Replaces yours")
                } else {
                    risk.to_owned()
                },
            )
        })
        .collect();
    if items.len() > MAX_LISTED_IMPORTS {
        rows.push(QuickActionControl::new(
            "",
            format!("…and {} more.", items.len() - MAX_LISTED_IMPORTS),
            "",
        ));
    }
    rows
}

/// Title of the page shown when a saved action will not be in the list.
pub const SAVED_PAGE_TITLE: &str = "Quick Action saved";

/// Why an action that was just saved will not show in the list of the terminal in
/// use, in short lines. `None` means it will show, so no page is needed.
pub fn hidden_after_save(
    enabled: bool,
    shells: &[ShellKind],
    current: ShellKind,
) -> Option<Vec<String>> {
    if !enabled {
        return Some(vec![
            "It is turned off, so the list will not show it.".into(),
            "Turn Enabled on in its editor to use it.".into(),
        ]);
    }
    if shells.contains(&current) {
        return None;
    }
    let names: Vec<&str> = shells.iter().map(|shell| shell_name(*shell)).collect();
    Some(vec![
        format!(
            "It is saved for {}, not for {}.",
            names.join(", "),
            shell_name(current)
        ),
        "It shows only in terminals that use that shell.".into(),
    ])
}

/// Rows for the page that says a saved action will not show in the list.
pub fn saved_controls(name: &str, reasons: &[String]) -> Vec<QuickActionControl> {
    let text = |label: String| QuickActionControl::new("", label, "");
    let mut rows: Vec<QuickActionControl> = wrap_guidance(&format!("Saved {name}."))
        .into_iter()
        .map(text)
        .collect();
    rows.extend(reasons.iter().cloned().map(text));
    rows.push(QuickActionControl::new(
        BACK_TO_LIST_CONTROL_ID,
        "Back to Quick Actions",
        "Esc",
    ));
    rows.push(QuickActionControl::new(
        "manage",
        "Edit or delete actions",
        "",
    ));
    rows
}

/// The line that confirms a starter was added, shown on its pack's page.
pub fn starter_added_line(name: &str) -> String {
    format!("Added {name}. It is saved, never run.")
}

/// Control that opens the preview of the draft being edited.
pub const PREVIEW_CONTROL_ID: &str = "preview";

/// Title of the preview page.
pub const PREVIEW_PAGE_TITLE: &str = "Preview";

/// Prefix of the control that changes the example value for one blank.
pub const SAMPLE_VALUE_PREFIX: &str = "try:";

/// Characters of the command shown on one preview row.
pub const PREVIEW_ROW_CHARS: usize = 52;

/// Most rows the command may take before the rest is summarised.
pub const MAX_PREVIEW_COMMAND_ROWS: usize = 6;

/// The value a blank takes in the preview until the person types another:
/// its default when it has one, otherwise a clearly made-up word.
pub fn sample_value(placeholder: &Placeholder) -> String {
    placeholder
        .default
        .clone()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| format!("example-{}", placeholder.name))
}

/// Why the preview cannot show the command, in one short sentence.
pub fn expansion_problem(error: &ExpansionError, shell: &str) -> String {
    match error {
        ExpansionError::MissingPlaceholder(name) => {
            format!("Try a value for {{{name}}}.")
        }
        ExpansionError::UnsafeValue => {
            format!("That value cannot be used safely in {shell}. Try another.")
        }
        ExpansionError::UnsupportedShell => format!("Not offered in {shell}."),
        ExpansionError::CommandTooLarge => "The command is too long.".into(),
        ExpansionError::SecretReferenceUnavailable(_) => {
            "Secret values are not available yet.".into()
        }
        ExpansionError::HostNeedsResolution | ExpansionError::NotAnSshShortcut => {
            "Choose a saved host to see the command.".into()
        }
        ExpansionError::Disabled
        | ExpansionError::ExactLaunchDisabled
        | ExpansionError::WorkflowNeedsReview => {
            "This kind of action cannot be previewed here.".into()
        }
    }
}

/// What the preview shows for the draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewBody {
    /// A single command, or the reason it cannot be built yet, and the example
    /// value each blank currently has.
    Command {
        command: Result<String, String>,
        samples: Vec<(String, String)>,
    },
    /// The commands of a workflow, in order.
    Steps(Vec<String>),
}

/// Everything the preview page is built from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewInput<'a> {
    /// The first thing that would stop a save, already worded for people.
    pub problem: Option<String>,
    /// The shell the command is built for.
    pub shell: &'a str,
    /// Whether the action is turned off, so it would not appear in the list.
    pub turned_off: bool,
    pub body: PreviewBody,
}

/// The example value each blank of `action` takes in the preview: what the
/// person typed for it, otherwise its default or a made-up word.
pub fn preview_samples(
    action: &QuickAction,
    typed: &[(String, String)],
) -> Vec<(String, String)> {
    action
        .placeholders
        .iter()
        .map(|placeholder| {
            let value = typed
                .iter()
                .find(|(name, _)| *name == placeholder.name)
                .map_or_else(|| sample_value(placeholder), |(_, value)| value.clone());
            (placeholder.name.clone(), value)
        })
        .collect()
}

/// Builds what the preview shows for a draft in `shell`, using the same
/// expansion that building the real command uses. A turned-off draft still
/// previews, and nothing here runs or stores anything.
pub fn preview_body(
    action: &QuickAction,
    shell: ShellKind,
    shell_name: &str,
    typed: &[(String, String)],
) -> PreviewBody {
    if let ActionTemplate::Workflow { steps, .. } = &action.template {
        return PreviewBody::Steps(
            steps
                .iter()
                .map(|step| {
                    if step.command.trim().is_empty() {
                        "(no command yet)".to_owned()
                    } else {
                        step.command.clone()
                    }
                })
                .collect(),
        );
    }
    if let ActionTemplate::SshHost { .. } = &action.template {
        // The host is looked up in the SSH manager only when the action is used,
        // so the preview shows the line with `<saved host>` where it will go and
        // the remote command quoted exactly as it will be for this shell.
        let mut preview = action.clone();
        preview.enabled = true;
        let stand_in = ResolvedSshHost {
            display_name: "saved host".into(),
            command: format!("ssh {SSH_HOST_PLACEHOLDER}"),
        };
        let command = expand_ssh_host(&preview, shell, &stand_in)
            .map(|expanded| expanded.command)
            .map_err(|error| expansion_problem(&error, shell_name));
        return PreviewBody::Command {
            command,
            samples: Vec::new(),
        };
    }
    let samples = preview_samples(action, typed);
    let unfinished = match &action.template {
        ActionTemplate::RawInsertOnly { text, .. } => text.trim().is_empty(),
        ActionTemplate::TypedArgv { executable_id, .. } => executable_id.is_empty(),
        ActionTemplate::Workflow { .. } | ActionTemplate::SshHost { .. } => false,
    };
    let command = if unfinished {
        Err("Add the command to see it here.".to_owned())
    } else {
        let mut bindings = PlaceholderBindings::default();
        for (name, value) in &samples {
            bindings.insert(name.as_str(), value.as_str());
        }
        let mut preview = action.clone();
        preview.enabled = true;
        expand_for_shell(&preview, shell, &bindings)
            .map(|expanded| expanded.command)
            .map_err(|error| expansion_problem(&error, shell_name))
    };
    PreviewBody::Command { command, samples }
}

fn command_rows(command: &str) -> Vec<String> {
    let chars: Vec<char> = command.chars().collect();
    let mut rows: Vec<String> = chars
        .chunks(PREVIEW_ROW_CHARS)
        .take(MAX_PREVIEW_COMMAND_ROWS)
        .map(|chunk| chunk.iter().collect())
        .collect();
    let shown = rows.len() * PREVIEW_ROW_CHARS;
    if chars.len() > shown {
        if let Some(last) = rows.last_mut() {
            *last = format!(
                "…and {} more characters",
                chars.len() - shown + PREVIEW_ROW_CHARS
            );
        }
    }
    rows
}

/// Rows for the preview page: whether the draft can be saved, the exact command
/// the shell would receive for example values, a way to try other values, and
/// one way back. Nothing here runs or saves anything.
pub fn preview_controls(input: &PreviewInput<'_>) -> Vec<QuickActionControl> {
    let text = |label: String| QuickActionControl::new("", label, "");
    let mut rows = Vec::new();
    match &input.problem {
        None => rows.push(text("Ready to save. Saving never runs it.".into())),
        Some(problem) => {
            rows.push(text("Not ready to save yet:".into()));
            rows.push(text(problem.clone()));
        }
    }
    if input.turned_off {
        rows.push(text(
            "It is turned off, so the list will not show it.".into(),
        ));
    }
    match &input.body {
        PreviewBody::Command { command, samples } => {
            match command {
                Ok(command) => {
                    rows.push(text(format!("In {} the command is:", input.shell)));
                    rows.extend(
                        command_rows(command)
                            .into_iter()
                            .map(QuickActionControl::code),
                    );
                }
                Err(problem) => rows.push(text(problem.clone())),
            }
            for (index, (name, value)) in samples.iter().enumerate() {
                rows.push(QuickActionControl::new(
                    format!("{SAMPLE_VALUE_PREFIX}{index}"),
                    format!("Try a value for {{{name}}}"),
                    value.clone(),
                ));
            }
            if !samples.is_empty() {
                rows.push(text(
                    "You are asked for real values when you use it.".into(),
                ));
            }
        }
        PreviewBody::Steps(steps) => {
            rows.push(text(match steps.len() {
                1 => "1 step runs after you review and approve it.".to_owned(),
                count => format!("{count} steps run in order after you approve."),
            }));
            rows.extend(
                steps
                    .iter()
                    .enumerate()
                    .map(|(index, step)| text(format!("{}. {step}", index + 1))),
            );
        }
    }
    rows.push(text("Nothing was run or saved.".into()));
    rows.push(QuickActionControl::new("editor", "Back to editing", "Esc"));
    rows
}

/// Hint on the page of a starter that was added to the person's actions. Its
/// commands are reviewed and fixed, so it can be turned off or deleted, and a
/// copy is made to change it.
pub const STARTER_COPY_HINT: &str = "Ready-made command. Duplicate it to change it.";

/// What the saved-actions list says next to an action: whether it is turned off
/// or came from a starter pack, its risk and the shells it appears in. This is
/// where a person finds out why an action is missing from a terminal.
pub fn manage_detail(action: &QuickAction) -> String {
    manage_detail_parts(action).join(" · ")
}

/// The facts [`manage_detail`] joins, most important first: off, starter, risk,
/// then the shells.
pub(crate) fn manage_detail_parts(action: &QuickAction) -> Vec<String> {
    let shells = match action.shells.as_slice() {
        [] => "No shell".to_owned(),
        [shell] => shell_name(*shell).to_owned(),
        many if many.len() >= 5 => "Every shell".to_owned(),
        many => format!("{} shells", many.len()),
    };
    let mut parts = Vec::new();
    if !action.enabled {
        parts.push("Off".to_owned());
    }
    if matches!(action.provenance, ActionProvenance::BuiltIn { .. }) {
        parts.push("Ready-made".to_owned());
    }
    if matches!(action.template, ActionTemplate::SshHost { .. }) {
        parts.push("SSH".to_owned());
    }
    parts.push(risk_label(action.risk.into()).to_owned());
    parts.push(shells);
    parts
}

/// Whether an action was added from a starter pack. Its reviewed commands are
/// fixed, so the editor offers to turn it off, delete it or copy it, not to
/// change it in place.
pub fn is_starter_copy(action: &QuickAction) -> bool {
    matches!(action.provenance, ActionProvenance::BuiltIn { .. })
}

/// Control in the editor that opens the table page.
pub const TABLE_ROW_CONTROL_ID: &str = "table-row";

/// Title of the page that connects blanks to table columns.
pub const TABLE_ROW_PAGE_TITLE: &str = "Fill from a table";

/// Prefix of the control that names the column filling one blank.
pub const TABLE_COLUMN_PREFIX: &str = "column:";

/// Control that names further columns a table must have.
pub const TABLE_REQUIRES_CONTROL_ID: &str = "table-requires";

/// Control that stops offering the action on tables.
pub const TABLE_OFF_CONTROL_ID: &str = "table-off";

/// The column that fills `placeholder`, if one is named.
pub fn column_for<'a>(
    binding: Option<&'a TableRowBinding>,
    placeholder: &str,
) -> Option<&'a str> {
    binding?
        .bindings
        .iter()
        .find(|column| column.placeholder == placeholder)
        .map(|column| column.column.as_str())
}

/// Short label for the editor row: `Off`, the column, or the first column and
/// how many more.
pub fn table_row_summary(binding: Option<&TableRowBinding>) -> String {
    match binding.map(|binding| binding.bindings.as_slice()) {
        None | Some([]) => "Off".to_owned(),
        Some([only]) => only.column.clone(),
        Some([first, rest @ ..]) => format!("{} +{}", first.column, rest.len()),
    }
}

/// `binding` with the column for `placeholder` set to `column`, or removed when
/// `column` is empty. Without any column left the action is not a table action,
/// so nothing is returned.
pub fn with_column(
    binding: Option<TableRowBinding>,
    placeholder: &str,
    column: &str,
) -> Option<TableRowBinding> {
    let column = column.trim();
    let mut binding = binding.unwrap_or(TableRowBinding {
        requires: Vec::new(),
        bindings: Vec::new(),
    });
    binding
        .bindings
        .retain(|existing| existing.placeholder != placeholder);
    if !column.is_empty() {
        binding.bindings.push(ColumnBinding {
            placeholder: placeholder.to_owned(),
            column: column.to_owned(),
        });
    }
    (!binding.bindings.is_empty()).then_some(binding)
}

/// `binding` without columns for blanks that no longer exist. A command edited
/// to drop a blank must not keep a column for it, because that would stop the
/// action from saving.
pub fn prune_table_row(
    binding: Option<TableRowBinding>,
    placeholders: &[Placeholder],
) -> Option<TableRowBinding> {
    let mut binding = binding?;
    binding.bindings.retain(|column| {
        placeholders
            .iter()
            .any(|placeholder| placeholder.name == column.placeholder)
    });
    (!binding.bindings.is_empty()).then_some(binding)
}

/// Column names typed as `A, B, C`, without blanks or repeats (names are
/// compared the way tables are, ignoring case and extra spaces).
pub fn parse_required_columns(input: &str) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    let mut names = Vec::new();
    for part in input.split(',') {
        let name = part.trim();
        let key = normalize_column_name(name);
        if key.is_empty() || seen.contains(&key) {
            continue;
        }
        seen.push(key);
        names.push(name.to_owned());
    }
    names.truncate(MAX_TABLE_REQUIRED_COLUMNS);
    names
}

/// Why a typed column name cannot be used, if it cannot.
pub fn column_name_problem(name: &str) -> Option<String> {
    (name.trim().len() > MAX_TABLE_COLUMN_NAME_BYTES)
        .then(|| format!("A column name is at most {MAX_TABLE_COLUMN_NAME_BYTES} bytes."))
}

/// Rows for the page that connects blanks to table columns.
pub fn table_row_controls(
    placeholders: &[Placeholder],
    binding: Option<&TableRowBinding>,
) -> Vec<QuickActionControl> {
    let text = |label: &str| QuickActionControl::new("", label, "");
    let mut rows = vec![
        text("Offer this command for a row you pick in a table."),
        text("Name the table column whose cell fills each blank."),
        text("A blank with no column is asked for as usual."),
    ];
    for (index, placeholder) in placeholders.iter().enumerate() {
        // A secret is never read out of a table, so it has no column to name.
        if placeholder.sensitivity == PlaceholderSensitivity::SecretReference {
            continue;
        }
        rows.push(QuickActionControl::new(
            format!("{TABLE_COLUMN_PREFIX}{index}"),
            format!("Column for {{{}}}", placeholder.name),
            column_for(binding, &placeholder.name).unwrap_or("Ask each time"),
        ));
    }
    if let Some(binding) = binding.filter(|binding| !binding.bindings.is_empty()) {
        rows.push(QuickActionControl::new(
            TABLE_REQUIRES_CONTROL_ID,
            "Also require columns",
            if binding.requires.is_empty() {
                "None".to_owned()
            } else {
                binding.requires.join(", ")
            },
        ));
        rows.push(QuickActionControl::new(
            TABLE_OFF_CONTROL_ID,
            "Stop offering on tables",
            "Clears the columns",
        ));
    }
    rows.push(QuickActionControl::new("editor", "Back to editing", "Esc"));
    rows
}

/// Why a command cannot be reviewed or used, in words for the review page.
pub fn review_problem(error: &ExpansionError, shell: &str) -> String {
    match error {
        ExpansionError::MissingPlaceholder(name) => {
            format!("A value is needed for {{{name}}}.")
        }
        ExpansionError::UnsafeValue => {
            format!("A value cannot be used safely in {shell}.")
        }
        ExpansionError::UnsupportedShell => {
            format!("This action is not offered in {shell}.")
        }
        ExpansionError::CommandTooLarge => "The command is too long to use.".into(),
        ExpansionError::SecretReferenceUnavailable(_) => {
            "Secret values are not available yet.".into()
        }
        ExpansionError::Disabled => "This action is turned off.".into(),
        ExpansionError::ExactLaunchDisabled => {
            "Running a command directly is not available yet.".into()
        }
        ExpansionError::WorkflowNeedsReview => {
            "Open the workflow to review it, then choose Run.".into()
        }
        ExpansionError::HostNeedsResolution | ExpansionError::NotAnSshShortcut => {
            "Choose a saved host first.".into()
        }
    }
}

/// The prompt for a value, optionally leading with what was wrong with the last
/// try. The prompt shows only while the field is empty, which is when a person
/// who just pressed Enter without typing needs to read it.
pub fn value_prompt(placeholder: &Placeholder, note: Option<&str>) -> String {
    let suffix = if placeholder.required {
        " (required)"
    } else {
        " (optional)"
    };
    match note {
        Some(note) => format!("{note} · {}{suffix}", placeholder.prompt),
        None => format!("{}{suffix}", placeholder.prompt),
    }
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
    if problem.field.starts_with("table_row") {
        return match problem.code {
            ValidationCode::TooManyTableColumns => "Too many table columns. Remove some.",
            ValidationCode::DuplicateTableColumn => {
                "Required table columns must all differ."
            }
            ValidationCode::EmptyText => "A table column name is empty. Type one.",
            ValidationCode::StringTooLong => {
                "A table column name is too long. Shorten it."
            }
            ValidationCode::MissingPlaceholder | ValidationCode::DuplicatePlaceholder => {
                "A table column does not match a blank. Set it again."
            }
            ValidationCode::TableRowDenied => {
                "Fill from a table needs a command you wrote."
            }
            _ => "The table columns cannot be saved. Check them.",
        }
        .into();
    }
    let field = field_label(problem.field);
    match problem.code {
        ValidationCode::EmptyText => format!("{field} is empty. Fill it in, then Save."),
        ValidationCode::StringTooLong => format!("{field} is too long. Shorten it."),
        ValidationCode::InvalidExecutableId => {
            "The program must be a plain name like git, not a path.".into()
        }
        ValidationCode::MissingPlaceholder => {
            "An argument uses a parameter that is not defined.".into()
        }
        ValidationCode::TooManyArguments => "Too many arguments. Remove some.".into(),
        ValidationCode::RawInsertShellMismatch => {
            "The command and the action use different shells.".into()
        }
        ValidationCode::EmptyShellSet => "Choose a shell for this action.".into(),
        ValidationCode::InvalidSshHostId => {
            "The saved host cannot be used. Pick the host again.".into()
        }
        ValidationCode::SshHostDenied => {
            "An SSH shortcut only inserts or copies, and holds no blanks or folder."
                .into()
        }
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
        ValidationCode::UnsafeText if problem.detail.contains("dash") => {
            "A command on the host cannot start with a dash, because ssh would read \
             it as one of its own options. Start with the command's name."
                .into()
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
        "template.remote_command" => "Command on the host",
        "template.host" => "Host",
        "template.arguments" | "template.arguments.value" | "template.arguments.name" => {
            "Arguments"
        }
        "placeholders.prompt" => "Question",
        "placeholders" | "placeholders.name" | "placeholders.default" => "Parameters",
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
        assert_eq!(item.accessibility_label, "Inspect cluster, Changes things, source User, shadows 1 lower-priority definition(s)");
        assert_eq!(item.metadata_label, "Changes things · User · 1 conflict(s)");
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
        assert!(item.accessibility_label.contains(", Read-only,"));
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
        assert_eq!(review.primary_label, "Insert into terminal");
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
        assert_eq!(view.primary_label, "Insert into terminal");
        assert!(view.accessibility_label.contains("remains unexecuted"));
    }
}

#[cfg(test)]
mod guidance_tests {
    use super::*;
    use automexia_command_productivity::actions::{
        materialize_pack_action, validate_quick_actions, ActionProvenance, ActionScope,
        ActionTemplate, ExecutionMode, QuickAction, QuickActionDocument, RiskClass,
        ShellKind, WorkflowCompletion, WorkflowStep, WorkingDirectoryPolicy,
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
            new_draft_hint(NewActionKind::Command).into(),
            new_draft_hint(NewActionKind::Blanks).into(),
            new_draft_hint(NewActionKind::Steps).into(),
            shell_hint("PowerShell"),
            risk_hint(QuickActionRisk::ReadOnly).into(),
            risk_hint(QuickActionRisk::Mutating).into(),
            risk_hint(QuickActionRisk::Destructive).into(),
            risk_hint(QuickActionRisk::Privileged).into(),
        ]
        .into_iter()
        .flat_map(|text| text.lines().map(str::to_owned).collect::<Vec<_>>())
        .chain(help_controls().into_iter().map(|row| row.label))
        .chain(create_choice_controls().into_iter().map(|row| row.label))
        .chain(
            [
                BlanksProblem::Empty,
                BlanksProblem::ProgramIsBlank,
                BlanksProblem::BadBlank,
                BlanksProblem::ShellSyntax,
                BlanksProblem::TooManyWords,
                BlanksProblem::TooManyBlanks,
            ]
            .into_iter()
            .map(|problem| problem.message().to_owned()),
        )
        .chain(std::iter::once(blank_question_label(&"x".repeat(32))))
        .chain([0, 1, 32].into_iter().map(blanks_summary))
        .chain(
            [
                ExpansionError::MissingPlaceholder("x".repeat(32)),
                ExpansionError::UnsafeValue,
                ExpansionError::UnsupportedShell,
                ExpansionError::CommandTooLarge,
                ExpansionError::SecretReferenceUnavailable("s".into()),
                ExpansionError::Disabled,
            ]
            .iter()
            .map(|error| expansion_problem(error, "PowerShell")),
        )
        .chain(
            preview_controls(&PreviewInput {
                problem: None,
                shell: "PowerShell",
                turned_off: true,
                body: PreviewBody::Command {
                    command: Err("Add the command to see it here.".into()),
                    samples: vec![("x".repeat(32), "v".into())],
                },
            })
            .into_iter()
            .map(|row| row.label),
        )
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
        assert!(first_run.lines().next().unwrap().contains("Save a command"));
        assert!(first_run.contains("Nothing runs until you press Enter"));

        let one = empty_list_notice(EmptyListReason::OtherShells {
            saved: 1,
            shell: "Bash",
        });
        assert_eq!(
            one,
            "No saved actions for Bash.\n1 saved for another shell; it shows only there.\nEdit or delete actions lists them all."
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
        assert_eq!(back.id, BACK_TO_LIST_CONTROL_ID);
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

    #[test]
    fn every_pack_is_listed_and_every_starter_can_be_reviewed_and_added() {
        let rows = starter_pack_controls();
        let listed = rows
            .iter()
            .filter(|row| row.id.starts_with(STARTER_PACK_PREFIX))
            .count();
        assert_eq!(listed, builtin_packs().len());
        assert!(listed > 0);
        assert_eq!(rows.last().unwrap().id, BACK_TO_LIST_CONTROL_ID);
        assert!(rows.first().unwrap().id.is_empty(), "intro row is text");

        for pack in builtin_packs() {
            let rows = starter_action_controls(pack, &|_| false);
            let actions = rows
                .iter()
                .filter(|row| row.id.starts_with(STARTER_ACTION_PREFIX))
                .count();
            assert_eq!(actions, pack.actions.len(), "{}", pack.id);
            assert_eq!(rows.last().unwrap().id, STARTER_UP_CONTROL_ID);
            for entry in &pack.actions {
                let id = &entry.action.id;
                materialize_pack_action(&pack.id, id).expect("starter must be addable");
                let found = find_starter(id).expect("starter must be found by id");
                assert_eq!(
                    (found.0.id.as_str(), found.1.action.id.as_str()),
                    (pack.id.as_str(), id.as_str())
                );
                let review = starter_review_controls(entry, false);
                let adds: Vec<_> = review
                    .iter()
                    .filter(|row| row.id.starts_with(STARTER_ADD_PREFIX))
                    .collect();
                assert_eq!(adds.len(), 1, "{id}");
                assert_eq!(adds[0].id, format!("{STARTER_ADD_PREFIX}{id}"));
                assert_eq!(adds[0].detail, "Saves it; never runs it");
            }
        }
        assert!(find_starter("not.a.starter").is_none());
    }

    #[test]
    fn an_added_starter_is_marked_and_cannot_be_added_twice() {
        let (pack, entry) = find_starter("git.status").expect("git status starter");
        let rows = starter_action_controls(pack, &|id| id == "git.status");
        let status = rows
            .iter()
            .find(|row| row.id == format!("{STARTER_ACTION_PREFIX}git.status"))
            .unwrap();
        assert_eq!(status.detail, "Added");
        let other = rows
            .iter()
            .find(|row| row.id == format!("{STARTER_ACTION_PREFIX}git.log-recent"))
            .unwrap();
        assert_eq!(other.detail, "Read-only");

        let review = starter_review_controls(entry, true);
        assert!(review
            .iter()
            .all(|row| !row.id.starts_with(STARTER_ADD_PREFIX)));
        assert!(review
            .iter()
            .any(|row| row.label == "Already in your Quick Actions."));
    }

    #[test]
    fn previews_show_parameters_as_placeholders_never_values() {
        let (_, plain) = find_starter("git.status").unwrap();
        assert_eq!(
            starter_command_preview(plain),
            "git status --short --branch"
        );
        let (_, with_parameter) = find_starter("kubernetes.use-context").unwrap();
        assert_eq!(
            starter_command_preview(with_parameter),
            "kubectl config use-context <context>"
        );
        let review = starter_review_controls(with_parameter, false);
        assert!(review
            .iter()
            .any(|row| row.label == "You are asked for: context"));
        assert!(review
            .iter()
            .any(|row| row.label.starts_with("Changes things:")));
    }

    #[test]
    fn starter_rows_stay_on_one_palette_line() {
        for pack in builtin_packs() {
            assert!(pack.display_name.chars().count() <= 40, "{}", pack.id);
            for entry in &pack.actions {
                assert!(
                    entry.action.display_name.chars().count() <= 40,
                    "{}",
                    entry.action.id
                );
                for row in starter_review_controls(entry, false) {
                    // Descriptions come from the reviewed registry and may elide;
                    // every row the interface writes itself must fit.
                    if row.label != entry.action.description {
                        assert!(
                            row.label.chars().count() <= MAX_GUIDANCE_LINE_CHARS,
                            "{:?}",
                            row.label
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_new_page_offers_every_kind_then_one_way_back() {
        let rows = create_choice_controls();
        let ids: Vec<&str> = rows
            .iter()
            .filter(|row| !row.id.is_empty())
            .map(|row| row.id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                CREATE_COMMAND_CONTROL_ID,
                CREATE_BLANKS_CONTROL_ID,
                CREATE_STEPS_CONTROL_ID,
                CREATE_SSH_CONTROL_ID,
                STARTERS_CONTROL_ID,
                BACK_TO_LIST_CONTROL_ID
            ]
        );
        // Explanations come first so the first highlighted row is an option, and the
        // plain command is that first option: New then Enter behaves as it always did.
        let first_option = rows.iter().position(|row| !row.id.is_empty()).unwrap();
        assert!(rows[..first_option].iter().all(|row| row.id.is_empty()));
        assert_eq!(rows[first_option].id, CREATE_COMMAND_CONTROL_ID);
        assert_eq!(rows.last().unwrap().id, BACK_TO_LIST_CONTROL_ID);
    }

    #[test]
    fn a_typed_command_splits_into_program_words_and_blanks() {
        let parsed = parse_command_with_blanks("  git   switch {branch}  ").unwrap();
        assert_eq!(parsed.executable, "git");
        assert_eq!(
            parsed.arguments,
            [
                ArgumentToken::Literal {
                    value: "switch".into()
                },
                ArgumentToken::Placeholder {
                    name: "branch".into()
                }
            ]
        );
        assert_eq!(parsed.blanks, ["branch"]);
        // A program with no arguments is a valid command.
        assert_eq!(
            parse_command_with_blanks("htop").unwrap().arguments,
            Vec::<ArgumentToken>::new()
        );
    }

    #[test]
    fn a_blank_used_twice_is_asked_once() {
        let parsed = parse_command_with_blanks("cp {file} {file}").unwrap();
        assert_eq!(parsed.blanks, ["file"]);
        assert_eq!(parsed.arguments.len(), 2);
        // `{file}-copy` is not a whole word, so it is refused rather than guessed.
        assert_eq!(
            parse_command_with_blanks("cp {file} {file}-copy"),
            Err(BlanksProblem::BadBlank)
        );
    }

    #[test]
    fn unusable_commands_say_why() {
        for (line, problem) in [
            ("", BlanksProblem::Empty),
            ("   \t ", BlanksProblem::Empty),
            ("{tool} --help", BlanksProblem::ProgramIsBlank),
            ("git switch {Branch}", BlanksProblem::BadBlank),
            ("git switch {}", BlanksProblem::BadBlank),
            ("git switch {a b}", BlanksProblem::BadBlank),
            ("git switch {1st}", BlanksProblem::BadBlank),
            ("git switch {branch", BlanksProblem::BadBlank),
            ("git switch {{branch}}", BlanksProblem::BadBlank),
            ("docker ps | grep {name}", BlanksProblem::ShellSyntax),
            ("echo \"hello world\"", BlanksProblem::ShellSyntax),
            ("echo 'hi'", BlanksProblem::ShellSyntax),
            ("echo $HOME", BlanksProblem::ShellSyntax),
            ("make && make test", BlanksProblem::ShellSyntax),
            ("ls > out.txt", BlanksProblem::ShellSyntax),
            ("echo `date`", BlanksProblem::ShellSyntax),
            ("echo a;rm b", BlanksProblem::ShellSyntax),
        ] {
            assert_eq!(parse_command_with_blanks(line), Err(problem), "{line:?}");
        }
        let words = format!("tool {}", "a ".repeat(MAX_ARGUMENTS_PER_ACTION + 1));
        assert_eq!(
            parse_command_with_blanks(&words),
            Err(BlanksProblem::TooManyWords)
        );
        let blanks: String = (0..=MAX_PLACEHOLDERS_PER_ACTION)
            .map(|i| format!(" {{b{i}}}"))
            .collect();
        assert_eq!(
            parse_command_with_blanks(&format!("tool{blanks}")),
            Err(BlanksProblem::TooManyBlanks)
        );
    }

    #[test]
    fn a_typed_command_becomes_a_valid_saveable_action() {
        let (template, placeholders) = parse_command_with_blanks("git switch {branch}")
            .unwrap()
            .into_template(&[]);
        assert_eq!(placeholders.len(), 1);
        assert_eq!(placeholders[0].name, "branch");
        assert_eq!(placeholders[0].prompt, "Enter branch");
        assert!(placeholders[0].required);
        let mut action = draft();
        action.template = template;
        action.placeholders = placeholders;
        action.shells = vec![ShellKind::Bash, ShellKind::Zsh];
        validate_quick_actions(QuickActionDocument {
            schema_version: QUICK_ACTION_SCHEMA_VERSION,
            revision: 0,
            actions: vec![action],
        })
        .expect("a parsed command saves as a typed action");
    }

    #[test]
    fn editing_a_command_keeps_the_questions_the_person_wrote() {
        let existing = [
            Placeholder {
                name: "branch".into(),
                prompt: "Which branch?".into(),
                sensitivity: PlaceholderSensitivity::Public,
                required: true,
                default: Some("main".into()),
            },
            Placeholder {
                name: "gone".into(),
                prompt: "Removed".into(),
                sensitivity: PlaceholderSensitivity::Public,
                required: true,
                default: None,
            },
        ];
        let (_, placeholders) = parse_command_with_blanks("git switch {branch} {remote}")
            .unwrap()
            .into_template(&existing);
        assert_eq!(
            placeholders
                .iter()
                .map(|p| (p.name.as_str(), p.prompt.as_str()))
                .collect::<Vec<_>>(),
            [("branch", "Which branch?"), ("remote", "Enter remote")]
        );
        assert_eq!(placeholders[0].default.as_deref(), Some("main"));
    }

    #[test]
    fn every_starter_command_reads_back_as_one_line_and_parses_to_itself() {
        for pack in builtin_packs() {
            for entry in &pack.actions {
                let template = &entry.action.template;
                let line = command_with_blanks_line(template).unwrap_or_else(|| {
                    panic!("{} has no one-line form", entry.action.id)
                });
                let parsed = parse_command_with_blanks(&line).unwrap();
                let (rebuilt, placeholders) =
                    parsed.into_template(&entry.action.placeholders);
                assert_eq!(&rebuilt, template, "{}", entry.action.id);
                assert_eq!(
                    placeholders, entry.action.placeholders,
                    "{}",
                    entry.action.id
                );
            }
        }
    }

    #[test]
    fn words_a_line_cannot_hold_keep_the_argument_by_argument_editor() {
        let spaced = ActionTemplate::TypedArgv {
            executable_id: "git".into(),
            arguments: vec![ArgumentToken::Literal {
                value: "two words".into(),
            }],
        };
        assert_eq!(command_with_blanks_line(&spaced), None);
        let empty_word = ActionTemplate::TypedArgv {
            executable_id: "git".into(),
            arguments: vec![ArgumentToken::Literal { value: "".into() }],
        };
        assert_eq!(command_with_blanks_line(&empty_word), None);
        let blank_like = ActionTemplate::TypedArgv {
            executable_id: "git".into(),
            arguments: vec![ArgumentToken::Literal {
                value: "{branch}".into(),
            }],
        };
        assert_eq!(command_with_blanks_line(&blank_like), None);
        let raw = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: "ls".into(),
        };
        assert_eq!(command_with_blanks_line(&raw), None);
        let fresh = ActionTemplate::TypedArgv {
            executable_id: String::new(),
            arguments: vec![],
        };
        assert_eq!(command_with_blanks_line(&fresh), Some(String::new()));
    }

    #[test]
    fn typed_problems_read_as_questions_and_programs_not_codes() {
        let mut action = draft();
        action.template = ActionTemplate::TypedArgv {
            executable_id: "/usr/bin/git".into(),
            arguments: vec![],
        };
        action.shells = vec![ShellKind::Bash];
        assert_eq!(
            rejection(action.clone()),
            "The program must be a plain name like git, not a path."
        );
        action.template = ActionTemplate::TypedArgv {
            executable_id: "git".into(),
            arguments: vec![ArgumentToken::Placeholder {
                name: "branch".into(),
            }],
        };
        action.placeholders = vec![Placeholder {
            name: "branch".into(),
            prompt: " ".into(),
            sensitivity: PlaceholderSensitivity::Public,
            required: true,
            default: None,
        }];
        assert_eq!(
            rejection(action),
            "Question is empty. Fill it in, then Save."
        );
    }

    fn preview(body: PreviewBody) -> PreviewInput<'static> {
        PreviewInput {
            problem: None,
            shell: "Bash",
            turned_off: false,
            body,
        }
    }

    #[test]
    fn a_ready_preview_shows_the_command_and_a_way_to_try_values() {
        let rows = preview_controls(&preview(PreviewBody::Command {
            command: Ok("git 'switch' 'example-branch'".into()),
            samples: vec![("branch".into(), "example-branch".into())],
        }));
        let labels: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
        assert_eq!(labels[0], "Ready to save. Saving never runs it.");
        assert!(labels.contains(&"In Bash the command is:"));
        assert!(labels.contains(&"git 'switch' 'example-branch'"));
        let tryable: Vec<(&str, &str)> = rows
            .iter()
            .filter(|row| row.id.starts_with(SAMPLE_VALUE_PREFIX))
            .map(|row| (row.id.as_str(), row.detail.as_str()))
            .collect();
        assert_eq!(tryable, [("try:0", "example-branch")]);
        assert!(labels.contains(&"Nothing was run or saved."));
        let last = rows.last().unwrap();
        assert_eq!(
            (last.id.as_str(), last.label.as_str()),
            ("editor", "Back to editing")
        );
    }

    #[test]
    fn a_draft_that_cannot_save_says_why_before_the_command() {
        let mut input = preview(PreviewBody::Command {
            command: Err("Add the command to see it here.".into()),
            samples: vec![],
        });
        input.problem = Some("Name is empty. Fill it in, then Save.".into());
        input.turned_off = true;
        let labels: Vec<String> = preview_controls(&input)
            .into_iter()
            .map(|row| row.label)
            .collect();
        assert_eq!(labels[0], "Not ready to save yet:");
        assert_eq!(labels[1], "Name is empty. Fill it in, then Save.");
        assert!(labels.iter().any(|row| row.contains("turned off")));
        assert!(labels
            .iter()
            .any(|row| row == "Add the command to see it here."));
        // Without blanks there is nothing to try.
        assert!(!labels.iter().any(|row| row.starts_with("Try a value")));
    }

    #[test]
    fn a_long_command_is_split_across_rows_and_the_rest_is_counted() {
        let long = "x".repeat(PREVIEW_ROW_CHARS * 2 + 3);
        let rows: Vec<String> = preview_controls(&preview(PreviewBody::Command {
            command: Ok(long.clone()),
            samples: vec![],
        }))
        .into_iter()
        .map(|row| row.label)
        .collect();
        let shown: String = rows
            .iter()
            .filter(|row| row.chars().all(|c| c == 'x'))
            .cloned()
            .collect();
        assert_eq!(shown, long, "nothing is lost when it fits");

        let huge = "y".repeat(PREVIEW_ROW_CHARS * MAX_PREVIEW_COMMAND_ROWS + 100);
        let rows: Vec<String> = preview_controls(&preview(PreviewBody::Command {
            command: Ok(huge),
            samples: vec![],
        }))
        .into_iter()
        .map(|row| row.label)
        .collect();
        let full = rows
            .iter()
            .filter(|row| row.chars().all(|c| c == 'y'))
            .count();
        assert_eq!(full, MAX_PREVIEW_COMMAND_ROWS - 1);
        // 100 characters beyond the cap, plus the one full row the summary replaces.
        assert!(rows.iter().any(
            |row| *row == format!("…and {} more characters", 100 + PREVIEW_ROW_CHARS)
        ));
        assert!(rows
            .iter()
            .all(|row| row.chars().count()
                <= PREVIEW_ROW_CHARS.max(MAX_GUIDANCE_LINE_CHARS)));
    }

    #[test]
    fn a_workflow_previews_its_steps_in_order() {
        let rows: Vec<String> = preview_controls(&preview(PreviewBody::Steps(vec![
            "git pull".into(),
            "cargo test".into(),
        ])))
        .into_iter()
        .map(|row| row.label)
        .collect();
        assert!(rows.contains(&"2 steps run in order after you approve.".to_owned()));
        let first = rows.iter().position(|row| row == "1. git pull").unwrap();
        assert_eq!(rows[first + 1], "2. cargo test");
        let single: Vec<String> =
            preview_controls(&preview(PreviewBody::Steps(vec!["ls".into()])))
                .into_iter()
                .map(|row| row.label)
                .collect();
        assert!(
            single.contains(&"1 step runs after you review and approve it.".to_owned())
        );
    }

    #[test]
    fn sample_values_are_defaults_or_obviously_made_up() {
        let mut blank = Placeholder {
            name: "branch".into(),
            prompt: "Enter branch".into(),
            sensitivity: PlaceholderSensitivity::Public,
            required: true,
            default: None,
        };
        assert_eq!(sample_value(&blank), "example-branch");
        blank.default = Some("main".into());
        assert_eq!(sample_value(&blank), "main");
        blank.default = Some(String::new());
        assert_eq!(sample_value(&blank), "example-branch");
    }

    #[test]
    fn the_preview_of_a_parsed_command_matches_what_use_would_build() {
        use automexia_command_productivity::actions::{
            expand_for_shell, PlaceholderBindings,
        };
        let (template, placeholders) = parse_command_with_blanks("git switch {branch}")
            .unwrap()
            .into_template(&[]);
        let mut action = draft();
        action.template = template;
        action.shells = vec![ShellKind::Bash, ShellKind::Powershell, ShellKind::Cmd];
        action.placeholders = placeholders;
        let mut bindings = PlaceholderBindings::default();
        bindings.insert("branch", sample_value(&action.placeholders[0]));
        assert_eq!(
            expand_for_shell(&action, ShellKind::Bash, &bindings)
                .unwrap()
                .command,
            "git 'switch' 'example-branch'"
        );
        // Shell-specific quoting is exactly what the preview will show.
        assert_eq!(
            expand_for_shell(&action, ShellKind::Cmd, &bindings)
                .unwrap()
                .command,
            "git \"switch\" \"example-branch\""
        );
        // A value the shell cannot carry safely is explained, not silently altered.
        bindings.insert("branch", "a&b");
        let error = expand_for_shell(&action, ShellKind::Cmd, &bindings).unwrap_err();
        assert_eq!(
            expansion_problem(&error, "CMD"),
            "That value cannot be used safely in CMD. Try another."
        );
        bindings = PlaceholderBindings::default();
        let error = expand_for_shell(&action, ShellKind::Bash, &bindings).unwrap_err();
        assert_eq!(
            expansion_problem(&error, "Bash"),
            "Try a value for {branch}."
        );
    }

    #[test]
    fn the_preview_of_a_draft_builds_the_real_command_for_example_values() {
        let mut action = draft();
        action.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: "echo ready".into(),
        };
        let body = preview_body(&action, ShellKind::Bash, "Bash", &[]);
        assert_eq!(
            body,
            PreviewBody::Command {
                command: Ok("echo ready".into()),
                samples: vec![]
            }
        );
        // An unfinished draft says what is missing instead of showing nothing.
        action.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: "  ".into(),
        };
        let PreviewBody::Command { command, .. } =
            preview_body(&action, ShellKind::Bash, "Bash", &[])
        else {
            panic!("a single command previews as a command");
        };
        assert_eq!(command, Err("Add the command to see it here.".into()));
        // A draft in another shell is explained, not previewed as if it worked.
        action.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: "echo ready".into(),
        };
        let PreviewBody::Command { command, .. } =
            preview_body(&action, ShellKind::Zsh, "Zsh", &[])
        else {
            panic!("a single command previews as a command");
        };
        assert_eq!(command, Err("Not offered in Zsh.".into()));
    }

    #[test]
    fn a_blank_previews_with_an_example_until_the_person_tries_a_value() {
        let (template, placeholders) = parse_command_with_blanks("git switch {branch}")
            .unwrap()
            .into_template(&[]);
        let mut action = draft();
        action.template = template;
        action.placeholders = placeholders;
        action.shells = vec![ShellKind::Bash];
        action.enabled = false;
        let preview = |typed: &[(String, String)]| {
            preview_body(&action, ShellKind::Bash, "Bash", typed)
        };
        // Turned off, it still previews.
        assert_eq!(
            preview(&[]),
            PreviewBody::Command {
                command: Ok("git 'switch' 'example-branch'".into()),
                samples: vec![("branch".into(), "example-branch".into())],
            }
        );
        let typed = [("branch".to_owned(), "it's".to_owned())];
        assert_eq!(
            preview(&typed),
            PreviewBody::Command {
                command: Ok("git 'switch' 'it'\\''s'".into()),
                samples: vec![("branch".into(), "it's".into())],
            }
        );
        // An empty value for a required blank is the same refusal real use gives.
        let blank = [("branch".to_owned(), String::new())];
        let PreviewBody::Command { command, .. } = preview(&blank) else {
            panic!("a typed action previews as a command");
        };
        assert_eq!(command, Err("Try a value for {branch}.".into()));
        // A fresh typed draft has no program yet.
        let fresh = QuickAction {
            template: ActionTemplate::TypedArgv {
                executable_id: String::new(),
                arguments: vec![],
            },
            placeholders: vec![],
            ..action.clone()
        };
        let PreviewBody::Command { command, .. } =
            preview_body(&fresh, ShellKind::Bash, "Bash", &[])
        else {
            panic!("a typed action previews as a command");
        };
        assert_eq!(command, Err("Add the command to see it here.".into()));
    }

    #[test]
    fn a_workflow_draft_previews_each_step_and_marks_an_empty_one() {
        let action = workflow("git pull", 60);
        assert_eq!(
            preview_body(&action, ShellKind::Bash, "Bash", &[]),
            PreviewBody::Steps(vec!["git pull".into()])
        );
        let empty = workflow("  ", 60);
        assert_eq!(
            preview_body(&empty, ShellKind::Bash, "Bash", &[]),
            PreviewBody::Steps(vec!["(no command yet)".into()])
        );
    }

    #[test]
    fn the_share_page_offers_export_and_import_and_a_way_back() {
        let rows = share_menu_controls(None);
        let ids: Vec<&str> = rows
            .iter()
            .filter(|row| !row.id.is_empty())
            .map(|row| row.id.as_str())
            .collect();
        assert_eq!(
            ids,
            [
                SHARE_EXPORT_CONTROL_ID,
                SHARE_IMPORT_CONTROL_ID,
                BACK_TO_LIST_CONTROL_ID
            ]
        );
        // A failure is the first row, above the explanation.
        let rows = share_menu_controls(Some("The file is not text."));
        assert_eq!(rows[0].label, "The file is not text.");
        assert!(rows[0].id.is_empty());
    }

    #[test]
    fn an_import_review_offers_exactly_one_way_to_go_ahead() {
        let ids = |summary| -> Vec<String> {
            import_review_controls(summary)
                .into_iter()
                .filter(|row| !row.id.is_empty())
                .map(|row| row.id)
                .collect()
        };
        assert_eq!(
            ids(ImportSummary {
                actions: 3,
                existing: 0
            }),
            [
                SHARE_APPLY_CONTROL_ID,
                SHARE_IMPORT_CONTROL_ID,
                SHARE_MENU_CONTROL_ID
            ]
        );
        // Replacing is a different, plainly named choice, never the default one.
        let replace = import_review_controls(ImportSummary {
            actions: 3,
            existing: 2,
        });
        assert!(replace.iter().all(|row| row.id != SHARE_APPLY_CONTROL_ID));
        let row = replace
            .iter()
            .find(|row| row.id == SHARE_REPLACE_CONTROL_ID)
            .unwrap();
        assert_eq!(
            (row.label.as_str(), row.detail.as_str()),
            ("Replace 2 and import", "Overwrites yours")
        );
        assert!(replace
            .iter()
            .any(|row| row.label.contains("2 already saved")));
        // An empty file offers nothing to import.
        let empty = import_review_controls(ImportSummary {
            actions: 0,
            existing: 0,
        });
        assert_eq!(empty[0].label, "The file has no actions to import.");
        assert!(empty.iter().all(|row| {
            row.id != SHARE_APPLY_CONTROL_ID && row.id != SHARE_REPLACE_CONTROL_ID
        }));
    }

    #[test]
    fn export_and_import_results_say_what_happened_and_what_was_left_out() {
        let rows: Vec<String> = export_done_controls(
            ExportSummary {
                exported: 1,
                not_shareable: 33,
                tied_to_a_folder: 2,
                tied_to_a_host: 0,
            },
            "/shared/actions.toml",
        )
        .into_iter()
        .map(|row| row.label)
        .collect();
        assert_eq!(rows[0], "Saved 1 action to the file.");
        assert_eq!(rows[1], "File: /shared/actions.toml");
        assert!(rows.contains(&"33 built-in or session are not included.".to_owned()));
        assert!(rows.contains(&"2 tied to a folder are left out.".to_owned()));
        // Nothing to mention when nothing was left out.
        let quiet: Vec<String> = export_done_controls(
            ExportSummary {
                exported: 5,
                not_shareable: 0,
                tied_to_a_folder: 0,
                tied_to_a_host: 0,
            },
            "x.toml",
        )
        .into_iter()
        .map(|row| row.label)
        .collect();
        assert!(!quiet
            .iter()
            .any(|row| row.contains("not included") || row.contains("left out")));
        let none = export_done_controls(
            ExportSummary {
                exported: 0,
                not_shareable: 0,
                tied_to_a_folder: 0,
                tied_to_a_host: 0,
            },
            "x.toml",
        );
        assert!(none[0].label.contains("empty"));
        let done = import_done_controls(2);
        assert_eq!(done[0].label, "Imported 2 actions.");
        let first_choice = done.iter().find(|row| !row.id.is_empty()).unwrap();
        assert_eq!(first_choice.id, BACK_TO_LIST_CONTROL_ID);
    }

    #[test]
    fn share_wording_fits_one_row() {
        let mut labels: Vec<String> = share_menu_controls(None)
            .into_iter()
            .chain(import_done_controls(999))
            .chain(import_review_controls(ImportSummary {
                actions: 999,
                existing: 999,
            }))
            .chain(import_review_controls(ImportSummary {
                actions: 0,
                existing: 0,
            }))
            .chain(export_done_controls(
                ExportSummary {
                    exported: 999,
                    not_shareable: 999,
                    tied_to_a_folder: 999,
                    tied_to_a_host: 0,
                },
                "",
            ))
            .map(|row| row.label)
            .collect();
        // The file row carries a path chosen by the person, which may elide.
        labels.retain(|label| !label.starts_with("File: "));
        for label in labels {
            assert!(
                label.chars().count() <= MAX_GUIDANCE_LINE_CHARS,
                "{label:?} is {} characters",
                label.chars().count()
            );
        }
    }
}

#[cfg(test)]
mod review_fix_tests {
    use super::*;
    use automexia_command_productivity::actions::{
        ActionScope, ExecutionMode, PlaceholderSensitivity, WorkingDirectoryPolicy,
    };

    fn blank(name: &str) -> Placeholder {
        Placeholder {
            name: name.into(),
            prompt: format!("Which {name}?"),
            required: true,
            default: None,
            sensitivity: PlaceholderSensitivity::Public,
        }
    }

    fn typed(command: &str) -> QuickAction {
        let parsed = parse_command_with_blanks(command).expect("fixture parses");
        let (template, placeholders) = parsed.into_template(&[]);
        QuickAction {
            id: "typed-1".into(),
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
    fn wrapped_guidance_keeps_every_word_and_fits_a_row() {
        let text = "Saved for Bash, not for PowerShell. It shows only in terminals that use that shell, so nothing is lost.";
        let lines = wrap_guidance(text);
        assert!(lines.len() >= 2);
        assert!(lines
            .iter()
            .all(|line| line.chars().count() <= WRAP_GUIDANCE_CHARS));
        assert_eq!(lines.join(" "), text);
        assert!(wrap_guidance("").is_empty());
        // A word longer than a row is cut instead of being lost.
        let long = "x".repeat(WRAP_GUIDANCE_CHARS * 2 + 5);
        let cut = wrap_guidance(&long);
        assert_eq!(cut.concat(), long);
        assert!(cut
            .iter()
            .all(|line| line.chars().count() <= WRAP_GUIDANCE_CHARS));
    }

    #[test]
    fn a_long_command_is_shown_whole_across_rows() {
        let command = format!("git 'log' '{}'", "a".repeat(400));
        let rows = command_display_rows(&command);
        assert!(rows.len() > 6, "no row cap may hide the end of a command");
        assert!(rows
            .iter()
            .all(|row| row.chars().count() <= PREVIEW_ROW_CHARS));
        assert_eq!(rows.concat(), command);
        assert_eq!(command_display_rows(""), vec![String::new()]);
        // Multi-byte characters are never cut in the middle.
        let wide = "é".repeat(PREVIEW_ROW_CHARS + 3);
        assert_eq!(command_display_rows(&wide).concat(), wide);
    }

    #[test]
    fn the_review_shows_the_whole_command_or_the_whole_reason() {
        let command = format!("kubectl 'logs' '{}'", "p".repeat(200));
        let view = QuickActionReviewView::new(
            "a".into(),
            "Logs".into(),
            command.clone(),
            QuickActionRisk::ReadOnly,
            QuickActionMode::Insert,
        );
        assert_eq!(view.command_lines.concat(), command);
        let reason = "This action needs another folder. Change folder in the shell, or use an action that runs where you are.";
        let view = QuickActionReviewView::new(
            "a".into(),
            "Logs".into(),
            reason.into(),
            QuickActionRisk::ReadOnly,
            QuickActionMode::Unavailable,
        );
        assert_eq!(view.command_lines.join(" "), reason);
        assert!(view
            .command_lines
            .iter()
            .all(|line| line.chars().count() <= MAX_GUIDANCE_LINE_CHARS));
    }

    #[test]
    fn pasting_tidies_one_line_and_refuses_the_rest() {
        assert_eq!(
            single_line_paste("git status\n").as_deref(),
            Some("git status")
        );
        assert_eq!(
            single_line_paste("git status\r\n").as_deref(),
            Some("git status")
        );
        assert_eq!(
            single_line_paste("git\tstatus").as_deref(),
            Some("git status")
        );
        assert_eq!(single_line_paste("").as_deref(), Some(""));
        assert_eq!(single_line_paste("one\ntwo"), None);
        assert_eq!(single_line_paste("bell\u{7}"), None);
        assert_eq!(single_line_paste("esc\u{1b}[31m"), None);
    }

    #[test]
    fn the_list_says_which_actions_are_off_or_for_another_shell() {
        let mut action = typed("kubectl logs {pod}");
        assert_eq!(manage_detail(&action), "Read-only · Bash");
        action.enabled = false;
        assert_eq!(manage_detail(&action), "Off · Read-only · Bash");
        action.shells = vec![ShellKind::Bash, ShellKind::Zsh];
        assert!(manage_detail(&action).ends_with("2 shells"));
        action.shells = vec![
            ShellKind::Bash,
            ShellKind::Zsh,
            ShellKind::Fish,
            ShellKind::Cmd,
            ShellKind::Powershell,
        ];
        assert!(manage_detail(&action).ends_with("Every shell"));
        action.provenance = ActionProvenance::BuiltIn {
            pack_id: "p".into(),
            version: "1".into(),
        };
        assert!(manage_detail(&action).contains("Ready-made"));
        assert!(is_starter_copy(&action));
    }

    #[test]
    fn a_table_column_is_set_replaced_cleared_and_pruned() {
        let one = with_column(None, "pod", " Name ").expect("a column was named");
        assert_eq!(column_for(Some(&one), "pod"), Some("Name"));
        let replaced = with_column(Some(one.clone()), "pod", "Pod").unwrap();
        assert_eq!(replaced.bindings.len(), 1);
        assert_eq!(column_for(Some(&replaced), "pod"), Some("Pod"));
        // Clearing the last column leaves no table action at all.
        assert!(with_column(Some(replaced.clone()), "pod", "  ").is_none());
        let two = with_column(Some(replaced), "ns", "Namespace").unwrap();
        assert_eq!(table_row_summary(Some(&two)), "Pod +1");
        assert_eq!(table_row_summary(None), "Off");
        // A blank that left the command takes its column with it.
        let kept = prune_table_row(Some(two.clone()), &[blank("pod")]).unwrap();
        assert_eq!(kept.bindings.len(), 1);
        assert!(prune_table_row(Some(two), &[blank("other")]).is_none());
        assert!(prune_table_row(None, &[blank("pod")]).is_none());
    }

    #[test]
    fn required_columns_are_trimmed_unique_and_bounded() {
        assert_eq!(
            parse_required_columns(" Name , Status,, name ,Ready "),
            ["Name", "Status", "Ready"]
        );
        assert!(parse_required_columns(" , ").is_empty());
        let many = (0..MAX_TABLE_REQUIRED_COLUMNS + 5)
            .map(|index| format!("c{index}"))
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(
            parse_required_columns(&many).len(),
            MAX_TABLE_REQUIRED_COLUMNS
        );
        assert!(column_name_problem("Name").is_none());
        assert!(
            column_name_problem(&"n".repeat(MAX_TABLE_COLUMN_NAME_BYTES + 1)).is_some()
        );
    }

    #[test]
    fn the_table_page_lists_each_blank_and_hides_secrets() {
        let mut secret = blank("token");
        secret.sensitivity = PlaceholderSensitivity::SecretReference;
        let placeholders = [blank("pod"), secret];
        let rows = table_row_controls(&placeholders, None);
        let ids: Vec<&str> = rows
            .iter()
            .filter(|row| !row.id.is_empty())
            .map(|row| row.id.as_str())
            .collect();
        assert_eq!(ids, ["column:0", "editor"]);
        let bound = with_column(None, "pod", "Name");
        let rows = table_row_controls(&placeholders, bound.as_ref());
        assert!(rows.iter().any(|row| row.id == TABLE_REQUIRES_CONTROL_ID));
        assert!(rows.iter().any(|row| row.id == TABLE_OFF_CONTROL_ID));
        assert!(rows
            .iter()
            .any(|row| row.label == "Column for {pod}" && row.detail == "Name"));
        for row in &rows {
            assert!(row.label.chars().count() <= MAX_GUIDANCE_LINE_CHARS);
        }
    }

    #[test]
    fn a_command_must_name_a_program_not_a_path() {
        for line in ["./deploy {env}", "/usr/bin/git status", "../tool {x}"] {
            assert_eq!(
                parse_command_with_blanks(line).unwrap_err(),
                BlanksProblem::ProgramNotAName,
                "{line}"
            );
        }
        assert!(parse_command_with_blanks("git switch {branch}").is_ok());
        assert!(
            BlanksProblem::ProgramNotAName.message().chars().count()
                <= MAX_GUIDANCE_LINE_CHARS
        );
    }

    #[test]
    fn every_review_problem_is_plain_language_that_fits_a_row() {
        for error in [
            ExpansionError::MissingPlaceholder("pod".into()),
            ExpansionError::UnsafeValue,
            ExpansionError::UnsupportedShell,
            ExpansionError::CommandTooLarge,
            ExpansionError::SecretReferenceUnavailable("token".into()),
            ExpansionError::Disabled,
            ExpansionError::ExactLaunchDisabled,
            ExpansionError::WorkflowNeedsReview,
        ] {
            let text = review_problem(&error, "PowerShell");
            assert!(
                text.chars().count() <= MAX_GUIDANCE_LINE_CHARS + 8,
                "{text}"
            );
            for jargon in ["D3", "broker", "future", "expanded"] {
                assert!(!text.contains(jargon), "{text}");
            }
        }
        assert!(review_problem(&ExpansionError::UnsafeValue, "CMD").contains("CMD"));
    }

    #[test]
    fn a_refused_value_is_asked_for_again_with_the_reason() {
        let pod = blank("pod");
        assert_eq!(value_prompt(&pod, None), "Which pod? (required)");
        assert_eq!(
            value_prompt(&pod, Some("A value is needed")),
            "A value is needed · Which pod? (required)"
        );
        let mut optional = blank("ns");
        optional.required = false;
        assert!(value_prompt(&optional, None).ends_with("(optional)"));
    }

    #[test]
    fn a_saved_action_that_will_not_show_says_why() {
        assert!(hidden_after_save(true, &[ShellKind::Bash], ShellKind::Bash).is_none());
        let off = hidden_after_save(false, &[ShellKind::Bash], ShellKind::Bash).unwrap();
        assert!(off[0].contains("turned off"));
        let other =
            hidden_after_save(true, &[ShellKind::Bash, ShellKind::Zsh], ShellKind::Fish)
                .unwrap();
        assert!(other[0].contains("Bash, Zsh") && other[0].contains("Fish"));
        let rows = saved_controls("Show logs", &other);
        assert_eq!(rows.last().unwrap().id, "manage");
        assert!(rows.iter().any(|row| row.id == BACK_TO_LIST_CONTROL_ID));
        for row in rows.iter().filter(|row| row.id.is_empty()) {
            assert!(row.label.chars().count() <= MAX_GUIDANCE_LINE_CHARS);
        }
        assert!(starter_added_line("Git status").contains("never run"));
    }

    #[test]
    fn an_import_names_what_arrives_and_what_it_replaces() {
        let items: Vec<ImportItem> = (0..9)
            .map(|index| ImportItem {
                name: format!("Action {index}"),
                risk: QuickActionRisk::Destructive,
                replaces: index == 1,
            })
            .collect();
        let rows = import_listing_controls(&items);
        assert_eq!(rows.len(), MAX_LISTED_IMPORTS + 1);
        assert!(rows.iter().all(|row| row.id.is_empty()));
        assert_eq!(rows[0].label, "Action 0");
        assert_eq!(rows[0].detail, risk_label(QuickActionRisk::Destructive));
        assert!(rows[1].detail.ends_with("Replaces yours"));
        assert_eq!(rows.last().unwrap().label, "…and 3 more.");
        assert!(import_listing_controls(&[]).is_empty());
    }

    #[test]
    fn a_starter_review_shows_the_whole_command() {
        let (_, entry) = builtin_packs()
            .iter()
            .flat_map(|pack| pack.actions.iter().map(move |entry| (pack, entry)))
            .next()
            .expect("a starter exists");
        let rows = starter_review_controls(entry, false);
        let command: String = rows
            .iter()
            .filter(|row| row.style == RowStyle::Code)
            .map(|row| row.label.as_str())
            .collect();
        assert!(
            command.starts_with(&starter_command_preview(entry)[..1]),
            "{command}"
        );
        assert_eq!(command, starter_command_preview(entry));
    }
}

#[cfg(test)]
mod ssh_shortcut_tests {
    use super::*;
    use crate::quick_action_manager::{manager_detail, SshHostStatus};
    use automexia_command_productivity::actions::{
        validate_quick_actions, ActionProvenance, ActionScope, ActionTemplate,
        ExecutionMode, QuickAction, QuickActionDocument, RiskClass, ShellKind,
        WorkingDirectoryPolicy, QUICK_ACTION_SCHEMA_VERSION,
    };

    fn host(id: &str, name: &str) -> SshHostChoice {
        SshHostChoice {
            id: id.into(),
            name: name.into(),
            target: format!("deploy@{name}.example.test:22"),
            favorite: false,
            production: false,
        }
    }

    fn shortcut(host: Option<&str>, command: Option<&str>) -> QuickAction {
        QuickAction {
            id: "ssh.web-01".into(),
            display_name: "Connect to web-01".into(),
            description: String::new(),
            tags: vec![],
            scope: ActionScope::GlobalUser,
            shells: vec![ShellKind::Bash],
            template: ActionTemplate::SshHost {
                host: host.map(str::to_owned),
                remote_command: command.map(str::to_owned),
            },
            placeholders: vec![],
            working_directory_policy: WorkingDirectoryPolicy::Inherit,
            risk: RiskClass::Mutating,
            execution: ExecutionMode::Insert,
            provenance: ActionProvenance::User,
            enabled: true,
            alias_projection: None,
            table_row: None,
        }
    }

    fn ids(rows: &[QuickActionControl]) -> Vec<&str> {
        rows.iter()
            .filter(|row| !row.id.is_empty())
            .map(|row| row.id.as_str())
            .collect()
    }

    #[test]
    fn the_editor_chooser_lists_saved_hosts_then_ask_then_back() {
        let hosts = [
            host("saved-profile-a", "web-01"),
            host("saved-profile-b", "db-01"),
        ];
        let rows = ssh_host_editor_controls(&hosts, SshHostSelection::AskEachTime);
        assert_eq!(
            ids(&rows),
            [
                "ssh-pick:saved-profile-a",
                "ssh-pick:saved-profile-b",
                SSH_HOST_ASK_CONTROL_ID,
                "editor"
            ]
        );
        // Explanations come first so the first highlighted row is a choice.
        let first = rows.iter().position(|row| !row.id.is_empty()).unwrap();
        assert!(rows[..first].iter().all(|row| row.id.is_empty()));
        assert!(rows[0].label.contains("Connection Hub"));
    }

    #[test]
    fn the_chooser_marks_the_current_choice_only() {
        let hosts = [
            host("saved-profile-a", "web-01"),
            host("saved-profile-b", "db-01"),
        ];
        let rows =
            ssh_host_editor_controls(&hosts, SshHostSelection::Host("saved-profile-b"));
        let value =
            |id: &str| rows.iter().find(|row| row.id == id).unwrap().detail.clone();
        assert!(value("ssh-pick:saved-profile-b").starts_with("Selected"));
        assert!(!value("ssh-pick:saved-profile-a").contains("Selected"));
        assert!(!value(SSH_HOST_ASK_CONTROL_ID).contains("Selected"));

        let asking = ssh_host_editor_controls(&hosts, SshHostSelection::AskEachTime);
        let ask = asking
            .iter()
            .find(|row| row.id == SSH_HOST_ASK_CONTROL_ID)
            .unwrap();
        assert!(ask.detail.starts_with("Selected"));
    }

    #[test]
    fn a_host_that_is_gone_is_said_so_and_never_offered() {
        let hosts = [host("saved-profile-a", "web-01")];
        let rows = ssh_host_editor_controls(
            &hosts,
            SshHostSelection::Host("saved-profile-gone"),
        );
        assert!(rows.iter().any(|row| row.label.contains("no longer saved")));
        assert!(!ids(&rows).contains(&"ssh-pick:saved-profile-gone"));
        // Leaving it as it is stays possible, and so does choosing again.
        assert!(ids(&rows).contains(&"ssh-pick:saved-profile-a"));
        assert!(ids(&rows).contains(&SSH_HOST_ASK_CONTROL_ID));
    }

    #[test]
    fn with_no_saved_hosts_the_page_says_where_to_save_one_and_adds_none() {
        let rows = ssh_host_editor_controls(&[], SshHostSelection::AskEachTime);
        let text: Vec<&str> = rows.iter().map(|row| row.label.as_str()).collect();
        assert!(text
            .iter()
            .any(|label| label.contains("No hosts are saved yet")));
        assert!(text.iter().any(|label| label.contains("Connection Hub")));
        // Quick Actions only reads hosts: nothing here creates or edits one.
        assert!(ids(&rows)
            .iter()
            .all(|id| matches!(*id, SSH_HOST_ASK_CONTROL_ID | "editor")));
        for row in &rows {
            let words = format!("{} {}", row.label, row.detail).to_lowercase();
            assert!(
                !words.contains("add host") && !words.contains("edit host"),
                "{words}"
            );
        }
        let use_rows = ssh_host_use_controls(&[]);
        assert_eq!(ids(&use_rows), [BACK_TO_LIST_CONTROL_ID]);
        assert!(use_rows
            .iter()
            .any(|row| row.label.contains("Connection Hub")));
    }

    #[test]
    fn the_use_chooser_lists_hosts_without_the_ask_option() {
        let hosts = [host("saved-profile-a", "web-01")];
        let rows = ssh_host_use_controls(&hosts);
        assert_eq!(
            ids(&rows),
            ["ssh-use:saved-profile-a", BACK_TO_LIST_CONTROL_ID]
        );
    }

    #[test]
    fn the_chooser_marks_production_and_favorite_hosts_before_the_destination() {
        let mut busy = host("saved-profile-a", "web-01");
        busy.production = true;
        busy.favorite = true;
        let rows = ssh_host_use_controls(&[busy]);
        let row = rows
            .iter()
            .find(|row| row.id.starts_with("ssh-use:"))
            .unwrap();
        assert_eq!(
            row.detail,
            "Production · Favorite · deploy@web-01.example.test:22"
        );
    }

    #[test]
    fn a_long_host_list_is_bounded_and_says_how_many_were_left_out() {
        let hosts: Vec<SshHostChoice> = (0..MAX_SSH_HOST_CHOICES + 25)
            .map(|index| {
                host(&format!("saved-profile-{index}"), &format!("host-{index}"))
            })
            .collect();
        let rows = ssh_host_use_controls(&hosts);
        let listed = rows
            .iter()
            .filter(|row| row.id.starts_with("ssh-use:"))
            .count();
        assert_eq!(listed, MAX_SSH_HOST_CHOICES);
        assert!(rows
            .iter()
            .any(|row| row.label.contains(&format!("{} hosts", hosts.len()))));
    }

    #[test]
    fn chooser_lines_fit_one_palette_row() {
        let rows = ssh_host_editor_controls(&[], SshHostSelection::AskEachTime);
        for row in rows.iter().filter(|row| row.id.is_empty()) {
            assert!(
                row.label.chars().count() <= MAX_GUIDANCE_LINE_CHARS,
                "{:?}",
                row.label
            );
        }
        for row in ssh_host_use_controls(&[])
            .iter()
            .filter(|row| row.id.is_empty())
        {
            assert!(
                row.label.chars().count() <= MAX_GUIDANCE_LINE_CHARS,
                "{:?}",
                row.label
            );
        }
    }

    #[test]
    fn the_new_page_offers_the_shortcut_and_its_hint_never_promises_a_connection() {
        let ids = create_choice_controls()
            .into_iter()
            .map(|row| row.id)
            .collect::<Vec<_>>();
        assert!(ids.iter().any(|id| id == CREATE_SSH_CONTROL_ID));
        let hint = new_draft_hint(NewActionKind::SshHost);
        assert!(hint.contains("never connects"), "{hint}");
    }

    #[test]
    fn a_shortcut_previews_a_stand_in_host_and_its_command_without_a_host_name() {
        let preview = template_command_preview(
            &shortcut(Some("saved-profile-a"), Some("uptime")).template,
        );
        assert_eq!(preview, "ssh <saved host> uptime");
        let login = template_command_preview(&shortcut(None, None).template);
        assert_eq!(login, "ssh <saved host>");
        // The identifier of a host is never shown as if it were a name.
        assert!(!preview.contains("saved-profile"));
    }

    #[test]
    fn list_rows_say_which_host_and_keep_the_conflict_count() {
        let item = QuickActionListItem::new(
            "ssh.web-01".into(),
            "Connect to web-01".into(),
            String::new(),
            "User".into(),
            QuickActionRisk::Mutating,
            2,
        )
        .with_ssh_host("web-01");
        assert_eq!(
            item.metadata_label,
            "Changes things · SSH · web-01 · 2 conflict(s)"
        );
        assert!(item.ssh_host);
        assert!(item.accessibility_label.contains("SSH shortcut, web-01"));
        assert!(item
            .accessibility_label
            .ends_with("shadows 2 lower-priority definition(s)"));
        let plain = QuickActionListItem::new(
            "x".into(),
            "X".into(),
            String::new(),
            "User".into(),
            QuickActionRisk::ReadOnly,
            0,
        );
        assert!(!plain.ssh_host);
    }

    #[test]
    fn a_production_host_asks_for_a_second_confirmation_and_says_so() {
        let view = QuickActionReviewView::new(
            "ssh.web-01".into(),
            "Connect to web-01".into(),
            "ssh web-01".into(),
            QuickActionRisk::ReadOnly,
            QuickActionMode::Insert,
        );
        assert!(!view.requires_second_confirmation);
        let calm = view.clone().with_ssh_host("web-01", false);
        assert!(!calm.requires_second_confirmation);
        assert_eq!(calm.command_context_label, "SSH · web-01");
        let busy = view.with_ssh_host("web-01", true);
        assert!(busy.requires_second_confirmation);
        assert_eq!(busy.command_context_label, "SSH · web-01 · Production");
        assert!(busy.accessibility_label.contains("marked production"));
        // The review stays about a command that is never run.
        assert!(busy
            .accessibility_label
            .contains("Command remains unexecuted"));
        assert!(!busy.provider_context);
    }

    #[test]
    fn a_destructive_shortcut_to_a_calm_host_still_asks_twice() {
        let view = QuickActionReviewView::new(
            "ssh.web-01".into(),
            "Reboot web-01".into(),
            "ssh web-01 'sudo reboot'".into(),
            QuickActionRisk::Destructive,
            QuickActionMode::Insert,
        )
        .with_ssh_host("web-01", false);
        assert!(view.requires_second_confirmation);
    }

    #[test]
    fn saving_problems_for_a_shortcut_read_as_plain_sentences() {
        let mut bad_host = shortcut(Some("web 01"), None);
        let error = validate_quick_actions(QuickActionDocument {
            schema_version: QUICK_ACTION_SCHEMA_VERSION,
            revision: 0,
            actions: vec![bad_host.clone()],
        })
        .unwrap_err();
        assert_eq!(
            save_problem_message(&error),
            "The saved host cannot be used. Pick the host again."
        );
        bad_host.template = ActionTemplate::SshHost {
            host: Some("saved-profile-a".into()),
            remote_command: Some("uptime\nreboot".into()),
        };
        let error = validate_quick_actions(QuickActionDocument {
            schema_version: QUICK_ACTION_SCHEMA_VERSION,
            revision: 0,
            actions: vec![bad_host],
        })
        .unwrap_err();
        assert_eq!(
            save_problem_message(&error),
            "Command on the host has a hidden control character. Remove it."
        );
        let mut dashed = shortcut(Some("saved-profile-a"), None);
        dashed.template = ActionTemplate::SshHost {
            host: Some("saved-profile-a".into()),
            remote_command: Some("-oProxyCommand=touch x".into()),
        };
        let error = validate_quick_actions(QuickActionDocument {
            schema_version: QUICK_ACTION_SCHEMA_VERSION,
            revision: 0,
            actions: vec![dashed],
        })
        .unwrap_err();
        assert_eq!(
            save_problem_message(&error),
            "A command on the host cannot start with a dash, because ssh would read it \
             as one of its own options. Start with the command's name."
        );
        let mut copy = shortcut(Some("saved-profile-a"), None);
        copy.execution = ExecutionMode::RunWorkflow;
        let error = validate_quick_actions(QuickActionDocument {
            schema_version: QUICK_ACTION_SCHEMA_VERSION,
            revision: 0,
            actions: vec![copy],
        })
        .unwrap_err();
        assert!(!save_problem_message(&error).is_empty());
    }

    #[test]
    fn the_manager_page_names_the_host_or_says_why_it_cannot() {
        let action = shortcut(Some("saved-profile-a"), Some("uptime"));
        let all = [action.clone()];
        let page = |status| {
            manager_detail(&action, &all, ShellKind::Bash, "", None, Some(status))
        };
        let text = |status| {
            page(status)
                .controls
                .iter()
                .map(|row| format!("{} {}", row.label, row.detail))
                .collect::<Vec<_>>()
                .join("\n")
        };
        assert!(text(SshHostStatus::Saved("web-01")).contains("Host web-01"));
        assert!(text(SshHostStatus::AskEachTime).contains("Host Asked each time"));
        let gone = text(SshHostStatus::NotSaved);
        assert!(gone.contains("Host No longer saved"));
        assert!(gone.contains("Pick another host in the editor"));
        assert!(text(SshHostStatus::Unknown).contains("Host Not loaded yet"));
        // The page never shows the identifier a shortcut keeps.
        assert!(!text(SshHostStatus::Saved("web-01")).contains("saved-profile"));
        // Other actions have no Host row.
        let mut ordinary = shortcut(None, None);
        ordinary.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: "ls".into(),
        };
        let plain = manager_detail(&ordinary, &[], ShellKind::Bash, "", None, None);
        assert!(plain.controls.iter().all(|row| row.label != "Host"));
    }

    #[test]
    fn exports_say_how_many_shortcuts_were_left_out() {
        let rows = export_done_controls(
            ExportSummary {
                exported: 3,
                not_shareable: 0,
                tied_to_a_folder: 0,
                tied_to_a_host: 2,
            },
            "actions.toml",
        );
        assert!(rows
            .iter()
            .any(|row| row.label == "2 tied to a saved host are left out."));
        let quiet = export_done_controls(
            ExportSummary {
                exported: 3,
                not_shareable: 0,
                tied_to_a_folder: 0,
                tied_to_a_host: 0,
            },
            "actions.toml",
        );
        assert!(quiet.iter().all(|row| !row.label.contains("saved host")));
    }
}
