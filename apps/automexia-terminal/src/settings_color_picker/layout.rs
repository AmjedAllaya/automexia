//! Where the editor's controls go, and what a pointer position hits.
use super::*;

impl SettingsView {
    pub(in crate::settings_view) fn color_palette_controls(
        &self,
    ) -> Vec<(ColorFocus, Rect)> {
        if self
            .color_editor
            .as_ref()
            .is_none_or(|e| e.text_limits.is_some())
        {
            return Vec::new();
        }
        let area = self.color_geometry.palette;
        if area.height < 120.0 {
            return Vec::new();
        }
        let group_width = (area.width - 16.0) / 3.0;
        let mut controls = vec![
            (
                ColorFocus::Suggested,
                Rect {
                    width: group_width,
                    height: 26.0,
                    ..area
                },
            ),
            (
                ColorFocus::Favorites,
                Rect {
                    x: area.x + group_width + 8.0,
                    width: group_width,
                    height: 26.0,
                    ..area
                },
            ),
        ];
        controls.push((
            ColorFocus::FavoriteToggle,
            Rect {
                x: area.x + (group_width + 8.0) * 2.0,
                width: group_width,
                height: 26.0,
                ..area
            },
        ));
        let cell = (area.width - 6.0 * 7.0) / PALETTE_COLUMNS as f32;
        for index in 0..self.color_palette_colors().len() {
            controls.push((
                ColorFocus::Swatch(index),
                Rect {
                    x: area.x + (index % PALETTE_COLUMNS) as f32 * (cell + 6.0),
                    y: area.y + 34.0 + (index / PALETTE_COLUMNS) as f32 * 34.0,
                    width: cell,
                    height: 28.0,
                },
            ));
        }
        controls
    }

    pub(in crate::settings_view) fn color_palette_target(
        &self,
        x: f32,
        y: f32,
    ) -> Option<ColorFocus> {
        self.color_palette_controls()
            .into_iter()
            .find(|(focus, rect)| {
                rect.contains(x, y)
                    && (*focus != ColorFocus::FavoriteToggle
                        || self.color_editor.as_ref().and_then(editor_value).is_some())
            })
            .map(|(focus, _)| focus)
    }
}

impl SettingsView {
    pub(in crate::settings_view) fn color_requires_larger_window(&self) -> bool {
        let font = self.font.max(10.0);
        self.width < font * 13.0 + 32.0 || self.height < font * 1.45 * 10.0 + 72.0
    }

    pub(in crate::settings_view) fn prepare_color(&mut self, viewport: Rect) {
        let line = self.font.max(10.0) * 1.45;
        let width = (self.font.max(10.0) * 13.0 + 16.0)
            .max(520.0)
            .min(self.width - 32.0);
        let palette_height = if self
            .color_editor
            .as_ref()
            .is_some_and(|e| e.text_limits.is_none())
            && self.height >= line * 10.0 + 72.0 + PALETTE_HEIGHT
            && self.width >= 320.0
        {
            PALETTE_HEIGHT
        } else {
            0.0
        };
        if palette_height == 0.0 {
            if let Some(editor) = &mut self.color_editor {
                if matches!(
                    editor.focus,
                    ColorFocus::Suggested
                        | ColorFocus::Favorites
                        | ColorFocus::FavoriteToggle
                        | ColorFocus::Swatch(_)
                ) {
                    editor.focus = ColorFocus::Hex;
                }
                editor.palette_browsing = false;
            }
        }
        let height = (line * 10.0 + 40.0 + palette_height).min(self.height - 32.0);
        let card = Rect {
            x: (self.width - width) * 0.5,
            y: (self.height - height) * 0.5,
            width,
            height,
        };
        let area = Rect {
            x: card.x + 8.0,
            y: card.y + 8.0,
            width: width - 16.0,
            height: line,
        };
        let split = width >= 480.0;
        let form = if split {
            Rect {
                width: (area.width - 12.0) * 0.5,
                ..area
            }
        } else {
            area
        };
        let input = Rect {
            y: form.y + line * 3.0 + 8.0,
            height: line + 8.0,
            ..form
        };
        let preview = if split {
            Rect {
                x: form.x + form.width + 12.0,
                y: area.y + line + 4.0,
                width: form.width,
                height: line * 6.0 + 12.0,
            }
        } else {
            Rect {
                y: input.y + input.height + 8.0,
                height: line + 8.0,
                ..area
            }
        };
        let button_width = (area.width - 16.0) / 3.0;
        let apply = Rect {
            y: card.y + height - line - 16.0,
            height: line + 8.0,
            width: button_width,
            ..area
        };
        self.color_geometry = ColorGeometry {
            palette: Rect {
                x: area.x,
                y: apply.y - palette_height - 4.0,
                width: area.width,
                height: palette_height,
            },
            card,
            title: area,
            name: Rect {
                y: form.y + line + 4.0,
                height: line * 2.0,
                ..form
            },
            input,
            preview,
            help: Rect {
                y: if split {
                    input.y + input.height + 8.0
                } else {
                    preview.y + preview.height + 8.0
                },
                height: line * 2.0,
                ..form
            },
            apply,
            cancel: Rect {
                x: apply.x + button_width + 8.0,
                ..apply
            },
            reset: Rect {
                x: apply.x + (button_width + 8.0) * 2.0,
                ..apply
            },
        };
        self.geometry.viewport = viewport;
        self.rows.clear();
        self.caret_rect = Rect::default();
    }
}
