//! Keys of the SSH picker, and the keys that open the form for a server.
use super::*;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MarkShortcut {
    Down,
    Up,
    Listed,
}

/// Shift with an arrow marks the highlighted server and moves on, as file
/// managers in a terminal do. Ctrl/Cmd+A marks every listed one.
fn mark_shortcut(
    logical_key: &Key,
    physical_key: PhysicalKey,
    modifiers: ModifiersState,
) -> Option<MarkShortcut> {
    if modifiers == ModifiersState::SHIFT {
        return match logical_key {
            Key::Named(NamedKey::ArrowDown) => Some(MarkShortcut::Down),
            Key::Named(NamedKey::ArrowUp) => Some(MarkShortcut::Up),
            _ => None,
        };
    }
    (matches!(modifiers, ModifiersState::CONTROL | ModifiersState::SUPER)
        && mnemonic_letter(logical_key, physical_key) == Some('a'))
    .then_some(MarkShortcut::Listed)
}

/// A click with Ctrl, Cmd or Shift marks the server as well.
pub(super) fn marks_by_click(modifiers: ModifiersState) -> bool {
    matches!(
        modifiers,
        ModifiersState::CONTROL | ModifiersState::SUPER | ModifiersState::SHIFT
    )
}

pub(super) fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| u64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}

impl Screen<'_> {
    /// Keys that mean the same thing everywhere in the picker, and the two that
    /// open the server form, which the Hub's list has as well. Returns whether
    /// the key was taken.
    pub(super) fn dispatch_picker_key(
        &mut self,
        key_event: &KeyEvent,
        modifiers: ModifiersState,
    ) -> bool {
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
        if self.dispatch_mark_key(key_event, modifiers) {
            return true;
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
        false
    }

    /// The keys that mark servers, and Enter while some are marked.
    fn dispatch_mark_key(
        &mut self,
        key_event: &KeyEvent,
        modifiers: ModifiersState,
    ) -> bool {
        let opens = self.connection_hub.can_open_marked()
            && picker_row_action(
                &key_event.logical_key,
                modifiers,
                &self.connection_hub.focus(),
            ) == Some(PickerRowAction::Use);
        if opens {
            // The picker closes, and a key still held must not repeat into the
            // terminals, where Enter would run the lines.
            self.retain_overlay_key(key_event);
            if !key_event.repeat {
                self.open_marked_servers();
            }
            return true;
        }
        if !self.connection_hub.can_mark() {
            return false;
        }
        let Some(shortcut) =
            mark_shortcut(&key_event.logical_key, key_event.physical_key, modifiers)
        else {
            return false;
        };
        let step = match shortcut {
            MarkShortcut::Down => Some(HubKey::Down),
            MarkShortcut::Up => Some(HubKey::Up),
            MarkShortcut::Listed => None,
        };
        if let Some(step) = step {
            self.connection_hub.mark_and_move(step);
        } else if !key_event.repeat {
            self.connection_hub.toggle_listed_marks();
        }
        self.sync_connection_hub();
        self.mark_dirty();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn character(value: &str) -> Key {
        Key::Character(value.into())
    }

    fn code(value: KeyCode) -> PhysicalKey {
        PhysicalKey::Code(value)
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
    fn servers_are_marked_by_shift_and_an_arrow_and_never_by_typing() {
        let shortcut = |key: &Key, physical, modifiers| {
            mark_shortcut(key, code(physical), modifiers)
        };
        let down = Key::Named(NamedKey::ArrowDown);
        let up = Key::Named(NamedKey::ArrowUp);
        let shift = ModifiersState::SHIFT;
        assert_eq!(
            shortcut(&down, KeyCode::ArrowDown, shift),
            Some(MarkShortcut::Down)
        );
        assert_eq!(
            shortcut(&up, KeyCode::ArrowUp, shift),
            Some(MarkShortcut::Up)
        );
        for modifiers in [
            ModifiersState::empty(),
            ModifiersState::CONTROL,
            ModifiersState::ALT,
            shift | ModifiersState::CONTROL,
        ] {
            assert_eq!(shortcut(&down, KeyCode::ArrowDown, modifiers), None);
        }
        for letter in ["a", "ф"] {
            for modifiers in [ModifiersState::CONTROL, ModifiersState::SUPER] {
                assert_eq!(
                    shortcut(&character(letter), KeyCode::KeyA, modifiers),
                    Some(MarkShortcut::Listed),
                    "{letter}"
                );
            }
            for modifiers in [
                ModifiersState::empty(),
                shift,
                shift | ModifiersState::CONTROL,
                ModifiersState::CONTROL | ModifiersState::ALT,
            ] {
                assert_eq!(
                    shortcut(&character(letter), KeyCode::KeyA, modifiers),
                    None,
                    "{letter} with {modifiers:?}"
                );
            }
        }
        assert!(!marks_by_click(ModifiersState::empty()));
        assert!(!marks_by_click(ModifiersState::ALT));
        for modifiers in [shift, ModifiersState::CONTROL, ModifiersState::SUPER] {
            assert!(marks_by_click(modifiers));
        }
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
}
