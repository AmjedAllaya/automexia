//! Opening, closing and the suggestion and favorite lists.
use super::*;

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
            editor.last_valid_color = None;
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
        if favorites == self.color_favorites {
            return;
        }
        let mut bounded = Vec::with_capacity(16);
        for color in favorites
            .iter()
            .take(crate::automexia::preferences::MAX_COLOR_FAVORITES)
        {
            if !bounded.contains(color) {
                bounded.push(*color);
            }
        }
        if bounded != self.color_favorites {
            let previous = self.focused_palette_color();
            self.color_favorites = bounded;
            self.pressed = None;
            self.layout_dirty = true;
            if self.color_editor.as_ref().is_some_and(|e| e.show_favorites) {
                self.reconcile_palette_focus(previous);
            }
        }
    }

    pub(crate) fn take_color_favorite_intent(&mut self) -> Option<ColorFavoriteIntent> {
        self.pending_color_favorite.take()
    }

    pub(super) fn update_color_suggestions(&mut self, theme: UiTheme) {
        let mut colors = Vec::with_capacity(16);
        for color in [
            theme.background,
            theme.surface,
            theme.text,
            theme.muted_text,
            theme.accent,
            theme.blue,
            theme.purple,
            theme.success,
            theme.warning,
            theme.danger,
        ]
        .map(color_u8)
        .into_iter()
        .chain([
            [255, 255, 255, 255],
            [18, 24, 32, 255],
            [255, 153, 102, 255],
            [247, 128, 179, 255],
            [93, 211, 193, 255],
            [196, 213, 125, 255],
        ]) {
            if !colors.contains(&color) {
                colors.push(color);
            }
        }
        if colors != self.color_suggestions {
            let previous = self.focused_palette_color();
            self.color_suggestions = colors;
            self.pressed = None;
            if self
                .color_editor
                .as_ref()
                .is_some_and(|e| !e.show_favorites)
            {
                self.reconcile_palette_focus(previous);
            }
        }
    }

    pub(super) fn focused_palette_color(&self) -> Option<[u8; 4]> {
        let ColorFocus::Swatch(index) = self.color_editor.as_ref()?.focus else {
            return None;
        };
        self.color_palette_colors().get(index).copied()
    }

    pub(super) fn reconcile_palette_focus(&mut self, previous: Option<[u8; 4]>) {
        let colors = self.color_palette_colors();
        let Some(editor) = &mut self.color_editor else {
            return;
        };
        if !editor.palette_browsing {
            return;
        }
        let index = previous
            .and_then(|color| colors.iter().position(|c| *c == color))
            .unwrap_or_else(|| match editor.focus {
                ColorFocus::Swatch(index) => index.min(colors.len().saturating_sub(1)),
                _ => 0,
            });
        editor.focus = if colors.is_empty() {
            if editor.show_favorites {
                ColorFocus::Favorites
            } else {
                ColorFocus::Suggested
            }
        } else {
            ColorFocus::Swatch(index)
        };
    }

    pub(in crate::settings_view) fn color_palette_colors(&self) -> Vec<[u8; 4]> {
        let Some(editor) = &self.color_editor else {
            return Vec::new();
        };
        if editor.text_limits.is_some() || self.color_geometry.palette.height < 120.0 {
            return Vec::new();
        }
        let colors = if editor.show_favorites {
            &self.color_favorites
        } else {
            &self.color_suggestions
        };
        colors
            .iter()
            .copied()
            .filter(|color| editor.alpha || color[3] == 255)
            .take(16)
            .collect()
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
        self.color_editor = Some(ColorEditor {
            id: entry.id.clone(),
            revision: self.catalog.as_ref().map_or(0, Catalog::revision),
            alpha,
            text_limits,
            caret: draft.len(),
            anchor: Some(0),
            draft,
            focus: ColorFocus::Hex,
            composing: false,
            original: Some(entry.value.clone()),
            show_favorites: false,
            palette_browsing: false,
            custom_input: false,
            last_valid_color: match &entry.value {
                SettingValue::Color(color) => Some(*color),
                _ => None,
            },
            feedback: None,
        });
        #[cfg(feature = "native-gui-test-hooks")]
        {
            self.previous_color_dismissal = self.last_color_dismissal;
            self.color_open_generation = self.color_open_generation.saturating_add(1);
            self.last_color_dismissal = None;
        }
        self.preedit.clear();
        self.pressed = None;
        self.touch = None;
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
