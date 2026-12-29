//! Keys, pointer, drag and paste.
use super::value::{read_draft, synced_hsv};
use super::*;
use rio_window::window::CursorIcon;

const UNREADABLE_COLOR: &str =
    "Could not read that color. Paste #RRGGBB, rgb() or hsl().";
const TRANSLUCENT_COLOR: &str = "This color cannot be transparent here.";
const SAVED_FULL: &str = "Saved colors are full. Remove one with Del first.";

/// A swatch keeps the draft's opacity unless it was saved with its own.
pub(super) fn swatch_value(mut swatch: [u8; 4], editor: &ColorEditor) -> [u8; 4] {
    if editor.alpha && swatch[3] == u8::MAX {
        let current = editor.color.or(editor.last_valid_color);
        // A fully transparent draft has no visible opacity worth keeping.
        if let Some([.., alpha]) = current.filter(|color| color[3] != 0) {
            swatch[3] = alpha;
        }
    }
    swatch
}

/// One step of the keyboard on the color area or a slider.
fn stepped(
    focus: ColorFocus,
    key: &Key,
    big: bool,
    mut hsv: Hsv,
    alpha: u8,
) -> Option<(Hsv, u8)> {
    let Key::Named(key) = key else {
        return None;
    };
    // Steps land on whole units, so repeated presses read predictably.
    let unit = |value: f32, scale: f32, change: f32| {
        ((value * scale).round() + change).clamp(0.0, scale) / scale
    };
    let size = if big { 10.0 } else { 1.0 };
    match focus {
        ColorFocus::Area => match key {
            NamedKey::ArrowLeft => hsv.saturation = unit(hsv.saturation, 100.0, -size),
            NamedKey::ArrowRight => hsv.saturation = unit(hsv.saturation, 100.0, size),
            NamedKey::ArrowDown => hsv.value = unit(hsv.value, 100.0, -size),
            NamedKey::ArrowUp => hsv.value = unit(hsv.value, 100.0, size),
            NamedKey::PageDown => hsv.value = unit(hsv.value, 100.0, -10.0),
            NamedKey::PageUp => hsv.value = unit(hsv.value, 100.0, 10.0),
            NamedKey::Home => hsv.saturation = 0.0,
            NamedKey::End => hsv.saturation = 1.0,
            _ => return None,
        },
        ColorFocus::Hue => {
            let change = match key {
                NamedKey::ArrowLeft | NamedKey::ArrowDown => -size,
                NamedKey::ArrowRight | NamedKey::ArrowUp => size,
                NamedKey::PageDown => -30.0,
                NamedKey::PageUp => 30.0,
                NamedKey::Home => -360.0,
                NamedKey::End => 360.0,
                _ => return None,
            };
            hsv.hue = (hsv.hue.round() + change).clamp(0.0, 359.0);
        }
        ColorFocus::Opacity => {
            let change = match key {
                NamedKey::ArrowLeft | NamedKey::ArrowDown => -size,
                NamedKey::ArrowRight | NamedKey::ArrowUp => size,
                NamedKey::PageDown => -25.0,
                NamedKey::PageUp => 25.0,
                NamedKey::Home => -100.0,
                NamedKey::End => 100.0,
                _ => return None,
            };
            let percent = (f32::from(alpha) * 100.0 / 255.0).round() + change;
            let alpha = (percent.clamp(0.0, 100.0) * 255.0 / 100.0).round() as u8;
            return Some((hsv, alpha));
        }
        _ => return None,
    }
    Some((hsv, alpha))
}

impl SettingsView {
    /// Takes the draft from the picker position.
    fn set_picker_color(&mut self, hsv: Hsv, alpha: u8) {
        if let Some(editor) = &mut self.color_editor {
            let [red, green, blue] = hsv.to_rgb();
            editor.hsv = hsv;
            let alpha = if editor.alpha { alpha } else { u8::MAX };
            editor.show_color([red, green, blue, alpha]);
        }
    }

    /// Takes the draft from a swatch, a paste or the opening color.
    pub(super) fn set_draft_color(&mut self, color: [u8; 4]) {
        if let Some(editor) = &mut self.color_editor {
            editor.hsv = synced_hsv(editor.hsv, color);
            editor.show_color(color);
        }
    }

    fn draft_alpha(&self) -> u8 {
        self.color_editor
            .as_ref()
            .and_then(|editor| editor.color.or(editor.last_valid_color))
            .map_or(u8::MAX, |color| color[3])
    }

    /// Starts dragging when `target` is the color area or a slider.
    pub(in crate::settings_view) fn start_color_drag(
        &mut self,
        target: &Target,
        point: (f32, f32),
    ) -> bool {
        let Target::Color(
            focus @ (ColorFocus::Area | ColorFocus::Hue | ColorFocus::Opacity),
        ) = *target
        else {
            return false;
        };
        let Some(editor) = &mut self.color_editor else {
            return false;
        };
        editor.composing = false;
        editor.focus = focus;
        self.preedit.clear();
        self.color_drag = Some(focus);
        self.drag_color(point);
        true
    }

    /// Follows the pointer while a drag is held, also outside the control.
    pub(in crate::settings_view) fn drag_color(&mut self, (x, y): (f32, f32)) {
        let (Some(focus), Some(mut hsv)) = (
            self.color_drag,
            self.color_editor.as_ref().map(|editor| editor.hsv),
        ) else {
            return;
        };
        let g = self.color_geometry;
        let mut alpha = self.draft_alpha();
        let share = |position: f32, start: f32, length: f32| {
            if length > 0.0 {
                ((position - start) / length).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        match focus {
            ColorFocus::Area => {
                hsv.saturation = share(x, g.area.x, g.area.width);
                hsv.value = 1.0 - share(y, g.area.y, g.area.height);
            }
            ColorFocus::Hue => {
                let bar = self.slider_bar(g.hue);
                hsv.hue = (share(x, bar.x, bar.width) * 360.0).min(359.0);
            }
            ColorFocus::Opacity => {
                let bar = self.slider_bar(g.opacity);
                alpha = (share(x, bar.x, bar.width) * 255.0).round() as u8;
            }
            _ => return,
        }
        self.set_picker_color(hsv, alpha);
    }

    /// A click or tap on any control of the picker or the text editor.
    pub(in crate::settings_view) fn color_click(&mut self, focus: ColorFocus) {
        let pointer = self.pointer;
        let input = self.color_geometry.input;
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        editor.composing = false;
        self.preedit.clear();
        match focus {
            ColorFocus::Value => {
                // The first click selects everything; a click on a fully
                // selected field places the caret.
                let selected = editor.focus == ColorFocus::Value
                    && editor.anchor == Some(0)
                    && editor.caret == editor.draft.len();
                editor.focus = focus;
                let caret = pointer
                    .filter(|&(x, y)| selected && input.contains(x, y))
                    .and_then(|(x, _)| {
                        self.color_caret_stops
                            .iter()
                            .min_by(|left, right| {
                                (left.1 - x).abs().total_cmp(&(right.1 - x).abs())
                            })
                            .map(|&(index, _)| index)
                    })
                    .filter(|&index| editor.draft.is_char_boundary(index));
                editor.anchor = if caret.is_some() { None } else { Some(0) };
                editor.caret = caret.unwrap_or(editor.draft.len());
            }
            ColorFocus::Swatch(..) => self.activate_color(focus),
            _ => {
                editor.focus = focus;
                self.activate_color(focus);
            }
        }
    }

    /// The pointer shape over the picker, and while it is dragged.
    pub(crate) fn pointer_icon(&self) -> CursorIcon {
        if self.picking_from_terminal() {
            return CursorIcon::Crosshair;
        }
        if let Some(focus) = self.color_drag {
            return if focus == ColorFocus::Area {
                CursorIcon::Crosshair
            } else {
                CursorIcon::Grabbing
            };
        }
        let target = self
            .pointer
            .filter(|_| self.confirmation.is_none())
            .and_then(|(x, y)| self.color_target(x, y));
        match target {
            Some(ColorFocus::Area) => CursorIcon::Crosshair,
            Some(ColorFocus::Value) => CursorIcon::Text,
            Some(_) => CursorIcon::Pointer,
            None => CursorIcon::Default,
        }
    }

    fn pick_swatch(&mut self, row: SwatchRow, index: usize) {
        let color = self.swatch_colors(row).get(index).copied();
        let Some(editor) = &self.color_editor else {
            return;
        };
        let Some(color) = color.filter(|_| !editor.composing) else {
            return;
        };
        let color = swatch_value(color, editor);
        self.set_draft_color(color);
        if let Some(editor) = &mut self.color_editor {
            // Choosing a swatch leaves text entry explicit, so the next Apply
            // shortcut cannot be typed into the field.
            editor.focus = ColorFocus::Apply;
        }
    }

    fn toggle_saved_color(&mut self) {
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        let Some(color) = editor.color.filter(|_| editor.text_limits.is_none()) else {
            return;
        };
        if self.color_favorites.contains(&color) {
            self.pending_color_favorite = Some(ColorFavoriteIntent::Forget(color));
        } else if self.color_favorites.len() >= SWATCH_COUNT {
            editor.feedback = Some(SAVED_FULL.into());
        } else {
            self.pending_color_favorite = Some(ColorFavoriteIntent::Remember(color));
        }
    }

    fn copy_draft_color(&mut self) {
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        if let Some(color) = editor.color {
            self.pending_color_copy =
                Some(format_color(color, editor.format, editor.alpha));
            editor.feedback = Some("Copied.".into());
        }
    }

    /// Ctrl or Command C: the selected text, else the whole draft color.
    pub(crate) fn clipboard_copy(&self) -> Option<String> {
        self.clipboard_selection().or_else(|| {
            let editor = self.color_editor.as_ref()?;
            let ready = editor.text_limits.is_none()
                && !editor.composing
                && self.confirmation.is_none()
                && !self.color_requires_larger_window();
            editor
                .color
                .filter(|_| ready)
                .map(|color| format_color(color, editor.format, editor.alpha))
        })
    }

    fn set_color_format(&mut self, format: ValueFormat) {
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        if editor.format == format {
            return;
        }
        editor.format = format;
        match editor.color {
            Some(color) => editor.show_color(color),
            None => {
                editor.anchor = None;
                editor.read_field();
            }
        }
    }

    /// Back to the color the editor opened with.
    fn revert_color(&mut self) {
        let original = self
            .color_editor
            .as_ref()
            .and_then(|editor| editor.original.clone());
        if let Some(SettingValue::Color(color)) = original {
            self.set_draft_color(color);
        }
    }

    pub(in crate::settings_view) fn activate_color(&mut self, focus: ColorFocus) {
        match focus {
            ColorFocus::Swatch(row, index) => return self.pick_swatch(row, index),
            ColorFocus::Save => return self.toggle_saved_color(),
            ColorFocus::Copy => return self.copy_draft_color(),
            ColorFocus::Format(format) => return self.set_color_format(format),
            ColorFocus::Original => return self.revert_color(),
            ColorFocus::Pick => return self.start_terminal_pick(),
            ColorFocus::Cancel => return self.cancel_color(),
            _ => {}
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
            if let Change::Set(SettingValue::Color(color)) = &edit.change {
                self.pending_recent_color = Some(*color);
            }
            self.pending = Some(edit);
            self.status.clear();
            self.cancel_color();
        }
    }

    /// Controls Tab stops at: one per swatch grid and notation group.
    fn color_tab_stops(&self) -> Vec<ColorFocus> {
        let Some(editor) = &self.color_editor else {
            return Vec::new();
        };
        if editor.text_limits.is_some() {
            return vec![
                ColorFocus::Value,
                ColorFocus::Apply,
                ColorFocus::Cancel,
                ColorFocus::Reset,
            ];
        }
        let mut stops = Vec::new();
        for (focus, _) in self.color_controls() {
            match focus {
                ColorFocus::Format(format) if format != editor.format => {}
                ColorFocus::Swatch(..) => {
                    if !stops.iter().any(|s| matches!(s, ColorFocus::Swatch(..))) {
                        stops.extend(self.swatch_entry());
                    }
                }
                _ => stops.push(focus),
            }
        }
        stops
    }

    /// The swatch the keyboard lands on: the draft's own, else the first one.
    fn swatch_entry(&self) -> Option<ColorFocus> {
        let editor = self.color_editor.as_ref()?;
        let mut first = None;
        for (row, _) in self.color_geometry.rows.iter().flatten() {
            let colors = self.swatch_colors(*row);
            if colors.is_empty() {
                continue;
            }
            // Shades always contain the draft, so prefer the fixed rows.
            if let Some(index) = colors
                .iter()
                .position(|color| Some(*color) == editor.color)
                .filter(|_| *row != SwatchRow::Shades)
            {
                return Some(ColorFocus::Swatch(*row, index));
            }
            first.get_or_insert(ColorFocus::Swatch(*row, 0));
        }
        first
    }

    fn step_focus(&mut self, direction: isize) {
        let stops = self.color_tab_stops();
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        if stops.is_empty() {
            return;
        }
        let index = stops
            .iter()
            .position(|stop| {
                *stop == editor.focus
                    || matches!(
                        (stop, editor.focus),
                        (ColorFocus::Swatch(..), ColorFocus::Swatch(..))
                    )
            })
            .unwrap_or(0) as isize;
        editor.focus =
            stops[(index + direction).rem_euclid(stops.len() as isize) as usize];
        self.preedit.clear();
        self.pressed = None;
    }

    /// Moves within the swatch grid: along a row, or to the row above or below.
    fn move_swatch(&mut self, row: SwatchRow, index: usize, key: NamedKey) {
        let rows: Vec<(SwatchRow, usize)> = self
            .color_geometry
            .rows
            .iter()
            .flatten()
            .map(|(row, _)| (*row, self.swatch_colors(*row).len()))
            .filter(|(_, count)| *count > 0)
            .collect();
        let Some(position) = rows.iter().position(|(shown, _)| *shown == row) else {
            return;
        };
        let count = rows[position].1;
        let per_line = self.color_geometry.swatch_per_line.max(1);
        let next = match key {
            NamedKey::ArrowLeft => (row, (index + count - 1) % count),
            NamedKey::ArrowRight => (row, (index + 1) % count),
            NamedKey::Home => (row, 0),
            NamedKey::End => (row, count - 1),
            // Up and down follow what is on screen: first the other lines of a
            // wrapped row, then the neighbouring row, keeping the column.
            NamedKey::ArrowUp => {
                if index >= per_line {
                    (row, index - per_line)
                } else {
                    let Some(&(other, count)) =
                        position.checked_sub(1).and_then(|at| rows.get(at))
                    else {
                        return;
                    };
                    let last_line = (count - 1) / per_line * per_line;
                    (other, (last_line + index).min(count - 1))
                }
            }
            NamedKey::ArrowDown => {
                let column = index % per_line;
                if index / per_line < (count - 1) / per_line {
                    (row, (index + per_line).min(count - 1))
                } else {
                    let Some(&(other, count)) = rows.get(position + 1) else {
                        return;
                    };
                    (other, column.min(count - 1))
                }
            }
            _ => return,
        };
        if let Some(editor) = &mut self.color_editor {
            editor.focus = ColorFocus::Swatch(next.0, next.1);
        }
    }

    /// Keys that belong to the picker's own controls. Returns whether handled.
    fn picker_key(&mut self, key: &Key, modifiers: ModifiersState, repeat: bool) -> bool {
        let Some(editor) = &self.color_editor else {
            return false;
        };
        if editor.text_limits.is_some() {
            return false;
        }
        let focus = editor.focus;
        let plain = modifiers.is_empty();
        if !plain && modifiers != ModifiersState::SHIFT {
            return false;
        }
        let save = (plain && *key == Key::Named(NamedKey::F3))
            || (focus != ColorFocus::Value
                && matches!(key, Key::Character(value) if value.eq_ignore_ascii_case("s")));
        if save {
            if !repeat {
                self.toggle_saved_color();
            }
            return true;
        }
        match focus {
            ColorFocus::Area | ColorFocus::Hue | ColorFocus::Opacity => {
                let step = stepped(
                    focus,
                    key,
                    modifiers.shift_key(),
                    editor.hsv,
                    self.draft_alpha(),
                );
                if let Some((hsv, alpha)) = step {
                    self.set_picker_color(hsv, alpha);
                    return true;
                }
            }
            ColorFocus::Format(format) if plain => {
                let order = [ValueFormat::Hex, ValueFormat::Rgb, ValueFormat::Hsl];
                let index = order.iter().position(|item| *item == format).unwrap_or(0);
                let next = match key {
                    Key::Named(NamedKey::ArrowLeft | NamedKey::ArrowUp) => {
                        (index + 2) % 3
                    }
                    Key::Named(NamedKey::ArrowRight | NamedKey::ArrowDown) => {
                        (index + 1) % 3
                    }
                    _ => return false,
                };
                self.set_color_format(order[next]);
                if let Some(editor) = &mut self.color_editor {
                    editor.focus = ColorFocus::Format(order[next]);
                }
                return true;
            }
            ColorFocus::Swatch(row, index) => match key {
                Key::Named(NamedKey::Enter | NamedKey::Space) => {
                    if !repeat {
                        self.pick_swatch(row, index);
                    }
                    return true;
                }
                Key::Named(NamedKey::Delete) if row == SwatchRow::Saved => {
                    if !repeat {
                        if let Some(color) = self.swatch_colors(row).get(index) {
                            self.pending_color_favorite =
                                Some(ColorFavoriteIntent::Forget(*color));
                        }
                    }
                    return true;
                }
                Key::Named(
                    named @ (NamedKey::ArrowLeft
                    | NamedKey::ArrowRight
                    | NamedKey::ArrowUp
                    | NamedKey::ArrowDown
                    | NamedKey::Home
                    | NamedKey::End),
                ) => {
                    self.move_swatch(row, index, *named);
                    return true;
                }
                _ => {}
            },
            ColorFocus::Value if plain && *key == Key::Named(NamedKey::ArrowDown) => {
                if let Some(swatch) = self.swatch_entry() {
                    if let Some(editor) = &mut self.color_editor {
                        editor.focus = swatch;
                    }
                    return true;
                }
            }
            _ => {}
        }
        false
    }

    /// Text arriving from outside the keyboard may spell a whole color in
    /// another notation. In the value field anything else keeps the ordinary
    /// editing rules; elsewhere in the picker only a whole color is accepted.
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
        if self.color_requires_larger_window() || editor.composing {
            return false;
        }
        let in_field = editor.focus == ColorFocus::Value;
        let value = text.trim();
        if value.is_empty() {
            // Trimming must not turn a blank paste into a deletion.
            return self.reject_color_paste(UNREADABLE_COLOR);
        }
        let start = editor.anchor.unwrap_or(editor.caret).min(editor.caret);
        let end = editor.anchor.unwrap_or(editor.caret).max(editor.caret);
        let replaces_draft = !in_field || (start == 0 && end == editor.draft.len());
        let completes_draft = in_field
            && editor
                .draft
                .get(..start)
                .zip(editor.draft.get(end..))
                .is_some_and(|(head, tail)| {
                    value.len() <= draft_limit(editor)
                        && read_draft(
                            &format!("{head}{value}{tail}"),
                            editor.format,
                            editor.alpha,
                        )
                        .is_some()
                });
        // A short fragment typed into a partly selected draft is not a color of
        // its own, even when its digits would read as `#RGB`.
        let stands_alone = replaces_draft
            || value.starts_with('#')
            || value.contains('(')
            || value.len() >= 6;
        let expression = (!completes_draft && stands_alone)
            .then(|| color::parse_color_expression(value))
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
        self.set_draft_color(color);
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
        let max = draft_limit(editor);
        if !draft_accepts(editor, text) {
            return false;
        }
        if editor.focus != ColorFocus::Value || editor.composing {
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
        editor.caret = start + text.len();
        editor.anchor = None;
        editor.feedback = None;
        editor.read_field();
        self.pressed = None;
        self.layout_dirty = true;
        true
    }

    pub(in crate::settings_view) fn color_key(
        &mut self,
        key: &Key,
        text: Option<&str>,
        modifiers: ModifiersState,
        repeat: bool,
    ) {
        if matches!(key, Key::Named(NamedKey::Escape)) {
            if let Some(editor) =
                self.color_editor.as_mut().filter(|editor| editor.composing)
            {
                editor.composing = false;
                self.preedit.clear();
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
        if self.picker_key(key, modifiers, repeat) {
            self.pressed = None;
            return;
        }
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        let command = modifiers.control_key() || modifiers.super_key();
        if command
            && matches!(key, Key::Character(value) if value.eq_ignore_ascii_case("a"))
            && editor.focus == ColorFocus::Value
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
                if editor.focus != ColorFocus::Value =>
            {
                Some(-1)
            }
            Key::Named(NamedKey::ArrowRight | NamedKey::ArrowDown)
                if editor.focus != ColorFocus::Value =>
            {
                Some(1)
            }
            _ => None,
        };
        if let Some(direction) = cycle {
            self.step_focus(direction);
            return;
        }
        if !repeat && matches!(key, Key::Named(NamedKey::Enter)) {
            // Buttons do their own thing; anywhere else Enter applies.
            let focus = match editor.focus {
                focus @ (ColorFocus::Original
                | ColorFocus::Copy
                | ColorFocus::Save
                | ColorFocus::Pick
                | ColorFocus::Reset
                | ColorFocus::Cancel) => focus,
                _ => ColorFocus::Apply,
            };
            self.activate_color(focus);
            return;
        }
        if editor.focus != ColorFocus::Value {
            if repeat {
                return;
            }
            let focus = match key {
                Key::Character(value) if value.eq_ignore_ascii_case("r") => {
                    ColorFocus::Reset
                }
                Key::Character(value) if value.eq_ignore_ascii_case("i") => {
                    ColorFocus::Pick
                }
                Key::Character(value) if value.eq_ignore_ascii_case("a") => {
                    ColorFocus::Apply
                }
                Key::Named(NamedKey::Space) => editor.focus,
                _ => return,
            };
            self.activate_color(focus);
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
