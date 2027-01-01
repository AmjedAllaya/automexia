//! Screen-side input adapter for the Connection Hub.

use std::path::PathBuf;

use automexia_devops_ssh::GrantKind;
use automexia_extension_api::Decision;
use automexia_ui_model::connection_hub::{
    HubFocus, HubKey, HubRoute, HubVisualPreferences, Viewport,
};
use rio_backend::clipboard::{Clipboard, ClipboardType};
use rio_backend::crosswords::Mode;
use rio_window::{
    event::{ElementState, KeyEvent},
    keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey},
};

use crate::renderer::connection_hub::ConnectionHubHit;

use super::Screen;

#[cfg(feature = "native-gui-test-hooks")]
static NATIVE_CONNECTION_HUB_LAST_HIT: std::sync::OnceLock<
    std::sync::Mutex<Option<String>>,
> = std::sync::OnceLock::new();

#[cfg(feature = "native-gui-test-hooks")]
fn record_native_connection_hub_hit(hit: &ConnectionHubHit) {
    *NATIVE_CONNECTION_HUB_LAST_HIT
        .get_or_init(|| std::sync::Mutex::new(None))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(format!("{hit:?}"));
}

#[cfg(feature = "native-gui-test-hooks")]
pub(super) fn native_connection_hub_last_hit() -> Option<String> {
    NATIVE_CONNECTION_HUB_LAST_HIT
        .get_or_init(|| std::sync::Mutex::new(None))
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone()
}

/// The Latin letter a Hub mnemonic should treat a key as, in lower case.
///
/// A key whose layout character is ASCII keeps that character, so AZERTY,
/// Dvorak and Colemak users press the letter printed on their keys. A key whose
/// layout character is not ASCII (Arabic, Cyrillic, Greek, Hebrew, Devanagari
/// and so on) can never equal a Latin mnemonic, so it counts as the letter in the
/// same position of a US keyboard. Without that fallback every Hub shortcut
/// (`G`, `V`, `R`, `S`, `X`, `T`, `I`, `C`, ...) would be unreachable from the
/// keyboard on those layouts. An unidentified logical key, which native
/// automation and a few platform input paths report, uses the physical letter
/// too. Text fields never come through here: they keep the layout character.
fn mnemonic_letter(logical_key: &Key, physical_key: PhysicalKey) -> Option<char> {
    match logical_key {
        Key::Character(value) => {
            let mut characters = value.chars();
            let first = characters.next()?;
            if characters.next().is_some() {
                return None;
            }
            if first.is_ascii() {
                Some(first.to_ascii_lowercase())
            } else {
                physical_letter(physical_key)
            }
        }
        Key::Unidentified(_) => physical_letter(physical_key),
        _ => None,
    }
}

/// The saved-connection list action a plain letter selects while no field is
/// taking text: `N` adds a connection and `D` duplicates the selected one.
fn saved_list_letter_action(
    letter: Option<char>,
) -> Option<crate::automexia::connections::ProfileAction> {
    use crate::automexia::connections::ProfileAction;
    match letter? {
        'n' => Some(ProfileAction::Add),
        'd' => Some(ProfileAction::Duplicate),
        _ => None,
    }
}

/// The letter printed on a US keyboard at this physical position.
fn physical_letter(physical_key: PhysicalKey) -> Option<char> {
    let PhysicalKey::Code(code) = physical_key else {
        return None;
    };
    Some(match code {
        KeyCode::KeyA => 'a',
        KeyCode::KeyB => 'b',
        KeyCode::KeyC => 'c',
        KeyCode::KeyD => 'd',
        KeyCode::KeyE => 'e',
        KeyCode::KeyF => 'f',
        KeyCode::KeyG => 'g',
        KeyCode::KeyH => 'h',
        KeyCode::KeyI => 'i',
        KeyCode::KeyJ => 'j',
        KeyCode::KeyK => 'k',
        KeyCode::KeyL => 'l',
        KeyCode::KeyM => 'm',
        KeyCode::KeyN => 'n',
        KeyCode::KeyO => 'o',
        KeyCode::KeyP => 'p',
        KeyCode::KeyQ => 'q',
        KeyCode::KeyR => 'r',
        KeyCode::KeyS => 's',
        KeyCode::KeyT => 't',
        KeyCode::KeyU => 'u',
        KeyCode::KeyV => 'v',
        KeyCode::KeyW => 'w',
        KeyCode::KeyX => 'x',
        KeyCode::KeyY => 'y',
        KeyCode::KeyZ => 'z',
        _ => return None,
    })
}

/// The catalog-list shortcuts: tags and the grouping and filter controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CatalogShortcut {
    EditTags,
    CycleGrouping,
    ToggleFavorites,
    ToggleRecent,
    CycleSource,
    ClearFilters,
}

fn catalog_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
) -> Option<CatalogShortcut> {
    match mnemonic_letter(logical_key, physical_key)? {
        't' => Some(CatalogShortcut::EditTags),
        'g' => Some(CatalogShortcut::CycleGrouping),
        'v' => Some(CatalogShortcut::ToggleFavorites),
        'r' => Some(CatalogShortcut::ToggleRecent),
        's' => Some(CatalogShortcut::CycleSource),
        'x' => Some(CatalogShortcut::ClearFilters),
        _ => None,
    }
}

/// `/` and Ctrl/Cmd+F focus the search field. On a layout whose character at
/// the slash position is not ASCII, that physical key stands in for `/`.
fn search_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
) -> Option<HubKey> {
    if let Key::Character(value) = logical_key {
        if value.as_str() == "/" {
            return Some(HubKey::Slash);
        }
        if !value.is_ascii()
            && physical_key == PhysicalKey::Code(KeyCode::Slash)
            && !modifiers.control_key()
            && !modifiers.alt_key()
            && !modifiers.super_key()
        {
            return Some(HubKey::Slash);
        }
    }
    ((modifiers.control_key() || modifiers.super_key())
        && mnemonic_letter(logical_key, physical_key) == Some('f'))
    .then_some(HubKey::Find)
}

fn is_literal_destination_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
) -> bool {
    !modifiers.control_key()
        && !modifiers.super_key()
        && !modifiers.alt_key()
        && mnemonic_letter(logical_key, physical_key) == Some('l')
}

fn review_files_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
    focus: &HubFocus,
    route: HubRoute,
    action_available: bool,
) -> bool {
    action_available
        && route == HubRoute::Results
        && !matches!(focus, HubFocus::Search)
        && !modifiers.control_key()
        && !modifiers.super_key()
        && !modifiers.alt_key()
        && mnemonic_letter(logical_key, physical_key) == Some('f')
}

/// `U` and F5 scan the last confirmed SSH files again. The letter is a text
/// character, so it never fires while a field is taking text; F5 is not text and
/// always can.
fn rescan_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
    text_input_active: bool,
) -> bool {
    if modifiers.control_key() || modifiers.super_key() || modifiers.alt_key() {
        return false;
    }
    matches!(logical_key, Key::Named(NamedKey::F5))
        || (!text_input_active && mnemonic_letter(logical_key, physical_key) == Some('u'))
}

/// `D` opens the notes about what the last scan skipped. Like every letter it
/// never fires while a field is taking text, and a held modifier makes it
/// something else.
fn scan_notes_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
    text_input_active: bool,
) -> bool {
    !text_input_active
        && !modifiers.control_key()
        && !modifiers.super_key()
        && !modifiers.alt_key()
        && mnemonic_letter(logical_key, physical_key) == Some('d')
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HubSectionShortcut {
    Connections,
    Workspaces,
    Providers,
    Credentials,
    Profiles,
}

fn hub_section_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
    focus: &HubFocus,
    route: HubRoute,
) -> Option<HubSectionShortcut> {
    if matches!(focus, HubFocus::Search)
        || modifiers.control_key()
        || modifiers.super_key()
        || modifiers.alt_key()
        || !matches!(
            route,
            HubRoute::Results | HubRoute::Workspaces | HubRoute::Providers
        )
    {
        return None;
    }
    match mnemonic_letter(logical_key, physical_key) {
        Some('c') => Some(HubSectionShortcut::Connections),
        Some('w') => Some(HubSectionShortcut::Workspaces),
        Some('p') => Some(HubSectionShortcut::Providers),
        Some('k') => Some(HubSectionShortcut::Credentials),
        Some('n') => Some(HubSectionShortcut::Profiles),
        _ => None,
    }
}

enum ManagedApprovalAction {
    Allow(Decision),
    InsertReviewedCommand,
    CopyReviewedCommand,
    Deny,
}

fn managed_approval_action(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
    focus: &HubFocus,
) -> Option<ManagedApprovalAction> {
    if modifiers.control_key() || modifiers.super_key() || modifiers.alt_key() {
        return None;
    }
    if matches!(logical_key, Key::Named(NamedKey::Enter)) {
        return matches!(focus, HubFocus::Review | HubFocus::PrimaryAction)
            .then_some(ManagedApprovalAction::Allow(Decision::AllowOnce));
    }
    // An approval needs a deliberate character. An unidentified logical key
    // keeps working for the actions that cannot approve anything.
    let approves = matches!(logical_key, Key::Character(_));
    match mnemonic_letter(logical_key, physical_key)? {
        'a' if approves => Some(ManagedApprovalAction::Allow(Decision::AllowOnce)),
        's' if approves => Some(ManagedApprovalAction::Allow(Decision::AllowSession)),
        'i' => Some(ManagedApprovalAction::InsertReviewedCommand),
        'c' => Some(ManagedApprovalAction::CopyReviewedCommand),
        'd' => Some(ManagedApprovalAction::Deny),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ListRowAction {
    Insert,
    Copy,
}

/// Insert and Copy on the highlighted connection. Ctrl/Cmd+Enter and
/// Ctrl/Cmd+C work even while typing in the search field; the plain `I` and `C`
/// letters work once the list has focus, as they do on a review.
fn list_row_action(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
    typing: bool,
) -> Option<ListRowAction> {
    // AltGr arrives as Ctrl+Alt and types a character.
    if modifiers.alt_key() {
        return None;
    }
    let chord = modifiers.control_key() || modifiers.super_key();
    if matches!(logical_key, Key::Named(NamedKey::Enter)) {
        return chord.then_some(ListRowAction::Insert);
    }
    match mnemonic_letter(logical_key, physical_key)? {
        'c' if chord || !typing => Some(ListRowAction::Copy),
        'i' if !chord && !typing => Some(ListRowAction::Insert),
        _ => None,
    }
}

/// Keys of the SSH picker that act on the highlighted row, whether or not text
/// is being typed: Enter uses it and Right opens its details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PickerRowAction {
    Use,
    Details,
}

fn picker_row_action(
    logical_key: &Key,
    modifiers: ModifiersState,
    focus: &HubFocus,
) -> Option<PickerRowAction> {
    if !modifiers.is_empty()
        || !matches!(
            focus,
            HubFocus::Search | HubFocus::Results | HubFocus::Result(_)
        )
    {
        return None;
    }
    match logical_key {
        Key::Named(NamedKey::Enter) => Some(PickerRowAction::Use),
        Key::Named(NamedKey::ArrowRight) => Some(PickerRowAction::Details),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ServerShortcut {
    New,
    Edit,
}

/// Ctrl/Cmd+N and Ctrl/Cmd+E open the form for a new connection or for the
/// highlighted one, from the picker and from the Hub's list, also while typing.
fn server_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
) -> Option<ServerShortcut> {
    if modifiers.alt_key()
        || modifiers.shift_key()
        || !(modifiers.control_key() || modifiers.super_key())
    {
        return None;
    }
    match mnemonic_letter(logical_key, physical_key)? {
        'n' => Some(ServerShortcut::New),
        'e' => Some(ServerShortcut::Edit),
        _ => None,
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}

/// A full-screen program or terminal Vi mode reads keys itself, so text
/// inserted as if at a shell prompt would go to the wrong place.
fn terminal_owns_keyboard(mode: Mode) -> bool {
    mode.intersects(Mode::ALT_SCREEN | Mode::VI)
}

fn hub_paste_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
) -> bool {
    if modifiers.alt_key() {
        return false;
    }
    match logical_key {
        Key::Named(NamedKey::Insert) => modifiers == ModifiersState::SHIFT,
        _ => {
            mnemonic_letter(logical_key, physical_key) == Some('v')
                && (modifiers.control_key() || modifiers.super_key())
        }
    }
}

fn apply_managed_availability(
    presentation: &mut crate::automexia::connections::HubControllerPresentation,
    diagnostic: Option<&'static str>,
) {
    let Some(diagnostic) = diagnostic else { return };
    let Some(review) = &mut presentation.direct_openssh_review else {
        return;
    };
    review.approval_action_enabled = false;
    review.allow_session_enabled = false;
    review.primary_label = "Managed connection unavailable";
    let reason = "Managed connections require protected activation; use system OpenSSH in a terminal.";
    review.warnings.push(reason.into());
    for node in &mut review.accessibility_tree {
        if matches!(
            node.id.as_str(),
            "direct-openssh-decision-allow-once"
                | "direct-openssh-decision-allow-session"
        ) {
            node.disabled = true;
            node.focusable = false;
            node.description = reason.into();
        }
    }
    presentation
        .direct_openssh_diagnostic
        .get_or_insert(diagnostic);
}

fn managed_launch_diagnostic(
    error: &crate::context::external_tool_runner::RunnerError,
) -> &'static str {
    use crate::context::external_tool_runner::RunnerErrorCode;
    use crate::context::launch_broker::LaunchDenialCode;

    match error.code {
        RunnerErrorCode::LaunchDenied(LaunchDenialCode::PendingSecurityReview) => {
            "connection-launch-protected-review-pending"
        }
        RunnerErrorCode::LaunchDenied(LaunchDenialCode::InvalidPrincipal) => {
            "connection-launch-package-attestation-unavailable"
        }
        RunnerErrorCode::LaunchDenied(LaunchDenialCode::ExecutableUnavailable) => {
            "connection-launch-openssh-unavailable"
        }
        RunnerErrorCode::LaunchDenied(LaunchDenialCode::ExecutableIdentityChanged)
        | RunnerErrorCode::ExecutableIdentityChanged => {
            "connection-launch-executable-changed"
        }
        RunnerErrorCode::CapacityExceeded => "connection-launch-capacity-reached",
        RunnerErrorCode::SafeDefaultUnavailable => {
            "connection-launch-working-directory-unavailable"
        }
        RunnerErrorCode::InvalidRequest | RunnerErrorCode::InvalidRoute => {
            "connection-launch-review-stale"
        }
        RunnerErrorCode::NotPublished | RunnerErrorCode::StaleLease => {
            "connection-launch-publication-failed"
        }
        RunnerErrorCode::LaunchDenied(_) => "connection-launch-denied",
        RunnerErrorCode::ReviewBusy => "connection-launch-review-busy",
        RunnerErrorCode::ReviewUnavailable => "connection-launch-review-unavailable",
    }
}
fn managed_publish_diagnostic(
    error: crate::context::ManagedPublishError,
) -> &'static str {
    match error {
        crate::context::ManagedPublishError::CapacityExceeded => {
            "connection-launch-capacity-reached"
        }
        crate::context::ManagedPublishError::InvalidScope => {
            "connection-launch-review-stale"
        }
        crate::context::ManagedPublishError::PtyUnavailable => {
            "connection-launch-pty-unavailable"
        }
        crate::context::ManagedPublishError::PublicationFailed => {
            "connection-launch-publication-failed"
        }
    }
}

fn apply_openssh_review_completion(
    controller: &mut crate::automexia::connections::ConnectionHubController,
    result: Result<
        crate::automexia::connections::CurrentDirectOpenSshReview,
        crate::context::external_tool_runner::RunnerError,
    >,
) {
    match result {
        Ok(review) => {
            if !controller.install_direct_openssh_review(review) && controller.is_active()
            {
                controller
                    .report_direct_openssh_diagnostic("connection-launch-review-stale");
            }
        }
        Err(error) => {
            controller.invalidate_direct_openssh_review();
            controller
                .report_direct_openssh_diagnostic(managed_launch_diagnostic(&error));
        }
    }
}

impl Screen<'_> {
    pub fn open_connection_hub(&mut self) {
        self.dismiss_suggestions(
            crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
        );
        self.renderer.command_palette.set_enabled(false);
        let opener =
            format!("terminal-route-{}", self.context_manager.current().route_id);
        self.connection_hub.open(opener);
        // `amx connect` and other windows write the same saved connections.
        let route_id = self.context_manager.current_route();
        let wake = self.context_manager.devops_refresh_completion(route_id);
        self.connection_hub.runtime().reload_saved(wake);
        self.sync_connection_hub();
        self.mark_dirty();
    }
    pub fn open_ssh_picker(&mut self) {
        self.open_connection_hub();
        let opener =
            format!("terminal-route-{}", self.context_manager.current().route_id);
        self.connection_hub.open_ssh_picker(opener);
        self.sync_connection_hub();
        self.mark_dirty();
    }

    fn attempt_managed_openssh(&mut self, decision: Decision) {
        let Some(preparation) = self.connection_hub.direct_openssh_preparation().cloned()
        else {
            self.connection_hub
                .report_direct_openssh_diagnostic("connection-launch-review-stale");
            return;
        };
        if decision == Decision::AllowSession
            && preparation.tunnel_plan().requires_strong_confirmation()
        {
            self.connection_hub.report_direct_openssh_diagnostic(
                "connection-launch-tunnel-allow-once-required",
            );
            return;
        }
        if preparation.reviewed_destination().is_err() {
            self.connection_hub
                .report_direct_openssh_diagnostic("connection-launch-review-stale");
            return;
        }
        if let Some(error) = self.external_tool_runner.managed_openssh_activation_error()
        {
            self.connection_hub
                .report_direct_openssh_diagnostic(managed_launch_diagnostic(&error));
            return;
        }

        let now_ms = crate::context::external_tool_runner::current_time_ms();
        let binding = match self.connection_hub.direct_openssh_binding(now_ms) {
            Ok(binding) => binding,
            Err(_) => {
                self.connection_hub.invalidate_direct_openssh_review();
                if self.connection_hub_review_request.is_none() {
                    let route_id = self.context_manager.current_route();
                    let wake = self.context_manager.devops_refresh_completion(route_id);
                    match self.external_tool_runner.request_openssh_review(
                        preparation,
                        now_ms,
                        wake,
                    ) {
                        Ok(request) => {
                            self.connection_hub_review_request = Some(request);
                            self.connection_hub.report_direct_openssh_diagnostic(
                                "connection-launch-review-checking",
                            );
                        }
                        Err(error) => {
                            self.connection_hub.report_direct_openssh_diagnostic(
                                managed_launch_diagnostic(&error),
                            )
                        }
                    }
                } else {
                    self.connection_hub.report_direct_openssh_diagnostic(
                        "connection-launch-review-checking",
                    );
                }
                return;
            }
        };

        let reservation = match self.context_manager.reserve_managed_route() {
            Ok(reservation) => reservation,
            Err(error) => {
                self.connection_hub
                    .report_direct_openssh_diagnostic(managed_publish_diagnostic(error));
                return;
            }
        };
        let intent = match crate::context::external_tool_runner::OpenSshLaunchIntent::new(
            reservation,
            binding,
            decision,
            now_ms,
        ) {
            Ok(intent) => intent,
            Err(error) => {
                self.connection_hub
                    .report_direct_openssh_diagnostic(managed_launch_diagnostic(&error));
                return;
            }
        };
        let guarded = match self
            .external_tool_runner
            .authorize_openssh_candidate(intent)
        {
            Ok(guarded) => guarded,
            Err(error) => {
                self.connection_hub
                    .report_direct_openssh_diagnostic(managed_launch_diagnostic(&error));
                return;
            }
        };

        let old_index = self.context_manager.current_index();
        self.resize_top_or_bottom_line();
        #[cfg(not(target_os = "macos"))]
        self.context_manager.contexts_mut()[old_index]
            .update_dimensions(&mut self.sugarloaf);
        let rich_text_id = crate::context::next_rich_text_id();
        match self.context_manager.publish_managed_context(
            reservation,
            guarded,
            self.external_tool_runner.clone(),
            rich_text_id,
        ) {
            Ok(_) => {
                self.context_manager.invalidate_topology_redo();
                let new_index = self.context_manager.current_index();
                self.context_manager.switch_context_visibility(
                    &mut self.sugarloaf,
                    old_index,
                    new_index,
                );
                self.resize_top_or_bottom_line();
                let _ = self.connection_hub.close();
                self.renderer.command_palette.remember_menu_origin(None);
                self.renderer.connection_hub.set_presentation(None);
                self.mark_dirty();
            }
            Err(error) => self
                .connection_hub
                .report_direct_openssh_diagnostic(managed_publish_diagnostic(error)),
        }
    }
    /// Copy the exact reviewed command for the user to run in a terminal of
    /// their choice. Keyboard `C` and the Copy command button share this one
    /// path, so both report a failed clipboard write instead of a success.
    pub fn copy_reviewed_openssh_command(&mut self, clipboard: &mut Clipboard) {
        let command = self
            .connection_hub
            .direct_openssh_preparation()
            .map(|preparation| preparation.user_owned_command());
        self.copy_openssh_command(command, clipboard);
    }

    /// Copy the command for the highlighted connection without opening its
    /// review.
    pub fn copy_selected_openssh_command(&mut self, clipboard: &mut Clipboard) {
        let command = self.connection_hub.selected_openssh_command();
        self.copy_openssh_command(command, clipboard);
    }

    fn copy_openssh_command(
        &mut self,
        command: Option<String>,
        clipboard: &mut Clipboard,
    ) {
        if let Some(command) = command {
            let copied = clipboard.try_set(ClipboardType::Clipboard, command).is_ok();
            self.connection_hub
                .report_direct_openssh_diagnostic(if copied {
                    "connection-trust-command-copied"
                } else {
                    "connection-trust-copy-failed"
                });
        }
        self.sync_connection_hub();
        self.mark_dirty();
    }

    /// Put the exact reviewed command at the prompt of the terminal under the
    /// Hub.
    pub fn insert_reviewed_openssh_command(&mut self) {
        let command = self
            .connection_hub
            .direct_openssh_preparation()
            .map(|preparation| preparation.user_owned_command());
        self.insert_openssh_command(command);
    }

    /// Put the highlighted connection's command at the prompt without opening
    /// its review.
    pub fn insert_selected_openssh_command(&mut self) {
        let command = self.connection_hub.selected_openssh_command();
        self.insert_openssh_command(command);
    }

    /// Put a prepared command at the prompt of the terminal under the Hub, then
    /// close the Hub so the person can read it, edit it and press Enter
    /// themselves. This is the route-owned reviewed-command insertion
    /// (`deliver_action_insert`): one bounded, single-line paste to one
    /// route-pinned terminal that is never submitted. A full-screen program or
    /// terminal Vi mode owns the keyboard in a way a prompt insertion would
    /// corrupt, so those keep the Hub open and point to Copy instead.
    fn insert_openssh_command(&mut self, command: Option<String>) {
        let Some(command) = command else {
            self.sync_connection_hub();
            self.mark_dirty();
            return;
        };
        let context = self.context_manager.current();
        let target = context.paste_target();
        let owns_keyboard = terminal_owns_keyboard(context.terminal.lock().mode());
        let diagnostic = if owns_keyboard {
            "connection-insert-terminal-busy"
        } else {
            match self.context_manager.deliver_action_insert(target, &command) {
                Ok(_) => {
                    let wake = self
                        .context_manager
                        .devops_refresh_completion(self.context_manager.current_route());
                    self.connection_hub.record_selected_use(now_ms(), wake);
                    let _ = self.connection_hub.close();
                    self.renderer.command_palette.remember_menu_origin(None);
                    self.renderer.connection_hub.set_presentation(None);
                    self.mark_dirty();
                    return;
                }
                Err(_) => "connection-insert-failed",
            }
        };
        self.connection_hub
            .report_direct_openssh_diagnostic(diagnostic);
        self.sync_connection_hub();
        self.mark_dirty();
    }

    pub fn connection_hub_is_active(&self) -> bool {
        self.connection_hub.is_active()
    }

    pub fn connection_hub_file_picker_shortcut(&self, key_event: &KeyEvent) -> bool {
        key_event.state == ElementState::Pressed
            && review_files_shortcut(
                &key_event.logical_key,
                key_event.physical_key,
                self.modifiers.state(),
                &self.connection_hub.focus(),
                self.connection_hub.route(),
                self.connection_hub.can_begin_literal_destination_entry(),
            )
    }

    pub(super) fn sync_connection_hub(&mut self) {
        if let Some(request) = self.connection_hub_review_request {
            if !self.connection_hub.is_active() {
                self.external_tool_runner.cancel_openssh_review(request);
                self.connection_hub_review_request = None;
            } else if let Some(result) =
                self.external_tool_runner.take_openssh_review(request)
            {
                self.connection_hub_review_request = None;
                apply_openssh_review_completion(&mut self.connection_hub, result);
            }
        }
        if !self.connection_hub.is_active() {
            self.renderer.connection_hub.set_presentation(None);
            return;
        }
        self.connection_hub.sync();
        let size = self.sugarloaf.window_size();
        let scale = self.sugarloaf.scale_factor().max(f32::EPSILON);
        let mut presentation = self.connection_hub.presentation(
            Viewport::new(size.width / scale, size.height / scale, 1.0),
            HubVisualPreferences {
                high_contrast: false,
                reduced_motion: true,
                reduced_transparency: false,
            },
        );
        let activation = self.external_tool_runner.managed_openssh_activation_error();
        apply_managed_availability(
            &mut presentation,
            activation.as_ref().map(managed_launch_diagnostic),
        );
        self.renderer
            .connection_hub
            .set_presentation(Some(presentation));
    }

    pub fn handle_connection_hub_key(
        &mut self,
        key_event: &KeyEvent,
        clipboard: &mut Clipboard,
    ) -> bool {
        if !self.connection_hub.is_active() {
            return false;
        }
        let alias = crate::bindings::menu_back_shortcut(
            &key_event.logical_key,
            self.modifiers.state(),
            self.connection_hub.backspace_navigates(),
        );
        let back = alias || key_event.logical_key == Key::Named(NamedKey::Escape);
        if back {
            self.remember_menu_back_key(key_event);
        }
        if back && (key_event.repeat || (alias && self.connection_hub.text_composing())) {
            return true;
        }
        let mut translated;
        let event = if alias {
            translated = key_event.clone();
            translated.logical_key = Key::Named(NamedKey::Escape);
            translated.text = None;
            &translated
        } else {
            key_event
        };
        let consumed = self.dispatch_connection_hub_key(event, clipboard);
        if back && !self.connection_hub.is_active() {
            self.renderer.command_palette.resume_menu_parent();
        }
        consumed
    }

    fn dispatch_connection_hub_key(
        &mut self,
        key_event: &KeyEvent,
        clipboard: &mut Clipboard,
    ) -> bool {
        if !self.connection_hub.is_active() {
            return false;
        }
        if key_event.state != ElementState::Pressed {
            return true;
        }
        let modifiers = self.modifiers.state();

        // Winit reports a physical space as NamedKey::Space on native platforms.
        // Feed every focused Hub field through the same bounded text owner as IME
        // and paste, rather than dropping the key or invoking a catalog shortcut.
        if key_event.logical_key == Key::Named(NamedKey::Space)
            && !modifiers.control_key()
            && !modifiers.alt_key()
            && !modifiers.super_key()
            && self.connection_hub.text_input_active()
        {
            let _ = self.connection_hub.commit_ime(" ");
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }

        if hub_paste_shortcut(&key_event.logical_key, key_event.physical_key, modifiers) {
            if self.connection_hub.text_input_active() {
                if let Ok(value) = clipboard.try_get(ClipboardType::Clipboard) {
                    let _ = self.connection_hub.commit_ime(&value);
                }
            }
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }
        if self.connection_hub.scan_notes_are_open() {
            // The panel is read only and owns every key: it closes, or walks its
            // notes. Nothing reaches the list, the search field or a shortcut.
            let page = 5;
            match &key_event.logical_key {
                Key::Named(NamedKey::Escape | NamedKey::Enter | NamedKey::Backspace) => {
                    self.connection_hub.close_scan_notes();
                }
                Key::Named(NamedKey::ArrowLeft) if modifiers.alt_key() => {
                    self.connection_hub.close_scan_notes();
                }
                Key::Named(NamedKey::ArrowUp) => {
                    self.connection_hub.move_scan_notes_cursor(-1);
                }
                Key::Named(NamedKey::ArrowDown) => {
                    self.connection_hub.move_scan_notes_cursor(1);
                }
                Key::Named(NamedKey::PageUp) => {
                    self.connection_hub.move_scan_notes_cursor(-page);
                }
                Key::Named(NamedKey::PageDown) => {
                    self.connection_hub.move_scan_notes_cursor(page);
                }
                Key::Named(NamedKey::Home) => {
                    self.connection_hub.scan_notes_cursor_to_start()
                }
                Key::Named(NamedKey::End) => {
                    self.connection_hub.scan_notes_cursor_to_end()
                }
                _ if scan_notes_shortcut(
                    &key_event.logical_key,
                    key_event.physical_key,
                    modifiers,
                    false,
                ) =>
                {
                    self.connection_hub.close_scan_notes();
                }
                _ => {}
            }
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }
        if let Some(editor) = self.connection_hub.profile_editor() {
            use crate::automexia::connections::{ProfileAction as Action, ProfileFocus};
            let typing = editor.text_focused();
            let action = match &key_event.logical_key {
                Key::Character(_)
                    if typing
                        && mnemonic_letter(
                            &key_event.logical_key,
                            key_event.physical_key,
                        ) == Some('a')
                        && (modifiers.control_key() || modifiers.super_key())
                        && !modifiers.alt_key() =>
                {
                    Some(Action::SelectAll)
                }
                Key::Named(NamedKey::Escape) => Some(Action::Key(HubKey::Escape)),
                Key::Named(NamedKey::Tab) => {
                    Some(Action::Key(if modifiers.shift_key() {
                        HubKey::ShiftTab
                    } else {
                        HubKey::Tab
                    }))
                }
                Key::Named(NamedKey::Enter) => Some(Action::Key(HubKey::Enter)),
                Key::Named(NamedKey::ArrowUp) => Some(Action::Key(HubKey::Up)),
                Key::Named(NamedKey::ArrowDown) => Some(Action::Key(HubKey::Down)),
                Key::Named(NamedKey::ArrowLeft)
                    if editor.focus == ProfileFocus::Source =>
                {
                    Some(Action::CycleSource(false))
                }
                Key::Named(NamedKey::ArrowRight)
                    if editor.focus == ProfileFocus::Source =>
                {
                    Some(Action::CycleSource(true))
                }
                Key::Named(NamedKey::Backspace) if typing => Some(Action::Backspace),
                Key::Named(NamedKey::Delete) if editor.draft.is_none() => {
                    Some(Action::Remove)
                }
                Key::Unidentified(_)
                    if !typing
                        && editor.draft.is_none()
                        && !modifiers.control_key()
                        && !modifiers.alt_key()
                        && !modifiers.super_key() =>
                {
                    saved_list_letter_action(mnemonic_letter(
                        &key_event.logical_key,
                        key_event.physical_key,
                    ))
                }
                Key::Character(value)
                    if !modifiers.super_key()
                        && ((!modifiers.control_key() && !modifiers.alt_key())
                            || (typing
                                && modifiers.control_key()
                                && modifiers.alt_key())) =>
                {
                    if typing {
                        Some(Action::Append(value.to_string()))
                    } else if editor.draft.is_none() {
                        saved_list_letter_action(mnemonic_letter(
                            &key_event.logical_key,
                            key_event.physical_key,
                        ))
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(action) = action {
                let route = self.context_manager.current().route_id;
                let wake = self.context_manager.devops_refresh_completion(route);
                self.connection_hub.profile_action(action, wake);
            }
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }

        if let Some(editor) = self.connection_hub.credential_editor() {
            use crate::automexia::connections::{
                CredentialAction as Action, CredentialFocus,
            };
            let typing = editor.text_focused();
            let action = match &key_event.logical_key {
                Key::Character(_)
                    if typing
                        && mnemonic_letter(
                            &key_event.logical_key,
                            key_event.physical_key,
                        ) == Some('a')
                        && (modifiers.control_key() || modifiers.super_key())
                        && !modifiers.alt_key() =>
                {
                    Some(Action::SelectAll)
                }
                Key::Named(NamedKey::Escape) => Some(Action::Key(HubKey::Escape)),
                Key::Named(NamedKey::Tab) => {
                    Some(Action::Key(if modifiers.shift_key() {
                        HubKey::ShiftTab
                    } else {
                        HubKey::Tab
                    }))
                }
                Key::Named(NamedKey::Enter) => Some(Action::Key(HubKey::Enter)),
                Key::Named(NamedKey::ArrowUp) => Some(Action::Key(HubKey::Up)),
                Key::Named(NamedKey::ArrowDown) => Some(Action::Key(HubKey::Down)),
                Key::Named(NamedKey::ArrowLeft)
                    if editor.focus == CredentialFocus::Provider =>
                {
                    Some(Action::PreviousProvider)
                }
                Key::Named(NamedKey::ArrowRight)
                    if editor.focus == CredentialFocus::Provider =>
                {
                    Some(Action::NextProvider)
                }
                Key::Named(NamedKey::Backspace) if typing => Some(Action::Backspace),
                Key::Named(NamedKey::Delete) if editor.draft.is_none() => {
                    Some(Action::Remove)
                }
                Key::Unidentified(_)
                    if !typing
                        && editor.draft.is_none()
                        && !modifiers.control_key()
                        && !modifiers.alt_key()
                        && !modifiers.super_key()
                        && mnemonic_letter(
                            &key_event.logical_key,
                            key_event.physical_key,
                        ) == Some('n') =>
                {
                    Some(Action::Add)
                }
                Key::Character(value)
                    if !modifiers.super_key()
                        && ((!modifiers.control_key() && !modifiers.alt_key())
                            || (typing
                                && modifiers.control_key()
                                && modifiers.alt_key())) =>
                {
                    if typing {
                        Some(Action::Append(value.to_string()))
                    } else if editor.draft.is_none()
                        && mnemonic_letter(&key_event.logical_key, key_event.physical_key)
                            == Some('n')
                    {
                        Some(Action::Add)
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(action) = action {
                let route = self.context_manager.current().route_id;
                let wake = self.context_manager.devops_refresh_completion(route);
                self.connection_hub.credential_action(action, wake);
            }
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }

        if let Some(review) = self.connection_hub.pending_grant_review_request() {
            let handled = match &key_event.logical_key {
                Key::Named(NamedKey::ArrowUp) => {
                    self.connection_hub.scroll_grant_review(-1);
                    true
                }
                Key::Named(NamedKey::ArrowDown) => {
                    self.connection_hub.scroll_grant_review(1);
                    true
                }
                Key::Named(NamedKey::PageUp) => {
                    self.connection_hub.scroll_grant_review(-8);
                    true
                }
                Key::Named(NamedKey::PageDown) => {
                    self.connection_hub.scroll_grant_review(8);
                    true
                }
                Key::Named(NamedKey::Home) => {
                    self.connection_hub.jump_grant_review(false);
                    true
                }
                Key::Named(NamedKey::End) => {
                    self.connection_hub.jump_grant_review(true);
                    true
                }
                Key::Named(NamedKey::Enter) => {
                    let route_id = self.context_manager.current().route_id;
                    let wake = self.context_manager.devops_refresh_completion(route_id);
                    let _ = self.connection_hub.confirm_reviewed_scan(review, wake);
                    true
                }
                Key::Named(NamedKey::Escape) => {
                    self.connection_hub.cancel_grant_review();
                    true
                }
                _ => true,
            };
            if handled {
                self.sync_connection_hub();
                self.mark_dirty();
                return true;
            }
        }

        if self.connection_hub.metadata_review_is_pending() {
            let key = match &key_event.logical_key {
                Key::Named(NamedKey::Enter) => Some(HubKey::Enter),
                Key::Named(NamedKey::Escape) => Some(HubKey::Escape),
                _ => None,
            };
            if let Some(key) = key {
                let route_id = self.context_manager.current().route_id;
                let wake = self.context_manager.devops_refresh_completion(route_id);
                let _ = self.connection_hub.handle_key(key, wake);
            }
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }

        if self.connection_hub.tag_editor_is_active() {
            match &key_event.logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.connection_hub.cancel_tag_editor();
                }
                Key::Named(NamedKey::Enter) => {
                    let _ = self.connection_hub.finish_tag_editor();
                }
                Key::Named(NamedKey::Backspace) => {
                    self.connection_hub.backspace_tag_editor();
                }
                Key::Character(value)
                    if (!modifiers.control_key() && !modifiers.super_key())
                        || (modifiers.control_key() && modifiers.alt_key()) =>
                {
                    let _ = self.connection_hub.append_tag_editor(value);
                }
                _ => {}
            }
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }

        if self.connection_hub.literal_destination_entry_is_active() {
            match &key_event.logical_key {
                Key::Named(NamedKey::Escape) => {
                    self.connection_hub.cancel_literal_destination_entry();
                }
                Key::Named(NamedKey::Enter) => {
                    let _ = self.connection_hub.activate_literal_destination_focus();
                }
                Key::Named(NamedKey::Tab) => {
                    self.connection_hub
                        .cycle_literal_destination_focus(modifiers.shift_key());
                }
                Key::Named(NamedKey::Backspace)
                    if matches!(
                        self.connection_hub.focus(),
                        HubFocus::LiteralDestination
                            | HubFocus::LiteralUser
                            | HubFocus::LiteralPort
                    ) =>
                {
                    self.connection_hub.backspace_literal_field();
                }
                Key::Character(value)
                    if matches!(
                        self.connection_hub.focus(),
                        HubFocus::LiteralDestination
                            | HubFocus::LiteralUser
                            | HubFocus::LiteralPort
                    ) && ((!modifiers.control_key() && !modifiers.super_key())
                        || (modifiers.control_key() && modifiers.alt_key())) =>
                {
                    let _ = self.connection_hub.append_literal_field(value);
                }
                _ => {}
            }
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }

        let catalog_controls_visible = self.connection_hub.catalog_controls_visible();
        if self.connection_hub.can_open_server_form() {
            if let Some(shortcut) =
                server_shortcut(&key_event.logical_key, key_event.physical_key, modifiers)
            {
                let _ = match shortcut {
                    ServerShortcut::New => self.connection_hub.begin_new_server(),
                    ServerShortcut::Edit => {
                        self.connection_hub.begin_selected_server_edit()
                    }
                };
                self.sync_connection_hub();
                self.mark_dirty();
                return true;
            }
        }
        if self.connection_hub.is_ssh_picker()
            && self.connection_hub.route() == HubRoute::Review
            && key_event.logical_key == Key::Named(NamedKey::Enter)
            && modifiers.is_empty()
            && matches!(
                self.connection_hub.focus(),
                HubFocus::Review | HubFocus::PrimaryAction
            )
        {
            // In the picker Enter always means the same thing. It reached the
            // details by a press of its own, which must not run on into this.
            self.retain_overlay_key(key_event);
            if !key_event.repeat {
                self.insert_reviewed_openssh_command();
            }
            return true;
        }
        if self.connection_hub.direct_openssh_preparation().is_some() {
            match managed_approval_action(
                &key_event.logical_key,
                key_event.physical_key,
                modifiers,
                &self.connection_hub.focus(),
            ) {
                Some(ManagedApprovalAction::Allow(decision)) => {
                    self.attempt_managed_openssh(decision);
                    self.sync_connection_hub();
                    self.mark_dirty();
                    return true;
                }
                Some(ManagedApprovalAction::InsertReviewedCommand) => {
                    self.retain_overlay_key(key_event);
                    self.insert_reviewed_openssh_command();
                    return true;
                }
                Some(ManagedApprovalAction::CopyReviewedCommand) => {
                    self.copy_reviewed_openssh_command(clipboard);
                    return true;
                }
                Some(ManagedApprovalAction::Deny) => {
                    let route_id = self.context_manager.current().route_id;
                    let wake = self.context_manager.devops_refresh_completion(route_id);
                    let _ = self.connection_hub.handle_key(HubKey::Escape, wake);
                    self.sync_connection_hub();
                    self.mark_dirty();
                    return true;
                }
                None => {}
            }
        }

        if self.connection_hub.is_ssh_picker()
            && self.connection_hub.row_actions_available()
        {
            match picker_row_action(
                &key_event.logical_key,
                modifiers,
                &self.connection_hub.focus(),
            ) {
                Some(PickerRowAction::Use)
                    if !self.connection_hub.enter_shows_details() =>
                {
                    // The picker closes, and a key still held must not repeat
                    // into the terminal, where Enter would run the line.
                    self.retain_overlay_key(key_event);
                    if !key_event.repeat {
                        self.insert_selected_openssh_command();
                    }
                    return true;
                }
                Some(PickerRowAction::Use | PickerRowAction::Details) => {
                    if !key_event.repeat {
                        let route_id = self.context_manager.current().route_id;
                        let wake =
                            self.context_manager.devops_refresh_completion(route_id);
                        let _ = self.connection_hub.handle_key(HubKey::Enter, wake);
                    }
                    self.sync_connection_hub();
                    self.mark_dirty();
                    return true;
                }
                None => {}
            }
        }

        if self.connection_hub.row_actions_available() {
            if let Some(action) = list_row_action(
                &key_event.logical_key,
                key_event.physical_key,
                modifiers,
                matches!(self.connection_hub.focus(), HubFocus::Search),
            ) {
                // The Hub closes on an insert. A key still held must not then
                // repeat into the terminal, where Ctrl+Enter can run the line.
                self.retain_overlay_key(key_event);
                if !key_event.repeat {
                    match action {
                        ListRowAction::Insert => self.insert_selected_openssh_command(),
                        ListRowAction::Copy => {
                            self.copy_selected_openssh_command(clipboard)
                        }
                    }
                }
                return true;
            }
        }

        let focus = self.connection_hub.focus();
        if catalog_controls_visible && matches!(focus, HubFocus::Search) {
            match &key_event.logical_key {
                Key::Named(NamedKey::Backspace) => {
                    self.connection_hub.backspace_search();
                    self.sync_connection_hub();
                    self.mark_dirty();
                    return true;
                }
                Key::Character(value)
                    if (!modifiers.control_key() && !modifiers.super_key())
                        || (modifiers.control_key() && modifiers.alt_key()) =>
                {
                    let _ = self.connection_hub.append_search_text(value);
                    self.sync_connection_hub();
                    self.mark_dirty();
                    return true;
                }
                _ => {}
            }
        }
        if let Some(shortcut) = hub_section_shortcut(
            &key_event.logical_key,
            key_event.physical_key,
            modifiers,
            &self.connection_hub.focus(),
            self.connection_hub.route(),
        ) {
            let switched = match shortcut {
                HubSectionShortcut::Connections => self.connection_hub.open_connections(),
                HubSectionShortcut::Workspaces => self.connection_hub.open_workspaces(),
                HubSectionShortcut::Providers => self.connection_hub.open_providers(),
                HubSectionShortcut::Credentials => self.connection_hub.open_credentials(),
                HubSectionShortcut::Profiles => self.connection_hub.open_profiles(),
            };
            if switched {
                self.sync_connection_hub();
                self.mark_dirty();
                return true;
            }
        }
        if self.connection_hub.can_open_scan_notes()
            && scan_notes_shortcut(
                &key_event.logical_key,
                key_event.physical_key,
                modifiers,
                self.connection_hub.text_input_active(),
            )
        {
            let _ = self.connection_hub.open_scan_notes();
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }
        if self.connection_hub.can_rescan()
            && rescan_shortcut(
                &key_event.logical_key,
                key_event.physical_key,
                modifiers,
                self.connection_hub.text_input_active(),
            )
        {
            let route_id = self.context_manager.current().route_id;
            let wake = self.context_manager.devops_refresh_completion(route_id);
            let _ = self.connection_hub.rescan_reviewed_files(wake);
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }
        if self.connection_hub.can_begin_literal_destination_entry()
            && is_literal_destination_shortcut(
                &key_event.logical_key,
                key_event.physical_key,
                modifiers,
            )
        {
            let _ = self.connection_hub.begin_literal_destination_entry();
            self.sync_connection_hub();
            self.mark_dirty();
            return true;
        }

        if catalog_controls_visible
            && !matches!(self.connection_hub.focus(), HubFocus::Search)
            && !modifiers.control_key()
            && !modifiers.super_key()
            && !modifiers.alt_key()
        {
            let handled =
                match catalog_shortcut(&key_event.logical_key, key_event.physical_key) {
                    Some(CatalogShortcut::EditTags) => {
                        let _ = self.connection_hub.begin_selected_tag_editor();
                        true
                    }
                    Some(CatalogShortcut::CycleGrouping) => {
                        self.connection_hub.cycle_grouping();
                        true
                    }
                    Some(CatalogShortcut::ToggleFavorites) => {
                        self.connection_hub.toggle_favorites_filter();
                        true
                    }
                    Some(CatalogShortcut::ToggleRecent) => {
                        self.connection_hub.toggle_recent_filter();
                        true
                    }
                    Some(CatalogShortcut::CycleSource) => {
                        self.connection_hub.cycle_source_filter();
                        true
                    }
                    Some(CatalogShortcut::ClearFilters) => {
                        self.connection_hub.clear_filters();
                        true
                    }
                    None => false,
                };
            if handled {
                self.sync_connection_hub();
                self.mark_dirty();
                return true;
            }
        }

        let search_key = if catalog_controls_visible {
            search_shortcut(&key_event.logical_key, key_event.physical_key, modifiers)
        } else {
            None
        };
        let key = match &key_event.logical_key {
            Key::Named(NamedKey::Escape) => Some(HubKey::Escape),
            Key::Named(NamedKey::ArrowUp) => Some(HubKey::Up),
            Key::Named(NamedKey::ArrowDown) => Some(HubKey::Down),
            Key::Named(NamedKey::Home) => Some(HubKey::Home),
            Key::Named(NamedKey::End) => Some(HubKey::End),
            Key::Named(NamedKey::PageUp) => Some(HubKey::PageUp),
            Key::Named(NamedKey::PageDown) => Some(HubKey::PageDown),
            Key::Named(NamedKey::Enter) => Some(HubKey::Enter),
            Key::Named(NamedKey::Tab) if modifiers.shift_key() => Some(HubKey::ShiftTab),
            Key::Named(NamedKey::Tab) => Some(HubKey::Tab),
            _ if search_key.is_some() => search_key,
            Key::Named(NamedKey::Space)
                if !modifiers.control_key()
                    && !modifiers.alt_key()
                    && !modifiers.super_key() =>
            {
                Some(HubKey::Space)
            }
            Key::Character(value) if value.as_str() == " " => Some(HubKey::Space),
            _ => None,
        };
        if let Some(key) = key {
            let route_id = self.context_manager.current().route_id;
            let wake = self.context_manager.devops_refresh_completion(route_id);
            let _ = self.connection_hub.handle_key(key, wake);
        }
        self.sync_connection_hub();
        self.mark_dirty();
        true
    }

    pub fn handle_connection_hub_hit(&mut self, hit: ConnectionHubHit) {
        if !self.connection_hub.is_active() {
            return;
        }
        #[cfg(feature = "native-gui-test-hooks")]
        record_native_connection_hub_hit(&hit);
        let size = self.sugarloaf.window_size();
        let scale = self.sugarloaf.scale_factor().max(f32::EPSILON);
        let presentation = self.connection_hub.presentation(
            Viewport::new(size.width / scale, size.height / scale, 1.0),
            HubVisualPreferences::default(),
        );
        let visible_start = presentation.view.visible_range.start;
        let workspace_visible_start = presentation
            .workspace_catalog
            .as_ref()
            .map_or(0, |catalog| catalog.visible_range.start);
        let provider_visible_start = presentation
            .provider_catalog
            .as_ref()
            .map_or(0, |catalog| catalog.visible_range.start);
        let route_id = self.context_manager.current().route_id;
        match hit {
            ConnectionHubHit::OpenProfiles => {
                let _ = self.connection_hub.open_profiles();
            }
            ConnectionHubHit::Profile(action) => {
                let wake = self.context_manager.devops_refresh_completion(route_id);
                self.connection_hub.profile_action(action, wake);
            }
            ConnectionHubHit::OpenCredentials => {
                let _ = self.connection_hub.open_credentials();
            }
            ConnectionHubHit::Credential(action) => {
                let wake = self.context_manager.devops_refresh_completion(route_id);
                self.connection_hub.credential_action(action, wake);
            }
            ConnectionHubHit::Search => self.connection_hub.focus_search(),
            ConnectionHubHit::OpenConnections => {
                let _ = self.connection_hub.open_connections();
            }
            ConnectionHubHit::OpenWorkspaces => {
                let _ = self.connection_hub.open_workspaces();
            }
            ConnectionHubHit::OpenProviders => {
                let _ = self.connection_hub.open_providers();
            }
            ConnectionHubHit::SelectProvider { visible_index } => {
                let _ = self.connection_hub.select_provider_index(
                    provider_visible_start.saturating_add(visible_index),
                );
            }
            ConnectionHubHit::ReviewProvider => {
                let _ = self.connection_hub.review_selected_provider();
            }
            ConnectionHubHit::BackToProviders => {
                let _ = self.connection_hub.back_to_providers();
            }
            ConnectionHubHit::SelectWorkspace { visible_index } => {
                let _ = self.connection_hub.select_workspace_index(
                    workspace_visible_start.saturating_add(visible_index),
                );
            }
            ConnectionHubHit::ReviewWorkspace => {
                let _ = self.connection_hub.review_selected_workspace();
            }
            ConnectionHubHit::BackToWorkspaces => {
                let _ = self.connection_hub.back_to_workspaces();
            }
            ConnectionHubHit::NewServer => {
                let _ = self.connection_hub.begin_new_server();
            }
            ConnectionHubHit::BeginLiteralDestination => {
                let _ = self.connection_hub.begin_literal_destination_entry();
            }
            ConnectionHubHit::LiteralDestinationField => {
                self.connection_hub.focus_literal_destination();
            }
            ConnectionHubHit::LiteralUserField => {
                self.connection_hub.focus_literal_user();
            }
            ConnectionHubHit::LiteralPortField => {
                self.connection_hub.focus_literal_port();
            }
            ConnectionHubHit::ConfirmLiteralDestination => {
                let _ = self.connection_hub.confirm_literal_destination();
            }
            ConnectionHubHit::CancelLiteralDestination => {
                self.connection_hub.cancel_literal_destination_entry();
            }
            ConnectionHubHit::CycleGrouping => self.connection_hub.cycle_grouping(),
            ConnectionHubHit::ToggleFavoritesFilter => {
                self.connection_hub.toggle_favorites_filter();
            }
            ConnectionHubHit::ToggleRecentFilter => {
                self.connection_hub.toggle_recent_filter();
            }
            ConnectionHubHit::CycleSourceFilter => {
                self.connection_hub.cycle_source_filter();
            }
            ConnectionHubHit::ClearFilters => self.connection_hub.clear_filters(),
            ConnectionHubHit::BeginTagEditor => {
                let _ = self.connection_hub.begin_selected_tag_editor();
            }
            ConnectionHubHit::ConfirmMetadataChange => {
                if self.connection_hub.tag_editor_is_active() {
                    let _ = self.connection_hub.finish_tag_editor();
                } else {
                    let wake = self.context_manager.devops_refresh_completion(route_id);
                    let _ = self.connection_hub.confirm_metadata_review(wake);
                }
            }
            ConnectionHubHit::CancelOverlay => {
                if self.connection_hub.tag_editor_is_active() {
                    self.connection_hub.cancel_tag_editor();
                } else {
                    let wake = self.context_manager.devops_refresh_completion(route_id);
                    let _ = self.connection_hub.handle_key(HubKey::Escape, wake);
                }
            }
            ConnectionHubHit::SelectRow { visible_index } => self
                .connection_hub
                .select_projected_index(visible_start.saturating_add(visible_index)),
            ConnectionHubHit::ToggleFavorite { visible_index } => {
                let _ = self
                    .connection_hub
                    .toggle_favorite_at(visible_start.saturating_add(visible_index));
            }
            ConnectionHubHit::OpenScanNotes => {
                let _ = self.connection_hub.open_scan_notes();
            }
            ConnectionHubHit::CloseScanNotes => self.connection_hub.close_scan_notes(),
            ConnectionHubHit::RescanFiles => {
                let wake = self.context_manager.devops_refresh_completion(route_id);
                let _ = self.connection_hub.rescan_reviewed_files(wake);
            }
            ConnectionHubHit::ConfirmReviewedScan { request } => {
                let wake = self.context_manager.devops_refresh_completion(route_id);
                let _ = self.connection_hub.confirm_reviewed_scan(request, wake);
            }
            ConnectionHubHit::CancelReviewedScan => {
                self.connection_hub.cancel_grant_review();
            }
            // Copying needs the clipboard, so the pointer handler routes it
            // through `copy_reviewed_openssh_command` before reaching here.
            ConnectionHubHit::CopyCommand | ConnectionHubHit::CopySelected => {}
            ConnectionHubHit::InsertSelected => self.insert_selected_openssh_command(),
            ConnectionHubHit::InsertCommand => self.insert_reviewed_openssh_command(),
            ConnectionHubHit::ApproveOnce => {
                self.attempt_managed_openssh(Decision::AllowOnce);
            }
            ConnectionHubHit::ApproveSession => {
                self.attempt_managed_openssh(Decision::AllowSession);
            }
            ConnectionHubHit::DenyManagedLaunch => {
                let wake = self.context_manager.devops_refresh_completion(route_id);
                let _ = self.connection_hub.handle_key(HubKey::Escape, wake);
            }
            ConnectionHubHit::Close => {
                self.connection_hub.close();
                self.renderer.command_palette.remember_menu_origin(None);
            }
            ConnectionHubHit::ReviewFiles | ConnectionHubHit::Inert => {}
        }
        self.sync_connection_hub();
        self.mark_dirty();
    }

    pub fn review_connection_files(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() || !self.connection_hub.is_active() {
            return;
        }
        let route_id = self.context_manager.current().route_id;
        let wake = self.context_manager.devops_refresh_completion(route_id);
        let _ = self
            .connection_hub
            .review_exact_files(paths, GrantKind::User, wake);
        self.sync_connection_hub();
        self.mark_dirty();
    }

    pub fn connection_hub_ime_preedit(&mut self, value: Option<&str>) {
        if self.connection_hub.is_active() {
            let _ = self.connection_hub.set_ime_preedit(value);
            self.sync_connection_hub();
            self.mark_dirty();
        }
    }

    /// Wheel notches over the Hub, positive toward the top of its list.
    /// Returns whether anything moved so the caller redraws only then.
    pub fn scroll_connection_hub_lines(&mut self, lines_toward_top: f32) -> bool {
        if !self.connection_hub.is_active() {
            return false;
        }
        let moved = self.connection_hub.scroll_lines(lines_toward_top);
        self.finish_connection_hub_scroll(moved)
    }

    /// Precision-trackpad motion over the Hub in logical pixels, positive
    /// toward the top of its list.
    pub fn scroll_connection_hub_pixels(&mut self, pixels_toward_top: f64) -> bool {
        if !self.connection_hub.is_active() {
            return false;
        }
        let moved = self.connection_hub.scroll_pixels(pixels_toward_top);
        self.finish_connection_hub_scroll(moved)
    }

    pub fn reset_connection_hub_scroll_gesture(&mut self) {
        self.connection_hub.reset_scroll_gesture();
    }

    fn finish_connection_hub_scroll(&mut self, moved: bool) -> bool {
        if moved {
            self.sync_connection_hub();
            self.mark_dirty();
        }
        moved
    }

    pub fn connection_hub_ime_commit(&mut self, value: &str) {
        if self.connection_hub.is_active() {
            let _ = self.connection_hub.commit_ime(value);
            self.sync_connection_hub();
            self.mark_dirty();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(value: &str) -> Key {
        Key::Character(value.into())
    }

    fn unidentified() -> Key {
        Key::Unidentified(rio_window::keyboard::NativeKey::Unidentified)
    }

    fn code(code: KeyCode) -> PhysicalKey {
        PhysicalKey::Code(code)
    }

    #[test]
    fn insert_and_copy_keys_leave_the_search_field_its_letters() {
        let letter = |value: &str| Key::Character(value.into());
        let code = |code| PhysicalKey::Code(code);
        let enter = Key::Named(NamedKey::Enter);
        let none = ModifiersState::empty();
        let ctrl = ModifiersState::CONTROL;
        let action = |key: &Key, physical, modifiers, typing| {
            list_row_action(key, physical, modifiers, typing)
        };
        for (key, physical, expected) in [
            ("i", KeyCode::KeyI, ListRowAction::Insert),
            ("c", KeyCode::KeyC, ListRowAction::Copy),
        ] {
            let (key, physical) = (letter(key), code(physical));
            assert_eq!(action(&key, physical, none, false), Some(expected));
            assert_eq!(action(&key, physical, none, true), None);
        }
        for modifiers in [ctrl, ModifiersState::SUPER] {
            for typing in [false, true] {
                assert_eq!(
                    action(&enter, code(KeyCode::Enter), modifiers, typing),
                    Some(ListRowAction::Insert)
                );
                assert_eq!(
                    action(&letter("c"), code(KeyCode::KeyC), modifiers, typing),
                    Some(ListRowAction::Copy)
                );
            }
        }
        // Plain Enter still opens the review, and AltGr types a character.
        assert_eq!(action(&enter, code(KeyCode::Enter), none, false), None);
        let alt_gr = ctrl | ModifiersState::ALT;
        assert_eq!(
            action(&letter("c"), code(KeyCode::KeyC), alt_gr, true),
            None
        );
        // A layout without Latin letters uses the key's position.
        assert_eq!(
            action(&letter("с"), code(KeyCode::KeyC), none, false),
            Some(ListRowAction::Copy)
        );
    }

    #[test]
    fn enter_uses_a_picker_row_and_right_opens_it_without_taking_other_keys() {
        let action = |key: NamedKey, modifiers, focus: &HubFocus| {
            picker_row_action(&Key::Named(key), modifiers, focus)
        };
        for focus in [HubFocus::Search, HubFocus::Results] {
            assert_eq!(
                action(NamedKey::Enter, ModifiersState::empty(), &focus),
                Some(PickerRowAction::Use)
            );
            assert_eq!(
                action(NamedKey::ArrowRight, ModifiersState::empty(), &focus),
                Some(PickerRowAction::Details)
            );
            // Ctrl+Enter and the word keys keep their own meaning.
            for modifiers in [
                ModifiersState::CONTROL,
                ModifiersState::ALT,
                ModifiersState::SHIFT,
                ModifiersState::SUPER,
            ] {
                assert_eq!(action(NamedKey::Enter, modifiers, &focus), None);
                assert_eq!(action(NamedKey::ArrowRight, modifiers, &focus), None);
            }
        }
        // Enter on the close button closes.
        assert_eq!(
            action(NamedKey::Enter, ModifiersState::empty(), &HubFocus::Close),
            None
        );
    }

    #[test]
    fn the_server_form_opens_by_chord_on_any_layout_and_never_by_a_letter() {
        for (letter, physical, expected) in [
            ("n", KeyCode::KeyN, ServerShortcut::New),
            ("т", KeyCode::KeyN, ServerShortcut::New),
            ("e", KeyCode::KeyE, ServerShortcut::Edit),
            ("у", KeyCode::KeyE, ServerShortcut::Edit),
        ] {
            for modifiers in [ModifiersState::CONTROL, ModifiersState::SUPER] {
                assert_eq!(
                    server_shortcut(&character(letter), code(physical), modifiers),
                    Some(expected),
                    "{letter}"
                );
            }
            for modifiers in [
                ModifiersState::empty(),
                ModifiersState::SHIFT,
                ModifiersState::CONTROL | ModifiersState::ALT,
                ModifiersState::CONTROL | ModifiersState::SHIFT,
            ] {
                assert_eq!(
                    server_shortcut(&character(letter), code(physical), modifiers),
                    None,
                    "{letter} with {modifiers:?}"
                );
            }
        }
    }

    #[test]
    fn managed_approval_mnemonics_respect_focus_and_modified_keys() {
        let none = ModifiersState::empty();
        let any = code(KeyCode::KeyQ);
        assert!(matches!(
            managed_approval_action(
                &Key::Named(NamedKey::Enter),
                code(KeyCode::Enter),
                none,
                &HubFocus::Review,
            ),
            Some(ManagedApprovalAction::Allow(Decision::AllowOnce))
        ));
        assert!(matches!(
            managed_approval_action(
                &Key::Named(NamedKey::Enter),
                code(KeyCode::Enter),
                none,
                &HubFocus::PrimaryAction,
            ),
            Some(ManagedApprovalAction::Allow(Decision::AllowOnce))
        ));
        assert!(managed_approval_action(
            &Key::Named(NamedKey::Enter),
            code(KeyCode::Enter),
            none,
            &HubFocus::Back,
        )
        .is_none());
        assert!(matches!(
            managed_approval_action(
                &character("a"),
                code(KeyCode::KeyA),
                none,
                &HubFocus::Back
            ),
            Some(ManagedApprovalAction::Allow(Decision::AllowOnce))
        ));
        assert!(matches!(
            managed_approval_action(
                &character("S"),
                code(KeyCode::KeyS),
                none,
                &HubFocus::Review,
            ),
            Some(ManagedApprovalAction::Allow(Decision::AllowSession))
        ));
        assert!(matches!(
            managed_approval_action(
                &character("c"),
                code(KeyCode::KeyC),
                none,
                &HubFocus::Review,
            ),
            Some(ManagedApprovalAction::CopyReviewedCommand)
        ));
        for value in ["i", "I"] {
            assert!(matches!(
                managed_approval_action(
                    &character(value),
                    code(KeyCode::KeyI),
                    none,
                    &HubFocus::Back,
                ),
                Some(ManagedApprovalAction::InsertReviewedCommand)
            ));
        }
        assert!(managed_approval_action(
            &character("i"),
            code(KeyCode::KeyI),
            ModifiersState::CONTROL,
            &HubFocus::Review,
        )
        .is_none());
        assert!(matches!(
            managed_approval_action(
                &character("d"),
                code(KeyCode::KeyD),
                none,
                &HubFocus::Review,
            ),
            Some(ManagedApprovalAction::Deny)
        ));
        assert!(managed_approval_action(
            &character("a"),
            code(KeyCode::KeyA),
            ModifiersState::CONTROL,
            &HubFocus::Review,
        )
        .is_none());
        // A key that is not a mnemonic at all does nothing.
        assert!(
            managed_approval_action(&character("z"), any, none, &HubFocus::Review)
                .is_none()
        );
    }

    #[test]
    fn mnemonics_follow_a_latin_layout_and_fall_back_to_the_physical_key_otherwise() {
        // Latin layouts keep the character printed on the key, so Dvorak and
        // AZERTY users press the letter they see.
        assert_eq!(
            mnemonic_letter(&character("g"), code(KeyCode::KeyI)),
            Some('g')
        );
        assert_eq!(
            mnemonic_letter(&character("G"), code(KeyCode::KeyI)),
            Some('g')
        );
        assert_eq!(
            mnemonic_letter(&character("q"), code(KeyCode::KeyA)),
            Some('q')
        );

        // A layout whose character is not ASCII uses the US-keyboard letter at
        // the same position: Russian, Arabic, Greek, Hebrew and Hindi samples.
        for (value, position, expected) in [
            ("ф", KeyCode::KeyA, 'a'),
            ("Ы", KeyCode::KeyS, 's'),
            ("ш", KeyCode::KeyI, 'i'),
            ("ش", KeyCode::KeyA, 'a'),
            ("ل", KeyCode::KeyG, 'g'),
            ("ς", KeyCode::KeyW, 'w'),
            ("ש", KeyCode::KeyA, 'a'),
            ("ो", KeyCode::KeyX, 'x'),
        ] {
            assert_eq!(
                mnemonic_letter(&character(value), code(position)),
                Some(expected),
                "{value} at {position:?}"
            );
        }

        // Without a letter position there is nothing to fall back to, and
        // anything that is not one character or one key is never a mnemonic.
        assert_eq!(
            mnemonic_letter(&character("ф"), code(KeyCode::Digit1)),
            None
        );
        assert_eq!(
            mnemonic_letter(
                &character("ф"),
                PhysicalKey::Unidentified(
                    rio_window::keyboard::NativeKeyCode::Unidentified
                )
            ),
            None
        );
        assert_eq!(mnemonic_letter(&character("фы"), code(KeyCode::KeyA)), None);
        assert_eq!(mnemonic_letter(&character(""), code(KeyCode::KeyA)), None);
        assert_eq!(
            mnemonic_letter(&Key::Named(NamedKey::Enter), code(KeyCode::KeyA)),
            None
        );

        // An unidentified logical key reports its physical letter, for every
        // letter and not only a few.
        for (position, expected) in [
            (KeyCode::KeyA, 'a'),
            (KeyCode::KeyG, 'g'),
            (KeyCode::KeyX, 'x'),
            (KeyCode::KeyZ, 'z'),
        ] {
            assert_eq!(
                mnemonic_letter(&unidentified(), code(position)),
                Some(expected)
            );
        }
        assert_eq!(mnemonic_letter(&unidentified(), code(KeyCode::Enter)), None);
    }

    #[test]
    fn scan_again_has_a_letter_that_never_types_and_an_always_available_function_key() {
        let none = ModifiersState::empty();
        // The letter works on any layout, because its key is what counts.
        for (value, position) in [
            ("u", KeyCode::KeyU),
            ("U", KeyCode::KeyU),
            ("г", KeyCode::KeyU),
            ("ع", KeyCode::KeyU),
        ] {
            assert!(
                rescan_shortcut(&character(value), code(position), none, false),
                "{value}"
            );
            assert!(
                !rescan_shortcut(&character(value), code(position), none, true),
                "{value} is text while a field is taking text"
            );
        }
        assert!(rescan_shortcut(
            &unidentified(),
            code(KeyCode::KeyU),
            none,
            false
        ));
        // F5 is not text, so it works even while typing.
        for typing in [false, true] {
            assert!(rescan_shortcut(
                &Key::Named(NamedKey::F5),
                code(KeyCode::F5),
                none,
                typing
            ));
        }
        // Another key, a longer sequence or a held modifier is never scan again.
        assert!(!rescan_shortcut(
            &character("y"),
            code(KeyCode::KeyY),
            none,
            false
        ));
        assert!(!rescan_shortcut(
            &character("г"),
            code(KeyCode::KeyG),
            none,
            false
        ));
        assert!(!rescan_shortcut(
            &character("uu"),
            code(KeyCode::KeyU),
            none,
            false
        ));
        assert!(!rescan_shortcut(
            &Key::Named(NamedKey::Enter),
            code(KeyCode::Enter),
            none,
            false
        ));
        for held in [
            ModifiersState::CONTROL,
            ModifiersState::ALT,
            ModifiersState::SUPER,
        ] {
            assert!(!rescan_shortcut(
                &character("u"),
                code(KeyCode::KeyU),
                held,
                false
            ));
            assert!(!rescan_shortcut(
                &Key::Named(NamedKey::F5),
                code(KeyCode::F5),
                held,
                false
            ));
        }
    }

    #[test]
    fn scan_notes_key_works_on_every_layout_and_never_types() {
        let none = ModifiersState::empty();
        for (value, position) in [
            ("d", KeyCode::KeyD),
            ("D", KeyCode::KeyD),
            ("в", KeyCode::KeyD),
            ("ي", KeyCode::KeyD),
        ] {
            assert!(
                scan_notes_shortcut(&character(value), code(position), none, false),
                "{value}"
            );
            assert!(
                !scan_notes_shortcut(&character(value), code(position), none, true),
                "{value} is text while a field is taking text"
            );
        }
        assert!(scan_notes_shortcut(
            &unidentified(),
            code(KeyCode::KeyD),
            none,
            false
        ));
        assert!(!scan_notes_shortcut(
            &character("f"),
            code(KeyCode::KeyF),
            none,
            false
        ));
        assert!(!scan_notes_shortcut(
            &character("в"),
            code(KeyCode::KeyV),
            none,
            false
        ));
        assert!(!scan_notes_shortcut(
            &character("dd"),
            code(KeyCode::KeyD),
            none,
            false
        ));
        for held in [
            ModifiersState::CONTROL,
            ModifiersState::ALT,
            ModifiersState::SUPER,
        ] {
            assert!(!scan_notes_shortcut(
                &character("d"),
                code(KeyCode::KeyD),
                held,
                false
            ));
        }
        assert!(!scan_notes_shortcut(
            &Key::Named(NamedKey::F5),
            code(KeyCode::F5),
            none,
            false
        ));
    }

    #[test]
    fn every_hub_shortcut_is_reachable_from_a_russian_and_an_arabic_layout() {
        let none = ModifiersState::empty();

        // The connection list: tags, grouping and the filters.
        for (value, position, expected) in [
            ("е", KeyCode::KeyT, CatalogShortcut::EditTags),
            ("п", KeyCode::KeyG, CatalogShortcut::CycleGrouping),
            ("м", KeyCode::KeyV, CatalogShortcut::ToggleFavorites),
            ("к", KeyCode::KeyR, CatalogShortcut::ToggleRecent),
            ("ы", KeyCode::KeyS, CatalogShortcut::CycleSource),
            ("ч", KeyCode::KeyX, CatalogShortcut::ClearFilters),
            ("ف", KeyCode::KeyT, CatalogShortcut::EditTags),
            ("ل", KeyCode::KeyG, CatalogShortcut::CycleGrouping),
            ("ر", KeyCode::KeyV, CatalogShortcut::ToggleFavorites),
            ("ق", KeyCode::KeyR, CatalogShortcut::ToggleRecent),
            ("س", KeyCode::KeyS, CatalogShortcut::CycleSource),
            ("ء", KeyCode::KeyX, CatalogShortcut::ClearFilters),
        ] {
            assert_eq!(
                catalog_shortcut(&character(value), code(position)),
                Some(expected),
                "{value}"
            );
        }
        assert_eq!(
            catalog_shortcut(&character("g"), code(KeyCode::KeyG)),
            Some(CatalogShortcut::CycleGrouping)
        );
        assert_eq!(catalog_shortcut(&character("q"), code(KeyCode::KeyQ)), None);
        assert_eq!(catalog_shortcut(&character("й"), code(KeyCode::KeyQ)), None);
        assert_eq!(
            catalog_shortcut(&Key::Named(NamedKey::Enter), code(KeyCode::Enter)),
            None
        );

        // The connection review: insert, copy and back out.
        assert!(matches!(
            managed_approval_action(
                &character("ш"),
                code(KeyCode::KeyI),
                none,
                &HubFocus::Review
            ),
            Some(ManagedApprovalAction::InsertReviewedCommand)
        ));
        assert!(matches!(
            managed_approval_action(
                &character("с"),
                code(KeyCode::KeyC),
                none,
                &HubFocus::Review
            ),
            Some(ManagedApprovalAction::CopyReviewedCommand)
        ));
        assert!(matches!(
            managed_approval_action(
                &character("ؤ"),
                code(KeyCode::KeyC),
                none,
                &HubFocus::Review
            ),
            Some(ManagedApprovalAction::CopyReviewedCommand)
        ));
        assert!(matches!(
            managed_approval_action(
                &character("в"),
                code(KeyCode::KeyD),
                none,
                &HubFocus::Review
            ),
            Some(ManagedApprovalAction::Deny)
        ));
        // Modified keys still never act as a mnemonic.
        assert!(managed_approval_action(
            &character("ш"),
            code(KeyCode::KeyI),
            ModifiersState::CONTROL,
            &HubFocus::Review,
        )
        .is_none());

        // Sections, host entry and file review.
        for (value, position, expected) in [
            ("с", KeyCode::KeyC, HubSectionShortcut::Connections),
            ("ц", KeyCode::KeyW, HubSectionShortcut::Workspaces),
            ("з", KeyCode::KeyP, HubSectionShortcut::Providers),
            ("л", KeyCode::KeyK, HubSectionShortcut::Credentials),
            ("т", KeyCode::KeyN, HubSectionShortcut::Profiles),
            ("ن", KeyCode::KeyN, HubSectionShortcut::Profiles),
        ] {
            assert_eq!(
                hub_section_shortcut(
                    &character(value),
                    code(position),
                    none,
                    &HubFocus::Results,
                    HubRoute::Results,
                ),
                Some(expected),
                "{value}"
            );
        }
        assert!(is_literal_destination_shortcut(
            &character("д"),
            code(KeyCode::KeyL),
            none
        ));
        assert!(review_files_shortcut(
            &character("а"),
            code(KeyCode::KeyF),
            none,
            &HubFocus::Results,
            HubRoute::Results,
            true,
        ));

        // Search and paste.
        assert_eq!(
            search_shortcut(&character("/"), code(KeyCode::Slash), none),
            Some(HubKey::Slash)
        );
        assert_eq!(
            search_shortcut(&character("ظ"), code(KeyCode::Slash), none),
            Some(HubKey::Slash)
        );
        assert_eq!(
            search_shortcut(
                &character("а"),
                code(KeyCode::KeyF),
                ModifiersState::CONTROL
            ),
            Some(HubKey::Find)
        );
        assert_eq!(
            search_shortcut(&character("ب"), code(KeyCode::KeyF), ModifiersState::SUPER),
            Some(HubKey::Find)
        );
        assert!(hub_paste_shortcut(
            &character("м"),
            code(KeyCode::KeyV),
            ModifiersState::CONTROL
        ));
        assert!(hub_paste_shortcut(
            &character("ر"),
            code(KeyCode::KeyV),
            ModifiersState::CONTROL | ModifiersState::SHIFT
        ));
    }

    #[test]
    fn layout_fallback_never_turns_plain_text_or_modified_keys_into_shortcuts() {
        let none = ModifiersState::empty();
        // The letter alone is not Find, and the slash fallback ignores Ctrl,
        // Alt and Super so AltGr text and application chords stay untouched.
        assert_eq!(
            search_shortcut(&character("а"), code(KeyCode::KeyF), none),
            None
        );
        for modifiers in [
            ModifiersState::CONTROL,
            ModifiersState::ALT,
            ModifiersState::SUPER,
        ] {
            assert_eq!(
                search_shortcut(&character("ظ"), code(KeyCode::Slash), modifiers),
                None
            );
        }
        // A non-Latin character on any other position, or a Latin character on
        // the slash position, is not a slash.
        assert_eq!(
            search_shortcut(&character("ظ"), code(KeyCode::KeyG), none),
            None
        );
        assert_eq!(
            search_shortcut(&character("."), code(KeyCode::Slash), none),
            None
        );
        // Paste needs Ctrl or Super, and never fires with Alt (AltGr).
        for modifiers in [
            ModifiersState::empty(),
            ModifiersState::SHIFT,
            ModifiersState::CONTROL | ModifiersState::ALT,
        ] {
            assert!(!hub_paste_shortcut(
                &character("м"),
                code(KeyCode::KeyV),
                modifiers
            ));
        }
        // An approval needs a deliberate character: an unidentified key can
        // still insert or copy but can never approve.
        for letter in [KeyCode::KeyA, KeyCode::KeyS] {
            assert!(managed_approval_action(
                &unidentified(),
                code(letter),
                none,
                &HubFocus::Review
            )
            .is_none());
        }
        assert!(matches!(
            managed_approval_action(
                &unidentified(),
                code(KeyCode::KeyC),
                none,
                &HubFocus::Review
            ),
            Some(ManagedApprovalAction::CopyReviewedCommand)
        ));
        // A non-Latin letter on the approval positions approves exactly like
        // the Latin letter does.
        assert!(matches!(
            managed_approval_action(
                &character("ф"),
                code(KeyCode::KeyA),
                none,
                &HubFocus::Review
            ),
            Some(ManagedApprovalAction::Allow(Decision::AllowOnce))
        ));
        assert!(matches!(
            managed_approval_action(
                &character("ы"),
                code(KeyCode::KeyS),
                none,
                &HubFocus::Review
            ),
            Some(ManagedApprovalAction::Allow(Decision::AllowSession))
        ));
    }

    #[test]
    fn insertion_is_refused_only_where_a_program_owns_the_keyboard() {
        assert!(terminal_owns_keyboard(Mode::ALT_SCREEN));
        assert!(terminal_owns_keyboard(Mode::VI));
        assert!(terminal_owns_keyboard(
            Mode::ALT_SCREEN | Mode::BRACKETED_PASTE
        ));
        assert!(!terminal_owns_keyboard(Mode::empty()));
        assert!(!terminal_owns_keyboard(Mode::BRACKETED_PASTE));
        assert!(!terminal_owns_keyboard(
            Mode::BRACKETED_PASTE | Mode::SHOW_CURSOR
        ));
    }

    #[test]
    fn literal_destination_shortcut_is_mnemonic_and_never_steals_modified_keys() {
        let physical = PhysicalKey::Code(KeyCode::KeyL);
        for value in ["l", "L"] {
            assert!(is_literal_destination_shortcut(
                &Key::Character(value.into()),
                physical,
                ModifiersState::empty(),
            ));
        }
        assert!(is_literal_destination_shortcut(
            &Key::Character("L".into()),
            physical,
            ModifiersState::SHIFT,
        ));
        assert!(is_literal_destination_shortcut(
            &Key::Unidentified(rio_window::keyboard::NativeKey::Unidentified),
            physical,
            ModifiersState::empty(),
        ));
        for modifiers in [
            ModifiersState::CONTROL,
            ModifiersState::ALT,
            ModifiersState::SUPER,
            ModifiersState::CONTROL | ModifiersState::ALT,
        ] {
            assert!(!is_literal_destination_shortcut(
                &Key::Character("l".into()),
                physical,
                modifiers,
            ));
        }
        assert!(!is_literal_destination_shortcut(
            &Key::Character("ll".into()),
            physical,
            ModifiersState::empty(),
        ));
        assert!(!is_literal_destination_shortcut(
            &Key::Named(NamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            ModifiersState::empty(),
        ));
    }

    #[test]
    fn file_picker_shortcut_is_mnemonic_scope_safe_and_never_steals_input() {
        let none = ModifiersState::empty();
        let physical = PhysicalKey::Code(KeyCode::KeyF);
        for value in ["f", "F"] {
            assert!(review_files_shortcut(
                &Key::Character(value.into()),
                physical,
                none,
                &HubFocus::Results,
                HubRoute::Results,
                true,
            ));
        }
        assert!(review_files_shortcut(
            &Key::Character("F".into()),
            physical,
            ModifiersState::SHIFT,
            &HubFocus::PrimaryAction,
            HubRoute::Results,
            true,
        ));
        assert!(review_files_shortcut(
            &Key::Unidentified(rio_window::keyboard::NativeKey::Unidentified),
            physical,
            none,
            &HubFocus::Results,
            HubRoute::Results,
            true,
        ));

        for (focus, route, available) in [
            (HubFocus::Search, HubRoute::Results, true),
            (HubFocus::Review, HubRoute::Review, true),
            (HubFocus::WorkspaceList, HubRoute::Workspaces, true),
            (HubFocus::ProviderList, HubRoute::Providers, true),
            (HubFocus::Results, HubRoute::Results, false),
        ] {
            assert!(!review_files_shortcut(
                &Key::Character("f".into()),
                physical,
                none,
                &focus,
                route,
                available,
            ));
        }
        for modifiers in [
            ModifiersState::CONTROL,
            ModifiersState::ALT,
            ModifiersState::SUPER,
            ModifiersState::CONTROL | ModifiersState::SHIFT,
        ] {
            assert!(!review_files_shortcut(
                &Key::Character("f".into()),
                physical,
                modifiers,
                &HubFocus::Results,
                HubRoute::Results,
                true,
            ));
        }
        assert!(!review_files_shortcut(
            &Key::Named(NamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            none,
            &HubFocus::Results,
            HubRoute::Results,
            true,
        ));
    }

    #[test]
    fn workspace_section_shortcuts_are_mnemonic_scope_safe_and_search_safe() {
        let none = ModifiersState::empty();
        let workspaces_key = PhysicalKey::Code(KeyCode::KeyW);
        for value in ["w", "W"] {
            assert_eq!(
                hub_section_shortcut(
                    &Key::Character(value.into()),
                    workspaces_key,
                    none,
                    &HubFocus::Results,
                    HubRoute::Results,
                ),
                Some(HubSectionShortcut::Workspaces)
            );
        }
        assert_eq!(
            hub_section_shortcut(
                &Key::Unidentified(rio_window::keyboard::NativeKey::Unidentified),
                workspaces_key,
                none,
                &HubFocus::Results,
                HubRoute::Results,
            ),
            Some(HubSectionShortcut::Workspaces)
        );
        assert_eq!(
            hub_section_shortcut(
                &Key::Unidentified(rio_window::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::KeyK),
                none,
                &HubFocus::Results,
                HubRoute::Results,
            ),
            Some(HubSectionShortcut::Credentials)
        );
        assert_eq!(
            mnemonic_letter(
                &Key::Unidentified(rio_window::keyboard::NativeKey::Unidentified),
                PhysicalKey::Code(KeyCode::KeyN)
            ),
            Some('n')
        );
        assert_eq!(
            hub_section_shortcut(
                &Key::Character("c".into()),
                PhysicalKey::Code(KeyCode::KeyC),
                none,
                &HubFocus::WorkspaceList,
                HubRoute::Workspaces,
            ),
            Some(HubSectionShortcut::Connections)
        );
        assert_eq!(
            hub_section_shortcut(
                &Key::Character("p".into()),
                PhysicalKey::Code(KeyCode::KeyP),
                none,
                &HubFocus::WorkspaceList,
                HubRoute::Workspaces,
            ),
            Some(HubSectionShortcut::Providers)
        );
        assert_eq!(
            hub_section_shortcut(
                &Key::Character("w".into()),
                workspaces_key,
                none,
                &HubFocus::ProviderList,
                HubRoute::Providers,
            ),
            Some(HubSectionShortcut::Workspaces)
        );
        assert!(hub_section_shortcut(
            &Key::Character("w".into()),
            workspaces_key,
            none,
            &HubFocus::Search,
            HubRoute::Results,
        )
        .is_none());
        assert!(hub_section_shortcut(
            &Key::Character("w".into()),
            workspaces_key,
            none,
            &HubFocus::Results,
            HubRoute::WorkspaceReview,
        )
        .is_none());
        for modifiers in [
            ModifiersState::CONTROL,
            ModifiersState::ALT,
            ModifiersState::SUPER,
            ModifiersState::CONTROL | ModifiersState::SHIFT,
        ] {
            assert!(hub_section_shortcut(
                &Key::Character("w".into()),
                workspaces_key,
                modifiers,
                &HubFocus::Results,
                HubRoute::Results,
            )
            .is_none());
        }
        assert!(hub_section_shortcut(
            &Key::Named(NamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            none,
            &HubFocus::Results,
            HubRoute::Results,
        )
        .is_none());
    }
    #[test]
    fn completed_executable_review_is_installed_for_the_second_decision() {
        use crate::automexia::connections::{
            ConnectionHubController, ConnectionHubRuntime, CurrentDirectOpenSshReview,
        };
        use automexia_connectivity::connections::ResolvedExecutable;

        const NOW_MS: u64 = 1_700_000_000_000;
        let temporary = tempfile::tempdir().unwrap();
        let runtime = ConnectionHubRuntime::open_at_root(temporary.path());
        assert!(runtime.wait_for_settled(std::time::Duration::from_secs(5)));
        let mut controller = ConnectionHubController::new(runtime);
        controller.open("terminal-grid");
        assert!(controller.begin_literal_destination_entry());
        assert!(controller.append_literal_destination("host.example.invalid"));
        assert_eq!(
            controller.confirm_literal_destination(),
            crate::automexia::connections::HubControllerEffect::LiteralReviewReady
        );
        let preparation = controller.direct_openssh_preparation().unwrap().clone();
        let review = CurrentDirectOpenSshReview::new(
            preparation,
            ResolvedExecutable {
                executable_id: "ssh".into(),
                identity_digest: "e".repeat(64),
            },
            9,
            NOW_MS,
        )
        .unwrap();

        apply_openssh_review_completion(&mut controller, Ok(review));

        assert!(controller.direct_openssh_binding(NOW_MS + 1).is_ok());

        let mut presentation = controller.presentation(
            Viewport::new(1280.0, 800.0, 1.0),
            HubVisualPreferences::default(),
        );
        apply_managed_availability(
            &mut presentation,
            Some("connection-launch-protected-review-pending"),
        );
        let review = presentation.direct_openssh_review.unwrap();
        assert!(!review.approval_action_enabled);
        assert!(!review.allow_session_enabled);
        for id in [
            "direct-openssh-decision-allow-once",
            "direct-openssh-decision-allow-session",
        ] {
            let node = review
                .accessibility_tree
                .iter()
                .find(|node| node.id == id)
                .unwrap();
            assert!(node.disabled);
            assert!(!node.focusable);
            assert!(node.description.contains("protected activation"));
        }
        assert!(review
            .accessibility_tree
            .iter()
            .any(|node| node.id == "direct-openssh-trust-copy" && !node.disabled));
    }

    #[test]
    fn paste_shortcuts_support_platform_conventions_without_stealing_altgr() {
        let key = Key::Character("v".into());
        let physical = PhysicalKey::Code(KeyCode::KeyV);
        for modifiers in [
            ModifiersState::CONTROL,
            ModifiersState::CONTROL | ModifiersState::SHIFT,
            ModifiersState::SUPER,
        ] {
            assert!(hub_paste_shortcut(&key, physical, modifiers));
        }
        for modifiers in [
            ModifiersState::empty(),
            ModifiersState::SHIFT,
            ModifiersState::CONTROL | ModifiersState::ALT,
        ] {
            assert!(!hub_paste_shortcut(&key, physical, modifiers));
        }
        assert!(hub_paste_shortcut(
            &Key::Named(NamedKey::Insert),
            PhysicalKey::Code(KeyCode::Insert),
            ModifiersState::SHIFT
        ));
        assert!(!hub_paste_shortcut(
            &Key::Named(NamedKey::Enter),
            PhysicalKey::Code(KeyCode::Enter),
            ModifiersState::CONTROL
        ));
    }

    #[test]
    fn saved_list_letters_add_and_duplicate_on_any_layout() {
        use crate::automexia::connections::ProfileAction;
        for (key, code, expected) in [
            (
                Key::Character("n".into()),
                KeyCode::KeyN,
                Some(ProfileAction::Add),
            ),
            (
                Key::Character("N".into()),
                KeyCode::KeyN,
                Some(ProfileAction::Add),
            ),
            (
                Key::Character("d".into()),
                KeyCode::KeyD,
                Some(ProfileAction::Duplicate),
            ),
            // A Russian layout types its own letter on the same physical key.
            (
                Key::Character("в".into()),
                KeyCode::KeyD,
                Some(ProfileAction::Duplicate),
            ),
            (
                Key::Character("т".into()),
                KeyCode::KeyN,
                Some(ProfileAction::Add),
            ),
            (Key::Character("x".into()), KeyCode::KeyX, None),
            (Key::Character("dd".into()), KeyCode::KeyD, None),
        ] {
            assert_eq!(
                saved_list_letter_action(mnemonic_letter(&key, PhysicalKey::Code(code))),
                expected,
                "{key:?}"
            );
        }
        assert_eq!(saved_list_letter_action(None), None);
    }

    #[test]
    fn saved_and_vault_shortcuts_do_not_steal_favorites_or_text() {
        let none = ModifiersState::empty();
        for (letter, code, expected) in [
            ("v", KeyCode::KeyV, None),
            ("k", KeyCode::KeyK, Some(HubSectionShortcut::Credentials)),
            ("n", KeyCode::KeyN, Some(HubSectionShortcut::Profiles)),
        ] {
            assert_eq!(
                hub_section_shortcut(
                    &Key::Character(letter.into()),
                    PhysicalKey::Code(code),
                    none,
                    &HubFocus::Results,
                    HubRoute::Results
                ),
                expected
            );
            assert_eq!(
                hub_section_shortcut(
                    &Key::Character(letter.into()),
                    PhysicalKey::Code(code),
                    none,
                    &HubFocus::Search,
                    HubRoute::Results
                ),
                None
            );
        }
    }
}
