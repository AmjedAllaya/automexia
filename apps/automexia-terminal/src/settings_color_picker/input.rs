//! Keys, pointer activation and paste.
use super::*;

const UNREADABLE_COLOR: &str =
    "Could not read that color. Paste #RRGGBB, rgb() or hsl().";
const TRANSLUCENT_COLOR: &str = "This color cannot be transparent here.";

/// A swatch keeps the draft's opacity unless it was saved with its own.
fn swatch_value(mut swatch: [u8; 4], editor: &ColorEditor) -> [u8; 4] {
    if editor.alpha && swatch[3] == u8::MAX {
        let current = match editor_value(editor) {
            Some(SettingValue::Color(color)) => Some(color),
            _ => editor.last_valid_color,
        };
        // A fully transparent draft has no visible opacity worth keeping.
        if let Some([.., alpha]) = current.filter(|color| color[3] != 0) {
            swatch[3] = alpha;
        }
    }
    swatch
}

impl SettingsView {
    pub(in crate::settings_view) fn activate_color_palette(&mut self, focus: ColorFocus) {
        let colors = self.color_palette_colors();
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        if editor.text_limits.is_some() || editor.composing {
            return;
        }
        match focus {
            ColorFocus::FavoriteToggle => {
                let Some(SettingValue::Color(color)) = editor_value(editor) else {
                    return;
                };
                self.pending_color_favorite =
                    Some(if self.color_favorites.contains(&color) {
                        ColorFavoriteIntent::Forget(color)
                    } else {
                        ColorFavoriteIntent::Remember(color)
                    });
                if !editor.palette_browsing {
                    editor.focus = focus;
                }
            }
            ColorFocus::Suggested | ColorFocus::Favorites => {
                editor.show_favorites = focus == ColorFocus::Favorites;
                editor.focus = focus;
                editor.palette_browsing = true;
            }
            ColorFocus::Swatch(index) => {
                let Some(color) = colors.get(index).copied() else {
                    return;
                };
                let color = swatch_value(color, editor);
                editor.draft = hex_color(color, editor.alpha);
                editor.caret = editor.draft.len();
                editor.anchor = None;
                editor.last_valid_color = Some(color);
                editor.custom_input = false;
                editor.feedback = None;
                // Choosing a swatch leaves text entry explicit, so the next
                // Apply/Reset shortcut cannot replace the selected color.
                editor.focus = ColorFocus::Apply;
                editor.palette_browsing = false;
            }
            _ => return,
        }
        self.reconcile_palette_focus(None);
        self.preedit.clear();
        self.pressed = None;
        self.layout_dirty = true;
    }

    pub(super) fn color_palette_key(
        &mut self,
        key: &Key,
        modifiers: ModifiersState,
        repeat: bool,
    ) -> bool {
        let Some(editor) = &self.color_editor else {
            return false;
        };
        if editor.text_limits.is_some() || self.color_geometry.palette.height < 120.0 {
            return false;
        }
        if modifiers.is_empty() {
            let shortcut = match key {
                Key::Named(NamedKey::F1) => Some(ColorFocus::Suggested),
                Key::Named(NamedKey::F2) => Some(ColorFocus::Favorites),
                Key::Named(NamedKey::F3) => Some(ColorFocus::FavoriteToggle),
                _ => None,
            };
            if let Some(focus) = shortcut {
                if !repeat {
                    self.activate_color_palette(focus);
                }
                return true;
            }
        }
        let colors = self.color_palette_colors();
        if key == &Key::Named(NamedKey::ArrowDown)
            && modifiers.is_empty()
            && editor.focus == ColorFocus::Hex
            && !colors.is_empty()
        {
            if let Some(editor) = &mut self.color_editor {
                editor.focus = ColorFocus::Swatch(0);
                editor.palette_browsing = true;
            }
            self.pressed = None;
            return true;
        }
        if editor.palette_browsing {
            // Palette navigation is its own focus scope, including an empty
            // favorites list. Only Escape or choosing a swatch ends keyboard
            // browsing; Apply/Reset mnemonics cannot leak through from here.
            let index = match editor.focus {
                ColorFocus::Swatch(i) => i,
                _ => 0,
            };
            if !modifiers.is_empty() && modifiers != ModifiersState::SHIFT {
                return true;
            }
            if modifiers.is_empty()
                && matches!(key, Key::Named(NamedKey::Enter | NamedKey::Space))
            {
                if !repeat && !colors.is_empty() {
                    self.activate_color_palette(ColorFocus::Swatch(index));
                }
                return true;
            }
            if modifiers.is_empty()
                && key == &Key::Named(NamedKey::Delete)
                && editor.show_favorites
            {
                if !repeat {
                    if let Some(color) = colors.get(index) {
                        self.pending_color_favorite =
                            Some(ColorFavoriteIntent::Forget(*color));
                    }
                }
                return true;
            }
            let delta = match key {
                Key::Named(NamedKey::Tab) => {
                    if modifiers.shift_key() {
                        -1
                    } else {
                        1
                    }
                }
                Key::Named(NamedKey::ArrowLeft) => -1,
                Key::Named(NamedKey::ArrowRight) => 1,
                Key::Named(NamedKey::ArrowUp) => -(PALETTE_COLUMNS as isize),
                Key::Named(NamedKey::ArrowDown) => PALETTE_COLUMNS as isize,
                Key::Named(NamedKey::Home) => -(index as isize),
                Key::Named(NamedKey::End) => {
                    colors.len().saturating_sub(1) as isize - index as isize
                }
                _ => return true,
            };
            if !colors.is_empty() {
                if let Some(editor) = &mut self.color_editor {
                    editor.focus = ColorFocus::Swatch(
                        (index as isize + delta).rem_euclid(colors.len() as isize)
                            as usize,
                    );
                }
            }
            self.pressed = None;
            return true;
        }
        false
    }

    /// Text arriving from outside the keyboard may spell a whole color in
    /// another notation. Anything else keeps the ordinary editing rules.
    pub(in crate::settings_view) fn paste_color_expression(
        &mut self,
        text: &str,
    ) -> bool {
        let Some(editor) = &self.color_editor else {
            return false;
        };
        if editor.text_limits.is_some() || text.is_empty() {
            return self.paste_color(text);
        }
        if self.color_requires_larger_window()
            || editor.focus != ColorFocus::Hex
            || editor.composing
        {
            return false;
        }
        let value = text.trim();
        if value.is_empty() {
            // Trimming must not turn a blank paste into a deletion.
            return self.reject_color_paste(UNREADABLE_COLOR);
        }
        let start = editor.anchor.unwrap_or(editor.caret).min(editor.caret);
        let end = editor.anchor.unwrap_or(editor.caret).max(editor.caret);
        let replaces_draft = start == 0 && end == editor.draft.len();
        let completes_draft = editor
            .draft
            .get(..start)
            .zip(editor.draft.get(end..))
            .is_some_and(|(head, tail)| {
                value.len() <= MAX_COLOR_BYTES
                    && parse_color(&format!("{head}{value}{tail}"), editor.alpha)
                        .is_some()
            });
        // A short fragment typed into a partly selected draft is not a color of
        // its own, even when its digits would read as `#RGB`.
        let stands_alone = replaces_draft
            || value.starts_with('#')
            || value.contains('(')
            || value.len() >= 6;
        let expression = (!completes_draft && stands_alone)
            .then(|| automexia_ui_model::color::parse_color_expression(value))
            .flatten();
        let usable = expression.filter(|color| editor.alpha || color[3] == u8::MAX);
        let Some(color) = usable else {
            let reason = if expression.is_some() {
                TRANSLUCENT_COLOR
            } else {
                UNREADABLE_COLOR
            };
            // Text the draft can hold stays editable and reports itself invalid.
            return self.paste_color(value) || self.reject_color_paste(reason);
        };
        if let Some(editor) = &mut self.color_editor {
            editor.draft = hex_color(color, editor.alpha);
            editor.caret = editor.draft.len();
            editor.anchor = None;
            editor.last_valid_color = Some(color);
            editor.custom_input = true;
            editor.feedback = None;
        }
        self.pressed = None;
        self.layout_dirty = true;
        true
    }

    pub(super) fn reject_color_paste(&mut self, reason: &str) -> bool {
        if let Some(editor) = &mut self.color_editor {
            editor.feedback = Some(reason.into());
        }
        self.layout_dirty = true;
        false
    }

    pub(in crate::settings_view) fn paste_color(&mut self, text: &str) -> bool {
        if self.color_requires_larger_window() {
            return false;
        }
        let Some(editor) = &mut self.color_editor else {
            return false;
        };
        let max = editor.text_limits.map_or(MAX_COLOR_BYTES, |(max, _)| max);
        if text.len() > max
            || if editor.text_limits.is_some() {
                !safe_editor_text(text, max, true)
            } else {
                !text.bytes().all(|byte| byte.is_ascii_graphic())
            }
        {
            return false;
        }
        if editor.focus != ColorFocus::Hex || editor.composing {
            return false;
        }
        let start = editor.anchor.unwrap_or(editor.caret).min(editor.caret);
        let end = editor.anchor.unwrap_or(editor.caret).max(editor.caret);
        if editor.draft.len() - (end - start) + text.len() > max {
            return false;
        }
        // Keyboard and mouse paths maintain UTF-8 boundaries for this draft.
        if !editor.draft.is_char_boundary(start) || !editor.draft.is_char_boundary(end) {
            return false;
        }
        editor.draft.replace_range(start..end, text);
        if editor.text_limits.is_none() {
            if let Some(color) = parse_color(&editor.draft, editor.alpha) {
                editor.last_valid_color = Some(color);
            }
        }
        editor.caret = start + text.len();
        editor.anchor = None;
        editor.feedback = None;
        editor.custom_input = editor.text_limits.is_none();
        self.pressed = None;
        self.layout_dirty = true;
        true
    }

    pub(in crate::settings_view) fn activate_color(&mut self, focus: ColorFocus) {
        if matches!(
            focus,
            ColorFocus::Suggested
                | ColorFocus::Favorites
                | ColorFocus::FavoriteToggle
                | ColorFocus::Swatch(_)
        ) {
            self.activate_color_palette(focus);
            return;
        }
        if focus == ColorFocus::Cancel {
            self.cancel_color();
            return;
        }
        let Some(editor) = &self.color_editor else {
            return;
        };
        let change = match focus {
            ColorFocus::Apply => {
                if editor.composing {
                    return;
                }
                let Some(value) = editor_value(editor) else {
                    return;
                };
                // Applying an untouched color writes nothing, so an inherited
                // color is not pinned as an explicit override.
                if editor.text_limits.is_none()
                    && editor.original.as_ref() == Some(&value)
                {
                    self.cancel_color();
                    return;
                }
                Change::Set(value)
            }
            // Only a tab without a color has nothing to reset.
            ColorFocus::Reset if editor.original.is_none() => {
                self.cancel_color();
                return;
            }
            ColorFocus::Reset => Change::Reset,
            _ => return,
        };
        let edit = Edit {
            revision: editor.revision,
            id: editor.id.clone(),
            change,
        };
        if self.pending.is_none()
            && self
                .catalog
                .as_ref()
                .is_some_and(|catalog| catalog.validate_edit(&edit).is_ok())
        {
            if focus == ColorFocus::Reset {
                let title = self
                    .catalog
                    .as_ref()
                    .and_then(|catalog| catalog.get(&edit.id))
                    .map_or_else(
                        || "Reset this value?".into(),
                        |entry| format!("Reset {}?", entry.label),
                    );
                self.ask_confirmation(
                    ConfirmedSettingsAction::Setting(edit),
                    title,
                    "Restore this value to its configured default.",
                    "Reset",
                );
                return;
            }
            if editor.custom_input {
                if let Change::Set(SettingValue::Color(color)) = &edit.change {
                    // An explicit save from this editor keeps its own meaning.
                    self.pending_color_favorite
                        .get_or_insert(ColorFavoriteIntent::RememberTyped(*color));
                }
            }
            self.pending = Some(edit);
            self.status.clear();
            self.cancel_color();
        }
    }

    pub(in crate::settings_view) fn color_key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        modifiers: ModifiersState,
        repeat: bool,
    ) {
        if matches!(key, Key::Named(NamedKey::Escape)) {
            if self
                .color_editor
                .as_ref()
                .is_some_and(|editor| editor.composing)
            {
                self.preedit.clear();
                if let Some(editor) = &mut self.color_editor {
                    editor.composing = false;
                }
            } else if let Some(editor) = &mut self.color_editor {
                if editor.palette_browsing {
                    editor.palette_browsing = false;
                    editor.focus = if editor.show_favorites {
                        ColorFocus::Favorites
                    } else {
                        ColorFocus::Suggested
                    };
                    self.pressed = None;
                } else {
                    self.cancel_color();
                }
            } else {
                self.cancel_color();
            }
            return;
        }
        if self
            .color_editor
            .as_ref()
            .is_some_and(|editor| editor.composing)
            || self.color_requires_larger_window()
        {
            return;
        }
        if self.color_palette_key(key, modifiers, repeat) {
            return;
        }
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        let command = modifiers.control_key() || modifiers.super_key();
        if command
            && matches!(key, Key::Character(value) if value.eq_ignore_ascii_case("a"))
            && editor.focus == ColorFocus::Hex
        {
            editor.anchor = Some(0);
            editor.caret = editor.draft.len();
            return;
        }
        if command || modifiers.alt_key() {
            return;
        }
        let cycle = match key {
            Key::Named(NamedKey::Tab) => Some(if modifiers.shift_key() { -1 } else { 1 }),
            Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowUp)
                if editor.focus != ColorFocus::Hex =>
            {
                Some(-1)
            }
            Key::Named(NamedKey::ArrowRight | NamedKey::ArrowDown)
                if editor.focus != ColorFocus::Hex =>
            {
                Some(1)
            }
            _ => None,
        };
        if let Some(direction) = cycle {
            let mut order = vec![ColorFocus::Hex];
            if editor.text_limits.is_none() && self.color_geometry.palette.height >= 120.0
            {
                order.extend([
                    ColorFocus::Suggested,
                    ColorFocus::Favorites,
                    ColorFocus::FavoriteToggle,
                ]);
            }
            order.extend([ColorFocus::Apply, ColorFocus::Cancel, ColorFocus::Reset]);
            let index = order
                .iter()
                .position(|focus| *focus == editor.focus)
                .unwrap_or(0) as i32;
            editor.focus =
                order[(index + direction).rem_euclid(order.len() as i32) as usize];
            self.preedit.clear();
            self.pressed = None;
            return;
        }
        if !repeat && matches!(key, Key::Named(NamedKey::Enter)) {
            let focus = if editor.focus == ColorFocus::Hex {
                ColorFocus::Apply
            } else {
                editor.focus
            };
            self.activate_color(focus);
            return;
        }
        if editor.focus != ColorFocus::Hex {
            if !repeat
                && matches!(key, Key::Character(value) if value.eq_ignore_ascii_case("r"))
            {
                self.activate_color(ColorFocus::Reset);
                return;
            }
            if !repeat
                && matches!(key, Key::Character(value) if value.eq_ignore_ascii_case("a"))
            {
                self.activate_color(ColorFocus::Apply);
                return;
            }
            if !repeat && matches!(key, Key::Named(NamedKey::Space)) {
                let focus = editor.focus;
                self.activate_color(focus);
            }
            return;
        }
        let old = editor.caret;
        match key {
            Key::Named(NamedKey::ArrowLeft) => {
                editor.caret = editor.draft[..editor.caret]
                    .grapheme_indices(true)
                    .next_back()
                    .map_or(0, |(index, _)| index);
            }
            Key::Named(NamedKey::ArrowRight) => {
                editor.caret = editor.draft[editor.caret..]
                    .graphemes(true)
                    .next()
                    .map_or(editor.caret, |next| editor.caret + next.len());
            }
            Key::Named(NamedKey::Home) => editor.caret = 0,
            Key::Named(NamedKey::End) => editor.caret = editor.draft.len(),
            Key::Named(NamedKey::Backspace | NamedKey::Delete) => {
                if editor.anchor == Some(editor.caret) {
                    editor.anchor = None;
                }
                if editor.anchor.is_none() {
                    editor.anchor =
                        Some(if matches!(key, Key::Named(NamedKey::Backspace)) {
                            editor.draft[..editor.caret]
                                .grapheme_indices(true)
                                .next_back()
                                .map_or(0, |(index, _)| index)
                        } else {
                            editor.draft[editor.caret..]
                                .graphemes(true)
                                .next()
                                .map_or(editor.caret, |next| editor.caret + next.len())
                        });
                }
                self.paste_color("");
                return;
            }
            _ => {
                if let Some(text) = text {
                    self.paste_color(text);
                }
                return;
            }
        }
        if modifiers.shift_key() {
            editor.anchor.get_or_insert(old);
        } else {
            editor.anchor = None;
        }
        self.pressed = None;
    }
}
