//! The field, buttons and compact card shared by the color picker and the
//! plain text editor.
use super::*;

impl SettingsView {
    /// Card, title, setting name and the editable field with its selection and
    /// caret. Returns `false` when there is nothing to edit.
    pub(super) fn paint_editor_card(
        &mut self,
        canvas: &mut impl Canvas,
        theme: UiTheme,
        title: &str,
    ) -> bool {
        let Some(editor) = &self.color_editor else {
            return false;
        };
        let Some(entry) = self
            .catalog
            .as_ref()
            .and_then(|catalog| catalog.get(&editor.id))
        else {
            return false;
        };
        let g = self.color_geometry;
        let viewport = self.geometry.viewport;
        let font = self.font.max(10.0);
        let line = font * 1.45;
        rounded_surface(canvas, g.card, theme.surface, viewport);
        label(canvas, g.title, title, font, theme.text, true, g.card);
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
        self.paint_editor_field(canvas, theme);
        true
    }

    /// The editable field with its selection, caret and input-method text.
    pub(super) fn paint_editor_field(
        &mut self,
        canvas: &mut impl Canvas,
        theme: UiTheme,
    ) {
        let Some(editor) = &self.color_editor else {
            return;
        };
        let g = self.color_geometry;
        let font = self.font.max(10.0);
        let opts = DrawOpts {
            font_size: font,
            color: color_u8(theme.text),
            ..DrawOpts::default()
        };
        control(
            canvas,
            g.input,
            editor.focus == ColorFocus::Value,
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
        if editor.focus == ColorFocus::Value && self.preedit.is_empty() {
            rect(canvas, self.caret_rect, theme.outline, g.input);
        }
        self.color_caret_stops.clear();
        let start = g.input.x + 8.0 - shift;
        for (index, _) in editor
            .draft
            .grapheme_indices(true)
            .chain([(editor.draft.len(), "")])
        {
            let width = canvas.text().measure(&editor.draft[..index], &opts);
            self.color_caret_stops.push((index, start + width));
        }
    }

    /// Up to two lines of guidance under the field.
    pub(super) fn paint_editor_help(
        &self,
        canvas: &mut impl Canvas,
        theme: UiTheme,
        help: &str,
    ) {
        let g = self.color_geometry;
        let font = self.font.max(10.0);
        let line = font * 1.45;
        let opts = DrawOpts {
            font_size: font,
            color: color_u8(theme.text),
            ..DrawOpts::default()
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
    }

    /// Apply, Cancel and Reset with their keys.
    pub(super) fn paint_editor_buttons(
        &self,
        canvas: &mut impl Canvas,
        theme: UiTheme,
        ready: bool,
    ) {
        let Some(editor) = &self.color_editor else {
            return;
        };
        let g = self.color_geometry;
        let font = self.font.max(10.0);
        // In a text field "A" is a letter, so the color picker names Enter.
        let apply_key = if editor.text_limits.is_some() {
            "A"
        } else {
            "Enter"
        };
        for (bounds, focus, caption, key) in [
            (
                g.apply,
                ColorFocus::Apply,
                if editor.id.as_str().starts_with("configuration.") {
                    "Export patch"
                } else {
                    "Apply"
                },
                apply_key,
            ),
            (g.cancel, ColorFocus::Cancel, "Cancel", "Esc"),
            (g.reset, ColorFocus::Reset, "Reset", "R"),
        ] {
            action_button(
                canvas,
                bounds,
                (caption, key),
                font,
                (editor.focus == focus, focus != ColorFocus::Apply || ready),
                theme,
                g.card,
            );
        }
    }
}
