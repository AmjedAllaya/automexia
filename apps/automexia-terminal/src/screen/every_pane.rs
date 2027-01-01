//! One pressed key for the focused pane, or for every pane of its tab.
//!
//! Each pane gets the key in its own encoding: one may hold a plain prompt and
//! the next a program that asked for another keyboard protocol.

use super::{cmd_host_clear_allowed, Screen};
use crate::bindings::kitty_keyboard::build_key_sequence;
use crate::context::Context;
use crate::crosswords::Mode;
use rio_backend::event::EventListener;
use rio_window::event::{ElementState, KeyEvent};
use rio_window::keyboard::{Key, ModifiersState, NamedKey};
use rio_window::platform::modifier_supplement::KeyEventExtModifierSupplement;

/// A key Automexia may act on itself at a shell prompt, before the shell sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PromptKey {
    ClearScreen,
    DeleteWord { forward: bool },
}

impl PromptKey {
    /// Act on it in one pane. `false` means the pane's program gets the key.
    pub(super) fn act_in<T: EventListener>(
        self,
        context: &mut Context<T>,
        mode: Mode,
        searching: bool,
    ) -> bool {
        match self {
            Self::ClearScreen => clear_screen(context, mode, searching),
            Self::DeleteWord { forward } => delete_word(context, forward),
        }
    }
}

/// Only Windows has one: `cmd`, whose line the console edits, not the shell.
fn is_command_prompt<T: EventListener>(context: &Context<T>) -> bool {
    cfg!(windows)
        && context.launch_descriptor.is_native_command_prompt_active(
            context.renderable_content.shell_name.as_deref(),
        )
}

fn clear_screen<T: EventListener>(
    context: &mut Context<T>,
    mode: Mode,
    searching: bool,
) -> bool {
    if !cmd_host_clear_allowed(mode, searching) {
        return false;
    }
    let command_prompt = is_command_prompt(context);
    let mut terminal = context.terminal.lock();
    if command_prompt && terminal.host_clear_input_prompt_active() {
        let first = terminal.clear_window_preserving_input();
        drop(terminal);
        context.renderable_content.command_rows.follow();
        context.renderable_content.command_rows.clear_before(first);
        context
            .renderable_content
            .pending_update
            .set_terminal_damage(rio_backend::event::TerminalDamage::Full);
        context.set_selection(None);
        return true;
    }
    // Other shells and foreground programs retain ownership of their normal
    // form-feed input. The shell may erase and repaint the live prompt. Suppress
    // only stale prompt restoration during that bounded repaint; the shell still
    // receives the ordinary control byte. It gets the original key record
    // (including Win32 modifiers and release): pasting a control byte can insert
    // ^L in a native console editor instead.
    terminal.begin_shell_clear();
    false
}

fn delete_word<T: EventListener>(context: &Context<T>, forward: bool) -> bool {
    let terminal = context.terminal.lock();
    if let Some(sequence) = terminal.shell_word_delete_sequence(forward) {
        context.messenger.send_write(sequence.as_bytes());
        return true;
    }
    if forward && is_command_prompt(context) {
        if let Some(receipt) = terminal.cmd_word_delete_receipt() {
            let _ = context
                .messenger
                .channel
                .send(rio_backend::event::Msg::CmdWordDelete(receipt));
            return true;
        }
    }
    // Preserve the original Win32/Kitty key, modifiers and release for native
    // editors and applications.
    false
}

/// Hand a pressed key to the program of one pane.
fn write_pressed_key<T: EventListener>(
    context: &Context<T>,
    key: &KeyEvent,
    mods: ModifiersState,
    bytes: Vec<u8>,
) {
    let from_console = cfg!(windows)
        && is_plain_enter(key, mods)
        && !context.renderable_content.remote_session.active()
        && context
            .launch_descriptor
            .program()
            .is_some_and(reads_host_enter);
    match from_console {
        #[cfg(windows)]
        true => {
            let _ = context
                .messenger
                .channel
                .send(crate::event::Msg::HostEnter(bytes.into()));
        }
        _ => context.messenger.send_write(bytes),
    }
}

fn is_plain_enter(key: &KeyEvent, mods: ModifiersState) -> bool {
    use rio_window::keyboard::{KeyCode, PhysicalKey};
    key.state == ElementState::Pressed
        && matches!(key.logical_key, Key::Named(NamedKey::Enter))
        && matches!(
            key.physical_key,
            PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter)
        )
        && !key.repeat
        && mods.is_empty()
}

/// The shells that read Enter from the Windows console itself.
fn reads_host_enter(program: &str) -> bool {
    let executable = program.rsplit(['/', '\\']).next().unwrap_or(program);
    [
        "cmd",
        "cmd.exe",
        "powershell",
        "powershell.exe",
        "pwsh",
        "pwsh.exe",
    ]
    .iter()
    .any(|shell| executable.eq_ignore_ascii_case(shell))
}

impl Screen<'_> {
    /// Turn typing into every pane of this tab on or off.
    pub(crate) fn toggle_type_into_every_pane(&mut self) {
        let wanted = !self.context_manager.types_into_every_pane();
        let on = self.context_manager.set_type_into_every_pane(wanted);
        // While it is on, every pane says so for as long as it lasts.
        if !on {
            let route = self.context_manager.current().route_id;
            self.renderer.session_footer.show_notice(
                route,
                if wanted {
                    "Split this tab first: what you type then goes to each pane"
                } else {
                    "Typing goes to this pane only"
                }
                .into(),
            );
        }
        self.mark_dirty();
    }

    pub(super) fn forward_pressed_key(
        &mut self,
        key: &KeyEvent,
        mods: ModifiersState,
        bytes: Vec<u8>,
    ) {
        // A held pane has no program to type into. Enter closes it; other keys
        // leave its text and selection as they are.
        if self.ctx().current().held {
            if matches!(key.logical_key, Key::Named(NamedKey::Enter))
                && !key.repeat
                && self.context_manager.dismiss_held()
            {
                // Keeps the key's release away from the pane that gets focus.
                self.retain_overlay_key(key);
            }
            return;
        }
        let current = self.context_manager.current_mut();
        current.prepare_for_typing();
        write_pressed_key(current, key, mods, bytes);
        self.press_key_in_other_panes(key, mods);
    }

    /// The same key for the other panes, when the tab types into every pane.
    pub(super) fn press_key_in_other_panes(
        &mut self,
        key: &KeyEvent,
        mods: ModifiersState,
    ) {
        let prompt_key = self.prompt_key.take();
        if !self.context_manager.types_into_every_pane() {
            return;
        }
        let text = key.text_with_all_modifiers().unwrap_or_default();
        for (route_id, mode) in self.context_manager.typing_receivers() {
            let bytes = self.encode_pressed_key_event(key, text, mode, mods);
            let Some(context) = self.context_manager.get_by_route_id(route_id) else {
                continue;
            };
            if prompt_key.is_some_and(|action| action.act_in(context, mode, false))
                || bytes.is_empty()
            {
                continue;
            }
            context.prepare_for_typing();
            write_pressed_key(context, key, mods, bytes);
        }
    }

    /// The release of a key, for the other panes whose program asked for it.
    pub(super) fn release_key_in_other_panes(
        &mut self,
        key: &KeyEvent,
        mods: ModifiersState,
    ) {
        if !self.context_manager.types_into_every_pane() {
            return;
        }
        for (route_id, mode) in self.context_manager.typing_receivers() {
            let Some(bytes) = self.encode_released_key_event(key, mode, mods) else {
                continue;
            };
            if let Some(context) = self.context_manager.get_by_route_id(route_id) {
                context.messenger.send_write(bytes);
            }
        }
    }

    /// Bytes a configured shortcut types into the focused pane.
    pub(super) fn type_bytes_in_other_panes(&mut self, bytes: impl Fn(Mode) -> Vec<u8>) {
        if !self.context_manager.types_into_every_pane() {
            return;
        }
        for (route_id, mode) in self.context_manager.typing_receivers() {
            if let Some(context) = self.context_manager.get_by_route_id(route_id) {
                context.messenger.send_write(bytes(mode));
            }
        }
    }

    /// Encode the release of a key for a program that asked for releases.
    pub(super) fn encode_released_key_event(
        &self,
        key: &KeyEvent,
        mode: Mode,
        mods: ModifiersState,
    ) -> Option<Vec<u8>> {
        #[cfg(windows)]
        if mode.contains(Mode::WIN32_INPUT) {
            return super::build_win32_key_sequence(key);
        }
        if !mode.contains(Mode::REPORT_EVENT_TYPES) {
            return None;
        }
        // Mask `Alt` modifier from input when we won't send esc.
        let text = key.text_with_all_modifiers().unwrap_or_default();
        let mods = if self.alt_send_esc(key, text) {
            mods
        } else {
            mods & !ModifiersState::ALT
        };
        match key.logical_key.as_ref() {
            Key::Named(NamedKey::Enter | NamedKey::Tab | NamedKey::Backspace)
                if !mode.contains(Mode::REPORT_ALL_KEYS_AS_ESC) =>
            {
                None
            }
            _ => Some(build_key_sequence(key, mods, mode)),
        }
    }
}
