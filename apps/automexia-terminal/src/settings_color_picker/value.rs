//! The draft color and the text the value field shows for it.
use super::*;

/// Longest draft the field holds.
pub(in crate::settings_view) fn draft_limit(editor: &ColorEditor) -> usize {
    match editor.text_limits {
        Some((max, _)) => max,
        None if editor.format == ValueFormat::Hex => MAX_COLOR_BYTES,
        None => color::MAX_COLOR_EXPRESSION_BYTES,
    }
}

/// Characters the field may receive. Only `rgb()` and `hsl()` use spaces.
pub(in crate::settings_view) fn draft_accepts(editor: &ColorEditor, text: &str) -> bool {
    let max = draft_limit(editor);
    if editor.text_limits.is_some() {
        return safe_editor_text(text, max, true);
    }
    let spaces = editor.format != ValueFormat::Hex;
    text.len() <= max
        && text
            .bytes()
            .all(|byte| byte.is_ascii_graphic() || (spaces && byte == b' '))
}

/// A color written in one of the three notations, readable by paste again.
pub(in crate::settings_view) fn format_color(
    [red, green, blue, alpha]: [u8; 4],
    format: ValueFormat,
    with_alpha: bool,
) -> String {
    let translucent = with_alpha && alpha != u8::MAX;
    let opacity = f32::from(alpha) / 255.0;
    match format {
        ValueFormat::Hex => hex_color([red, green, blue, alpha], with_alpha),
        ValueFormat::Rgb if translucent => {
            format!("rgba({red}, {green}, {blue}, {opacity:.3})")
        }
        ValueFormat::Rgb => format!("rgb({red}, {green}, {blue})"),
        ValueFormat::Hsl => {
            let hsl = color::Hsl::from_rgb([red, green, blue]);
            let (hue, saturation, lightness) =
                (hsl.hue, hsl.saturation * 100.0, hsl.lightness * 100.0);
            if translucent {
                format!("hsla({hue:.1}, {saturation:.1}%, {lightness:.1}%, {opacity:.3})")
            } else {
                format!("hsl({hue:.1}, {saturation:.1}%, {lightness:.1}%)")
            }
        }
    }
}

/// The color a typed draft spells. Hex stays strict, so `#F80` is not applied
/// while the sixth digit is still being typed.
pub(super) fn read_draft(
    draft: &str,
    format: ValueFormat,
    alpha: bool,
) -> Option<[u8; 4]> {
    match format {
        ValueFormat::Hex => parse_color(draft, alpha),
        ValueFormat::Rgb | ValueFormat::Hsl => color::parse_color_expression(draft)
            .filter(|color| alpha || color[3] == u8::MAX),
    }
}

/// The picker position for `color`, keeping what the bytes cannot express:
/// the hue of a gray, and the hue and saturation of black.
pub(super) fn synced_hsv(previous: Hsv, color: [u8; 4]) -> Hsv {
    let rgb = [color[0], color[1], color[2]];
    if previous.to_rgb() == rgb {
        return previous;
    }
    let mut next = Hsv::from_rgb(rgb);
    if next.value == 0.0 {
        next.saturation = previous.saturation;
    }
    if next.saturation == 0.0 || next.value == 0.0 {
        next.hue = previous.hue;
    }
    next
}

impl ColorEditor {
    /// Replaces the draft with a color chosen outside the value field.
    pub(super) fn show_color(&mut self, color: [u8; 4]) {
        self.draft = format_color(color, self.format, self.alpha);
        self.caret = self.draft.len();
        self.anchor = None;
        self.color = Some(color);
        self.last_valid_color = Some(color);
        self.feedback = None;
    }

    /// Reads the color back after the field was edited.
    pub(super) fn read_field(&mut self) {
        if self.text_limits.is_some() {
            return;
        }
        self.color = read_draft(&self.draft, self.format, self.alpha);
        if let Some(color) = self.color {
            self.last_valid_color = Some(color);
            self.hsv = synced_hsv(self.hsv, color);
        }
    }
}
