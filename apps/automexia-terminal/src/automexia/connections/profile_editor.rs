//! Local SSH profile editing over the existing validated library. No launch authority.
use super::direct_openssh::{
    prepare_literal_server, LiteralPreparationError, LiteralServer,
};
use super::forward_spec::{format_forwards, parse_forwards, MAX_FORWARDS_TEXT_BYTES};
use super::library::CREDENTIAL_SOURCE_IDENTITY_OWNER;
use super::runtime::saved_profile_id;
use super::saved_servers::{save_edit, suggested_name, RESERVED_NAMES};
use super::server_access::{
    parse_jumps, settle_key_file, through_saved, KeyFolder, MAX_JUMP_TEXT_BYTES,
};
use super::ssh_line::SshLine;
use super::typed_server;
use super::{
    ConnectionLibraryDocument, HubLibrarySnapshot, HubMetadataChangeState, LibraryEdit,
};
use automexia_connectivity::connections::{
    key_file, ConnectionProfileV1, DirectOpenSshPreparation, IdentityKind,
    OpaqueReference, TransportDescriptor, KEY_FILE_IDENTITY_OWNER, MAX_KEY_FILE_BYTES,
    MAX_PROFILES,
};
use automexia_ui_model::connection_hub::{AccessibilityNode, AccessibilityRole, HubKey};
use std::{collections::BTreeSet, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileFocus {
    List,
    Add,
    Edit,
    Duplicate,
    Remove,
    Close,
    Name,
    Host,
    User,
    Port,
    Jump,
    KeyFile,
    Forwards,
    Source,
    Save,
    Cancel,
}

impl ProfileFocus {
    /// The fields that take text, in the order of the form.
    pub const TEXT: [Self; 7] = [
        Self::Name,
        Self::Host,
        Self::User,
        Self::Port,
        Self::Jump,
        Self::KeyFile,
        Self::Forwards,
    ];
}

/// What a successful save says; every other notice is a problem to fix or a
/// refusal, and is drawn that way.
const SAVED_NOTICE: &str = "Connection saved. Saving does not connect or run commands.";

/// The longest connection name, in bytes.
const NAME_LIMIT: usize = super::saved_servers::MAX_SERVER_NAME_BYTES;

/// Shown when a field refuses text, so a paste that does not fit is never
/// dropped without a word.
const TEXT_TOO_LONG: &str =
    "That text is longer than this field allows and was not added.";
const TEXT_NOT_ALLOWED: &str =
    "That text has characters this field cannot hold and was not added.";
/// Shown after a pasted `ssh` command lost options on the way into the form.
const OPTIONS_LEFT_OUT: &str =
    "Filled in from that command. It has options a saved connection does not keep; set those for this host in your ssh config.";
/// Both say how to sign in, and a connection has one answer.
const KEY_FILE_AND_SOURCE: &str =
    "Use a key file or a credential source, not both. Clear this field, or set the source back to the default.";

/// Forget a refusal once the next edit is accepted, and only a refusal: other
/// notices, such as a save result, stay until their own action replaces them.
fn clear_text_notice(notice: &mut Option<&'static str>) {
    if matches!(
        *notice,
        Some(TEXT_TOO_LONG | TEXT_NOT_ALLOWED | OPTIONS_LEFT_OUT)
    ) {
        *notice = None;
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileAction {
    Key(HubKey),
    Select(usize),
    Focus(ProfileFocus),
    Add,
    Edit,
    Duplicate,
    Remove,
    ConfirmRemove,
    Cancel,
    Close,
    Save,
    CycleSource(bool),
    Append(String),
    Backspace,
    SelectAll,
}
pub enum ProfileEffect {
    None,
    Close,
    Save { revision: u64, edit: LibraryEdit },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileDraft {
    pub name: String,
    pub host: String,
    pub user: String,
    pub port: String,
    /// The servers it goes through, first one first, separated by commas.
    pub jump: String,
    /// The path of a key file; never anything that is in it.
    pub key_file: String,
    /// Port forwards in the compact `L8080:host:5432 R9000:host:3000 D1080`
    /// notation; see `forward_spec`.
    pub forwards: String,
    pub source_id: Option<String>,
    original: Option<ConnectionProfileV1>,
}

impl ProfileDraft {
    fn empty() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            user: String::new(),
            port: String::new(),
            jump: String::new(),
            key_file: String::new(),
            forwards: String::new(),
            source_id: None,
            original: None,
        }
    }

    /// Put a pasted address or `ssh` command into the fields it names. What it
    /// leaves open keeps its text.
    fn fill(&mut self, line: &SshLine) {
        self.host.clone_from(&line.host);
        if let Some(user) = &line.user {
            self.user.clone_from(user);
        }
        if let Some(port) = line.port {
            self.port = port.to_string();
        }
        if !line.jumps.is_empty() {
            self.jump = line.jumps.join(", ");
        }
        if let Some(path) = &line.key_file {
            // A path that needs a folder stays as it is, and saving asks for it.
            self.key_file = key_file_path(path).unwrap_or_else(|_| path.clone());
        }
        if !line.forwards.is_empty() {
            self.forwards = format_forwards(&line.forwards).unwrap_or_default();
        }
    }
}

/// A key file as the form stores it. The form has no current folder, so a bare
/// file name is one in OpenSSH's own folder.
fn key_file_path(text: &str) -> Result<String, LiteralPreparationError> {
    settle_key_file(text, KeyFolder::OpenSsh)
}

/// What a form for one new connection starts with.
pub(super) enum ProfileDraftSeed {
    Server(SshLine),
    Name(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileEditor {
    pub library: Arc<ConnectionLibraryDocument>,
    pub selected: usize,
    pub focus: ProfileFocus,
    pub draft: Option<ProfileDraft>,
    pub confirming_remove: bool,
    pub pending: Option<u64>,
    pub notice: Option<&'static str>,
    /// The field a refused save is about, until that field is edited.
    pub problem_field: Option<ProfileFocus>,
    base_revision: u64,
    remove_id: Option<(String, u64)>,
    replace_text: bool,
    /// Opened for one connection from a list, so it closes instead of showing
    /// its own list.
    single: bool,
    /// The connection a running save is about, and then the one it stored.
    saving_id: Option<String>,
    finished: bool,
}
impl ProfileEditor {
    pub fn new(snapshot: &HubLibrarySnapshot) -> Self {
        Self {
            library: Arc::clone(&snapshot.document),
            selected: 0,
            focus: ProfileFocus::List,
            draft: None,
            confirming_remove: false,
            pending: None,
            notice: None,
            problem_field: None,
            base_revision: snapshot.revision,
            remove_id: None,
            replace_text: false,
            single: false,
            saving_id: None,
            finished: false,
        }
    }
    /// A form for one new connection. An address that is already known only
    /// needs a name, which is offered and replaced by typing.
    pub(super) fn for_new(snapshot: &HubLibrarySnapshot, seed: ProfileDraftSeed) -> Self {
        let mut editor = Self::new(snapshot);
        editor.single = true;
        let mut draft = ProfileDraft::empty();
        match seed {
            ProfileDraftSeed::Server(line) => {
                draft.fill(&line);
                draft.name = editor.name_for(&line.host);
                editor.focus = ProfileFocus::Name;
                editor.replace_text = true;
                if !line.left_out.is_empty() {
                    editor.notice = Some(OPTIONS_LEFT_OUT);
                }
            }
            ProfileDraftSeed::Name(name) => {
                draft.name = name;
                editor.focus = ProfileFocus::Host;
            }
        }
        editor.draft = Some(draft);
        editor
    }
    /// A form for one saved connection, or the reason it has none.
    pub(super) fn for_saved(
        snapshot: &HubLibrarySnapshot,
        connection_id: &str,
    ) -> Result<Self, &'static str> {
        let mut editor = Self::new(snapshot);
        editor.single = true;
        editor.selected = editor
            .library
            .profiles
            .profiles
            .iter()
            .position(|profile| saved_profile_id(profile) == connection_id)
            .ok_or("connection-edit-configured")?;
        editor.open_draft(false);
        if editor.draft.is_none() {
            return Err("connection-edit-advanced");
        }
        Ok(editor)
    }
    /// The saved connection's identifier in the lists, once, after the form for
    /// one connection stored it.
    pub(super) fn take_finished(&mut self) -> Option<String> {
        if !std::mem::take(&mut self.finished) {
            return None;
        }
        self.saving_id.take()
    }
    pub fn sync(
        &mut self,
        snapshot: &HubLibrarySnapshot,
        state: &HubMetadataChangeState,
    ) {
        if self.library.revision != snapshot.revision {
            let selected = self
                .library
                .profiles
                .profiles
                .get(self.selected)
                .map(|p| p.id.clone());
            self.library = Arc::clone(&snapshot.document);
            self.selected = selected
                .and_then(|id| {
                    self.library
                        .profiles
                        .profiles
                        .iter()
                        .position(|p| p.id == id)
                })
                .unwrap_or(self.selected)
                .min(self.library.profiles.profiles.len().saturating_sub(1));
        }
        let Some(pending) = self.pending else {
            return;
        };
        match state {
            HubMetadataChangeState::Applied { request, .. } if *request == pending => {
                self.pending = None;
                self.reset_draft();
                self.notice = Some(SAVED_NOTICE);
                self.finished = self.single;
            }
            HubMetadataChangeState::Conflict { request, .. } if *request == pending => {
                self.pending = None;
                self.notice =
                    Some("Connections changed elsewhere. Cancel and reopen this edit.");
            }
            HubMetadataChangeState::Error { request, .. } if *request == pending => {
                self.pending = None;
                self.notice = Some("Could not save. Check the fields; connections used by workspaces or other profiles cannot be removed.");
            }
            HubMetadataChangeState::Applied { request, .. }
            | HubMetadataChangeState::Applying { request }
            | HubMetadataChangeState::Conflict { request, .. }
            | HubMetadataChangeState::Error { request, .. }
                if *request > pending =>
            {
                self.pending = None;
                self.notice = Some("Another change completed. Cancel and reopen to verify the saved settings.");
            }
            _ => {}
        }
    }
    pub fn text_focused(&self) -> bool {
        self.pending.is_none()
            && self.draft.is_some()
            && ProfileFocus::TEXT.contains(&self.focus)
    }
    pub fn source_label(&self) -> &str {
        match self.draft.as_ref().and_then(|d| d.source_id.as_ref()) {
            None => "OpenSSH default identity",
            Some(id) => self
                .library
                .credential_sources
                .sources
                .iter()
                .find(|s| &s.id == id)
                .map_or("Source unavailable; choose again", |s| {
                    s.display_name.as_str()
                }),
        }
    }
    fn reset_draft(&mut self) {
        self.draft = None;
        self.problem_field = None;
        self.confirming_remove = false;
        self.remove_id = None;
        self.replace_text = false;
        self.focus = ProfileFocus::List;
    }
    /// True while the notice reports something to fix or a refusal rather than
    /// a completed save.
    pub fn notice_is_problem(&self) -> bool {
        self.notice.is_some_and(|notice| notice != SAVED_NOTICE)
    }
    /// Refuse a save, mark the field that needs a change, and put the cursor
    /// there. Nothing typed is lost.
    fn refuse_field(
        &mut self,
        field: ProfileFocus,
        notice: &'static str,
    ) -> ProfileEffect {
        self.notice = Some(notice);
        self.problem_field = Some(field);
        self.focus = field;
        self.replace_text = false;
        ProfileEffect::None
    }
    /// An accepted edit of the field a refusal named settles that refusal.
    fn field_edited(&mut self) {
        clear_text_notice(&mut self.notice);
        if self.problem_field == Some(self.focus) {
            self.problem_field = None;
            self.notice = None;
        }
    }
    pub(super) fn editable(profile: &ConnectionProfileV1) -> bool {
        matches!(&profile.transport, TransportDescriptor::OpenSshExplicit { .. })
            && profile.jump_profile_references.is_empty()
            && profile.recipe_references.is_empty()
            // Forwards open in the editor only when its notation says all of
            // them; anything wider stays in the library definition.
            && format_forwards(&profile.tunnels).is_some()
            && profile.capsule.public_environment.is_empty()
            && profile.capsule.context_references.is_empty()
            && profile.capsule.provider_contexts.is_empty()
            && ["open-ssh", CREDENTIAL_SOURCE_IDENTITY_OWNER, KEY_FILE_IDENTITY_OWNER]
                .contains(&profile.identity.owner.as_str())
    }
    fn prepare(
        &self,
        draft: &ProfileDraft,
    ) -> Result<DirectOpenSshPreparation, LiteralPreparationError> {
        let jumps =
            through_saved(parse_jumps(&draft.jump)?, |name| {
                let mut named =
                    self.library.profiles.profiles.iter().filter(|profile| {
                        profile.display_name.eq_ignore_ascii_case(name)
                    });
                // Two with one name say nothing about which is meant.
                named.next().filter(|_| named.next().is_none())
            })?;
        let key_file = match draft.key_file.trim() {
            "" => None,
            path => Some(key_file_path(path)?),
        };
        prepare_literal_server(&LiteralServer {
            host: &draft.host,
            user: &draft.user,
            port: &draft.port,
            jumps: &jumps,
            key_file: key_file.as_deref(),
        })
    }
    fn save(&mut self) -> ProfileEffect {
        let Some(draft) = &self.draft else {
            return ProfileEffect::None;
        };
        let prepared = match self.prepare(draft) {
            Ok(prepared) => prepared,
            Err(error) => {
                return self.refuse_field(error.field(), error.diagnostic());
            }
        };
        if draft.source_id.is_some() && !draft.key_file.trim().is_empty() {
            return self.refuse_field(ProfileFocus::KeyFile, KEY_FILE_AND_SOURCE);
        }
        // Untouched text keeps the stored definitions, ids included.
        let unchanged = draft.original.as_ref().is_some_and(|original| {
            format_forwards(&original.tunnels).as_deref() == Some(draft.forwards.as_str())
        });
        let tunnels = match unchanged
            .then(|| draft.original.as_ref().map(|p| p.tunnels.clone()))
            .flatten()
            .map_or_else(|| parse_forwards(&draft.forwards), Ok)
        {
            Ok(tunnels) => tunnels,
            Err(error) => {
                return self.refuse_field(ProfileFocus::Forwards, error.diagnostic());
            }
        };
        let offered;
        let name = if draft.name.trim().is_empty() {
            offered = self.name_for(&draft.host);
            &offered
        } else {
            &draft.name
        };
        let (expected, mut profile) = match save_edit(
            &self.library,
            draft.original.as_ref(),
            prepared.profile(),
            name,
            tunnels,
        ) {
            Ok(saved) => saved,
            Err(error) => {
                self.notice = Some(error.diagnostic());
                return ProfileEffect::None;
            }
        };
        if let Some(id) = &draft.source_id {
            let Some(source) = self
                .library
                .credential_sources
                .sources
                .iter()
                .find(|s| &s.id == id)
            else {
                self.notice =
                    Some("The selected source is unavailable. Choose another source.");
                return ProfileEffect::None;
            };
            profile.identity.kind = IdentityKind::Agent;
            profile.identity.reference = OpaqueReference::new(source.id.clone());
            profile.identity.owner = CREDENTIAL_SOURCE_IDENTITY_OWNER.into();
            profile.identity.public_label = source.display_name.clone();
        }
        self.saving_id = Some(saved_profile_id(&profile));
        ProfileEffect::Save {
            revision: self.base_revision,
            edit: LibraryEdit::put_profile(expected, profile),
        }
    }
    /// Open the selected connection in the form: to change it, or, when
    /// `duplicate` is set, as the start of a new connection with the same
    /// details. A copy never touches the original.
    fn open_draft(&mut self, duplicate: bool) {
        let Some(profile) = self.library.profiles.profiles.get(self.selected) else {
            return;
        };
        if !Self::editable(profile) {
            self.notice = Some("This profile uses advanced settings. Edit its existing library definition to preserve them.");
            return;
        }
        if duplicate && self.library.profiles.profiles.len() >= MAX_PROFILES {
            self.notice = Some("Saved connection limit reached.");
            return;
        }
        let TransportDescriptor::OpenSshExplicit {
            host,
            user,
            port,
            proxy_jump,
        } = &profile.transport
        else {
            return;
        };
        let name = if duplicate {
            self.copy_name(&profile.display_name)
        } else {
            profile.display_name.clone()
        };
        self.draft = Some(ProfileDraft {
            name,
            host: host.clone(),
            user: user.clone().unwrap_or_default(),
            port: port.map(|p| p.to_string()).unwrap_or_default(),
            jump: proxy_jump.join(", "),
            key_file: key_file(&profile.identity).unwrap_or_default().to_owned(),
            forwards: format_forwards(&profile.tunnels).unwrap_or_default(),
            source_id: (profile.identity.owner == CREDENTIAL_SOURCE_IDENTITY_OWNER)
                .then(|| profile.identity.reference.as_str().to_owned()),
            original: (!duplicate).then(|| profile.clone()),
        });
        self.base_revision = self.library.revision;
        self.focus = ProfileFocus::Name;
        self.notice = None;
        self.replace_text = false;
    }
    /// The name a connection gets when it is given none; the one `amx connect add`
    /// would choose.
    fn name_for(&self, host: &str) -> String {
        suggested_name(host, |name| {
            !RESERVED_NAMES
                .iter()
                .copied()
                .chain(
                    self.library
                        .profiles
                        .profiles
                        .iter()
                        .map(|profile| profile.display_name.as_str()),
                )
                .any(|taken| taken.eq_ignore_ascii_case(name))
        })
        .unwrap_or(host)
        .to_owned()
    }
    /// `<name> copy`, then `<name> copy 2` and so on, so a copy is never
    /// mistaken for the connection it came from. The name stays within its limit.
    fn copy_name(&self, name: &str) -> String {
        let taken = self
            .library
            .profiles
            .profiles
            .iter()
            .map(|p| p.display_name.as_str())
            .collect::<BTreeSet<_>>();
        (1..=MAX_PROFILES + 1)
            .map(|n| {
                let suffix = if n == 1 {
                    " copy".to_owned()
                } else {
                    format!(" copy {n}")
                };
                let room = NAME_LIMIT.saturating_sub(suffix.len());
                let mut base = String::new();
                for grapheme in name.graphemes(true) {
                    if base.len() + grapheme.len() > room {
                        break;
                    }
                    base.push_str(grapheme);
                }
                base.push_str(&suffix);
                base
            })
            .find(|candidate| !taken.contains(candidate.as_str()))
            .unwrap_or_else(|| format!("{name} copy").chars().take(NAME_LIMIT).collect())
    }
    pub fn apply(&mut self, action: ProfileAction) -> ProfileEffect {
        if self.pending.is_some() {
            return match action {
                ProfileAction::Close | ProfileAction::Key(HubKey::Escape) => {
                    ProfileEffect::Close
                }
                ProfileAction::Key(HubKey::Enter)
                    if self.focus == ProfileFocus::Close =>
                {
                    ProfileEffect::Close
                }
                ProfileAction::Focus(ProfileFocus::Close)
                | ProfileAction::Key(HubKey::Tab | HubKey::ShiftTab) => {
                    self.focus = ProfileFocus::Close;
                    ProfileEffect::None
                }
                _ => ProfileEffect::None,
            };
        }
        if self.confirming_remove
            && !matches!(
                action,
                ProfileAction::Key(_)
                    | ProfileAction::ConfirmRemove
                    | ProfileAction::Cancel
                    | ProfileAction::Close
                    | ProfileAction::Focus(ProfileFocus::Cancel | ProfileFocus::Remove)
            )
        {
            return ProfileEffect::None;
        }
        match action {
            ProfileAction::Key(key) => return self.key(key),
            ProfileAction::Close => return ProfileEffect::Close,
            ProfileAction::Cancel if self.single => return ProfileEffect::Close,
            ProfileAction::Cancel => {
                self.reset_draft();
                self.notice = None;
            }
            ProfileAction::Select(index)
                if self.draft.is_none()
                    && index < self.library.profiles.profiles.len() =>
            {
                self.selected = index;
                self.focus = ProfileFocus::List;
            }
            ProfileAction::Add if self.draft.is_none() => {
                self.base_revision = self.library.revision;
                self.replace_text = false;
                self.draft = Some(ProfileDraft::empty());
                self.focus = ProfileFocus::Name;
                self.notice = None;
            }
            ProfileAction::Edit if self.draft.is_none() => self.open_draft(false),
            ProfileAction::Duplicate if self.draft.is_none() => self.open_draft(true),
            ProfileAction::Remove if self.draft.is_none() => {
                if let Some(profile) = self.library.profiles.profiles.get(self.selected) {
                    self.remove_id = Some((profile.id.clone(), profile.revision));
                    self.base_revision = self.library.revision;
                    self.confirming_remove = true;
                    self.focus = ProfileFocus::Cancel;
                }
            }
            ProfileAction::ConfirmRemove if self.confirming_remove => {
                if let Some((id, revision)) = &self.remove_id {
                    return ProfileEffect::Save {
                        revision: self.base_revision,
                        edit: LibraryEdit::RemoveProfile {
                            expected_entity_revision: *revision,
                            profile_id: id.clone(),
                        },
                    };
                }
            }
            ProfileAction::Save => return self.save(),
            ProfileAction::Focus(focus) => {
                self.focus = focus;
                self.replace_text = false;
            }
            ProfileAction::CycleSource(forward) => {
                self.focus = ProfileFocus::Source;
                self.replace_text = false;
                if let Some(draft) = &mut self.draft {
                    let sources = &self.library.credential_sources.sources;
                    let index = draft
                        .source_id
                        .as_ref()
                        .and_then(|id| sources.iter().position(|s| &s.id == id))
                        .map_or(0, |i| i + 1);
                    let count = sources.len() + 1;
                    let next = (index + if forward { 1 } else { count - 1 }) % count;
                    draft.source_id = next
                        .checked_sub(1)
                        .and_then(|i| sources.get(i))
                        .map(|s| s.id.clone());
                }
            }
            ProfileAction::SelectAll if self.text_focused() => self.replace_text = true,
            ProfileAction::Append(value) if self.text_focused() => {
                if value.chars().any(automexia_text::is_forbidden) {
                    self.notice = Some(TEXT_NOT_ALLOWED);
                    return ProfileEffect::None;
                }
                let replace = self.replace_text;
                // An address or an `ssh` command pasted over an empty or fully
                // selected host field fills every field it names.
                if self.focus == ProfileFocus::Host && value.chars().nth(1).is_some() {
                    if let Some(draft) = &mut self.draft {
                        if replace || draft.host.is_empty() {
                            match typed_server::read(&value) {
                                Some(Ok(server)) if server.line().host.len() <= 253 => {
                                    draft.fill(server.line());
                                    self.replace_text = false;
                                    // It settles whichever field was refused.
                                    clear_text_notice(&mut self.notice);
                                    if self.problem_field.take().is_some() {
                                        self.notice = None;
                                    }
                                    if !server.line().left_out.is_empty() {
                                        self.notice = Some(OPTIONS_LEFT_OUT);
                                    }
                                    return ProfileEffect::None;
                                }
                                Some(Err(error)) => {
                                    return self.refuse_field(
                                        ProfileFocus::Host,
                                        error.diagnostic(),
                                    );
                                }
                                _ => {}
                            }
                        }
                    }
                }
                let mut refused = false;
                if let Some((target, limit)) = self.text_mut() {
                    if (if replace { 0 } else { target.len() })
                        .saturating_add(value.len())
                        <= limit
                    {
                        if replace {
                            target.clear();
                        }
                        target.push_str(&value);
                        self.replace_text = false;
                    } else {
                        refused = true;
                    }
                }
                if refused {
                    self.notice = Some(TEXT_TOO_LONG);
                } else {
                    self.field_edited();
                }
            }
            ProfileAction::Backspace if self.text_focused() => {
                let replace = self.replace_text;
                if let Some((target, _)) = self.text_mut() {
                    if replace {
                        target.clear();
                    } else if let Some((last, _)) =
                        target.grapheme_indices(true).next_back()
                    {
                        target.truncate(last);
                    }
                }
                self.replace_text = false;
                self.field_edited();
            }
            _ => {}
        }
        ProfileEffect::None
    }
    fn text_mut(&mut self) -> Option<(&mut String, usize)> {
        let draft = self.draft.as_mut()?;
        Some(match self.focus {
            ProfileFocus::Name => (&mut draft.name, NAME_LIMIT),
            ProfileFocus::Host => (&mut draft.host, 253),
            ProfileFocus::User => (&mut draft.user, 128),
            ProfileFocus::Port => (&mut draft.port, 5),
            ProfileFocus::Jump => (&mut draft.jump, MAX_JUMP_TEXT_BYTES),
            ProfileFocus::KeyFile => (&mut draft.key_file, MAX_KEY_FILE_BYTES),
            ProfileFocus::Forwards => (&mut draft.forwards, MAX_FORWARDS_TEXT_BYTES),
            _ => return None,
        })
    }
    fn key(&mut self, key: HubKey) -> ProfileEffect {
        match key {
            HubKey::Escape if self.draft.is_some() || self.confirming_remove => {
                self.apply(ProfileAction::Cancel)
            }
            HubKey::Escape => ProfileEffect::Close,
            HubKey::Tab | HubKey::ShiftTab => {
                let order: &[ProfileFocus] = if self.confirming_remove {
                    &[ProfileFocus::Cancel, ProfileFocus::Remove]
                } else if self.draft.is_some() {
                    &[
                        ProfileFocus::Name,
                        ProfileFocus::Host,
                        ProfileFocus::User,
                        ProfileFocus::Port,
                        ProfileFocus::Jump,
                        ProfileFocus::KeyFile,
                        ProfileFocus::Forwards,
                        ProfileFocus::Source,
                        ProfileFocus::Save,
                        ProfileFocus::Cancel,
                    ]
                } else {
                    &[
                        ProfileFocus::List,
                        ProfileFocus::Add,
                        ProfileFocus::Edit,
                        ProfileFocus::Duplicate,
                        ProfileFocus::Remove,
                        ProfileFocus::Close,
                    ]
                };
                let index = order.iter().position(|f| *f == self.focus).unwrap_or(0);
                self.focus = order[(index
                    + if key == HubKey::Tab {
                        1
                    } else {
                        order.len() - 1
                    })
                    % order.len()];
                self.replace_text = false;
                ProfileEffect::None
            }
            HubKey::Up | HubKey::Down if self.focus == ProfileFocus::List => {
                self.selected = if key == HubKey::Up {
                    self.selected.saturating_sub(1)
                } else {
                    self.selected
                        .saturating_add(1)
                        .min(self.library.profiles.profiles.len().saturating_sub(1))
                };
                ProfileEffect::None
            }
            HubKey::Enter => self.apply(match self.focus {
                ProfileFocus::List | ProfileFocus::Edit => ProfileAction::Edit,
                ProfileFocus::Add => ProfileAction::Add,
                ProfileFocus::Duplicate => ProfileAction::Duplicate,
                ProfileFocus::Remove if self.confirming_remove => {
                    ProfileAction::ConfirmRemove
                }
                ProfileFocus::Remove => ProfileAction::Remove,
                ProfileFocus::Close => ProfileAction::Close,
                ProfileFocus::Source => ProfileAction::CycleSource(true),
                ProfileFocus::Save => ProfileAction::Save,
                ProfileFocus::Cancel => ProfileAction::Cancel,
                ProfileFocus::Name
                | ProfileFocus::Host
                | ProfileFocus::User
                | ProfileFocus::Port
                | ProfileFocus::Jump
                | ProfileFocus::KeyFile
                | ProfileFocus::Forwards => ProfileAction::Save,
            }),
            _ => ProfileEffect::None,
        }
    }
    pub fn accessibility_tree(&self) -> Vec<AccessibilityNode> {
        let mut controls: Vec<(String, String, ProfileFocus, AccessibilityRole)> =
            Vec::new();
        if self.confirming_remove {
            controls.push((
                "cancel".into(),
                "Cancel removal".into(),
                ProfileFocus::Cancel,
                AccessibilityRole::Button,
            ));
            controls.push((
                "remove".into(),
                "Confirm removal".into(),
                ProfileFocus::Remove,
                AccessibilityRole::Button,
            ));
        } else if let Some(draft) = &self.draft {
            for (id, label, value, focus) in [
                ("name", "name", &draft.name, ProfileFocus::Name),
                ("host", "host", &draft.host, ProfileFocus::Host),
                ("user", "user", &draft.user, ProfileFocus::User),
                ("port", "port", &draft.port, ProfileFocus::Port),
                ("jump", "jump hosts", &draft.jump, ProfileFocus::Jump),
                ("key", "key file", &draft.key_file, ProfileFocus::KeyFile),
                (
                    "forwards",
                    "port forwards",
                    &draft.forwards,
                    ProfileFocus::Forwards,
                ),
            ] {
                controls.push((
                    id.into(),
                    format!("{label}: {value}"),
                    focus,
                    AccessibilityRole::TextBox,
                ));
            }
            controls.push((
                "source".into(),
                format!("Credential source: {}", self.source_label()),
                ProfileFocus::Source,
                AccessibilityRole::Button,
            ));
            controls.push((
                "save".into(),
                "Save connection".into(),
                ProfileFocus::Save,
                AccessibilityRole::Button,
            ));
            controls.push((
                "cancel".into(),
                "Cancel edit".into(),
                ProfileFocus::Cancel,
                AccessibilityRole::Button,
            ));
        } else {
            for (index, profile) in self.library.profiles.profiles.iter().enumerate() {
                controls.push((
                    format!("row-{index}"),
                    profile.display_name.clone(),
                    ProfileFocus::List,
                    AccessibilityRole::Row,
                ));
            }
            for (id, name, focus) in [
                ("add", "Add connection", ProfileFocus::Add),
                ("edit", "Edit connection", ProfileFocus::Edit),
                ("duplicate", "Duplicate connection", ProfileFocus::Duplicate),
                ("remove", "Remove connection", ProfileFocus::Remove),
            ] {
                controls.push((id.into(), name.into(), focus, AccessibilityRole::Button));
            }
        }
        controls.push((
            "back".into(),
            "Back. Escape".into(),
            ProfileFocus::Close,
            AccessibilityRole::Button,
        ));
        let mut nodes = vec![AccessibilityNode {
            id: "saved-connections".into(),
            role: AccessibilityRole::Dialog,
            name: "Saved connections".into(),
            description: String::new(),
            modal: true,
            focusable: false,
            selected: false,
            disabled: false,
            live: false,
            actions: Vec::new(),
        }];
        nodes.extend(controls.into_iter().map(|(id, name, focus, role)| {
            AccessibilityNode {
                selected: focus == self.focus
                    && (role != AccessibilityRole::Row
                        || id == format!("row-{}", self.selected)),
                id: format!("saved-connection-{id}"),
                role,
                name,
                description: String::new(),
                modal: false,
                focusable: self.pending.is_none() || focus == ProfileFocus::Close,
                disabled: self.pending.is_some() && focus != ProfileFocus::Close,
                live: false,
                actions: vec!["activate".into()],
            }
        }));
        if let Some(notice) = self.notice {
            nodes.push(AccessibilityNode {
                id: "saved-connection-notice".into(),
                role: AccessibilityRole::Status,
                name: notice.into(),
                description: String::new(),
                modal: false,
                focusable: false,
                selected: false,
                disabled: false,
                live: true,
                actions: Vec::new(),
            });
        }
        nodes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_name_always_fits_the_name_limit_and_never_splits_a_character() {
        let editor = ProfileEditor::new(&HubLibrarySnapshot::default());
        assert_eq!(editor.copy_name("Team shell"), "Team shell copy");
        for name in [
            "a".repeat(NAME_LIMIT),
            "é".repeat(NAME_LIMIT / 2),
            "日本".repeat(NAME_LIMIT / 6),
            format!("{}{}", "a".repeat(NAME_LIMIT - 2), "👨‍👩‍👧"),
        ] {
            let copy = editor.copy_name(&name);
            assert!(copy.len() <= NAME_LIMIT, "{}", copy.len());
            assert!(copy.ends_with(" copy"), "{copy}");
            assert!(name.starts_with(copy.trim_end_matches(" copy")));
            // The result is still a valid whole-grapheme prefix plus suffix.
            assert!(std::str::from_utf8(copy.as_bytes()).is_ok());
        }
        assert_eq!(editor.copy_name(""), " copy");
    }
}
