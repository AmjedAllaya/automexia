//! Capability-free CP2.2 indexing, review, and shell insertion planning.
//!
//! Filesystem watches, system copy-buffer access, PTY writes, and renderer state remain
//! application responsibilities. This module accepts validated in-memory action
//! layers and returns bounded immutable values.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fmt,
    sync::Arc,
};

use super::search::{SearchQuery, SearchText};
use super::table_row::normalized_header;
use super::validation::starts_like_ssh_option;
use super::{
    validate_quick_actions, ActionScope, ActionStanding, ActionTemplate, ArgumentToken,
    ExecutionMode, PlaceholderSensitivity, ProviderActionBinding, ProviderActionSnapshot,
    QuickAction, QuickActionDocument, RiskClass, ShellKind, MAX_ACTIONS,
    MAX_STRING_BYTES, QUICK_ACTION_SCHEMA_VERSION,
};

pub const MAX_QUERY_BYTES: usize = MAX_STRING_BYTES;
pub const MAX_SEARCH_RESULTS: usize = 128;
pub const MAX_EXPANDED_COMMAND_BYTES: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LayerIdentity {
    Session { session_id: u64 },
    Capsule { session_id: u64, revision: u64 },
    TrustedWorkspace { identity: String },
    ShellUser,
    GlobalUser,
    BuiltIn,
}

impl LayerIdentity {
    pub const fn scope(&self) -> ActionScope {
        match self {
            Self::Session { .. } => ActionScope::Session,
            Self::Capsule { .. } => ActionScope::Capsule,
            Self::TrustedWorkspace { .. } => ActionScope::TrustedWorkspace,
            Self::ShellUser => ActionScope::ShellUser,
            Self::GlobalUser => ActionScope::GlobalUser,
            Self::BuiltIn => ActionScope::BuiltinDisabled,
        }
    }

    const fn precedence(&self) -> u8 {
        match self {
            Self::Session { .. } => 0,
            Self::Capsule { .. } => 1,
            Self::TrustedWorkspace { .. } => 2,
            Self::ShellUser => 3,
            Self::GlobalUser => 4,
            Self::BuiltIn => 5,
        }
    }

    pub const fn label(&self) -> &'static str {
        match self {
            Self::Session { .. } => "Session",
            Self::Capsule { .. } => "Environment capsule",
            Self::TrustedWorkspace { .. } => "Trusted workspace",
            Self::ShellUser => "Shell user",
            Self::GlobalUser => "Global user",
            Self::BuiltIn => "Built-in (disabled)",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ActionLayer {
    pub identity: LayerIdentity,
    pub revision: u64,
    pub actions: Vec<QuickAction>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchContext {
    pub session_id: u64,
    pub capsule_revision: u64,
    pub workspace_identity: Option<String>,
    pub workspace_trusted: bool,
    pub shell: ShellKind,
}

#[derive(Clone, Debug)]
struct IndexedAction {
    action: Arc<QuickAction>,
    text: Arc<SearchText>,
    layer: LayerIdentity,
    revision: u64,
    provider: Option<Arc<ProviderActionBinding>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionConflict {
    pub action_id: String,
    pub winner: &'static str,
    pub shadowed: &'static str,
}

#[derive(Clone, Debug)]
pub struct ActionSearchHit {
    pub action: Arc<QuickAction>,
    pub provider: Option<Arc<ProviderActionBinding>>,
    pub source: &'static str,
    pub source_revision: u64,
    pub score: i32,
    pub shadowed_count: usize,
    /// How much the person uses it, and whether they pinned it.
    pub standing: ActionStanding,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexError {
    TooManyActions,
    DuplicateId {
        layer: &'static str,
        action_id: String,
    },
    ScopeMismatch {
        layer: &'static str,
        action_id: String,
    },
    InvalidLayerIdentity,
    InvalidAction {
        layer: &'static str,
    },
    InvalidQuery,
}

impl fmt::Display for IndexError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooManyActions => write!(
                formatter,
                "active Quick Action layers exceed {MAX_ACTIONS} actions"
            ),
            Self::DuplicateId { layer, action_id } => {
                write!(formatter, "duplicate action {action_id:?} in {layer} layer")
            }
            Self::ScopeMismatch { layer, action_id } => write!(
                formatter,
                "action {action_id:?} has a scope incompatible with the {layer} layer"
            ),
            Self::InvalidLayerIdentity => {
                formatter.write_str("Quick Action layer identity is incomplete")
            }
            Self::InvalidAction { layer } => {
                write!(formatter, "{layer} layer contains an invalid Quick Action")
            }
            Self::InvalidQuery => formatter.write_str(
                "Quick Action query is oversized or contains unsafe control text",
            ),
        }
    }
}

impl std::error::Error for IndexError {}

#[derive(Clone, Debug, Default)]
pub struct ActionIndex {
    actions: Vec<IndexedAction>,
}

impl ActionIndex {
    pub fn build(layers: Vec<ActionLayer>) -> Result<Self, IndexError> {
        let total = layers
            .iter()
            .map(|layer| layer.actions.len())
            .sum::<usize>();
        if total > MAX_ACTIONS {
            return Err(IndexError::TooManyActions);
        }

        let mut indexed = Vec::with_capacity(total);
        for layer in layers {
            validate_layer_identity(&layer.identity)?;
            let layer_label = layer.identity.label();
            let validated = validate_quick_actions(QuickActionDocument {
                schema_version: QUICK_ACTION_SCHEMA_VERSION,
                revision: layer.revision,
                actions: layer.actions,
            })
            .map_err(|_| IndexError::InvalidAction { layer: layer_label })?;
            let mut ids = BTreeSet::new();
            for action in validated.into_document().actions {
                if !scope_matches_layer(action.scope, &layer.identity) {
                    return Err(IndexError::ScopeMismatch {
                        layer: layer.identity.label(),
                        action_id: action.id,
                    });
                }
                if !ids.insert(action.id.clone()) {
                    return Err(IndexError::DuplicateId {
                        layer: layer.identity.label(),
                        action_id: action.id,
                    });
                }
                indexed.push(IndexedAction {
                    text: Arc::new(SearchText::of(&action)),
                    action: Arc::new(action),
                    layer: layer.identity.clone(),
                    revision: layer.revision,
                    provider: None,
                });
            }
        }
        indexed.sort_by_key(|entry| entry.layer.precedence());
        Ok(Self { actions: indexed })
    }

    pub fn build_with_provider_snapshot(
        mut layers: Vec<ActionLayer>,
        snapshot: &ProviderActionSnapshot,
    ) -> Result<Self, IndexError> {
        let identity = LayerIdentity::Capsule {
            session_id: snapshot.session_id(),
            revision: snapshot.capsule_revision(),
        };
        if layers.iter().any(|layer| layer.identity == identity) {
            return Err(IndexError::InvalidLayerIdentity);
        }
        let bindings = snapshot
            .actions()
            .iter()
            .map(|candidate| {
                (
                    candidate.action().id.clone(),
                    Arc::new(candidate.binding().clone()),
                )
            })
            .collect::<BTreeMap<_, _>>();
        layers.push(ActionLayer {
            identity: identity.clone(),
            revision: snapshot.capsule_revision(),
            actions: snapshot
                .actions()
                .iter()
                .map(|candidate| candidate.action().clone())
                .collect(),
        });
        let mut index = Self::build(layers)?;
        let mut attached = 0usize;
        for entry in &mut index.actions {
            if entry.layer == identity {
                let Some(binding) = bindings.get(&entry.action.id) else {
                    return Err(IndexError::InvalidAction {
                        layer: identity.label(),
                    });
                };
                entry.provider = Some(Arc::clone(binding));
                attached += 1;
            }
        }
        if attached != bindings.len() {
            return Err(IndexError::InvalidAction {
                layer: identity.label(),
            });
        }
        Ok(index)
    }

    pub fn len(&self) -> usize {
        self.actions.len()
    }
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    pub fn search(
        &self,
        query: &str,
        context: &SearchContext,
    ) -> Result<Vec<ActionSearchHit>, IndexError> {
        self.search_ranked(query, context, None::<&[&str]>, |_| {
            ActionStanding::default()
        })
    }

    /// Like `search`, but only actions whose `table_row` binding matches the
    /// header of the table the user is looking at. The match is applied to each
    /// action that would win the search, before the result is bounded, so a
    /// crowded index cannot push a matching action out of the list. An action
    /// shadowed by a higher layer stays shadowed.
    pub fn search_for_table<S: AsRef<str>>(
        &self,
        query: &str,
        context: &SearchContext,
        header: &[S],
    ) -> Result<Vec<ActionSearchHit>, IndexError> {
        self.search_ranked(query, context, Some(header), |_| ActionStanding::default())
    }

    /// Like `search`, and `search_for_table` when there is a `table_header`, with
    /// pinned and much used actions first. `standing` says how an action stands.
    /// It is applied before the result is bounded, so a crowded index cannot push
    /// a pinned action out of the list. With a query, the match still counts most.
    pub fn search_ranked<S: AsRef<str>>(
        &self,
        query: &str,
        context: &SearchContext,
        table_header: Option<&[S]>,
        standing: impl Fn(&str) -> ActionStanding,
    ) -> Result<Vec<ActionSearchHit>, IndexError> {
        validate_search_query(query)?;
        let table_header = table_header.map(normalized_header);
        let query = SearchQuery::new(query);
        let mut winners: BTreeMap<&str, (&IndexedAction, usize)> = BTreeMap::new();
        for entry in self
            .actions
            .iter()
            .filter(|entry| active_for(entry, context))
        {
            winners
                .entry(entry.action.id.as_str())
                .and_modify(|(_, shadowed)| *shadowed += 1)
                .or_insert((entry, 0));
        }

        let mut hits = winners
            .into_values()
            .filter_map(|(entry, shadowed_count)| {
                if let Some(header) = &table_header {
                    entry
                        .action
                        .table_row
                        .as_ref()?
                        .matches_normalized(header)
                        .then_some(())?;
                }
                let score = entry.text.score(&query)?;
                let standing = standing(&entry.action.id);
                let score = if query.is_empty() {
                    score
                } else {
                    score.saturating_add(standing.search_boost())
                };
                Some(ActionSearchHit {
                    action: Arc::clone(&entry.action),
                    provider: entry.provider.as_ref().map(Arc::clone),
                    source: entry.layer.label(),
                    source_revision: entry.revision,
                    score,
                    shadowed_count,
                    standing,
                })
            })
            .collect::<Vec<_>>();
        sort_and_truncate_hits(&mut hits);
        Ok(hits)
    }

    pub fn conflicts(&self, context: &SearchContext) -> Vec<ActionConflict> {
        let mut owners: BTreeMap<&str, &IndexedAction> = BTreeMap::new();
        let mut conflicts = Vec::new();
        for entry in self
            .actions
            .iter()
            .filter(|entry| active_for(entry, context))
        {
            if let Some(winner) = owners.get(entry.action.id.as_str()) {
                conflicts.push(ActionConflict {
                    action_id: entry.action.id.clone(),
                    winner: winner.layer.label(),
                    shadowed: entry.layer.label(),
                });
            } else {
                owners.insert(entry.action.id.as_str(), entry);
            }
        }
        conflicts
    }
}

/// Merge independently cached search layers while preserving primary precedence.
pub fn merge_action_search_hits(
    primary: Vec<ActionSearchHit>,
    secondary: Vec<ActionSearchHit>,
) -> Vec<ActionSearchHit> {
    let mut winners = BTreeMap::<String, ActionSearchHit>::new();
    for hit in primary.into_iter().chain(secondary) {
        if let Some(winner) = winners.get_mut(&hit.action.id) {
            winner.shadowed_count = winner
                .shadowed_count
                .saturating_add(hit.shadowed_count)
                .saturating_add(1);
        } else {
            winners.insert(hit.action.id.clone(), hit);
        }
    }
    let mut hits = winners.into_values().collect::<Vec<_>>();
    sort_and_truncate_hits(&mut hits);
    hits
}

fn sort_and_truncate_hits(hits: &mut Vec<ActionSearchHit>) {
    hits.sort_by_cached_key(|hit| {
        (
            Reverse(hit.score),
            Reverse(hit.standing.order()),
            hit.action.display_name.to_lowercase(),
            hit.action.id.clone(),
        )
    });
    hits.truncate(MAX_SEARCH_RESULTS);
}
fn validate_layer_identity(identity: &LayerIdentity) -> Result<(), IndexError> {
    let valid = match identity {
        LayerIdentity::Session { session_id } => *session_id != 0,
        LayerIdentity::Capsule {
            session_id,
            revision,
        } => *session_id != 0 && *revision != 0,
        LayerIdentity::TrustedWorkspace { identity } => {
            !identity.trim().is_empty() && identity.len() <= MAX_STRING_BYTES
        }
        LayerIdentity::ShellUser | LayerIdentity::GlobalUser | LayerIdentity::BuiltIn => {
            true
        }
    };
    valid.then_some(()).ok_or(IndexError::InvalidLayerIdentity)
}

fn scope_matches_layer(scope: ActionScope, layer: &LayerIdentity) -> bool {
    match layer {
        LayerIdentity::Session { .. } => scope == ActionScope::Session,
        LayerIdentity::Capsule { .. } => scope == ActionScope::Capsule,
        LayerIdentity::TrustedWorkspace { .. } => scope == ActionScope::TrustedWorkspace,
        LayerIdentity::ShellUser => scope == ActionScope::ShellUser,
        LayerIdentity::GlobalUser => scope == ActionScope::GlobalUser,
        LayerIdentity::BuiltIn => scope == ActionScope::BuiltinDisabled,
    }
}

fn active_for(entry: &IndexedAction, context: &SearchContext) -> bool {
    if !entry.action.enabled || !entry.action.shells.contains(&context.shell) {
        return false;
    }
    match &entry.layer {
        LayerIdentity::Session { session_id } => *session_id == context.session_id,
        LayerIdentity::Capsule {
            session_id,
            revision,
        } => *session_id == context.session_id && *revision == context.capsule_revision,
        LayerIdentity::TrustedWorkspace { identity } => {
            context.workspace_trusted
                && context.workspace_identity.as_ref() == Some(identity)
        }
        LayerIdentity::ShellUser | LayerIdentity::GlobalUser => true,
        LayerIdentity::BuiltIn => false,
    }
}

pub fn validate_search_query(query: &str) -> Result<(), IndexError> {
    if query.len() > MAX_QUERY_BYTES || query.chars().any(automexia_text::is_forbidden) {
        return Err(IndexError::InvalidQuery);
    }
    Ok(())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceholderBindings(BTreeMap<String, String>);

impl PlaceholderBindings {
    pub fn insert(&mut self, name: impl Into<String>, value: impl Into<String>) {
        self.0.insert(name.into(), value.into());
    }
    pub fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExpandedAction {
    pub action_id: String,
    pub display_name: String,
    pub command: String,
    pub risk: RiskClass,
    pub mode: ExecutionMode,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExpansionError {
    WorkflowNeedsReview,
    /// An SSH shortcut is built from a host the SSH manager prepared; see
    /// [`expand_ssh_host`].
    HostNeedsResolution,
    /// [`expand_ssh_host`] was given an action that is not an SSH shortcut.
    NotAnSshShortcut,
    Disabled,
    UnsupportedShell,
    ExactLaunchDisabled,
    MissingPlaceholder(String),
    SecretReferenceUnavailable(String),
    UnsafeValue,
    CommandTooLarge,
}

impl fmt::Display for ExpansionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WorkflowNeedsReview => formatter.write_str("Review the workflow and choose Run; workflows cannot be inserted as a single command"),
            Self::HostNeedsResolution => formatter.write_str(
                "An SSH shortcut is built from a host saved in the SSH manager",
            ),
            Self::NotAnSshShortcut => {
                formatter.write_str("Quick Action is not an SSH shortcut")
            }
            Self::Disabled => formatter.write_str("Quick Action is disabled"),
            Self::UnsupportedShell => {
                formatter.write_str("Quick Action does not support the active shell")
            }
            Self::ExactLaunchDisabled => formatter.write_str(
                "exact launch remains disabled until the D3 broker is accepted",
            ),
            Self::MissingPlaceholder(name) => {
                write!(formatter, "placeholder {name:?} needs a value")
            }
            Self::SecretReferenceUnavailable(name) => write!(
                formatter,
                "secret-reference placeholder {name:?} requires the future secret broker"
            ),
            Self::UnsafeValue => formatter.write_str(
                "Quick Action value cannot be represented safely for this shell",
            ),
            Self::CommandTooLarge => write!(
                formatter,
                "expanded command exceeds {MAX_EXPANDED_COMMAND_BYTES} bytes"
            ),
        }
    }
}

impl std::error::Error for ExpansionError {}

/// Whether one typed value can be written for `shell` without changing what it
/// means. A value that cannot is refused when it is typed, so a person is not
/// asked for every other blank first and then told the first one was unusable.
pub fn check_value_for_shell(
    shell: ShellKind,
    value: &str,
) -> Result<(), ExpansionError> {
    validate_insert_value(value)?;
    quote_argument(shell, value).map(|_| ())
}

pub fn expand_for_shell(
    action: &QuickAction,
    shell: ShellKind,
    bindings: &PlaceholderBindings,
) -> Result<ExpandedAction, ExpansionError> {
    if !action.enabled {
        return Err(ExpansionError::Disabled);
    }
    if !action.shells.contains(&shell) {
        return Err(ExpansionError::UnsupportedShell);
    }
    if action.execution == ExecutionMode::ExactLaunch {
        return Err(ExpansionError::ExactLaunchDisabled);
    }
    for placeholder in &action.placeholders {
        if placeholder.sensitivity == PlaceholderSensitivity::SecretReference {
            return Err(ExpansionError::SecretReferenceUnavailable(
                placeholder.name.clone(),
            ));
        }
    }

    let command = match &action.template {
        ActionTemplate::Workflow { .. } => {
            return Err(ExpansionError::WorkflowNeedsReview)
        }
        ActionTemplate::SshHost { .. } => {
            return Err(ExpansionError::HostNeedsResolution)
        }
        ActionTemplate::RawInsertOnly {
            shell: expected,
            text,
        } => {
            if *expected != shell {
                return Err(ExpansionError::UnsupportedShell);
            }
            validate_insert_value(text)?;
            text.clone()
        }
        ActionTemplate::TypedArgv {
            executable_id,
            arguments,
        } => {
            let mut tokens = Vec::with_capacity(arguments.len() + 1);
            tokens.push(executable_id.clone());
            for argument in arguments {
                let value = match argument {
                    ArgumentToken::Literal { value } => value.as_str(),
                    ArgumentToken::Placeholder { name } => {
                        let placeholder = action
                            .placeholders
                            .iter()
                            .find(|placeholder| placeholder.name == *name)
                            .ok_or_else(|| {
                                ExpansionError::MissingPlaceholder(name.clone())
                            })?;
                        match bindings.get(name) {
                            Some(value) if placeholder.required && value.is_empty() => {
                                return Err(ExpansionError::MissingPlaceholder(
                                    name.clone(),
                                ));
                            }
                            Some(value) => value,
                            None => placeholder
                                .default
                                .as_deref()
                                .or_else(|| (!placeholder.required).then_some(""))
                                .ok_or_else(|| {
                                    ExpansionError::MissingPlaceholder(name.clone())
                                })?,
                        }
                    }
                };
                validate_insert_value(value)?;
                tokens.push(quote_argument(shell, value)?);
            }
            tokens.join(" ")
        }
    };
    if command.len() > MAX_EXPANDED_COMMAND_BYTES {
        return Err(ExpansionError::CommandTooLarge);
    }
    Ok(ExpandedAction {
        action_id: action.id.clone(),
        display_name: action.display_name.clone(),
        command,
        risk: action.risk,
        mode: action.execution,
    })
}

/// The command as it stands while its values are still being typed. What is filled
/// in reads exactly as [`expand_for_shell`] would write it, and a blank that has no
/// value yet, or one this shell cannot take, as `{name}`. It is for reading only.
pub fn preview_for_shell(
    action: &QuickAction,
    shell: ShellKind,
    bindings: &PlaceholderBindings,
) -> String {
    let (executable_id, arguments) = match &action.template {
        ActionTemplate::TypedArgv {
            executable_id,
            arguments,
        } => (executable_id, arguments),
        ActionTemplate::RawInsertOnly { text, .. } => return text.clone(),
        ActionTemplate::Workflow { .. } | ActionTemplate::SshHost { .. } => {
            return String::new()
        }
    };
    let written = |value: &str| {
        check_value_for_shell(shell, value)
            .and_then(|()| quote_argument(shell, value))
            .ok()
    };
    let mut preview = executable_id.clone();
    for argument in arguments {
        let word = match argument {
            ArgumentToken::Literal { value } => {
                written(value).unwrap_or_else(|| value.clone())
            }
            ArgumentToken::Placeholder { name } => {
                let blank = action
                    .placeholders
                    .iter()
                    .find(|placeholder| placeholder.name == *name);
                bindings
                    .get(name)
                    .filter(|value| {
                        !value.is_empty() || blank.is_some_and(|blank| !blank.required)
                    })
                    .or_else(|| blank.and_then(|blank| blank.default.as_deref()))
                    .and_then(written)
                    .unwrap_or_else(|| format!("{{{name}}}"))
            }
        };
        if preview.len() + 1 + word.len() > MAX_EXPANDED_COMMAND_BYTES {
            preview.push_str(" …");
            break;
        }
        preview.push(' ');
        preview.push_str(&word);
    }
    preview
}

/// The command that opens one saved SSH host, as the SSH manager prepared it.
///
/// Quick Actions never builds this itself and never stores it: it is asked for
/// each time an SSH shortcut is used, so the host is described in one place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedSshHost {
    /// The name the SSH manager gives the host. Shown, never stored.
    pub display_name: String,
    /// `ssh` and its arguments, ending at the destination, with no line break.
    pub command: String,
}

/// Builds the command for an SSH shortcut: the prepared command that opens
/// `host`, followed by the shortcut's remote command, if it has one.
///
/// The remote command is quoted as one word for `shell`, the shell of the
/// terminal the command is inserted into, so a `;` or `$(...)` in it is the
/// remote shell's to read and not the local shell's. Whatever the remote shell
/// makes of it is the person's own text, shown in full on the review.
pub fn expand_ssh_host(
    action: &QuickAction,
    shell: ShellKind,
    host: &ResolvedSshHost,
) -> Result<ExpandedAction, ExpansionError> {
    if !action.enabled {
        return Err(ExpansionError::Disabled);
    }
    if !action.shells.contains(&shell) {
        return Err(ExpansionError::UnsupportedShell);
    }
    let ActionTemplate::SshHost { remote_command, .. } = &action.template else {
        return Err(ExpansionError::NotAnSshShortcut);
    };
    if !matches!(
        action.execution,
        ExecutionMode::Insert | ExecutionMode::Copy
    ) {
        return Err(ExpansionError::ExactLaunchDisabled);
    }
    validate_insert_value(&host.command)?;
    if !host.command.starts_with("ssh ") {
        return Err(ExpansionError::UnsafeValue);
    }
    let mut command = host.command.clone();
    if let Some(remote) = remote_command {
        validate_insert_value(remote)?;
        if starts_like_ssh_option(remote) {
            return Err(ExpansionError::UnsafeValue);
        }
        command.push(' ');
        command.push_str(&quote_argument(shell, remote)?);
    }
    if command.len() > MAX_EXPANDED_COMMAND_BYTES {
        return Err(ExpansionError::CommandTooLarge);
    }
    Ok(ExpandedAction {
        action_id: action.id.clone(),
        display_name: action.display_name.clone(),
        command,
        risk: action.risk,
        mode: action.execution,
    })
}

fn validate_insert_value(value: &str) -> Result<(), ExpansionError> {
    if value.len() > MAX_STRING_BYTES || value.chars().any(automexia_text::is_forbidden) {
        return Err(ExpansionError::UnsafeValue);
    }
    Ok(())
}

/// Whether `shell` reads the word exactly as it is written, so that it needs no
/// quotes. Anything not known to be plain is quoted.
fn is_plain_word(shell: ShellKind, value: &str) -> bool {
    let Some(first) = value.chars().next() else {
        return false;
    };
    // `=` starts a path lookup in Zsh, `@` a splat in PowerShell, and `+` and `@`
    // mean nothing anywhere else, so only the inside of a word may have them.
    if !(first.is_alphanumeric() || "_-./".contains(first)) {
        return false;
    }
    let windows = matches!(shell, ShellKind::Powershell | ShellKind::Cmd);
    let plain = value.chars().all(|character| {
        character.is_alphanumeric()
            || "_-./:@+".contains(character)
            // CMD splits words at `=` and `,`, and PowerShell makes a list of `,`.
            || (character == '=' && shell != ShellKind::Cmd)
            || (character == ',' && !windows)
            || (character == '\\' && windows)
    });
    plain && (shell != ShellKind::Powershell || is_plain_powershell_word(value))
}

/// PowerShell also reads numbers, such as `1kb`, and splits a word that starts like
/// a parameter at its first `.` or `:`.
fn is_plain_powershell_word(value: &str) -> bool {
    let starts_with_digit = |text: &str| text.starts_with(|c: char| c.is_ascii_digit());
    if let Some(parameter) = value.strip_prefix('-') {
        return !starts_with_digit(parameter)
            && !parameter.contains(['.', ':'])
            && parameter.contains(char::is_alphanumeric);
    }
    if starts_with_digit(value.trim_start_matches('.')) {
        // A whole number is passed on as it is written.
        return value.len() < 10
            && !(value.len() > 1 && value.starts_with('0'))
            && value.bytes().all(|byte| byte.is_ascii_digit());
    }
    true
}

fn quote_argument(shell: ShellKind, value: &str) -> Result<String, ExpansionError> {
    if is_plain_word(shell, value) {
        return Ok(value.to_owned());
    }
    match shell {
        ShellKind::Powershell => {
            if value.chars().any(|character| {
                matches!(character, '\u{2018}' | '\u{2019}' | '\u{201c}' | '\u{201d}')
            }) {
                return Err(ExpansionError::UnsafeValue);
            }
            Ok(format!("'{}'", value.replace('\'', "''")))
        }
        ShellKind::Bash | ShellKind::Zsh => {
            Ok(format!("'{}'", value.replace('\'', "'\\''")))
        }
        ShellKind::Fish => Ok(format!(
            "'{}'",
            value.replace('\\', "\\\\").replace('\'', "\\'")
        )),
        ShellKind::Cmd => quote_cmd(value),
    }
}

fn quote_cmd(value: &str) -> Result<String, ExpansionError> {
    if value.chars().any(|character| {
        matches!(
            character,
            '%' | '!' | '^' | '&' | '|' | '<' | '>' | '(' | ')' | '"'
        )
    }) {
        return Err(ExpansionError::UnsafeValue);
    }
    Ok(format!("\"{value}\""))
}
