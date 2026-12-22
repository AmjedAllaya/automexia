//! Painting the picker and its graphic samples.
use super::sample::ColorState;
use super::*;
use automexia_ui_model::color::ContrastLevel;

const WHITE: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const RING_SHADE: [f32; 4] = [0.0, 0.0, 0.0, 0.55];
const CHECKER: [[f32; 4]; 2] = [[0.75, 0.75, 0.75, 1.0], [0.3, 0.3, 0.3, 1.0]];

/// Marks the swatch behind the draft, including one carrying kept opacity.
pub(in crate::settings_view) fn swatch_selected(
    swatch: [u8; 4],
    colors: &[[u8; 4]],
    editor: &ColorEditor,
) -> bool {
    let Some(draft) = editor.color else {
        return false;
    };
    draft == swatch
        || (swatch[3] == u8::MAX && swatch[..3] == draft[..3] && !colors.contains(&draft))
}

fn rgba(color: [u8; 4]) -> [f32; 4] {
    color.map(|channel| f32::from(channel) / 255.0)
}

fn opaque([red, green, blue]: [u8; 3]) -> [f32; 4] {
    rgba([red, green, blue, u8::MAX])
}

/// `top` painted over an opaque `under`, the way the renderer blends.
fn composite(top: [u8; 4], under: [u8; 4]) -> [u8; 3] {
    let alpha = f32::from(top[3]) / 255.0;
    std::array::from_fn(|index| {
        (f32::from(top[index]) * alpha + f32::from(under[index]) * (1.0 - alpha)).round()
            as u8
    })
}

/// Shortens `value` to one line of `width`, ending in an ellipsis.
fn fitted(canvas: &mut impl Canvas, value: &str, font: f32, width: f32) -> String {
    let opts = DrawOpts {
        font_size: font,
        ..DrawOpts::default()
    };
    if canvas.text().measure(value, &opts) + 8.0 <= width {
        return value.to_owned();
    }
    let mut cut = value.to_owned();
    while !cut.is_empty()
        && canvas.text().measure(&format!("{cut}…"), &opts) + 8.0 > width
    {
        let end = cut
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(start, _)| start);
        cut.truncate(end);
    }
    cut.push('…');
    cut
}

fn square(x: f32, y: f32, radius: f32) -> Rect {
    Rect {
        x: x - radius,
        y: y - radius,
        width: radius * 2.0,
        height: radius * 2.0,
    }
}

/// The round handle of the color area and the sliders.
fn handle(
    canvas: &mut impl Canvas,
    center: (f32, f32),
    fill: [f32; 4],
    focused: bool,
    theme: UiTheme,
    clip: Rect,
) {
    let radius = 7.0;
    let outer = radius + if focused { 3.0 } else { 1.5 };
    rounded_fill(
        canvas,
        square(center.0, center.1, outer),
        outer,
        if focused { theme.outline } else { RING_SHADE },
        clip,
    );
    rounded_fill(
        canvas,
        square(center.0, center.1, radius),
        radius,
        WHITE,
        clip,
    );
    rounded_fill(
        canvas,
        square(center.0, center.1, radius - 2.0),
        radius - 2.0,
        fill,
        clip,
    );
}

/// Adjacent strips sharing their edges, so no seam shows at any scale.
fn strips(
    canvas: &mut impl Canvas,
    bounds: Rect,
    count: usize,
    vertical: bool,
    color: impl Fn(f32) -> [f32; 4],
    clip: Rect,
) {
    let last = (count - 1).max(1) as f32;
    let edge = |index: usize| {
        if vertical {
            bounds.x + bounds.width * index as f32 / count as f32
        } else {
            bounds.y + bounds.height * index as f32 / count as f32
        }
    };
    for index in 0..count {
        let (start, end) = (edge(index), edge(index + 1));
        let strip = if vertical {
            Rect {
                x: start,
                width: end - start,
                ..bounds
            }
        } else {
            Rect {
                y: start,
                height: end - start,
                ..bounds
            }
        };
        rect(canvas, strip, color(index as f32 / last), clip);
    }
}

fn checker(canvas: &mut impl Canvas, bounds: Rect, clip: Rect) {
    let size = (bounds.height * 0.5).max(1.0);
    let columns = (bounds.width / size).ceil() as usize;
    for row in 0..2 {
        for column in 0..columns {
            let cell = Rect {
                x: bounds.x + column as f32 * size,
                y: bounds.y + row as f32 * size,
                width: size,
                height: size,
            };
            if let Some(cell) = cell.intersect(bounds) {
                rect(canvas, cell, CHECKER[(row + column) % 2], clip);
            }
        }
    }
}

/// How a setting's color meets text, for the settings where it does.
enum ContrastSubject {
    Tag,
    Background,
    Foreground,
}

fn contrast_subject(id: &str) -> Option<ContrastSubject> {
    if id.starts_with("tags.colors.") || id.starts_with("tags.slot.") {
        return Some(ContrastSubject::Tag);
    }
    let is_background = id.starts_with("output.backgrounds.")
        || (id.starts_with("tables.backgrounds.") && !id.ends_with("border"))
        || (id.starts_with("fonts.colors.") && id.contains("background"));
    if is_background {
        return Some(ContrastSubject::Background);
    }
    ["fonts.colors.", "output.colors.", "tables.colors."]
        .iter()
        .any(|prefix| id.starts_with(prefix))
        .then_some(ContrastSubject::Foreground)
}

/// Whether the picker keeps a line for the contrast reading of this setting.
pub(super) fn shows_contrast(id: &str) -> bool {
    contrast_subject(id).is_some()
}

impl SettingsView {
    /// Terminal background and foreground, for samples and contrast.
    fn color_backdrop(&self, theme: UiTheme) -> ([u8; 4], [u8; 4]) {
        self.color_terminal.map_or_else(
            || (color_u8(theme.background), color_u8(theme.text)),
            |(_, background, foreground)| (background, foreground),
        )
    }

    /// The draft as text, or with text on it, where that is how it is used.
    fn color_readability(
        &self,
        id: &str,
        color: [u8; 4],
        theme: UiTheme,
    ) -> Option<(&'static str, f32)> {
        let (background, foreground) = self.color_backdrop(theme);
        match contrast_subject(id)? {
            ContrastSubject::Tag => {
                let tag = automexia_ui_model::context_tag_colors(
                    rgba(background),
                    [color[0], color[1], color[2]],
                    75,
                );
                let byte = |color: [f32; 4]| color.map(|c| (c * 255.0).round() as u8);
                let surface = composite(byte(tag.background), background);
                Some((
                    "Tag text contrast",
                    color::contrast_over(byte(tag.foreground), surface),
                ))
            }
            ContrastSubject::Background => {
                let surface = composite(color, background);
                Some((
                    "Text contrast",
                    color::contrast_over(
                        [foreground[0], foreground[1], foreground[2], u8::MAX],
                        surface,
                    ),
                ))
            }
            ContrastSubject::Foreground => Some((
                "Contrast on background",
                color::contrast_over(
                    color,
                    [background[0], background[1], background[2]],
                ),
            )),
        }
    }

    pub(in crate::settings_view) fn paint_color(
        &mut self,
        canvas: &mut impl Canvas,
        theme: UiTheme,
    ) {
        let Some(editor) = &self.color_editor else {
            return;
        };
        if editor.text_limits.is_some() {
            self.paint_text_editor(canvas, theme);
            return;
        }
        if self.picking_from_terminal() {
            self.paint_pick_hint(canvas, theme);
            return;
        }
        if self.color_geometry.chips[0].height == 0.0 {
            self.paint_compact_color(canvas, theme);
        } else {
            self.paint_picker(canvas, theme);
        }
    }

    /// The plain card of a window too small for the picker.
    fn paint_compact_color(&mut self, canvas: &mut impl Canvas, theme: UiTheme) {
        if !self.paint_editor_card(canvas, theme, "Choose a color") {
            return;
        }
        let ready = self.color_control_enabled(ColorFocus::Apply);
        self.paint_color_preview(canvas, theme);
        let help = self.color_help(true);
        self.paint_editor_help(canvas, theme, &help);
        self.paint_editor_buttons(canvas, theme, ready);
    }

    fn paint_picker(&mut self, canvas: &mut impl Canvas, theme: UiTheme) {
        let Some((label_text, description)) = self
            .color_editor
            .as_ref()
            .zip(self.catalog.as_ref())
            .and_then(|(editor, catalog)| catalog.get(&editor.id))
            .map(|entry| (entry.label.clone(), entry.description.clone()))
        else {
            return;
        };
        let g = self.color_geometry;
        let font = self.font.max(10.0);
        rounded_surface(canvas, g.card, theme.surface, self.geometry.viewport);
        let chip = self.paint_color_state(canvas, theme);
        let title = fitted(canvas, &label_text, font, (g.title.width - chip).max(0.0));
        label(canvas, g.title, &title, font, theme.text, true, g.card);
        if g.name.height > 0.0 {
            let description = fitted(canvas, &description, font * 0.85, g.name.width);
            label(
                canvas,
                g.name,
                &description,
                font * 0.85,
                theme.muted_text,
                false,
                g.card,
            );
        }
        self.paint_color_area(canvas, theme);
        self.paint_color_sliders(canvas, theme);
        self.paint_color_sample(canvas, theme);
        self.paint_color_preview(canvas, theme);
        self.paint_color_contrast(canvas, theme);
        self.paint_color_field(canvas, theme);
        let help = self.color_help(false);
        self.paint_editor_help(canvas, theme, &help);
        self.paint_color_rows(canvas, theme);
        self.paint_pick_control(canvas, theme);
        self.paint_editor_buttons(
            canvas,
            theme,
            self.color_control_enabled(ColorFocus::Apply),
        );
        self.paint_color_tooltip(canvas, theme);
    }

    /// What to do while the editor has stepped aside.
    fn paint_pick_hint(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        let g = self.color_geometry;
        let font = self.font.max(10.0);
        rounded_surface(canvas, g.card, theme.surface, self.geometry.viewport);
        let missed = self
            .color_editor
            .as_ref()
            .and_then(|editor| editor.pick)
            .is_some_and(|pick| pick.missed);
        for (bounds, value, size, color, bold) in [
            (
                g.title,
                "Click a character to take its color",
                font,
                theme.text,
                true,
            ),
            (
                g.help,
                if missed {
                    "Nothing there. Try again, or press Esc."
                } else {
                    "Scroll to find it. Esc or right-click goes back."
                },
                font * 0.85,
                if missed {
                    theme.warning
                } else {
                    theme.muted_text
                },
                false,
            ),
        ] {
            let value = fitted(canvas, value, size, bounds.width);
            label(canvas, bounds, &value, size, color, bold, g.card);
        }
    }

    /// The pick control: a captioned footer button, or a crosshair beside Copy.
    fn paint_pick_control(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        let g = self.color_geometry;
        let Some(editor) = &self.color_editor else {
            return;
        };
        if g.pick.width <= 0.0 {
            return;
        }
        let focused = editor.focus == ColorFocus::Pick;
        let font = self.font.max(10.0);
        if g.pick.y != g.copy.y {
            let caption = if g.pick.width >= font * 12.0 {
                "Pick from terminal"
            } else {
                "Pick"
            };
            action_button(
                canvas,
                g.pick,
                (caption, "I"),
                font,
                (focused, true),
                theme,
                g.card,
            );
            return;
        }
        control(canvas, g.pick, focused, theme, g.card);
        // A crosshair; no icon font is needed.
        let side = (g.pick.height * 0.56).max(8.0);
        let x = g.pick.x + g.pick.width * 0.5;
        let y = g.pick.y + g.pick.height * 0.5;
        for bar in [
            [x - side * 0.5, y - 0.75, side * 0.35, 1.5],
            [x + side * 0.15, y - 0.75, side * 0.35, 1.5],
            [x - 0.75, y - side * 0.5, 1.5, side * 0.35],
            [x - 0.75, y + side * 0.15, 1.5, side * 0.35],
            [x - 1.0, y - 1.0, 2.0, 2.0],
        ] {
            canvas.rect(bar, theme.text);
        }
    }

    /// The chip at the end of the title line; returns the width it takes.
    fn paint_color_state(&self, canvas: &mut impl Canvas, theme: UiTheme) -> f32 {
        let Some(state) = self.color_state() else {
            return 0.0;
        };
        let g = self.color_geometry;
        let font = (self.font.max(10.0) * 0.76).clamp(9.0, 15.0);
        let text = state.label();
        let width = canvas.text().measure(
            text,
            &DrawOpts {
                font_size: font,
                ..DrawOpts::default()
            },
        ) + 16.0;
        // A title needs more room than the state that describes it.
        if width > g.title.width * 0.5 {
            return 0.0;
        }
        let chip = Rect {
            x: g.title.x + g.title.width - width,
            width,
            ..g.title
        };
        rounded_surface(canvas, chip, theme.raised, g.card);
        label(
            canvas,
            Rect {
                x: chip.x + 4.0,
                width: (chip.width - 4.0).max(0.0),
                ..centered_label(chip, font)
            },
            text,
            font,
            if state == ColorState::Preview {
                hint_accent(theme, theme.accent)
            } else {
                theme.muted_text
            },
            false,
            chip,
        );
        width + 8.0
    }

    fn color_help(&self, compact: bool) -> String {
        let Some(editor) = &self.color_editor else {
            return String::new();
        };
        if let Some(feedback) = &editor.feedback {
            return feedback.clone();
        }
        if editor.color.is_none() {
            return if editor.original.is_none() && editor.draft.is_empty() {
                "This tab has no color. Pick, type or paste one.".into()
            } else {
                match (editor.format, editor.alpha) {
                    (ValueFormat::Hex, true) => {
                        "Use #RRGGBB or #RRGGBBAA. Apply unavailable."
                    }
                    (ValueFormat::Hex, false) => "Use #RRGGBB. Apply unavailable.",
                    (ValueFormat::Rgb, _) => "Use rgb(r, g, b). Apply unavailable.",
                    (ValueFormat::Hsl, _) => "Use hsl(h, s%, l%). Apply unavailable.",
                }
                .into()
            };
        }
        if compact {
            "Enlarge the window for the color area and swatches.".into()
        } else {
            "Type or paste #RGB, rgb() or hsl().".into()
        }
    }

    fn paint_color_area(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        let g = self.color_geometry;
        let Some(editor) = &self.color_editor else {
            return;
        };
        if g.area.height <= 0.0 {
            return;
        }
        let hsv = editor.hsv;
        let pure = opaque(
            Hsv {
                saturation: 1.0,
                value: 1.0,
                ..hsv
            }
            .to_rgb(),
        );
        // White to the hue across, then black rising down: exactly
        // value * mix(white, hue, saturation) where the renderer blends.
        let columns = ((g.area.width / 4.0) as usize).clamp(16, 96);
        strips(
            canvas,
            g.area,
            columns,
            true,
            |saturation| {
                std::array::from_fn(|channel| 1.0 + (pure[channel] - 1.0) * saturation)
            },
            g.card,
        );
        let lines = ((g.area.height / 4.0) as usize).clamp(12, 64);
        strips(
            canvas,
            g.area,
            lines,
            false,
            |darkness| [0.0, 0.0, 0.0, darkness],
            g.card,
        );
        preview_rect_outline(
            canvas,
            g.area,
            1.0,
            if editor.focus == ColorFocus::Area {
                theme.outline
            } else {
                theme.raised
            },
        );
        if let Some(color) = editor.color {
            handle(
                canvas,
                (
                    g.area.x + g.area.width * hsv.saturation,
                    g.area.y + g.area.height * (1.0 - hsv.value),
                ),
                opaque([color[0], color[1], color[2]]),
                editor.focus == ColorFocus::Area,
                theme,
                g.card,
            );
        }
    }

    fn paint_color_sliders(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        let g = self.color_geometry;
        let Some(editor) = &self.color_editor else {
            return;
        };
        let font = (self.font.max(10.0) * 0.85).max(9.0);
        let color = editor.color.or(editor.last_valid_color);
        for (row, focus, caption) in [
            (g.hue, ColorFocus::Hue, "Hue"),
            (g.opacity, ColorFocus::Opacity, "Opacity"),
        ] {
            if row.height <= 0.0 {
                continue;
            }
            let focused = editor.focus == focus;
            let bar = self.slider_bar(row);
            label(
                canvas,
                centered_label(
                    Rect {
                        width: bar.x - row.x,
                        ..row
                    },
                    font,
                ),
                caption,
                font,
                if focused {
                    theme.text
                } else {
                    theme.muted_text
                },
                false,
                g.card,
            );
            let count = ((bar.width / 4.0) as usize).clamp(24, 90);
            let (position, value, fill) = if focus == ColorFocus::Hue {
                let turn = |hue: f32| {
                    opaque(
                        Hsv {
                            hue,
                            saturation: 1.0,
                            value: 1.0,
                        }
                        .to_rgb(),
                    )
                };
                strips(canvas, bar, count, true, |t| turn(t * 360.0), g.card);
                (
                    editor.hsv.hue / 360.0,
                    format!("{:.0}°", editor.hsv.hue),
                    turn(editor.hsv.hue),
                )
            } else {
                let [red, green, blue, alpha] = color.unwrap_or([0, 0, 0, u8::MAX]);
                checker(canvas, bar, g.card);
                strips(
                    canvas,
                    bar,
                    count,
                    true,
                    |t| {
                        let [r, g, b, _] = opaque([red, green, blue]);
                        [r, g, b, t]
                    },
                    g.card,
                );
                let share = f32::from(alpha) / 255.0;
                (
                    share,
                    format!("{:.0}%", share * 100.0),
                    rgba([red, green, blue, alpha]),
                )
            };
            handle(
                canvas,
                (bar.x + bar.width * position, bar.y + bar.height * 0.5),
                fill,
                focused,
                theme,
                g.card,
            );
            label(
                canvas,
                centered_label(
                    Rect {
                        x: bar.x + bar.width + 6.0,
                        width: (row.x + row.width - bar.x - bar.width - 6.0).max(0.0),
                        ..row
                    },
                    font,
                ),
                &value,
                font,
                theme.text,
                false,
                g.card,
            );
        }
    }

    /// The color it opened with beside the draft, each shown the way the
    /// setting uses it.
    fn paint_color_preview(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        let g = self.color_geometry;
        let font = self.font.max(10.0);
        let Some(editor) = &self.color_editor else {
            return;
        };
        let Some(SettingValue::Color(saved)) = self
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.get(&editor.id))
            .map(|entry| entry.value.clone())
        else {
            return;
        };
        let current = editor.original.is_some().then_some(saved);
        let draft = editor.color.or(editor.last_valid_color);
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
                draft,
                if editor.color.is_some() {
                    "New"
                } else if draft.is_some() {
                    "Last valid"
                } else {
                    "No draft"
                },
            ),
        ]
        .into_iter()
        .enumerate()
        {
            // The compact card stacks the two when it has a side column.
            let split =
                g.chips[0].height == 0.0 && g.preview.x > g.input.x + g.input.width;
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
            if index == 0 && editor.focus == ColorFocus::Original {
                preview_rounded_outline(canvas, section, 4.0, 2.0, theme.outline);
            }
        }
    }

    fn paint_color_contrast(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        let g = self.color_geometry;
        let Some(editor) = &self.color_editor else {
            return;
        };
        let Some(color) = editor.color.or(editor.last_valid_color) else {
            return;
        };
        let Some((what, ratio)) =
            self.color_readability(editor.id.as_str(), color, theme)
        else {
            return;
        };
        let level = ContrastLevel::for_ratio(ratio);
        let font = (self.font.max(10.0) * 0.85).max(9.0);
        let text = fitted(
            canvas,
            &format!("{what} {ratio:.1}:1, {}", level.label()),
            font,
            g.contrast.width,
        );
        label(
            canvas,
            centered_label(g.contrast, font),
            &text,
            font,
            match level {
                ContrastLevel::Low => theme.danger,
                ContrastLevel::Large => theme.warning,
                ContrastLevel::Aa | ContrastLevel::Aaa => theme.success,
            },
            false,
            g.card,
        );
    }

    /// The notation chips, the value field and its copy button.
    fn paint_color_field(&mut self, canvas: &mut impl Canvas, theme: UiTheme) {
        let g = self.color_geometry;
        let font = (self.font.max(10.0) * 0.8).max(9.0);
        let Some(editor) = &self.color_editor else {
            return;
        };
        let (focus, format) = (editor.focus, editor.format);
        for (chip, bounds) in [ValueFormat::Hex, ValueFormat::Rgb, ValueFormat::Hsl]
            .into_iter()
            .zip(g.chips)
        {
            control(
                canvas,
                bounds,
                focus == ColorFocus::Format(chip),
                theme,
                g.card,
            );
            if chip == format {
                rounded_fill(
                    canvas,
                    Rect {
                        x: bounds.x + 2.0,
                        y: bounds.y + 2.0,
                        width: bounds.width - 4.0,
                        height: bounds.height - 4.0,
                    },
                    4.0,
                    theme.raised,
                    g.card,
                );
            }
            let caption = match chip {
                ValueFormat::Hex => "HEX",
                ValueFormat::Rgb => "RGB",
                ValueFormat::Hsl => "HSL",
            };
            let width = canvas.text().measure(
                caption,
                &DrawOpts {
                    font_size: font,
                    bold: chip == format,
                    ..DrawOpts::default()
                },
            );
            label(
                canvas,
                centered_label(
                    Rect {
                        x: bounds.x + ((bounds.width - width) * 0.5 - 4.0).max(0.0),
                        ..bounds
                    },
                    font,
                ),
                caption,
                font,
                if chip == format {
                    theme.text
                } else {
                    theme.muted_text
                },
                chip == format,
                g.card,
            );
        }
        self.paint_editor_field(canvas, theme);
        control(canvas, g.copy, focus == ColorFocus::Copy, theme, g.card);
        // Two overlapping sheets; no icon font is needed.
        let side = (g.copy.height * 0.36).max(6.0);
        let tint = if self.color_control_enabled(ColorFocus::Copy) {
            theme.text
        } else {
            theme.muted_text
        };
        for offset in [0.0, side * 0.4] {
            preview_rect_outline(
                canvas,
                Rect {
                    x: g.copy.x + (g.copy.width - side * 1.4) * 0.5 + offset,
                    y: g.copy.y + (g.copy.height - side * 1.4) * 0.5 + offset,
                    width: side,
                    height: side,
                },
                1.5,
                tint,
            );
        }
    }

    fn paint_color_rows(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        let g = self.color_geometry;
        let Some(editor) = &self.color_editor else {
            return;
        };
        let font = (self.font.max(10.0) * 0.8).max(9.0);
        for (row, bounds) in g.rows.iter().flatten() {
            let (row, bounds) = (*row, *bounds);
            // Captions sit beside the first line of a wrapped row.
            let first_line = Rect {
                height: g.swatch_size,
                ..bounds
            };
            let caption = match row {
                SwatchRow::Shades => "Shades",
                SwatchRow::Theme => "Theme",
                SwatchRow::Saved => "Saved",
                SwatchRow::Recent => "Recent",
            };
            label(
                canvas,
                centered_label(first_line, font),
                caption,
                font,
                theme.muted_text,
                false,
                g.card,
            );
            let colors = self.swatch_colors(row);
            for (index, color) in colors.iter().enumerate() {
                let cell = self.swatch_cell(bounds, index);
                color_swatch(canvas, cell, *color, theme, g.card);
                if swatch_selected(*color, &colors, editor) {
                    preview_rounded_outline(canvas, cell, 5.0, 2.0, theme.text);
                }
                if editor.focus == ColorFocus::Swatch(row, index) {
                    preview_rounded_outline(
                        canvas,
                        Rect {
                            x: cell.x - 2.0,
                            y: cell.y - 2.0,
                            width: cell.width + 4.0,
                            height: cell.height + 4.0,
                        },
                        6.0,
                        2.0,
                        theme.outline,
                    );
                }
            }
            if colors.is_empty() {
                let note = match row {
                    SwatchRow::Saved => "Press S to keep a color",
                    SwatchRow::Recent => "Applied colors appear here",
                    _ => "",
                };
                let start = if row == SwatchRow::Saved {
                    self.save_button()
                        .map_or(bounds.x, |button| button.x + button.width + 4.0)
                } else {
                    self.swatch_cell(bounds, 0).x
                };
                let room = Rect {
                    x: start,
                    width: (bounds.x + bounds.width - start).max(0.0),
                    ..first_line
                };
                let note = fitted(canvas, note, font, room.width);
                if room.width > 40.0 {
                    label(
                        canvas,
                        centered_label(room, font),
                        &note,
                        font,
                        theme.muted_text,
                        false,
                        g.card,
                    );
                }
            }
        }
        if let Some(button) = self.save_button() {
            let saved = editor
                .color
                .is_some_and(|color| self.color_favorites.contains(&color));
            control(
                canvas,
                button,
                editor.focus == ColorFocus::Save,
                theme,
                g.card,
            );
            let wide = button.width >= self.font.max(10.0) * 4.5;
            let text = match (wide, saved) {
                (true, true) => "Remove  S",
                (true, false) => "+ Save  S",
                (false, true) => "−",
                (false, false) => "+",
            };
            let width = canvas.text().measure(
                text,
                &DrawOpts {
                    font_size: font,
                    ..DrawOpts::default()
                },
            );
            label(
                canvas,
                centered_label(
                    Rect {
                        x: button.x + ((button.width - width) * 0.5 - 4.0).max(0.0),
                        ..button
                    },
                    font,
                ),
                text,
                font,
                if self.color_control_enabled(ColorFocus::Save) {
                    theme.text
                } else {
                    theme.muted_text
                },
                false,
                g.card,
            );
        }
    }

    /// The name of the swatch under the pointer or the keyboard.
    fn paint_color_tooltip(&self, canvas: &mut impl Canvas, theme: UiTheme) {
        let g = self.color_geometry;
        let Some(editor) = &self.color_editor else {
            return;
        };
        let hovered = self
            .pointer
            .filter(|_| self.color_drag.is_none())
            .and_then(|(x, y)| self.color_target(x, y));
        let Some(focus) = hovered
            .filter(|focus| matches!(focus, ColorFocus::Swatch(..) | ColorFocus::Copy))
            .or(Some(editor.focus))
        else {
            return;
        };
        let (bounds, text) = match focus {
            ColorFocus::Swatch(row, index) => {
                let Some(color) = self.swatch_colors(row).get(index).copied() else {
                    return;
                };
                let Some((_, strip)) =
                    g.rows.iter().flatten().find(|(shown, _)| *shown == row)
                else {
                    return;
                };
                (
                    self.swatch_cell(*strip, index),
                    format!(
                        "{}, {}{}",
                        color::color_name(color),
                        hex_color(color, color[3] != u8::MAX),
                        if row == SwatchRow::Saved {
                            "  (Del removes)"
                        } else {
                            ""
                        }
                    ),
                )
            }
            ColorFocus::Copy => (g.copy, "Copy the color".into()),
            _ => return,
        };
        let font = (self.font.max(10.0) * 0.8).max(9.0);
        let opts = DrawOpts {
            font_size: font,
            ..DrawOpts::default()
        };
        let width = (canvas.text().measure(&text, &opts) + 16.0).min(g.card.width);
        let height = font * 1.45 + 6.0;
        let above = bounds.y - height - 4.0;
        let tip = Rect {
            x: (bounds.x + (bounds.width - width) * 0.5)
                .clamp(g.card.x, (g.card.x + g.card.width - width).max(g.card.x)),
            y: if above >= g.card.y {
                above
            } else {
                bounds.y + bounds.height + 4.0
            },
            width,
            height,
        };
        rounded_fill(canvas, tip, 5.0, theme.outline, g.card);
        rounded_fill(
            canvas,
            Rect {
                x: tip.x + 1.0,
                y: tip.y + 1.0,
                width: tip.width - 2.0,
                height: tip.height - 2.0,
            },
            4.0,
            theme.background,
            g.card,
        );
        let text = fitted(canvas, &text, font, tip.width - 8.0);
        label(
            canvas,
            centered_label(
                Rect {
                    x: tip.x + 4.0,
                    width: tip.width - 8.0,
                    ..tip
                },
                font,
            ),
            &text,
            font,
            theme.text,
            false,
            g.card,
        );
    }

    #[cfg(any(test, feature = "native-gui-test-hooks"))]
    pub(in crate::settings_view) fn color_palette_snapshot(&self) -> serde_json::Value {
        serde_json::json!({
            "focus": self.color_editor.as_ref().map(|e| format!("{:?}", e.focus)),
            "format": self.color_editor.as_ref().map(|e| format!("{:?}", e.format)),
            "controls": self.color_controls().into_iter().map(|(focus, rect)| serde_json::json!({
                "focus": format!("{focus:?}"), "bounds": rect.array(),
                "value": if let ColorFocus::Swatch(row, index) = focus { self.swatch_colors(row).get(index).copied() } else { None },
            })).collect::<Vec<_>>()
        })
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
