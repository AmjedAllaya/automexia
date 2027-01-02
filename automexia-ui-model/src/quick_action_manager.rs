//! Renderer-independent pages of the Quick Actions manager.
//!
//! The manager is where a person looks after the actions they have saved: sees
//! what is there and what each one does, turns actions on or off, edits, copies
//! and deletes them, one at a time or many at once, and takes a change back. This
//! module owns what those pages say and which changes they make. It holds no
//! state: every page is rebuilt from the saved actions, so it can never disagree
//! with them. The application owns the state (which page, which filter) and the
//! store that applies a [`ManagerChange`].

use std::collections::HashSet;

use automexia_command_productivity::actions::{
    builtin_packs, ActionProvenance, ActionTemplate, ExecutionMode, QuickAction,
    ShellKind,
};

use crate::quick_actions::{
    command_display_rows, hidden_after_save, manage_detail_parts, risk_label, shell_name,
    table_row_summary, template_command_preview, wrap_guidance, QuickActionControl,
    BACK_TO_LIST_CONTROL_ID, SHARE_CONTROL_ID, SHARE_PAGE_TITLE, STARTERS_CONTROL_ID,
    WRAP_GUIDANCE_CHARS,
};
use crate::quick_use::{COPY_CONTROL_ID, USE_CONTROL_ID};

/// Title of the manager's list page.
pub const MANAGER_PAGE_TITLE: &str = "Edit or delete actions";
/// Prefix of the row that opens one action's page; the action's id follows.
pub const MANAGER_OPEN_PREFIX: &str = "manage-open:";
/// Row that moves to the next filter of the list.
pub const MANAGER_FILTER_CONTROL_ID: &str = "manager-filter";
/// Row that goes up one page (action to list, confirmation to what asked).
pub const MANAGER_BACK_CONTROL_ID: &str = "manager-back";
/// Row that takes the last change back.
pub const MANAGER_UNDO_CONTROL_ID: &str = "manager-undo";
/// Row that opens the editor for the action being looked at.
pub const MANAGER_EDIT_CONTROL_ID: &str = "manager-edit";
/// Row that opens an editable copy of the action being looked at.
pub const MANAGER_DUPLICATE_CONTROL_ID: &str = "manager-duplicate";
/// Row that turns the action being looked at on or off.
pub const MANAGER_TOGGLE_CONTROL_ID: &str = "manager-toggle";
/// Row that keeps the action being looked at at the top of the list, or lets it go.
pub const MANAGER_PIN_CONTROL_ID: &str = "manager-pin";
/// Row that asks whether to delete the action being looked at.
pub const MANAGER_DELETE_CONTROL_ID: &str = "manager-delete";
/// Row that deletes the action being looked at.
pub const MANAGER_CONFIRM_DELETE_CONTROL_ID: &str = "manager-confirm-delete";
/// Row that opens the page for changing every action in the filter.
pub const MANAGER_BULK_CONTROL_ID: &str = "manager-bulk";
/// Row that turns every action in the filter off.
pub const MANAGER_BULK_OFF_CONTROL_ID: &str = "manager-bulk-off";
/// Row that turns every action in the filter on.
pub const MANAGER_BULK_ON_CONTROL_ID: &str = "manager-bulk-on";
/// Row that asks whether to delete every action in the filter.
pub const MANAGER_BULK_DELETE_CONTROL_ID: &str = "manager-bulk-delete";
/// Row that deletes every action in the filter.
pub const MANAGER_BULK_CONFIRM_DELETE_CONTROL_ID: &str = "manager-bulk-confirm-delete";

/// Title of the page that changes many actions at once.
pub const MANAGER_BULK_PAGE_TITLE: &str = "Change many actions";

/// Longest name put inside a sentence or title; longer names are cut with `…`.
const NAME_CHARS: usize = 34;
/// Names listed on the page that confirms deleting many actions.
const LISTED_NAMES: usize = 6;
/// Rows of command shown on an action's page before the rest is left out.
const MAX_COMMAND_ROWS: usize = 10;
/// Workflow steps shown on an action's page.
const MAX_STEP_ROWS: usize = 8;
/// Rows of description shown on an action's page.
const MAX_DESCRIPTION_ROWS: usize = 4;
/// Longest note shown beside a name on the list. The palette cuts what does not
/// fit, so the least important facts are left off instead of cut in the middle.
const ROW_DETAIL_CHARS: usize = 33;

/// Which saved actions the list shows. A filter never changes what is saved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ManagerFilter {
    /// Every saved action.
    #[default]
    All,
    /// Actions the person made or imported.
    Yours,
    /// Actions added from a reviewed starter pack.
    Starters,
    /// Actions that are turned off.
    Off,
    /// Actions that are on but are for other shells than the one in use.
    OtherShells,
}

impl ManagerFilter {
    const CYCLE: [Self; 5] = [
        Self::All,
        Self::Yours,
        Self::Starters,
        Self::Off,
        Self::OtherShells,
    ];

    /// Name shown on the filter row and in sentences.
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "All actions",
            Self::Yours => "Your actions",
            Self::Starters => "Ready-made",
            Self::Off => "Turned off",
            Self::OtherShells => "Other shells",
        }
    }

    /// Why a filter's actions are worth a look, for the page that changes many.
    pub const fn explanation(self) -> &'static str {
        match self {
            Self::All => "Every saved action.",
            Self::Yours => "Actions you made or imported.",
            Self::Starters => "Actions added from the ready-made list.",
            Self::Off => "Actions that are turned off.",
            Self::OtherShells => "On, but for other shells than this terminal's.",
        }
    }

    /// Whether `action` belongs to this filter in a terminal that uses `current`.
    pub fn matches(self, action: &QuickAction, current: ShellKind) -> bool {
        match self {
            Self::All => true,
            Self::Yours => matches!(
                action.provenance,
                ActionProvenance::User | ActionProvenance::Imported { .. }
            ),
            Self::Starters => {
                matches!(action.provenance, ActionProvenance::BuiltIn { .. })
            }
            Self::Off => !action.enabled,
            Self::OtherShells => action.enabled && !action.shells.contains(&current),
        }
    }

    /// The filter after this one that has at least one action, so a press of the
    /// filter row never lands on an empty list. `All` always qualifies.
    pub fn next(self, actions: &[QuickAction], current: ShellKind) -> Self {
        let start = Self::CYCLE
            .iter()
            .position(|filter| *filter == self)
            .unwrap_or(0);
        (1..=Self::CYCLE.len())
            .map(|step| Self::CYCLE[(start + step) % Self::CYCLE.len()])
            .find(|filter| {
                *filter == Self::All
                    || actions.iter().any(|action| filter.matches(action, current))
            })
            .unwrap_or(Self::All)
    }
}

/// How many saved actions each filter holds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ManagerCounts {
    pub all: usize,
    pub yours: usize,
    pub starters: usize,
    pub off: usize,
    pub other_shells: usize,
}

impl ManagerCounts {
    /// Counts `actions` for a terminal that uses `current`.
    pub fn of(actions: &[QuickAction], current: ShellKind) -> Self {
        let count = |filter: ManagerFilter| {
            actions
                .iter()
                .filter(|action| filter.matches(action, current))
                .count()
        };
        Self {
            all: actions.len(),
            yours: count(ManagerFilter::Yours),
            starters: count(ManagerFilter::Starters),
            off: count(ManagerFilter::Off),
            other_shells: count(ManagerFilter::OtherShells),
        }
    }

    /// The count for one filter.
    pub const fn of_filter(self, filter: ManagerFilter) -> usize {
        match filter {
            ManagerFilter::All => self.all,
            ManagerFilter::Yours => self.yours,
            ManagerFilter::Starters => self.starters,
            ManagerFilter::Off => self.off,
            ManagerFilter::OtherShells => self.other_shells,
        }
    }

    /// One sentence that says what is saved, such as `12 saved · 3 starters`.
    /// Only the groups that exist are named.
    pub fn summary(self) -> String {
        let mut parts = vec![format!("{} saved", self.all)];
        if self.starters > 0 {
            parts.push(format!("{} ready-made", self.starters));
        }
        if self.off > 0 {
            parts.push(format!("{} off", self.off));
        }
        if self.other_shells > 0 {
            parts.push(format!("{} for other shells", self.other_shells));
        }
        parts.join(" · ")
    }
}

/// Saved actions in the order the list shows them: the person's own first, then
/// imported ones, workspace tasks and starters, each group by name (ignoring
/// case) and then by identifier, so the order is the same on every redraw and
/// after every change.
pub fn manager_order(actions: &[QuickAction]) -> Vec<&QuickAction> {
    let group = |action: &QuickAction| match action.provenance {
        ActionProvenance::User => 0_u8,
        ActionProvenance::Imported { .. } => 1,
        ActionProvenance::WorkspaceTask { .. } => 2,
        ActionProvenance::BuiltIn { .. } => 3,
    };
    let mut ordered: Vec<&QuickAction> = actions.iter().collect();
    ordered.sort_by_cached_key(|action| {
        (
            group(action),
            action.display_name.to_lowercase(),
            action.id.clone(),
        )
    });
    ordered
}

/// The actions a filter shows, in list order.
pub fn manager_shown(
    actions: &[QuickAction],
    filter: ManagerFilter,
    current: ShellKind,
) -> Vec<&QuickAction> {
    let mut shown = manager_order(actions);
    shown.retain(|action| filter.matches(action, current));
    shown
}

/// A page the manager shows: its title and its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerPage {
    pub title: String,
    pub controls: Vec<QuickActionControl>,
}

/// What the list needs to be drawn.
pub struct ManagerListInput<'a> {
    pub actions: &'a [QuickAction],
    pub filter: ManagerFilter,
    /// The shell of the terminal the person is in.
    pub current_shell: ShellKind,
    /// What the last change did, or why it did not happen. Empty for nothing.
    pub notice: &'a str,
    /// What Undo would do, if there is something to take back.
    pub undo: Option<&'a str>,
}

/// The list page, and the filter it is really showing. A filter that no longer
/// holds an action (the last one was turned on, say) shows everything instead
/// of an empty list, so the caller keeps `filter` from the result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerList {
    pub page: ManagerPage,
    pub filter: ManagerFilter,
    /// How many actions the list shows.
    pub shown: usize,
}

fn text(label: impl Into<String>) -> QuickActionControl {
    QuickActionControl::new("", label, "")
}

fn text_rows(sentence: &str) -> Vec<QuickActionControl> {
    wrap_guidance(sentence).into_iter().map(text).collect()
}

fn undo_row(undo: Option<&str>) -> Option<QuickActionControl> {
    undo.map(|what| QuickActionControl::new(MANAGER_UNDO_CONTROL_ID, "Undo", what))
}

fn back_to_actions() -> QuickActionControl {
    QuickActionControl::new(BACK_TO_LIST_CONTROL_ID, "Back to Quick Actions", "Esc")
}

/// `name` cut to a length that fits inside a sentence or a title.
pub fn short_name(name: &str) -> String {
    let name = name.trim();
    if name.chars().count() <= NAME_CHARS {
        return name.to_owned();
    }
    let kept: String = name.chars().take(NAME_CHARS - 1).collect();
    format!("{}…", kept.trim_end())
}

fn plural_actions(count: usize) -> String {
    if count == 1 {
        "1 action".into()
    } else {
        format!("{count} actions")
    }
}

/// The list page: what is saved, the filter, and one row per action.
pub fn manager_list(input: &ManagerListInput<'_>) -> ManagerList {
    let counts = ManagerCounts::of(input.actions, input.current_shell);
    let filter = if counts.of_filter(input.filter) == 0 {
        ManagerFilter::All
    } else {
        input.filter
    };
    let mut controls = text_rows(input.notice);
    controls.extend(undo_row(input.undo));

    if input.actions.is_empty() {
        controls.extend(text_rows("Nothing is saved yet."));
        controls.extend(text_rows("Make your own, or add a ready-made one."));
        controls.push(QuickActionControl::new(
            "new-action",
            "New Quick Action",
            "Choose a kind",
        ));
        controls.push(QuickActionControl::new(
            STARTERS_CONTROL_ID,
            "Add ready-made actions",
            "Git, Docker…",
        ));
        controls.push(QuickActionControl::new(
            SHARE_CONTROL_ID,
            SHARE_PAGE_TITLE,
            "Bring actions in or back them up",
        ));
        controls.push(back_to_actions());
        return ManagerList {
            page: ManagerPage {
                title: MANAGER_PAGE_TITLE.into(),
                controls,
            },
            filter,
            shown: 0,
        };
    }

    controls.extend(text_rows(&counts.summary()));
    controls.push(QuickActionControl::new(
        "new-action",
        "New Quick Action",
        "Choose a kind",
    ));
    let shown = manager_shown(input.actions, filter, input.current_shell);
    // A filter is worth offering only when it would hide something.
    let can_narrow = [
        counts.yours,
        counts.starters,
        counts.off,
        counts.other_shells,
    ]
    .iter()
    .any(|&group| group > 0 && group < counts.all);
    if filter != ManagerFilter::All || can_narrow {
        controls.push(QuickActionControl::new(
            MANAGER_FILTER_CONTROL_ID,
            "Filter the list",
            if filter == ManagerFilter::All {
                format!("{} · {}", filter.label(), counts.all)
            } else {
                format!("{} · {} of {}", filter.label(), shown.len(), counts.all)
            },
        ));
    }
    controls.push(QuickActionControl::heading("Click an action to change it"));
    controls.extend(shown.iter().map(|action| {
        QuickActionControl::new(
            format!("{MANAGER_OPEN_PREFIX}{}", action.id),
            action.display_name.clone(),
            row_detail(action, filter),
        )
    }));
    if shown.len() > 1 {
        controls.push(QuickActionControl::new(
            MANAGER_BULK_CONTROL_ID,
            "Change many at once…",
            format!("{} · {}", filter.label(), shown.len()),
        ));
    }
    controls.push(back_to_actions());
    ManagerList {
        page: ManagerPage {
            title: MANAGER_PAGE_TITLE.into(),
            controls,
        },
        filter,
        shown: shown.len(),
    }
}

/// What the list says beside an action: whether it is off or a starter, its
/// risk, and its shell, as many as fit. What every action in the filter shares
/// is not repeated on each row.
fn row_detail(action: &QuickAction, filter: ManagerFilter) -> String {
    let skipped = match filter {
        ManagerFilter::Starters => "Ready-made",
        ManagerFilter::Off => "Off",
        _ => "",
    };
    let mut shown = String::new();
    for part in manage_detail_parts(action)
        .into_iter()
        .filter(|part| part != skipped)
    {
        let joined = if shown.is_empty() {
            part
        } else {
            format!("{shown} · {part}")
        };
        if !shown.is_empty() && joined.chars().count() > ROW_DETAIL_CHARS {
            break;
        }
        shown = joined;
    }
    shown
}

/// The shells an action is for, in words.
fn works_in(action: &QuickAction) -> String {
    match action.shells.as_slice() {
        [] => "No shell".to_owned(),
        many if many.len() >= 5 => "Every shell".to_owned(),
        some => some
            .iter()
            .map(|shell| shell_name(*shell))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// Where an action came from, in words.
fn source(action: &QuickAction) -> String {
    match &action.provenance {
        ActionProvenance::User => "Made by you".to_owned(),
        ActionProvenance::Imported { .. } => "Imported from a file".to_owned(),
        ActionProvenance::BuiltIn { pack_id, .. } => {
            let name = builtin_packs()
                .iter()
                .find(|pack| &pack.id == pack_id)
                .map_or(pack_id.as_str(), |pack| pack.display_name.as_str());
            format!("Ready-made · {}", short_name(name))
        }
        ActionProvenance::WorkspaceTask { task_name, .. } => {
            format!("Workspace task · {}", short_name(task_name))
        }
    }
}

/// What using the action does with its command.
fn use_phrase(execution: ExecutionMode) -> &'static str {
    match execution {
        ExecutionMode::Insert => "Typed, never run",
        ExecutionMode::Copy => "Copied, never run",
        ExecutionMode::ExactLaunch => "Starts the program",
        ExecutionMode::RunWorkflow => "Runs after you approve",
    }
}

fn cut_row(row: &str) -> String {
    if row.chars().count() <= WRAP_GUIDANCE_CHARS {
        return row.to_owned();
    }
    let kept: String = row.chars().take(WRAP_GUIDANCE_CHARS - 1).collect();
    format!("{}…", kept.trim_end())
}

/// The rows that show what an action runs: its command, or its steps.
fn command_rows(action: &QuickAction) -> Vec<QuickActionControl> {
    match &action.template {
        ActionTemplate::Workflow { steps, .. } => {
            let mut heading = QuickActionControl::heading(if steps.len() == 1 {
                "1 step".to_owned()
            } else {
                format!("{} steps", steps.len())
            });
            heading.detail = use_phrase(action.execution).into();
            let mut rows = vec![heading];
            rows.extend(steps.iter().take(MAX_STEP_ROWS).enumerate().map(
                |(index, step)| {
                    QuickActionControl::code(cut_row(&format!(
                        "{}. {}",
                        index + 1,
                        step.command
                    )))
                },
            ));
            if steps.len() > MAX_STEP_ROWS {
                rows.push(text(format!(
                    "…and {} more steps.",
                    steps.len() - MAX_STEP_ROWS
                )));
            }
            rows
        }
        template => {
            let mut heading = QuickActionControl::heading("Command");
            heading.detail = use_phrase(action.execution).into();
            let mut rows = vec![heading];
            let lines = command_display_rows(&template_command_preview(template));
            let left = lines.len().saturating_sub(MAX_COMMAND_ROWS);
            rows.extend(
                lines
                    .into_iter()
                    .take(MAX_COMMAND_ROWS)
                    .map(QuickActionControl::code),
            );
            if left > 0 {
                rows.push(text("…the rest is in the editor."));
            }
            rows
        }
    }
}

/// Rows that use an action from its own page. Empty when it cannot be used in the
/// terminal the person is in.
fn use_rows(action: &QuickAction, current: ShellKind) -> Vec<QuickActionControl> {
    if !action.enabled || !action.shells.contains(&current) {
        return Vec::new();
    }
    if matches!(action.template, ActionTemplate::Workflow { .. }) {
        return vec![QuickActionControl::new(
            USE_CONTROL_ID,
            "Check and run the steps",
            "",
        )];
    }
    let copy = QuickActionControl::new(COPY_CONTROL_ID, "Copy command", "");
    match action.execution {
        ExecutionMode::Insert => vec![
            QuickActionControl::new(
                USE_CONTROL_ID,
                "Insert into terminal",
                "Nothing runs",
            ),
            copy,
        ],
        ExecutionMode::Copy => vec![copy],
        ExecutionMode::ExactLaunch | ExecutionMode::RunWorkflow => Vec::new(),
    }
}

/// Row that keeps the action at the top of the list, or lets it go. One that is
/// turned off is in no list.
fn pin_row(action: &QuickAction, pinned: bool) -> Option<QuickActionControl> {
    let (label, detail) = if pinned {
        ("Unpin", "Now at the top of the list")
    } else {
        ("Pin to the top", "Always first in the list")
    };
    (action.enabled || pinned)
        .then(|| QuickActionControl::new(MANAGER_PIN_CONTROL_ID, label, detail))
}

/// Why an action is not offered in the terminal in use, in short lines. Empty
/// when it is.
fn availability_lines(action: &QuickAction, current: ShellKind) -> Vec<String> {
    let mut lines = Vec::new();
    if !action.enabled {
        lines.push("It is turned off, so it is not offered.".to_owned());
    }
    if let Some(reasons) = hidden_after_save(true, &action.shells, current) {
        lines.extend(reasons);
    }
    lines
}

/// Whether the person's own commands can be edited in place. Anything else is
/// changed by copying it.
pub fn is_editable(action: &QuickAction) -> bool {
    matches!(
        action.provenance,
        ActionProvenance::User | ActionProvenance::Imported { .. }
    )
}

/// Whether an action may be turned on or off from the manager. A workspace task
/// follows its workspace.
pub fn can_toggle(action: &QuickAction) -> bool {
    !matches!(action.provenance, ActionProvenance::WorkspaceTask { .. })
}

/// Where an SSH shortcut's host stands, so its page can say which host it opens
/// and whether that host can still be found in the SSH manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshHostStatus<'a> {
    /// The manager has the host under this name.
    Saved(&'a str),
    /// The shortcut asks for the host each time it is used.
    AskEachTime,
    /// The manager has no host with the identifier the shortcut holds.
    NotSaved,
    /// The manager is not ready, so whether the host exists is not known yet.
    Unknown,
}

fn ssh_host_rows(status: SshHostStatus<'_>) -> Vec<QuickActionControl> {
    match status {
        SshHostStatus::Saved(name) => {
            vec![QuickActionControl::new("", "Host", cut_row(name))]
        }
        SshHostStatus::AskEachTime => {
            vec![QuickActionControl::new("", "Host", "Asked each time")]
        }
        SshHostStatus::NotSaved => vec![
            QuickActionControl::new("", "Host", "No longer saved"),
            text("Pick another host in the editor, or save it again."),
        ],
        SshHostStatus::Unknown => {
            vec![QuickActionControl::new("", "Host", "Not loaded yet")]
        }
    }
}

/// One action's page: what it does and where it works, then what can be done
/// with it. `all` is every saved action, so a repeated name can be pointed out,
/// and `pinned` says whether the person keeps it at the top of the list.
pub fn manager_detail(
    action: &QuickAction,
    all: &[QuickAction],
    current: ShellKind,
    notice: &str,
    undo: Option<&str>,
    host: Option<SshHostStatus<'_>>,
    pinned: bool,
) -> ManagerPage {
    let mut controls = text_rows(notice);
    controls.extend(undo_row(undo));
    controls.extend(
        wrap_guidance(&action.description)
            .into_iter()
            .take(MAX_DESCRIPTION_ROWS)
            .map(text),
    );
    if matches!(action.template, ActionTemplate::SshHost { .. }) {
        controls.extend(ssh_host_rows(host.unwrap_or(SshHostStatus::Unknown)));
    }
    controls.extend(command_rows(action));
    for line in availability_lines(action, current) {
        controls.extend(text_rows(&line));
    }
    let same_name = |other: &&QuickAction| {
        other.id != action.id
            && other.display_name.trim().to_lowercase()
                == action.display_name.trim().to_lowercase()
    };
    match all.iter().filter(same_name).count() {
        0 => {}
        1 => controls.push(text("Another action has the same name.")),
        count => {
            controls.push(text(format!("{count} other actions have the same name.")))
        }
    }

    controls.extend(use_rows(action, current));
    if is_editable(action) {
        controls.push(QuickActionControl::new(
            MANAGER_EDIT_CONTROL_ID,
            "Edit",
            "Name, command, shells",
        ));
    } else {
        controls.push(QuickActionControl::new(
            MANAGER_DUPLICATE_CONTROL_ID,
            "Duplicate to change it",
            "Its own commands stay fixed",
        ));
    }
    controls.extend(pin_row(action, pinned));
    if can_toggle(action) {
        controls.push(QuickActionControl::new(
            MANAGER_TOGGLE_CONTROL_ID,
            if action.enabled {
                "Turn off"
            } else {
                "Turn on"
            },
            if action.enabled { "Now on" } else { "Now off" },
        ));
    }
    if is_editable(action) {
        controls.push(QuickActionControl::new(
            MANAGER_DUPLICATE_CONTROL_ID,
            "Duplicate",
            "Opens a copy to change",
        ));
    }
    controls.push(
        QuickActionControl::new(MANAGER_DELETE_CONTROL_ID, "Delete…", "Asks first")
            .danger(),
    );
    controls.push(QuickActionControl::heading("Details"));
    controls.push(QuickActionControl::new(
        "",
        "Risk",
        risk_label(action.risk.into()),
    ));
    controls.push(QuickActionControl::new("", "Works in", works_in(action)));
    controls.push(QuickActionControl::new("", "Source", source(action)));
    if action.table_row.is_some() {
        controls.push(QuickActionControl::new(
            "",
            "Fills from a table",
            table_row_summary(action.table_row.as_ref()),
        ));
    }
    controls.push(QuickActionControl::new(
        MANAGER_BACK_CONTROL_ID,
        "Back to the list",
        "Esc",
    ));
    ManagerPage {
        title: short_name(&action.display_name),
        controls,
    }
}

/// The page that asks before one action is deleted. It starts on the safe row.
pub fn manager_confirm_delete(action: &QuickAction) -> ManagerPage {
    let mut controls =
        text_rows(&format!("Delete “{}”?", short_name(&action.display_name)));
    controls.extend(text_rows("You can undo it from the list right after."));
    if matches!(action.provenance, ActionProvenance::BuiltIn { .. }) {
        controls.extend(text_rows(
            "It is ready-made: add it again from Add ready-made actions.",
        ));
    }
    controls.push(QuickActionControl::new(
        MANAGER_BACK_CONTROL_ID,
        "Keep it",
        "Esc",
    ));
    controls.push(
        QuickActionControl::new(
            MANAGER_CONFIRM_DELETE_CONTROL_ID,
            "Delete",
            "Saved at once",
        )
        .danger(),
    );
    ManagerPage {
        title: "Delete this action?".into(),
        controls,
    }
}

/// How many of `shown` a bulk turn-on or turn-off would change.
fn toggle_counts(shown: &[&QuickAction]) -> (usize, usize) {
    let on = shown
        .iter()
        .filter(|action| can_toggle(action) && action.enabled)
        .count();
    let off = shown
        .iter()
        .filter(|action| can_toggle(action) && !action.enabled)
        .count();
    (on, off)
}

/// The page that changes every action in a filter at once.
pub fn manager_bulk(
    actions: &[QuickAction],
    filter: ManagerFilter,
    current: ShellKind,
) -> ManagerPage {
    let shown = manager_shown(actions, filter, current);
    let (on, off) = toggle_counts(&shown);
    let mut controls = text_rows(&format!(
        "{}: {}.",
        filter.label(),
        plural_actions(shown.len())
    ));
    controls.extend(text_rows(filter.explanation()));
    if on > 0 {
        controls.push(QuickActionControl::new(
            MANAGER_BULK_OFF_CONTROL_ID,
            "Turn all off",
            format!("{} will change", plural_actions(on)),
        ));
    }
    if off > 0 {
        controls.push(QuickActionControl::new(
            MANAGER_BULK_ON_CONTROL_ID,
            "Turn all on",
            format!("{} will change", plural_actions(off)),
        ));
    }
    if on == 0 && off == 0 {
        controls.extend(text_rows("Nothing here can be turned on or off."));
    }
    if !shown.is_empty() {
        controls.push(
            QuickActionControl::new(
                MANAGER_BULK_DELETE_CONTROL_ID,
                "Delete all…",
                "Asks first",
            )
            .danger(),
        );
    }
    controls.push(QuickActionControl::new(
        MANAGER_BACK_CONTROL_ID,
        "Back to the list",
        "Esc",
    ));
    ManagerPage {
        title: MANAGER_BULK_PAGE_TITLE.into(),
        controls,
    }
}

/// The page that asks before every action in a filter is deleted. It names the
/// first few, so nobody deletes what they did not mean to.
pub fn manager_bulk_confirm_delete(
    actions: &[QuickAction],
    filter: ManagerFilter,
    current: ShellKind,
) -> ManagerPage {
    let shown = manager_shown(actions, filter, current);
    let mut controls = text_rows(&format!("Delete {}?", plural_actions(shown.len())));
    controls.extend(
        shown.iter().take(LISTED_NAMES).map(|action| {
            text(cut_row(&format!("• {}", short_name(&action.display_name))))
        }),
    );
    if shown.len() > LISTED_NAMES {
        controls.push(text(format!("…and {} more.", shown.len() - LISTED_NAMES)));
    }
    controls.extend(text_rows("You can undo it from the list right after."));
    controls.push(QuickActionControl::new(
        MANAGER_BACK_CONTROL_ID,
        "Keep them",
        "Esc",
    ));
    controls.push(
        QuickActionControl::new(
            MANAGER_BULK_CONFIRM_DELETE_CONTROL_ID,
            format!("Delete {}", plural_actions(shown.len())),
            "Saved at once",
        )
        .danger(),
    );
    ManagerPage {
        title: format!("Delete {}?", plural_actions(shown.len())),
        controls,
    }
}

/// A change to saved actions, applied all together or not at all.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManagerChange {
    SetEnabled {
        ids: Vec<String>,
        enabled: bool,
    },
    Delete {
        ids: Vec<String>,
    },
    /// Puts back actions a [`Self::Delete`] removed, exactly as they were.
    Restore {
        actions: Vec<QuickAction>,
    },
}

/// A change with its inverse and the words that go with each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerPlan {
    pub change: ManagerChange,
    /// The change that takes this one back.
    pub undo: ManagerChange,
    /// What was done, said once it is saved.
    pub done: String,
    /// What Undo does, shown next to the Undo row.
    pub undo_label: String,
    /// What was undone, said once the undo is saved.
    pub undone: String,
}

/// Names `ids` for a sentence: the one name, or how many.
fn subject(actions: &[&QuickAction]) -> String {
    match actions {
        [one] => short_name(&one.display_name),
        many => plural_actions(many.len()),
    }
}

/// Turns the actions among `ids` on or off. Actions that are already so, that
/// are not saved, or that follow their workspace, are left out; `None` means
/// nothing is left to change.
pub fn plan_enabled(
    actions: &[QuickAction],
    ids: &[String],
    enabled: bool,
) -> Option<ManagerPlan> {
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let chosen: Vec<&QuickAction> = actions
        .iter()
        .filter(|action| {
            wanted.contains(action.id.as_str())
                && can_toggle(action)
                && action.enabled != enabled
        })
        .collect();
    if chosen.is_empty() {
        return None;
    }
    let ids: Vec<String> = chosen.iter().map(|action| action.id.clone()).collect();
    let name = subject(&chosen);
    let (past, opposite) = if enabled {
        ("Turned on", "off")
    } else {
        ("Turned off", "on")
    };
    Some(ManagerPlan {
        change: ManagerChange::SetEnabled {
            ids: ids.clone(),
            enabled,
        },
        undo: ManagerChange::SetEnabled {
            ids,
            enabled: !enabled,
        },
        done: format!("{past} {name}."),
        undo_label: format!("Turn {name} back {opposite}"),
        undone: format!("Turned {name} back {opposite}."),
    })
}

/// Deletes the actions among `ids`. `None` means none of them is saved.
pub fn plan_delete(actions: &[QuickAction], ids: &[String]) -> Option<ManagerPlan> {
    let wanted: HashSet<&str> = ids.iter().map(String::as_str).collect();
    let chosen: Vec<&QuickAction> = actions
        .iter()
        .filter(|action| wanted.contains(action.id.as_str()))
        .collect();
    if chosen.is_empty() {
        return None;
    }
    let name = subject(&chosen);
    Some(ManagerPlan {
        change: ManagerChange::Delete {
            ids: chosen.iter().map(|action| action.id.clone()).collect(),
        },
        undo: ManagerChange::Restore {
            actions: chosen.iter().map(|action| (*action).clone()).collect(),
        },
        done: format!("Deleted {name}."),
        undo_label: format!("Bring back {name}"),
        undone: format!("Brought back {name}."),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::quick_actions::MAX_GUIDANCE_LINE_CHARS;
    use automexia_command_productivity::actions::{
        ActionScope, ColumnBinding, RiskClass, TableRowBinding, WorkflowCompletion,
        WorkflowStep, WorkingDirectoryPolicy, WORKFLOW_VERSION,
    };

    fn raw(id: &str, name: &str, shell: ShellKind) -> QuickAction {
        QuickAction {
            id: id.into(),
            display_name: name.into(),
            description: String::new(),
            tags: vec![],
            scope: ActionScope::GlobalUser,
            shells: vec![shell],
            template: ActionTemplate::RawInsertOnly {
                shell,
                text: format!("echo {id}"),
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

    fn starter(id: &str, name: &str) -> QuickAction {
        let mut action = raw(id, name, ShellKind::Bash);
        action.provenance = ActionProvenance::BuiltIn {
            pack_id: "git".into(),
            version: "1".into(),
        };
        action.risk = RiskClass::ReadOnly;
        action
    }

    fn imported(id: &str, name: &str) -> QuickAction {
        let mut action = raw(id, name, ShellKind::Bash);
        action.provenance = ActionProvenance::Imported {
            source_digest: "d".into(),
        };
        action
    }

    fn off(mut action: QuickAction) -> QuickAction {
        action.enabled = false;
        action
    }

    fn sample() -> Vec<QuickAction> {
        vec![
            starter("git.status", "Git status"),
            raw("act-b", "build", ShellKind::Bash),
            off(raw("act-a", "Alpha", ShellKind::Bash)),
            raw("act-c", "Fish only", ShellKind::Fish),
            imported("act-i", "Imported one"),
        ]
    }

    fn ids(page: &ManagerPage) -> Vec<&str> {
        page.controls
            .iter()
            .filter(|row| !row.id.is_empty())
            .map(|row| row.id.as_str())
            .collect()
    }

    fn open_ids(page: &ManagerPage) -> Vec<&str> {
        page.controls
            .iter()
            .filter_map(|row| row.id.strip_prefix(MANAGER_OPEN_PREFIX))
            .collect()
    }

    #[test]
    fn every_filter_selects_exactly_its_actions() {
        let actions = sample();
        let names = |filter: ManagerFilter| -> Vec<String> {
            manager_shown(&actions, filter, ShellKind::Bash)
                .iter()
                .map(|action| action.id.clone())
                .collect()
        };
        assert_eq!(names(ManagerFilter::All).len(), 5);
        assert_eq!(
            names(ManagerFilter::Yours),
            ["act-a", "act-b", "act-c", "act-i"]
        );
        assert_eq!(names(ManagerFilter::Starters), ["git.status"]);
        assert_eq!(names(ManagerFilter::Off), ["act-a"]);
        // Turned off is not "for another shell": the shell does not matter
        // when an action is off, so it is counted once.
        assert_eq!(names(ManagerFilter::OtherShells), ["act-c"]);
    }

    #[test]
    fn the_list_order_is_yours_then_imported_then_starters_by_name() {
        let actions = sample();
        let order: Vec<&str> = manager_order(&actions)
            .iter()
            .map(|action| action.id.as_str())
            .collect();
        // Own actions by name ignoring case (Alpha, build, Fish only), then
        // the imported one, then the starter.
        assert_eq!(order, ["act-a", "act-b", "act-c", "act-i", "git.status"]);
    }

    #[test]
    fn the_order_does_not_depend_on_how_actions_were_saved() {
        let actions = sample();
        let mut reversed = actions.clone();
        reversed.reverse();
        let a: Vec<&str> = manager_order(&actions)
            .iter()
            .map(|x| x.id.as_str())
            .collect();
        let b: Vec<&str> = manager_order(&reversed)
            .iter()
            .map(|x| x.id.as_str())
            .collect();
        assert_eq!(a, b);
    }

    #[test]
    fn equal_names_keep_a_stable_order_by_identifier() {
        let actions = vec![
            raw("act-z", "Same", ShellKind::Bash),
            raw("act-m", "same", ShellKind::Bash),
        ];
        let order: Vec<&str> = manager_order(&actions)
            .iter()
            .map(|action| action.id.as_str())
            .collect();
        assert_eq!(order, ["act-m", "act-z"]);
    }

    #[test]
    fn the_filter_cycle_skips_filters_without_actions_and_ends_at_all() {
        let actions = vec![raw("act-a", "One", ShellKind::Bash)];
        let mut filter = ManagerFilter::All;
        let mut seen = vec![filter];
        for _ in 0..6 {
            filter = filter.next(&actions, ShellKind::Bash);
            seen.push(filter);
        }
        // Only "Your actions" holds anything besides "All actions".
        assert_eq!(
            seen[..4],
            [
                ManagerFilter::All,
                ManagerFilter::Yours,
                ManagerFilter::All,
                ManagerFilter::Yours
            ]
        );
        // With everything present the cycle visits all five, in order.
        let full = sample();
        let mut filter = ManagerFilter::All;
        let mut order = Vec::new();
        for _ in 0..5 {
            filter = filter.next(&full, ShellKind::Bash);
            order.push(filter);
        }
        assert_eq!(
            order,
            [
                ManagerFilter::Yours,
                ManagerFilter::Starters,
                ManagerFilter::Off,
                ManagerFilter::OtherShells,
                ManagerFilter::All,
            ]
        );
        assert_eq!(
            ManagerFilter::Starters.next(&[], ShellKind::Bash),
            ManagerFilter::All
        );
    }

    #[test]
    fn counts_and_summary_name_only_groups_that_exist() {
        let plain = vec![raw("act-a", "One", ShellKind::Bash)];
        let counts = ManagerCounts::of(&plain, ShellKind::Bash);
        assert_eq!(counts.summary(), "1 saved");
        let counts = ManagerCounts::of(&sample(), ShellKind::Bash);
        assert_eq!(
            (
                counts.all,
                counts.yours,
                counts.starters,
                counts.off,
                counts.other_shells
            ),
            (5, 4, 1, 1, 1)
        );
        assert_eq!(
            counts.summary(),
            "5 saved · 1 ready-made · 1 off · 1 for other shells"
        );
        assert_eq!(counts.of_filter(ManagerFilter::Off), 1);
        let many = ManagerCounts {
            all: 9,
            starters: 3,
            ..ManagerCounts::default()
        };
        assert_eq!(many.summary(), "9 saved · 3 ready-made");
    }

    #[test]
    fn the_list_has_a_row_per_shown_action_and_the_controls_around_them() {
        let actions = sample();
        let list = manager_list(&ManagerListInput {
            actions: &actions,
            filter: ManagerFilter::All,
            current_shell: ShellKind::Bash,
            notice: "",
            undo: None,
        });
        assert_eq!(list.filter, ManagerFilter::All);
        assert_eq!(list.shown, 5);
        assert_eq!(
            open_ids(&list.page),
            ["act-a", "act-b", "act-c", "act-i", "git.status"]
        );
        let all = ids(&list.page);
        assert_eq!(all.first(), Some(&"new-action"));
        assert_eq!(all.get(1), Some(&MANAGER_FILTER_CONTROL_ID));
        assert_eq!(all.last(), Some(&BACK_TO_LIST_CONTROL_ID));
        assert!(all.contains(&MANAGER_BULK_CONTROL_ID));
        // The summary comes first, as text.
        assert_eq!(list.page.controls[0].id, "");
        assert!(list.page.controls[0].label.starts_with("5 saved"));
        // Each row says why an action may be missing from a terminal.
        let alpha = list
            .page
            .controls
            .iter()
            .find(|row| row.id == "manage-open:act-a")
            .unwrap();
        assert!(alpha.detail.starts_with("Off"));
    }

    #[test]
    fn a_filter_shows_only_its_actions_and_says_how_many() {
        let actions = sample();
        let list = manager_list(&ManagerListInput {
            actions: &actions,
            filter: ManagerFilter::Starters,
            current_shell: ShellKind::Bash,
            notice: "",
            undo: None,
        });
        assert_eq!(open_ids(&list.page), ["git.status"]);
        let filter = list
            .page
            .controls
            .iter()
            .find(|row| row.id == MANAGER_FILTER_CONTROL_ID)
            .unwrap();
        assert_eq!(filter.detail, "Ready-made · 1 of 5");
        // Changing many at once is offered only when there are many.
        assert!(!ids(&list.page).contains(&MANAGER_BULK_CONTROL_ID));
    }

    #[test]
    fn a_row_keeps_what_matters_most_and_never_repeats_the_filter() {
        let mut action = starter("git.status", "Git status");
        action.shells = vec![
            ShellKind::Powershell,
            ShellKind::Cmd,
            ShellKind::Bash,
            ShellKind::Zsh,
            ShellKind::Fish,
        ];
        action.enabled = false;
        // Off, starter, risk and shell do not all fit beside a name.
        assert_eq!(
            row_detail(&action, ManagerFilter::All),
            "Off · Ready-made · Read-only"
        );
        assert_eq!(
            row_detail(&action, ManagerFilter::Starters),
            "Off · Read-only · Every shell"
        );
        assert_eq!(
            row_detail(&action, ManagerFilter::Off),
            "Ready-made · Read-only"
        );
        // Whatever the budget cuts, a row always says something.
        let plain = raw("act-a", "One", ShellKind::Bash);
        assert_eq!(
            row_detail(&plain, ManagerFilter::All),
            "Changes things · Bash"
        );
        for filter in [
            ManagerFilter::All,
            ManagerFilter::Yours,
            ManagerFilter::Starters,
            ManagerFilter::Off,
            ManagerFilter::OtherShells,
        ] {
            assert!(row_detail(&action, filter).chars().count() <= ROW_DETAIL_CHARS);
            assert!(!row_detail(&action, filter).is_empty());
        }
    }

    #[test]
    fn a_filter_that_holds_nothing_shows_everything_and_says_so_in_the_result() {
        let actions = vec![raw("act-a", "One", ShellKind::Bash)];
        let list = manager_list(&ManagerListInput {
            actions: &actions,
            filter: ManagerFilter::Off,
            current_shell: ShellKind::Bash,
            notice: "",
            undo: None,
        });
        assert_eq!(list.filter, ManagerFilter::All);
        assert_eq!(open_ids(&list.page), ["act-a"]);
    }

    #[test]
    fn nothing_saved_offers_the_ways_to_get_something() {
        let list = manager_list(&ManagerListInput {
            actions: &[],
            filter: ManagerFilter::Off,
            current_shell: ShellKind::Bash,
            notice: "",
            undo: None,
        });
        assert_eq!(list.shown, 0);
        assert_eq!(
            ids(&list.page),
            [
                "new-action",
                STARTERS_CONTROL_ID,
                SHARE_CONTROL_ID,
                BACK_TO_LIST_CONTROL_ID
            ]
        );
        assert!(list
            .page
            .controls
            .iter()
            .any(|row| row.id.is_empty() && row.label.contains("Nothing is saved")));
        assert!(!ids(&list.page).contains(&MANAGER_BULK_CONTROL_ID));
    }

    #[test]
    fn a_notice_and_undo_come_before_everything_else() {
        let actions = sample();
        let list = manager_list(&ManagerListInput {
            actions: &actions,
            filter: ManagerFilter::All,
            current_shell: ShellKind::Bash,
            notice: "Turned off Alpha.",
            undo: Some("Turn Alpha back on"),
        });
        assert_eq!(list.page.controls[0].label, "Turned off Alpha.");
        assert_eq!(list.page.controls[1].id, MANAGER_UNDO_CONTROL_ID);
        assert_eq!(list.page.controls[1].detail, "Turn Alpha back on");
    }

    #[test]
    fn text_rows_always_fit_the_palette() {
        let long = "x".repeat(200);
        let mut actions = sample();
        actions[0].description = format!("{long} {long}");
        for action in &mut actions {
            action.display_name = format!("{} {long}", action.display_name);
        }
        let all = actions.clone();
        let mut pages = vec![
            manager_list(&ManagerListInput {
                actions: &all,
                filter: ManagerFilter::All,
                current_shell: ShellKind::Bash,
                notice: &format!("Turned off {long}."),
                undo: Some("Undo"),
            })
            .page,
            manager_bulk(&all, ManagerFilter::All, ShellKind::Bash),
            manager_bulk_confirm_delete(&all, ManagerFilter::All, ShellKind::Bash),
        ];
        for action in &all {
            pages.push(manager_detail(
                action,
                &all,
                ShellKind::Fish,
                "",
                None,
                None,
                false,
            ));
            pages.push(manager_confirm_delete(action));
        }
        for page in pages {
            for row in page.controls.iter().filter(|row| row.id.is_empty()) {
                assert!(
                    row.label.chars().count() <= MAX_GUIDANCE_LINE_CHARS,
                    "{:?} is too long",
                    row.label
                );
            }
            assert!(page.title.chars().count() <= 40, "{:?}", page.title);
        }
    }

    #[test]
    fn an_editable_action_offers_edit_and_a_starter_offers_a_copy() {
        let actions = sample();
        let own = manager_detail(
            &actions[1],
            &actions,
            ShellKind::Bash,
            "",
            None,
            None,
            false,
        );
        assert_eq!(
            ids(&own),
            [
                USE_CONTROL_ID,
                COPY_CONTROL_ID,
                MANAGER_EDIT_CONTROL_ID,
                MANAGER_PIN_CONTROL_ID,
                MANAGER_TOGGLE_CONTROL_ID,
                MANAGER_DUPLICATE_CONTROL_ID,
                MANAGER_DELETE_CONTROL_ID,
                MANAGER_BACK_CONTROL_ID,
            ]
        );
        let fixed = manager_detail(
            &actions[0],
            &actions,
            ShellKind::Bash,
            "",
            None,
            None,
            false,
        );
        assert_eq!(
            ids(&fixed),
            [
                USE_CONTROL_ID,
                COPY_CONTROL_ID,
                MANAGER_DUPLICATE_CONTROL_ID,
                MANAGER_PIN_CONTROL_ID,
                MANAGER_TOGGLE_CONTROL_ID,
                MANAGER_DELETE_CONTROL_ID,
                MANAGER_BACK_CONTROL_ID,
            ]
        );
        assert!(!ids(&fixed).contains(&MANAGER_EDIT_CONTROL_ID));
    }

    #[test]
    fn the_page_of_an_action_pins_it_and_lets_it_go_again() {
        let row = |action: &QuickAction, pinned| {
            let all = [action.clone()];
            let page =
                manager_detail(action, &all, ShellKind::Bash, "", None, None, pinned);
            page.controls
                .into_iter()
                .find(|row| row.id == MANAGER_PIN_CONTROL_ID)
                .map(|row| row.label)
        };
        let mut action = raw("act-a", "One", ShellKind::Bash);
        assert_eq!(row(&action, false).as_deref(), Some("Pin to the top"));
        assert_eq!(row(&action, true).as_deref(), Some("Unpin"));
        // One that is turned off is in no list to be at the top of.
        action.enabled = false;
        assert_eq!(row(&action, false), None);
        assert_eq!(row(&action, true).as_deref(), Some("Unpin"));
    }

    #[test]
    fn an_action_is_used_from_its_page_only_where_it_works() {
        let used = |action: &QuickAction, shell| {
            let all = [action.clone()];
            let page = manager_detail(action, &all, shell, "", None, None, false);
            ids(&page)
                .into_iter()
                .filter(|id| [USE_CONTROL_ID, COPY_CONTROL_ID].contains(id))
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let mut action = raw("act-a", "One", ShellKind::Bash);
        assert_eq!(
            used(&action, ShellKind::Bash),
            [USE_CONTROL_ID, COPY_CONTROL_ID]
        );
        assert!(used(&action, ShellKind::Fish).is_empty());
        action.execution = ExecutionMode::Copy;
        assert_eq!(used(&action, ShellKind::Bash), [COPY_CONTROL_ID]);
        action.execution = ExecutionMode::ExactLaunch;
        assert!(used(&action, ShellKind::Bash).is_empty());
        action.execution = ExecutionMode::Insert;
        action.enabled = false;
        assert!(used(&action, ShellKind::Bash).is_empty());
    }

    #[test]
    fn a_workspace_task_cannot_be_toggled_or_edited() {
        let mut task = raw("act-w", "just build", ShellKind::Bash);
        task.provenance = ActionProvenance::WorkspaceTask {
            runner: automexia_command_productivity::actions::TaskRunner::Just,
            task_name: "build".into(),
            workspace_identity: "w".into(),
        };
        let actions = vec![task.clone()];
        let page =
            manager_detail(&task, &actions, ShellKind::Bash, "", None, None, false);
        assert_eq!(
            ids(&page),
            [
                USE_CONTROL_ID,
                COPY_CONTROL_ID,
                MANAGER_DUPLICATE_CONTROL_ID,
                MANAGER_PIN_CONTROL_ID,
                MANAGER_DELETE_CONTROL_ID,
                MANAGER_BACK_CONTROL_ID
            ]
        );
        assert!(plan_enabled(&actions, &["act-w".into()], false).is_none());
        let bulk = manager_bulk(&actions, ManagerFilter::All, ShellKind::Bash);
        assert!(!ids(&bulk).contains(&MANAGER_BULK_OFF_CONTROL_ID));
        assert!(bulk
            .controls
            .iter()
            .any(|row| row.label.contains("Nothing here can be turned")));
    }

    #[test]
    fn the_toggle_row_says_what_it_will_do() {
        let mut action = raw("act-a", "One", ShellKind::Bash);
        let on = manager_detail(
            &action,
            &[action.clone()],
            ShellKind::Bash,
            "",
            None,
            None,
            false,
        );
        let row = on
            .controls
            .iter()
            .find(|row| row.id == MANAGER_TOGGLE_CONTROL_ID)
            .unwrap();
        assert_eq!(
            (row.label.as_str(), row.detail.as_str()),
            ("Turn off", "Now on")
        );
        action.enabled = false;
        let off = manager_detail(
            &action,
            &[action.clone()],
            ShellKind::Bash,
            "",
            None,
            None,
            false,
        );
        let row = off
            .controls
            .iter()
            .find(|row| row.id == MANAGER_TOGGLE_CONTROL_ID)
            .unwrap();
        assert_eq!(
            (row.label.as_str(), row.detail.as_str()),
            ("Turn on", "Now off")
        );
    }

    #[test]
    fn the_page_of_an_action_shows_all_it_does_and_where_it_works() {
        let mut action = raw("act-a", "Show logs", ShellKind::Bash);
        action.description = "Tail the logs of one pod.".into();
        action.table_row = Some(TableRowBinding {
            bindings: vec![ColumnBinding {
                placeholder: "pod".into(),
                column: "Name".into(),
            }],
            requires: vec![],
        });
        let page = manager_detail(
            &action,
            &[action.clone()],
            ShellKind::Bash,
            "",
            None,
            None,
            false,
        );
        let line = |label: &str| {
            page.controls
                .iter()
                .find(|row| row.id.is_empty() && row.label == label)
                .map(|row| row.detail.clone())
        };
        assert_eq!(page.title, "Show logs");
        assert_eq!(line("Command").as_deref(), Some("Typed, never run"));
        assert_eq!(line("Risk").as_deref(), Some("Changes things"));
        assert_eq!(line("Works in").as_deref(), Some("Bash"));
        assert_eq!(line("Source").as_deref(), Some("Made by you"));
        assert_eq!(line("Fills from a table").as_deref(), Some("Name"));
        assert!(page
            .controls
            .iter()
            .any(|row| row.label == "Tail the logs of one pod."));
        assert!(page.controls.iter().any(|row| row.label == "echo act-a"));
    }

    #[test]
    fn the_page_explains_why_an_action_is_not_offered_here() {
        let hidden = off(raw("act-a", "One", ShellKind::Fish));
        let actions = vec![hidden.clone()];
        let page =
            manager_detail(&hidden, &actions, ShellKind::Bash, "", None, None, false);
        let text: Vec<&str> = page
            .controls
            .iter()
            .filter(|row| row.id.is_empty())
            .map(|row| row.label.as_str())
            .collect();
        assert!(text.contains(&"It is turned off, so it is not offered."));
        assert!(text.iter().any(|line| line.contains("saved for Fish")));
        let shown =
            manager_detail(&hidden, &actions, ShellKind::Fish, "", None, None, false);
        assert!(!shown
            .controls
            .iter()
            .any(|row| row.label.contains("saved for")));
    }

    #[test]
    fn a_repeated_name_is_pointed_out() {
        let first = raw("act-a", "Deploy", ShellKind::Bash);
        let second = raw("act-b", " deploy ", ShellKind::Zsh);
        let third = raw("act-c", "DEPLOY", ShellKind::Fish);
        let all = vec![first.clone(), second, third];
        let page = manager_detail(&first, &all, ShellKind::Bash, "", None, None, false);
        assert!(page
            .controls
            .iter()
            .any(|row| row.label == "2 other actions have the same name."));
        let single = vec![first.clone(), raw("act-d", "Other", ShellKind::Bash)];
        let page =
            manager_detail(&first, &single, ShellKind::Bash, "", None, None, false);
        assert!(!page
            .controls
            .iter()
            .any(|row| row.label.contains("same name")));
        let pair = vec![first.clone(), raw("act-e", "deploy", ShellKind::Bash)];
        let page = manager_detail(&first, &pair, ShellKind::Bash, "", None, None, false);
        assert!(page
            .controls
            .iter()
            .any(|row| row.label == "Another action has the same name."));
    }

    #[test]
    fn a_workflow_lists_its_steps_and_a_long_command_is_cut_at_the_end() {
        let step = |command: &str| WorkflowStep {
            command: command.into(),
            shell: ShellKind::Bash,
            completion: WorkflowCompletion::Success,
            timeout_seconds: 300,
        };
        let mut flow = raw("act-f", "Release", ShellKind::Bash);
        flow.execution = ExecutionMode::RunWorkflow;
        flow.template = ActionTemplate::Workflow {
            version: WORKFLOW_VERSION,
            steps: (1..=10).map(|n| step(&format!("make step{n}"))).collect(),
        };
        let page = manager_detail(
            &flow,
            &[flow.clone()],
            ShellKind::Bash,
            "",
            None,
            None,
            false,
        );
        let labels: Vec<&str> =
            page.controls.iter().map(|row| row.label.as_str()).collect();
        assert!(labels.contains(&"10 steps"));
        assert!(labels.contains(&"1. make step1"));
        assert!(labels.contains(&"8. make step8"));
        assert!(!labels.contains(&"9. make step9"));
        assert!(labels.contains(&"…and 2 more steps."));

        let mut long = raw("act-l", "Long", ShellKind::Bash);
        long.template = ActionTemplate::RawInsertOnly {
            shell: ShellKind::Bash,
            text: "x".repeat(52 * 12),
        };
        let page = manager_detail(
            &long,
            &[long.clone()],
            ShellKind::Bash,
            "",
            None,
            None,
            false,
        );
        let rows = page
            .controls
            .iter()
            .filter(|row| row.id.is_empty() && row.label.starts_with('x'))
            .count();
        assert_eq!(rows, MAX_COMMAND_ROWS);
        assert!(page
            .controls
            .iter()
            .any(|row| row.label == "…the rest is in the editor."));
    }

    #[test]
    fn confirming_a_delete_starts_on_the_safe_row_and_names_the_action() {
        let actions = sample();
        let page = manager_confirm_delete(&actions[1]);
        assert_eq!(page.controls[0].label, "Delete “build”?");
        assert_eq!(
            ids(&page),
            [MANAGER_BACK_CONTROL_ID, MANAGER_CONFIRM_DELETE_CONTROL_ID]
        );
        assert!(!page
            .controls
            .iter()
            .any(|row| row.label.contains("starter")));
        let page = manager_confirm_delete(&actions[0]);
        assert!(page
            .controls
            .iter()
            .any(|row| row.label.contains("add it again")));
    }

    #[test]
    fn bulk_toggles_count_only_what_would_change() {
        let actions = sample();
        let page = manager_bulk(&actions, ManagerFilter::All, ShellKind::Bash);
        let detail = |id: &str| {
            page.controls
                .iter()
                .find(|row| row.id == id)
                .map(|row| row.detail.clone())
        };
        assert_eq!(
            detail(MANAGER_BULK_OFF_CONTROL_ID).as_deref(),
            Some("4 actions will change")
        );
        assert_eq!(
            detail(MANAGER_BULK_ON_CONTROL_ID).as_deref(),
            Some("1 action will change")
        );
        assert!(detail(MANAGER_BULK_DELETE_CONTROL_ID).is_some());
        let off_only = manager_bulk(&actions, ManagerFilter::Off, ShellKind::Bash);
        assert!(!ids(&off_only).contains(&MANAGER_BULK_OFF_CONTROL_ID));
        assert!(ids(&off_only).contains(&MANAGER_BULK_ON_CONTROL_ID));
    }

    #[test]
    fn deleting_many_lists_a_few_names_and_counts_the_rest() {
        let actions: Vec<QuickAction> = (0..9)
            .map(|n| raw(&format!("act-{n}"), &format!("Action {n}"), ShellKind::Bash))
            .collect();
        let page =
            manager_bulk_confirm_delete(&actions, ManagerFilter::All, ShellKind::Bash);
        assert_eq!(page.title, "Delete 9 actions?");
        let listed = page
            .controls
            .iter()
            .filter(|row| row.label.starts_with("• "))
            .count();
        assert_eq!(listed, LISTED_NAMES);
        assert!(page.controls.iter().any(|row| row.label == "…and 3 more."));
        assert_eq!(
            ids(&page),
            [
                MANAGER_BACK_CONTROL_ID,
                MANAGER_BULK_CONFIRM_DELETE_CONTROL_ID
            ]
        );
        let one = manager_bulk_confirm_delete(
            &actions[..1],
            ManagerFilter::All,
            ShellKind::Bash,
        );
        assert_eq!(one.title, "Delete 1 action?");
        assert!(!one.controls.iter().any(|row| row.label.starts_with("…and")));
    }

    #[test]
    fn a_toggle_plan_skips_what_is_already_so_and_says_what_it_did() {
        let actions = sample();
        let plan = plan_enabled(&actions, &["act-b".into(), "act-a".into()], false)
            .expect("one is on");
        assert_eq!(
            plan.change,
            ManagerChange::SetEnabled {
                ids: vec!["act-b".into()],
                enabled: false
            }
        );
        assert_eq!(plan.done, "Turned off build.");
        assert_eq!(plan.undo_label, "Turn build back on");
        assert_eq!(plan.undone, "Turned build back on.");
        assert_eq!(
            plan.undo,
            ManagerChange::SetEnabled {
                ids: vec!["act-b".into()],
                enabled: true
            }
        );
        assert!(plan_enabled(&actions, &["act-a".into()], false).is_none());
        assert!(plan_enabled(&actions, &["nope".into()], true).is_none());

        let many = plan_enabled(
            &actions,
            &["act-a".into(), "act-b".into(), "act-c".into()],
            true,
        )
        .expect("one is off");
        assert_eq!(many.done, "Turned on Alpha.");
        let all_off = plan_enabled(
            &actions,
            &actions.iter().map(|a| a.id.clone()).collect::<Vec<_>>(),
            false,
        )
        .unwrap();
        assert_eq!(all_off.done, "Turned off 4 actions.");
        assert_eq!(all_off.undo_label, "Turn 4 actions back on");
    }

    #[test]
    fn a_delete_plan_keeps_the_actions_so_undo_restores_them_exactly() {
        let actions = sample();
        let plan = plan_delete(&actions, &["act-b".into(), "gone".into()]).unwrap();
        assert_eq!(
            plan.change,
            ManagerChange::Delete {
                ids: vec!["act-b".into()]
            }
        );
        assert_eq!(
            plan.undo,
            ManagerChange::Restore {
                actions: vec![actions[1].clone()]
            }
        );
        assert_eq!(plan.done, "Deleted build.");
        assert_eq!(plan.undo_label, "Bring back build");
        assert_eq!(plan.undone, "Brought back build.");
        let ids: Vec<String> = actions.iter().map(|a| a.id.clone()).collect();
        let many = plan_delete(&actions, &ids).unwrap();
        assert_eq!(many.done, "Deleted 5 actions.");
        assert!(plan_delete(&actions, &["gone".into()]).is_none());
    }

    #[test]
    fn a_name_inside_a_sentence_is_cut_not_overflowed() {
        let long = "n".repeat(100);
        assert_eq!(short_name(&long).chars().count(), NAME_CHARS);
        assert!(short_name(&long).ends_with('…'));
        assert_eq!(short_name("  Short  "), "Short");
        let action = raw("act-a", &long, ShellKind::Bash);
        let plan = plan_delete(&[action], &["act-a".into()]).unwrap();
        assert!(plan.done.chars().count() <= WRAP_GUIDANCE_CHARS);
        assert!(plan.undo_label.chars().count() <= 45);
    }

    #[test]
    fn a_starter_names_its_pack_and_every_shell_is_one_phrase() {
        let pack = &builtin_packs()[0];
        let mut action = starter("git.status", "Git status");
        action.provenance = ActionProvenance::BuiltIn {
            pack_id: pack.id.clone(),
            version: pack.version.clone(),
        };
        action.shells = vec![
            ShellKind::Powershell,
            ShellKind::Cmd,
            ShellKind::Bash,
            ShellKind::Zsh,
            ShellKind::Fish,
        ];
        let page = manager_detail(
            &action,
            &[action.clone()],
            ShellKind::Bash,
            "",
            None,
            None,
            false,
        );
        let detail = |label: &str| {
            page.controls
                .iter()
                .find(|row| row.id.is_empty() && row.label == label)
                .map(|row| row.detail.clone())
                .unwrap()
        };
        assert_eq!(detail("Works in"), "Every shell");
        assert_eq!(
            detail("Source"),
            format!("Ready-made · {}", short_name(&pack.display_name))
        );
        // A pack that is not in this version is named by its identifier.
        action.provenance = ActionProvenance::BuiltIn {
            pack_id: "retired-pack".into(),
            version: "1".into(),
        };
        let page = manager_detail(
            &action,
            &[action.clone()],
            ShellKind::Bash,
            "",
            None,
            None,
            false,
        );
        assert!(page
            .controls
            .iter()
            .any(|row| row.detail == "Ready-made · retired-pack"));
    }
}
