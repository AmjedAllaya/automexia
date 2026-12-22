//! Plain text settings in the shared modal card: their copy, drawing and rules.
use super::*;

/// Accepts bounded text without control or bidirectional override characters.
pub(super) fn safe_editor_text(value: &str, max_bytes: usize, allow_empty: bool) -> bool {
    value.len() <= max_bytes
        && (allow_empty || !value.trim().is_empty())
        && !value.chars().any(|ch| {
            ch.is_control()
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        })
}

impl SettingsView {
    pub(super) fn paint_text_editor(&mut self, canvas: &mut impl Canvas, theme: UiTheme) {
        if !self.paint_editor_card(canvas, theme, "Edit text") {
            return;
        }
        let Some(editor) = &self.color_editor else {
            return;
        };
        let Some((max_bytes, allow_empty)) = editor.text_limits else {
            return;
        };
        let g = self.color_geometry;
        let font = self.font.max(10.0);
        let ready = editor_value(editor).is_some();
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
        let prompt = if allow_empty {
            "Optional text."
        } else {
            "Enter text."
        };
        let limits = format!("{prompt} Up to {max_bytes} UTF-8 bytes.");
        let help = if let Some(feedback) = editor.feedback.as_deref() {
            feedback
        } else if ready {
            &limits
        } else {
            "Text is too long or contains a control character. Apply unavailable."
        };
        self.paint_editor_help(canvas, theme, help);
        self.paint_editor_buttons(canvas, theme, ready);
    }

    /// What a screen reader hears while a text setting is being edited.
    pub(super) fn text_editor_summary(&self, editor: &ColorEditor, name: &str) -> String {
        if editor.id.as_str().starts_with("configuration.") {
            return format!("Edit TOML patch. {name}. Draft: {}. Enter exports a validated patch to the clipboard. Merge it in config.toml; no file is changed automatically. Tab: controls. Escape: cancel.", editor.draft);
        }
        let state = if editor_value(editor).is_some() {
            "Ready to apply"
        } else {
            "Invalid text; Apply unavailable"
        };
        format!("Edit text. {name}. Draft: {}. {state}. Tab changes focus between text, Apply, Cancel and Reset. Escape cancels the draft.", editor.draft)
    }
}
