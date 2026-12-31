//! Opening the terminal's context menu and giving it all input while it is up,
//! so that nothing meant for the menu reaches the program underneath.

use rio_backend::clipboard::Clipboard;
use rio_window::event::{ElementState, MouseButton, WindowEvent};
use rio_window::keyboard::{Key, NamedKey};

use super::Screen;
use crate::context::activity::{CloseRequest, ClosingScope};
use crate::renderer::command_palette::PaletteAction;
use crate::renderer::context_menu::{MenuCommand, MenuEntry, MenuOutcome};

impl Screen<'_> {
    /// Whether a right press with these modifiers asks for the menu rather
    /// than for the clipboard bindings.
    pub fn right_press_opens_menu(&self) -> bool {
        let modifiers = self.modifiers.state();
        if modifiers.control_key() || modifiers.alt_key() || modifiers.super_key() {
            return false;
        }
        let enabled = self.profile_base_config.right_click_menu;
        if self.mouse_mode() {
            // A program that reads the mouse keeps the click unless Shift is held.
            enabled && modifiers.shift_key()
        } else {
            // With the menu switched off, Shift still asks for it.
            enabled || modifiers.shift_key()
        }
    }

    /// Open the menu at the pointer for the focused pane.
    pub fn open_context_menu(&mut self) -> bool {
        if self.renderer.confirm_quit.is_active() {
            return false;
        }
        let entries = self.context_menu_entries();
        let owner = self.context_manager.current().route_id;
        let scale = self.sugarloaf.scale_factor();
        let size = self.sugarloaf.window_size();
        let anchor = [self.mouse.x as f32 / scale, self.mouse.y as f32 / scale];
        let window = [size.width / scale, size.height / scale];
        let opened = self
            .renderer
            .context_menu
            .open(owner, entries, anchor, window);
        if opened {
            self.dismiss_suggestions(
                crate::automexia::suggestions::SuggestionInvalidation::ModalOpened,
            );
            self.mark_dirty();
        }
        opened
    }

    fn context_menu_entries(&self) -> Vec<MenuEntry> {
        let entry = |label, action, enabled, starts_group| MenuEntry {
            label,
            shortcut: self.renderer.command_palette.shortcut_label(action),
            command: MenuCommand::Run(action),
            enabled,
            starts_group,
        };
        let closing = self.context_manager.closing(CloseRequest::PaneOrTab);
        let close_label = match closing.as_ref().map(|closing| closing.scope) {
            Some(ClosingScope::Pane) => "Close Pane",
            _ => "Close Tab",
        };
        vec![
            entry(
                "Copy",
                PaletteAction::Copy,
                self.has_nonempty_selection(),
                false,
            ),
            entry("Paste", PaletteAction::Paste, true, false),
            entry("Split Right", PaletteAction::SplitRight, true, true),
            entry("Split Down", PaletteAction::SplitDown, true, false),
            entry("New Tab", PaletteAction::TabCreate, true, false),
            entry("Find", PaletteAction::SearchForward, true, true),
            MenuEntry {
                label: "All Commands…",
                shortcut: String::new(),
                command: MenuCommand::AllCommands,
                enabled: true,
                starts_group: false,
            },
            entry(
                close_label,
                PaletteAction::CloseCurrentSplitOrTab,
                closing.is_some(),
                true,
            ),
        ]
    }

    pub(crate) fn close_context_menu(&mut self) {
        if self.renderer.context_menu.is_open() {
            self.renderer.context_menu.close();
            self.mark_dirty();
        }
    }

    /// Returns whether the event belonged to the menu.
    pub(crate) fn handle_context_menu_window_event(
        &mut self,
        event: &WindowEvent,
        clipboard: &mut Clipboard,
    ) -> bool {
        if let WindowEvent::MouseInput {
            state: ElementState::Released,
            button,
            ..
        } = event
        {
            if self.renderer.context_menu.take_swallowed(*button) {
                return true;
            }
        }
        if !self.renderer.context_menu.is_open() {
            return false;
        }
        // A question above the menu owns the input. A shell that exited can
        // move the focus, and the entries were for the session it left.
        if self.renderer.confirm_quit.is_active()
            || self.renderer.context_menu.owner()
                != Some(self.context_manager.current().route_id)
        {
            self.close_context_menu();
            return false;
        }
        let scale = self.sugarloaf.scale_factor();
        match event {
            WindowEvent::KeyboardInput { event: key, .. } => {
                if self.consume_overlay_key_release(key) {
                    return true;
                }
                // A release of a key pressed before the menu opened, and
                // modifiers, go on to whoever had them.
                if key.state != ElementState::Pressed || is_modifier(&key.logical_key) {
                    return false;
                }
                self.retain_overlay_key(key);
                let shift = self.modifiers.state().shift_key();
                let outcome = self.renderer.context_menu.key(&key.logical_key, shift);
                self.apply_menu_outcome(outcome, clipboard);
                true
            }
            WindowEvent::CursorMoved { position, .. } => {
                let size = self.sugarloaf.window_size();
                self.mouse.x =
                    position.x.clamp(0.0, f64::from(size.width.max(1.0) - 1.0));
                self.mouse.y =
                    position.y.clamp(0.0, f64::from(size.height.max(1.0) - 1.0));
                let (x, y) = self.pointer_in_logical_pixels(scale);
                if self.renderer.context_menu.hover(x, y) {
                    self.mark_dirty();
                }
                true
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let (x, y) = self.pointer_in_logical_pixels(scale);
                match state {
                    ElementState::Pressed => {
                        if self.renderer.context_menu.contains(x, y) {
                            self.renderer.context_menu.press(x, y);
                        } else {
                            self.close_context_menu();
                            // Another right click opens the menu where it lands.
                            if *button == MouseButton::Right {
                                return false;
                            }
                            self.renderer.context_menu.swallow_release(*button);
                        }
                    }
                    ElementState::Released => {
                        self.mouse.take_clipboard_release(*button);
                        self.release_button(*button);
                        let outcome = self.renderer.context_menu.release(x, y);
                        self.apply_menu_outcome(outcome, clipboard);
                    }
                }
                self.mark_dirty();
                true
            }
            WindowEvent::MouseWheel { .. } => {
                self.close_context_menu();
                true
            }
            WindowEvent::Ime(_) => true,
            WindowEvent::Focused(false)
            | WindowEvent::Resized(_)
            | WindowEvent::ScaleFactorChanged { .. }
            | WindowEvent::CloseRequested => {
                self.close_context_menu();
                false
            }
            _ => false,
        }
    }

    fn pointer_in_logical_pixels(&self, scale: f32) -> (f32, f32) {
        (self.mouse.x as f32 / scale, self.mouse.y as f32 / scale)
    }

    fn release_button(&mut self, button: MouseButton) {
        match button {
            MouseButton::Left => self.mouse.left_button_state = ElementState::Released,
            MouseButton::Middle => {
                self.mouse.middle_button_state = ElementState::Released
            }
            MouseButton::Right => self.mouse.right_button_state = ElementState::Released,
            _ => {}
        }
    }

    fn apply_menu_outcome(&mut self, outcome: MenuOutcome, clipboard: &mut Clipboard) {
        match outcome {
            MenuOutcome::Stay => {}
            MenuOutcome::Close => self.close_context_menu(),
            MenuOutcome::Run(command) => {
                self.close_context_menu();
                match command {
                    MenuCommand::Run(action) => {
                        self.execute_palette_action(action, clipboard)
                    }
                    MenuCommand::AllCommands => {
                        self.renderer.command_palette.set_enabled(true)
                    }
                }
            }
        }
        self.mark_dirty();
    }
}

fn is_modifier(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            NamedKey::Shift
                | NamedKey::Control
                | NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Super
                | NamedKey::Meta
        )
    )
}
