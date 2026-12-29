//! Native semantics reuse the settings sheet's painted rectangles and focus.
use super::color_picker::swatch_selected;
use super::*;
use accesskit::{Node, Role, Toggled};
use automexia_ui_model::accessibility::{
    physical_bounds, sanitize_accessible_text, Surface,
};

impl SettingsView {
    pub(crate) fn accessibility_surface(
        &self,
        scale: f32,
        viewport: accesskit::Rect,
    ) -> Surface {
        let card = if self.confirmation.is_some() {
            self.confirmation_geometry.card
        } else if self.color_editor.is_some() {
            self.color_geometry.card
        } else {
            self.geometry.card
        };
        let mut surface = Surface::dialog(
            u64::MAX - 6,
            self.title(),
            physical_bounds(card.array(), scale, viewport).unwrap_or(viewport),
        );
        let mut add = |id: u64,
                       role,
                       label: &str,
                       value: &str,
                       description: &str,
                       rect: Rect,
                       focused: bool,
                       enabled: bool| {
            let Some(bounds) = physical_bounds(rect.array(), scale, viewport) else {
                return;
            };
            let mut node = Node::new(role);
            if let Some(row) = id
                .checked_sub(100)
                .and_then(|index| self.rows.get(index as usize))
            {
                node.set_author_id(row.id.as_str());
            }
            node.set_label(sanitize_accessible_text(label));
            if !value.is_empty() {
                node.set_value(sanitize_accessible_text(value));
            }
            if !description.is_empty() {
                node.set_description(sanitize_accessible_text(description));
            }
            node.set_bounds(bounds);
            if !enabled {
                node.set_disabled();
            }
            if matches!(role, Role::CheckBox | Role::RadioButton) {
                node.set_toggled(if value == "On" {
                    Toggled::True
                } else {
                    Toggled::False
                });
            }
            surface.push(id, node, focused);
        };
        if let Some(confirmation) = &self.confirmation {
            add(
                1,
                Role::Label,
                &confirmation.title,
                "",
                &confirmation.description,
                self.confirmation_geometry.card,
                false,
                true,
            );
            add(
                2,
                Role::Button,
                "Cancel",
                "",
                "Escape",
                self.confirmation_geometry.cancel,
                !confirmation.accept_selected,
                true,
            );
            add(
                3,
                Role::Button,
                confirmation.accept_label,
                "",
                "Y",
                self.confirmation_geometry.accept,
                confirmation.accept_selected,
                true,
            );
            return surface;
        }
        if self.layout_dirty || self.requires_larger_window() {
            add(
                1,
                Role::Label,
                &self.accessibility_summary(),
                "",
                "",
                card,
                true,
                true,
            );
            return surface;
        }
        if let Some(editor) = &self.color_editor {
            let name = self
                .catalog
                .as_ref()
                .and_then(|catalog| catalog.get(&editor.id))
                .map_or("Value", |entry| entry.label.as_str());
            if let Some(pick) = editor.pick {
                let message = if pick.missed {
                    "No color there. Click a character in the terminal, or press Escape."
                } else {
                    "Click a character in the terminal to take its color, or press Escape."
                };
                add(
                    24,
                    Role::Status,
                    message,
                    "",
                    "",
                    self.color_geometry.card,
                    true,
                    true,
                );
                return surface;
            }
            let controls = if editor.text_limits.is_some() {
                let g = self.color_geometry;
                vec![
                    (ColorFocus::Value, g.input),
                    (ColorFocus::Apply, g.apply),
                    (ColorFocus::Cancel, g.cancel),
                    (ColorFocus::Reset, g.reset),
                ]
            } else {
                self.color_controls()
            };
            for (focus, rect) in controls {
                let focused = editor.focus == focus;
                let enabled = self.color_control_enabled(focus);
                let (id, role, label, value, description) =
                    self.color_node(editor, name, focus);
                add(
                    id,
                    role,
                    &label,
                    &value,
                    description,
                    rect,
                    focused,
                    enabled,
                );
            }
            return surface;
        }
        // These pages have their own layout owners; never expose the underlying
        // settings rows while they cover the sheet.
        if let Some(picker) = self.font_picker_accessibility_surface(scale, viewport) {
            return picker;
        }
        if let Some(gallery) = self.gallery_accessibility_surface(scale, viewport) {
            return gallery;
        }
        add(
            20,
            Role::SearchInput,
            "Search settings",
            self.query(),
            "Tab moves to settings",
            self.geometry.search,
            self.focus == Focus::Search,
            true,
        );
        if self.is_category_detail() {
            add(
                21,
                Role::Button,
                "Back",
                "",
                "Escape, Backspace or Alt+Left",
                self.geometry.back,
                false,
                true,
            );
        }
        for (index, row) in self.rows.iter().take(256).enumerate() {
            if let Some((title, rect)) = row.section {
                if let Some(rect) = rect.intersect(self.geometry.body) {
                    add(
                        1000 + index as u64,
                        Role::Heading,
                        title,
                        "",
                        "",
                        rect,
                        false,
                        true,
                    );
                }
            }
            let Some(rect) = row.bounds.intersect(self.geometry.body) else {
                continue;
            };
            let Some(entry) = self
                .catalog
                .as_ref()
                .and_then(|catalog| catalog.get(&row.id))
            else {
                continue;
            };
            let selected =
                self.view.as_ref().and_then(ViewState::focused) == Some(&row.id);
            let role = if row.navigation {
                Role::Button
            } else {
                match entry.kind {
                    SettingKind::Boolean => Role::CheckBox,
                    SettingKind::Number { .. } | SettingKind::ContinuousNumber { .. } => {
                        Role::SpinButton
                    }
                    SettingKind::Action => Role::Button,
                    SettingKind::Choice { .. } => Role::ComboBox,
                    _ => Role::TextInput,
                }
            };
            let value = self
                .numeric_editor
                .as_ref()
                .filter(|editor| editor.id == row.id)
                .map_or_else(|| display_value(entry), |editor| editor.draft.clone());
            let description = format!(
                "{}. {}. {}",
                entry.description,
                entry.ownership_summary(),
                entry.availability.reason().unwrap_or("")
            );
            add(
                100 + index as u64,
                role,
                &entry.label,
                &value,
                &description,
                rect,
                self.focus == Focus::List && selected,
                entry.availability.reason().is_none(),
            );
        }
        for (id, label, focus, rect, enabled) in [
            (
                30,
                "Edit preview",
                Focus::PreviewButton,
                self.preview_button,
                true,
            ),
            (31, "Reset", Focus::Reset, self.geometry.reset, true),
            (
                32,
                "Restore saved",
                Focus::Restore,
                self.geometry.restore,
                self.can_restore_customizations,
            ),
            (33, "Close", Focus::Close, self.geometry.close, true),
        ] {
            add(
                id,
                Role::Button,
                label,
                "",
                "",
                rect,
                self.focus == focus,
                enabled,
            );
        }
        if !self.status.is_empty() {
            add(
                40,
                Role::Status,
                &self.status,
                "",
                "",
                self.geometry.status,
                false,
                true,
            );
        }
        if self.is_window_controls_preview() {
            for (index, (id, rect)) in self.preview_targets.iter().enumerate() {
                let Some(style) = window_controls_preview::choice_style(id) else {
                    continue;
                };
                let Some(bounds) = physical_bounds(rect.array(), scale, viewport) else {
                    continue;
                };
                let mut node = Node::new(Role::RadioButton);
                node.set_author_id(id.as_str());
                node.set_label(format!("{} button style", style.label()));
                node.set_description(
                    "Choose a style. Live state examples below are not controls.",
                );
                node.set_toggled(if style == self.selected_window_control_style() {
                    Toggled::True
                } else {
                    Toggled::False
                });
                node.set_bounds(bounds);
                surface.push(
                    500 + index as u64,
                    node,
                    self.focus == Focus::Preview
                        && self.preview_selected.as_ref() == Some(id),
                );
            }
        }
        surface
    }

    /// What a screen reader hears while a color is being edited.
    pub(super) fn color_summary(&self, editor: &ColorEditor, name: &str) -> String {
        let state = if editor_value(editor).is_some() {
            "Ready to apply"
        } else if editor.original.is_none() && editor.draft.is_empty() {
            "No color set; Apply unavailable"
        } else {
            "Invalid color; Apply unavailable"
        };
        let notation = match editor.format {
            ValueFormat::Hex => "Hex",
            ValueFormat::Rgb => "RGB",
            ValueFormat::Hsl => "HSL",
        };
        let spoken = editor.color.map_or_else(String::new, |color| {
            format!(" {}.", automexia_ui_model::color::color_name(color))
        });
        let notice = editor
            .feedback
            .as_deref()
            .map_or_else(String::new, |feedback| format!(" {feedback}"));
        let source = self
            .color_state()
            .map_or_else(String::new, |source| format!(" {}.", source.label()));
        format!("Edit color. {name}. {notation} value: {}.{spoken} {state}.{source}{notice} Tab moves through the color area, sliders, notation, value, swatches and buttons. Arrows adjust, Shift+Arrows in larger steps, and Enter chooses a focused swatch or applies. S or F3 saves or removes the color. Escape cancels; Reset restores configuration.", editor.draft)
    }

    /// Identity, role, name, value and help of one editor control.
    fn color_node(
        &self,
        editor: &ColorEditor,
        name: &str,
        focus: ColorFocus,
    ) -> (u64, Role, String, String, &'static str) {
        const SLIDER: &str = "Arrows adjust; Shift or the Page keys take larger steps.";
        let color = editor.color.or(editor.last_valid_color);
        let button = |id: u64, label: &str| {
            (id, Role::Button, label.to_owned(), String::new(), "")
        };
        match focus {
            ColorFocus::Value => (
                10,
                Role::TextInput,
                name.to_owned(),
                editor.draft.clone(),
                "Enter applies; Escape cancels",
            ),
            ColorFocus::Apply => button(
                11,
                if editor.id.as_str().starts_with("configuration.") {
                    "Export TOML patch"
                } else {
                    "Apply"
                },
            ),
            ColorFocus::Cancel => button(12, "Cancel"),
            ColorFocus::Reset => button(13, "Reset to configuration"),
            ColorFocus::Area => (
                14,
                Role::Slider,
                "Saturation and brightness".into(),
                format!(
                    "Saturation {:.0}%, brightness {:.0}%",
                    editor.hsv.saturation * 100.0,
                    editor.hsv.value * 100.0
                ),
                "Left and right set saturation, up and down set brightness.",
            ),
            ColorFocus::Hue => (
                15,
                Role::Slider,
                "Hue".into(),
                format!("{:.0} degrees", editor.hsv.hue),
                SLIDER,
            ),
            ColorFocus::Opacity => (
                16,
                Role::Slider,
                "Opacity".into(),
                format!(
                    "{:.0}%",
                    f32::from(color.map_or(u8::MAX, |color| color[3])) * 100.0 / 255.0
                ),
                SLIDER,
            ),
            ColorFocus::Original => button(17, "Go back to the current color"),
            ColorFocus::Save => button(
                18,
                if editor
                    .color
                    .is_some_and(|color| self.color_favorites.contains(&color))
                {
                    "Remove saved color"
                } else {
                    "Save color"
                },
            ),
            ColorFocus::Copy => button(19, "Copy color"),
            ColorFocus::Pick => (
                23,
                Role::Button,
                "Pick from terminal".into(),
                String::new(),
                "Or press I outside the value field.",
            ),
            ColorFocus::Format(format) => {
                let (id, label) = match format {
                    ValueFormat::Hex => (20, "Hex notation"),
                    ValueFormat::Rgb => (21, "RGB notation"),
                    ValueFormat::Hsl => (22, "HSL notation"),
                };
                (
                    id,
                    Role::RadioButton,
                    label.into(),
                    if format == editor.format { "On" } else { "Off" }.into(),
                    "Left and right choose the notation.",
                )
            }
            ColorFocus::Swatch(row, index) => {
                let (base, row_name) = match row {
                    SwatchRow::Shades => (30, "Shade"),
                    SwatchRow::Theme => (50, "Theme color"),
                    SwatchRow::Saved => (70, "Saved color"),
                    SwatchRow::Recent => (90, "Recent color"),
                };
                let colors = self.swatch_colors(row);
                let color = colors.get(index).copied().unwrap_or_default();
                let [r, g, b, a] = color;
                (
                    base + index as u64,
                    Role::RadioButton,
                    format!(
                        "{row_name} {}: {}, #{r:02X}{g:02X}{b:02X}{a:02X}",
                        index + 1,
                        automexia_ui_model::color::color_name(color)
                    ),
                    if swatch_selected(color, &colors, editor) {
                        "On"
                    } else {
                        "Off"
                    }
                    .into(),
                    "Arrows move between swatches; Enter or Space chooses one; Delete removes a saved color.",
                )
            }
        }
    }
}
