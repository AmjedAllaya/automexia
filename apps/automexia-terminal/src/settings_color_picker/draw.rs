//! Painting the editor and its graphic samples.
use super::*;

/// Marks the swatch behind the draft, including one carrying kept opacity.
pub(in crate::settings_view) fn swatch_selected(
    swatch: [u8; 4],
    colors: &[[u8; 4]],
    editor: &ColorEditor,
) -> bool {
    let Some(draft) = parse_color(&editor.draft, editor.alpha) else {
        return false;
    };
    draft == swatch
        || (swatch[3] == u8::MAX && swatch[..3] == draft[..3] && !colors.contains(&draft))
}

impl SettingsView {
    pub(super) fn paint_color_palette(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        if self.color_geometry.palette.height < 120.0 {
            return;
        }
        let Some(editor) = &self.color_editor else {
            return;
        };
        let colors = self.color_palette_colors();
        let font = (self.font * 0.72).clamp(10.0, 16.0);
        let clip = self.color_geometry.card;
        for (focus, bounds) in self.color_palette_controls() {
            match focus {
                ColorFocus::Suggested
                | ColorFocus::Favorites
                | ColorFocus::FavoriteToggle => {
                    let selected = focus != ColorFocus::FavoriteToggle
                        && editor.show_favorites == (focus == ColorFocus::Favorites);
                    let mut button_theme = theme;
                    if selected {
                        button_theme.background = theme.raised;
                    }
                    let favorite = editor_value(editor).is_some_and(|v| matches!(v, SettingValue::Color(color) if self.color_favorites.contains(&color)));
                    let caption = if focus == ColorFocus::FavoriteToggle {
                        if bounds.width < 110.0 {
                            if favorite {
                                "Remove"
                            } else {
                                "Save"
                            }
                        } else if bounds.width < 190.0 {
                            if favorite {
                                "★ Remove"
                            } else {
                                "☆ Save"
                            }
                        } else if favorite {
                            "Remove favorite"
                        } else {
                            "Save favorite"
                        }
                    } else if focus == ColorFocus::Suggested {
                        if bounds.width < 110.0 {
                            "Suggest"
                        } else {
                            "Suggested"
                        }
                    } else if bounds.width < 110.0 {
                        "Saved"
                    } else {
                        "Favorites"
                    };
                    action_button(
                        canvas,
                        bounds,
                        (
                            caption,
                            match focus {
                                ColorFocus::Suggested => "F1",
                                ColorFocus::Favorites => "F2",
                                _ => "F3",
                            },
                        ),
                        font,
                        (
                            editor.focus == focus,
                            focus != ColorFocus::FavoriteToggle
                                || editor_value(editor).is_some(),
                        ),
                        button_theme,
                        clip,
                    );
                }
                ColorFocus::Swatch(index) => {
                    let Some(color) = colors.get(index).copied() else {
                        continue;
                    };
                    color_swatch(canvas, bounds, color, theme, clip);
                    if editor.focus == focus || swatch_selected(color, &colors, editor) {
                        preview_rounded_outline(
                            canvas,
                            Rect {
                                x: bounds.x + 1.0,
                                y: bounds.y + 1.0,
                                width: bounds.width - 2.0,
                                height: bounds.height - 2.0,
                            },
                            5.0,
                            2.0,
                            theme.outline,
                        );
                        let badge = Rect {
                            x: bounds.x + (bounds.width - 16.0) * 0.5,
                            y: bounds.y + 5.0,
                            width: 16.0,
                            height: 18.0,
                        };
                        rounded_fill(canvas, badge, 3.0, theme.background, bounds);
                        label(
                            canvas,
                            badge,
                            if editor.focus == focus { ">" } else { "✓" },
                            font,
                            theme.text,
                            true,
                            bounds,
                        );
                    }
                }
                _ => {}
            }
        }
        let message = if let ColorFocus::Swatch(index) = editor.focus {
            colors
                .get(index)
                .map(|color| {
                    format!(
                        "{}{}",
                        hex_color(*color, editor.alpha),
                        if editor.show_favorites {
                            " | Del: remove favorite"
                        } else {
                            ""
                        }
                    )
                })
                .unwrap_or_default()
        } else if editor.show_favorites && colors.is_empty() {
            if editor.palette_browsing {
                "No favorites. F3: save the draft".into()
            } else {
                "No favorites. F3: save the draft color".into()
            }
        } else {
            "F1: suggested | F2: favorites | F3: favorite".into()
        };
        let area = self.color_geometry.palette;
        let compact = area.width < 400.0;
        let navigation = if editor.palette_browsing {
            if compact {
                "Tab/Arrows | Enter: pick | Esc: back"
            } else {
                "Tab / Arrows: colors | Enter: choose | Esc: back"
            }
        } else if editor.focus == ColorFocus::Apply {
            if compact {
                "Tab: controls | Enter: apply | Esc: exit"
            } else {
                "Tab: controls | Enter: apply | Esc: cancel"
            }
        } else if compact {
            "Tab: controls | Enter: open | Esc: exit"
        } else {
            "Tab: controls | Enter: browse | Esc: cancel"
        };
        for (line, hint) in [&message, navigation].into_iter().enumerate() {
            shortcut_hint(
                canvas,
                Rect {
                    y: area.y + 102.0 + line as f32 * 22.0,
                    height: 22.0,
                    ..area
                },
                hint,
                if compact {
                    (font * 0.8).max(10.0)
                } else {
                    font
                },
                theme,
                clip,
            );
        }
    }

    #[cfg(any(test, feature = "native-gui-test-hooks"))]
    pub(in crate::settings_view) fn color_palette_snapshot(&self) -> serde_json::Value {
        let colors = self.color_palette_colors();
        serde_json::json!({
            "favorites": self.color_editor.as_ref().is_some_and(|e| e.show_favorites),
            "browsing": self.color_editor.as_ref().is_some_and(|e| e.palette_browsing),
            "focus": self.color_editor.as_ref().map(|e| format!("{:?}", e.focus)),
            "controls": self.color_palette_controls().into_iter().map(|(focus, rect)| serde_json::json!({
                "focus": format!("{focus:?}"), "bounds": rect.array(),
                "value": if let ColorFocus::Swatch(index) = focus { colors.get(index).copied() } else { None },
            })).collect::<Vec<_>>()
        })
    }

    pub(in crate::settings_view) fn paint_color(
        &mut self,
        canvas: &mut impl Canvas,
        theme: UiTheme,
    ) {
        self.update_color_suggestions(theme);
        let Some(editor) = &self.color_editor else {
            return;
        };
        let Some(entry) = self
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.get(&editor.id))
        else {
            return;
        };
        let g = self.color_geometry;
        let viewport = self.geometry.viewport;
        let font = self.font.max(10.0);
        let line = font * 1.45;
        rounded_surface(canvas, g.card, theme.surface, viewport);
        label(
            canvas,
            g.title,
            if editor.text_limits.is_some() {
                "Edit text"
            } else {
                "Choose a color"
            },
            font,
            theme.text,
            true,
            g.card,
        );
        let opts = DrawOpts {
            font_size: font,
            color: color_u8(theme.text),
            ..DrawOpts::default()
        };
        let mut names = wrapped(&entry.label, g.name.width - 8.0, canvas.text(), &opts);
        if names.len() > 2 {
            names.truncate(2);
            if let Some(last) = names.last_mut() {
                while !last.is_empty()
                    && canvas.text().measure(&format!("{last}…"), &opts)
                        > g.name.width - 8.0
                {
                    let end = last
                        .grapheme_indices(true)
                        .next_back()
                        .map_or(0, |(start, _)| start);
                    last.truncate(end);
                }
                last.push('…');
            }
        }
        for (index, name) in names.iter().enumerate() {
            label(
                canvas,
                Rect {
                    y: g.name.y + index as f32 * line,
                    height: line,
                    ..g.name
                },
                name,
                font,
                theme.text,
                false,
                g.name,
            );
        }
        control(
            canvas,
            g.input,
            editor.focus == ColorFocus::Hex,
            theme,
            g.card,
        );
        let display = format!(
            "{}{}{}",
            &editor.draft[..editor.caret],
            self.preedit,
            &editor.draft[editor.caret..]
        );
        let caret_width = canvas.text().measure(&editor.draft[..editor.caret], &opts);
        let shift = (caret_width - (g.input.width - 16.0)).max(0.0);
        self.caret_rect = Rect {
            x: g.input.x + 8.0 + caret_width - shift,
            y: g.input.y + 3.0,
            width: 1.0,
            height: g.input.height - 6.0,
        };
        if let Some(anchor) = editor.anchor.filter(|anchor| *anchor != editor.caret) {
            let left = canvas
                .text()
                .measure(&editor.draft[..anchor.min(editor.caret)], &opts);
            let right = canvas
                .text()
                .measure(&editor.draft[..anchor.max(editor.caret)], &opts);
            rect(
                canvas,
                Rect {
                    x: g.input.x + 8.0 + left - shift,
                    y: g.input.y + 3.0,
                    width: right - left,
                    height: g.input.height - 6.0,
                },
                theme.raised,
                g.input,
            );
        }
        canvas.text().draw_clipped(
            g.input.x + 8.0 - shift,
            g.input.y + 2.0,
            &display,
            &opts,
            g.input.array(),
        );
        if editor.focus == ColorFocus::Hex && self.preedit.is_empty() {
            rect(canvas, self.caret_rect, theme.outline, g.input);
        }
        let draft = editor_value(editor);
        if editor.text_limits.is_some() {
            label(
                canvas,
                g.preview,
                if self.profiles.is_some() {
                    "Saved text · no shell expansion"
                } else {
                    "Display text only · never evaluated"
                },
                font * 0.85,
                theme.muted_text,
                false,
                g.preview,
            );
        } else {
            let SettingValue::Color(color) = entry.value else {
                return;
            };
            let current = editor.original.is_some().then_some(color);
            let draft_color = draft
                .as_ref()
                .and_then(|value| match value {
                    SettingValue::Color(color) => Some(*color),
                    _ => None,
                })
                .or(editor.last_valid_color);
            for (index, (value, caption)) in [
                (
                    current,
                    if current.is_some() {
                        "Current"
                    } else {
                        "No color"
                    },
                ),
                (
                    draft_color,
                    if draft.is_some() {
                        "Draft"
                    } else if draft_color.is_some() {
                        "Last valid draft"
                    } else {
                        "No draft"
                    },
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let split = g.preview.x > g.input.x + g.input.width;
                let section = if split {
                    Rect {
                        y: g.preview.y + index as f32 * g.preview.height * 0.5,
                        height: g.preview.height * 0.5,
                        ..g.preview
                    }
                } else {
                    Rect {
                        x: g.preview.x + index as f32 * g.preview.width * 0.5,
                        width: g.preview.width * 0.5,
                        ..g.preview
                    }
                };
                if let Some(value) = value {
                    self.paint_color_graphic(
                        canvas,
                        section,
                        editor.id.as_str(),
                        value,
                        theme,
                    );
                }
                label(
                    canvas,
                    Rect {
                        x: section.x + 4.0,
                        width: (section.width - 8.0).max(0.0),
                        ..section
                    },
                    caption,
                    (font * 0.58).max(8.0),
                    theme.muted_text,
                    false,
                    g.preview,
                );
            }
        }
        let text_help = editor.text_limits.map(|(max, allow_empty)| {
            let prompt = if allow_empty {
                "Optional text."
            } else {
                "Enter text."
            };
            format!("{prompt} Up to {max} UTF-8 bytes.")
        });
        let help = if let Some(feedback) = editor.feedback.as_deref() {
            feedback
        } else if let Some(text_help) = text_help.as_deref() {
            if draft.is_none() {
                "Text is too long or contains a control character. Apply unavailable."
            } else {
                text_help
            }
        } else if draft.is_none() && editor.original.is_none() && editor.draft.is_empty()
        {
            "This tab has no color. Type one or pick a swatch."
        } else if draft.is_none() {
            if editor.alpha {
                "Use #RRGGBB or #RRGGBBAA. Apply unavailable."
            } else {
                "Use #RRGGBB. Apply unavailable."
            }
        } else if g.palette.height == 0.0 {
            "Enlarge the window for suggested colors and favorites."
        } else if editor.alpha {
            "#RRGGBBAA includes opacity (00–FF)."
        } else {
            "#RRGGBB uses an opaque color."
        };
        for (index, value) in wrapped(help, g.help.width - 8.0, canvas.text(), &opts)
            .iter()
            .take(2)
            .enumerate()
        {
            label(
                canvas,
                Rect {
                    y: g.help.y + index as f32 * line,
                    height: line,
                    ..g.help
                },
                value,
                font * 0.85,
                theme.muted_text,
                false,
                g.help,
            );
        }
        if editor.text_limits.is_none() {
            self.paint_color_palette(canvas, theme);
        }
        for (bounds, focus, caption, key) in [
            (
                g.apply,
                ColorFocus::Apply,
                if editor.id.as_str().starts_with("configuration.") {
                    "Export patch"
                } else {
                    "Apply"
                },
                if editor.palette_browsing {
                    "Esc→A"
                } else {
                    "A"
                },
            ),
            (
                g.cancel,
                ColorFocus::Cancel,
                "Cancel",
                if editor.palette_browsing {
                    "Esc×2"
                } else {
                    "Esc"
                },
            ),
            (
                g.reset,
                ColorFocus::Reset,
                "Reset",
                if editor.palette_browsing {
                    "Esc→R"
                } else {
                    "R"
                },
            ),
        ] {
            action_button(
                canvas,
                bounds,
                (caption, key),
                font,
                (
                    editor.focus == focus,
                    focus != ColorFocus::Apply || draft.is_some(),
                ),
                theme,
                g.card,
            );
        }
    }

    pub(in crate::settings_view) fn paint_color_graphic(
        &self,
        canvas: &mut impl Canvas,
        bounds: Rect,
        id: &str,
        color: [u8; 4],
        theme: UiTheme,
    ) {
        let (terminal_background, terminal_foreground) = self
            .customizations
            .as_ref()
            .and_then(|navigation| navigation.slot_pages.as_ref())
            .map_or(
                (theme.background, theme.text),
                SlotPageSnapshot::preview_terminal_colors,
            );
        let graphic = Rect {
            x: bounds.x + 4.0,
            y: bounds.y + 11.0,
            width: (bounds.width - 8.0).max(0.0),
            height: (bounds.height - 13.0).clamp(0.0, 24.0),
        };
        if graphic.width <= 0.0 || graphic.height <= 0.0 {
            return;
        }
        rect(canvas, graphic, terminal_background, bounds);
        if id.starts_with("tags.colors.") || id.starts_with("tags.slot.") {
            let name = tag_color_graphic_name(id);
            let style = self
                .customizations
                .as_ref()
                .and_then(|navigation| navigation.slot_pages.as_ref())
                .map_or(BarVisualStyle::Capsule, |snapshot| {
                    snapshot.preview_recipe().visual
                });
            let opacity = self
                .customizations
                .as_ref()
                .and_then(|navigation| navigation.slot_pages.as_ref())
                .map_or(75, |snapshot| {
                    let appearance = snapshot.preview_appearance();
                    if appearance.style
                        == rio_backend::config::presentation::TagStyle::Plain
                        || style == BarVisualStyle::Underline
                    {
                        0
                    } else {
                        appearance.opacity.get()
                    }
                });
            let tag = automexia_ui_model::context_tag_colors(
                terminal_background,
                [color[0], color[1], color[2]],
                opacity,
            );
            paint_sample_tag_surface(canvas, graphic, style, tag);
            label(
                canvas,
                graphic,
                &format!("{name} tag"),
                (self.font * 0.64).max(9.0),
                tag.foreground,
                false,
                graphic,
            );
        } else if id.starts_with("output.backgrounds.") {
            rect(
                canvas,
                graphic,
                color.map(|channel| f32::from(channel) / 255.0),
                graphic,
            );
            let severity = id.strip_prefix("output.backgrounds.").unwrap_or("status");
            label(
                canvas,
                graphic,
                &format!("{severity}: sample"),
                (self.font * 0.64).max(9.0),
                terminal_foreground,
                false,
                graphic,
            );
        } else if id.starts_with("output.colors.") {
            let severity = id.strip_prefix("output.colors.").unwrap_or("status");
            label(
                canvas,
                graphic,
                &format!("{severity}: sample"),
                (self.font * 0.64).max(9.0),
                color.map(|channel| f32::from(channel) / 255.0),
                false,
                graphic,
            );
        } else {
            color_swatch(canvas, graphic, color, theme, graphic);
        }
    }
}
