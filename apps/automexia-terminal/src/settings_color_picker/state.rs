//! Opening, closing, the swatch rows and what the host collects.
use super::*;
use rio_backend::config::colors::Colors;

/// Picker position of a tab that has no color yet.
const EMPTY_HSV: Hsv = Hsv {
    hue: 210.0,
    saturation: 0.6,
    value: 0.8,
};

fn bytes(color: [f32; 4]) -> [u8; 4] {
    color.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn terminal_swatches(colors: &Colors) -> TerminalPalette {
    let named = [
        colors.black,
        colors.red,
        colors.green,
        colors.yellow,
        colors.blue,
        colors.magenta,
        colors.cyan,
        colors.white,
        colors.light_black,
        colors.light_red,
        colors.light_green,
        colors.light_yellow,
        colors.light_blue,
        colors.light_magenta,
        colors.light_cyan,
        colors.light_white,
    ]
    .map(bytes);
    (named, bytes(colors.background.0), bytes(colors.foreground))
}

fn bounded(colors: &[[u8; 4]]) -> Vec<[u8; 4]> {
    let mut list = Vec::with_capacity(SWATCH_COUNT);
    for color in colors {
        if list.len() < SWATCH_COUNT && !list.contains(color) {
            list.push(*color);
        }
    }
    list
}

impl SettingsView {
    /// `has_color` is false for a tab that still follows the theme, so the
    /// editor shows no color instead of presenting the theme accent as chosen.
    pub(crate) fn open_tab_color_editor(
        &mut self,
        target: crate::context::TabColorTarget,
        has_color: bool,
    ) {
        self.standalone_color_route = Some(target);
        self.focus = Focus::List;
        self.open_color();
        if let Some(editor) = self.color_editor.as_mut().filter(|_| !has_color) {
            editor.draft.clear();
            editor.caret = 0;
            editor.anchor = None;
            editor.original = None;
            editor.color = None;
            editor.last_valid_color = None;
            editor.hsv = EMPTY_HSV;
        }
    }

    pub(crate) fn take_tab_color_edit(
        &mut self,
    ) -> Option<(crate::context::TabColorTarget, Option<[u8; 4]>)> {
        let target = self.standalone_color_route.as_ref()?.clone();
        let edit = self.pending.take()?;
        let color = match edit.change {
            Change::Set(SettingValue::Color(color))
                if edit.id.as_str() == "tab.color" =>
            {
                Some(color)
            }
            Change::Reset if edit.id.as_str() == "tab.color" => None,
            _ => return None,
        };
        self.close();
        Some((target, color))
    }

    pub(crate) fn set_color_favorites(&mut self, favorites: &[[u8; 4]]) {
        let list = bounded(favorites);
        if list != self.color_favorites {
            self.color_favorites = list;
            self.pressed = None;
            self.layout_dirty = true;
            self.fix_swatch_focus();
        }
    }

    /// Colors applied lately, newest first.
    pub(crate) fn set_recent_colors(&mut self, recent: &[[u8; 4]]) {
        let list = bounded(recent);
        if list != self.color_recent {
            self.color_recent = list;
            self.pressed = None;
            self.layout_dirty = true;
            self.fix_swatch_focus();
        }
    }

    /// The terminal's own colors: the theme row and the contrast backdrop.
    pub(crate) fn set_terminal_palette(&mut self, colors: &Colors) {
        let palette = Some(terminal_swatches(colors));
        if palette != self.color_terminal {
            self.color_terminal = palette;
            self.pressed = None;
            self.layout_dirty = true;
            self.fix_swatch_focus();
        }
    }

    pub(crate) fn take_color_favorite_intent(&mut self) -> Option<ColorFavoriteIntent> {
        self.pending_color_favorite.take()
    }

    /// The color the last Apply wrote, for the recent row.
    pub(crate) fn take_recent_color(&mut self) -> Option<[u8; 4]> {
        self.pending_recent_color.take()
    }

    /// Text the copy button wants on the clipboard.
    pub(crate) fn take_color_copy(&mut self) -> Option<String> {
        self.pending_color_copy.take()
    }

    /// The colors of one swatch row, in cell order.
    pub(in crate::settings_view) fn swatch_colors(&self, row: SwatchRow) -> Vec<[u8; 4]> {
        let Some(editor) = self
            .color_editor
            .as_ref()
            .filter(|editor| editor.text_limits.is_none())
        else {
            return Vec::new();
        };
        let colors = match row {
            SwatchRow::Shades => editor
                .color
                .or(editor.last_valid_color)
                .map_or_else(Vec::new, |color| color::shades(color).to_vec()),
            SwatchRow::Theme => {
                let (named, ..) = self
                    .color_terminal
                    .unwrap_or_else(|| terminal_swatches(&Colors::default()));
                bounded(&named)
            }
            SwatchRow::Saved => self.color_favorites.clone(),
            SwatchRow::Recent => self.color_recent.clone(),
        };
        colors
            .into_iter()
            .filter(|color| editor.alpha || color[3] == u8::MAX)
            .collect()
    }

    /// Keeps swatch focus on an existing cell after its row changed.
    pub(super) fn fix_swatch_focus(&mut self) {
        let Some(ColorFocus::Swatch(row, index)) =
            self.color_editor.as_ref().map(|editor| editor.focus)
        else {
            return;
        };
        let count = self.swatch_colors(row).len();
        let focus = if count == 0 {
            ColorFocus::Value
        } else {
            ColorFocus::Swatch(row, index.min(count - 1))
        };
        if let Some(editor) = &mut self.color_editor {
            editor.focus = focus;
        }
    }

    pub(in crate::settings_view) fn open_color(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let Some(entry) = self.focused_entry() else {
            return;
        };
        let (alpha, text_limits) = match (&entry.kind, &entry.value) {
            (SettingKind::Color { alpha }, SettingValue::Color(_)) => (*alpha, None),
            (
                SettingKind::Text {
                    max_bytes,
                    allow_empty,
                },
                SettingValue::Text(_),
            ) => (false, Some((*max_bytes, *allow_empty))),
            _ => return,
        };
        if let Some(reason) = entry.availability.reason() {
            self.status = reason.into();
            return;
        }
        if self.color_requires_larger_window() {
            self.set_status("Enlarge the window to edit this color.");
            return;
        }
        let draft = match &entry.value {
            SettingValue::Text(value) => value.clone(),
            _ => display_value(entry),
        };
        let color = match &entry.value {
            SettingValue::Color(color) => Some(*color),
            _ => None,
        };
        self.color_editor = Some(ColorEditor {
            id: entry.id.clone(),
            revision: self.catalog.as_ref().map_or(0, Catalog::revision),
            alpha,
            text_limits,
            caret: draft.len(),
            anchor: Some(0),
            draft,
            focus: ColorFocus::Value,
            composing: false,
            original: Some(entry.value.clone()),
            color,
            hsv: color.map_or(EMPTY_HSV, |color| {
                Hsv::from_rgb([color[0], color[1], color[2]])
            }),
            format: ValueFormat::Hex,
            last_valid_color: color,
            feedback: None,
            pick: None,
        });
        #[cfg(feature = "native-gui-test-hooks")]
        {
            self.previous_color_dismissal = self.last_color_dismissal;
            self.color_open_generation = self.color_open_generation.saturating_add(1);
            self.last_color_dismissal = None;
        }
        self.color_sample = None;
        self.preedit.clear();
        self.pressed = None;
        self.touch = None;
        self.color_drag = None;
        self.color_caret_stops.clear();
        self.layout_dirty = true;
    }

    #[cfg_attr(feature = "native-gui-test-hooks", track_caller)]
    pub(in crate::settings_view) fn cancel_color(&mut self) {
        if self.color_editor.take().is_none() {
            return;
        }
        #[cfg(feature = "native-gui-test-hooks")]
        {
            // Fixed source line only: no draft, path, terminal text or user data.
            self.last_color_dismissal = Some(std::panic::Location::caller().line());
        }
        self.color_drag = None;
        self.color_caret_stops.clear();
        self.color_sample = None;
        if self.standalone_color_route.is_some() && self.pending.is_none() {
            self.close();
            return;
        }
        self.restore_gallery_catalog();
        self.preedit.clear();
        self.pressed = None;
        self.touch = None;
        self.caret_rect = Rect::default();
        self.focus = Focus::List;
        self.layout_dirty = true;
        self.reveal_focus = true;
    }
}
