//! Shared layout and painting for the settings sheet.
//!
//! Rows, controls and page chrome of every Customizations page come from this
//! module, so spacing, control size and alignment have one owner. Layout
//! functions are pure: they return rectangles and wrapped text. Paint
//! functions draw those rectangles on [`Canvas`], which the real renderer and
//! the test rasters both implement.
use crate::renderer::ui_theme::{color_u8, UiTheme};
use automexia_ui_model::settings::SettingId;
use rio_backend::sugarloaf::{
    text::{DrawOpts, Text},
    Sugarloaf,
};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Rect {
    pub(super) x: f32,
    pub(super) y: f32,
    pub(super) width: f32,
    pub(super) height: f32,
}
impl Rect {
    pub(super) fn array(self) -> [f32; 4] {
        [self.x, self.y, self.width, self.height]
    }
    pub(super) fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
    pub(super) fn intersect(self, other: Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let width = (self.x + self.width).min(other.x + other.width) - x;
        let height = (self.y + self.height).min(other.y + other.height) - y;
        (width > 0.0 && height > 0.0).then_some(Self {
            x,
            y,
            width,
            height,
        })
    }
}
#[derive(Clone, Debug)]
pub(super) struct Row {
    pub(super) id: SettingId,
    pub(super) section: Option<(&'static str, Rect)>,
    pub(super) bounds: Rect,
    pub(super) control: Rect,
    pub(super) label: Rect,
    pub(super) help: Rect,
    pub(super) ownership: Rect,
    pub(super) ownership_lines: usize,
    pub(super) navigation: bool,
    pub(super) lines: Vec<String>,
    pub(super) label_lines: usize,
    pub(super) help_line: f32,
    pub(super) value_lines: Vec<String>,
}
pub(super) fn numeric_zones(bounds: Rect, _font: f32) -> (Rect, Rect, Rect) {
    let button = bounds.width * 0.25;
    (
        Rect {
            width: button,
            ..bounds
        },
        Rect {
            x: bounds.x + button,
            width: (bounds.width - button * 2.0).max(0.0),
            ..bounds
        },
        Rect {
            x: bounds.x + bounds.width - button,
            width: button,
            ..bounds
        },
    )
}
pub(super) trait Canvas {
    fn text(&mut self) -> &mut Text;
    fn rect(&mut self, bounds: [f32; 4], color: [f32; 4]);
    fn rounded_rect(&mut self, bounds: [f32; 4], radius: f32, color: [f32; 4]);
    fn polygon(&mut self, points: &[(f32, f32)], color: [f32; 4]);
    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: [f32; 4]);
    fn arc(
        &mut self,
        center: (f32, f32),
        radius: f32,
        angles: (f32, f32),
        width: f32,
        color: [f32; 4],
    );
}
impl Canvas for Sugarloaf<'_> {
    fn text(&mut self) -> &mut Text {
        self.text_mut()
    }
    fn rect(&mut self, [x, y, width, height]: [f32; 4], color: [f32; 4]) {
        Sugarloaf::rect(self, None, x, y, width, height, color, 0.0, 30);
    }
    fn rounded_rect(
        &mut self,
        [x, y, width, height]: [f32; 4],
        radius: f32,
        color: [f32; 4],
    ) {
        Sugarloaf::rounded_rect(self, None, x, y, width, height, color, 0.0, radius, 30);
    }
    fn polygon(&mut self, points: &[(f32, f32)], color: [f32; 4]) {
        Sugarloaf::polygon_with_order(self, points, 0.0, color, 30);
    }
    fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: [f32; 4]) {
        Sugarloaf::line(self, from.0, from.1, to.0, to.1, width, 0.0, color, 30);
    }
    fn arc(
        &mut self,
        center: (f32, f32),
        radius: f32,
        angles: (f32, f32),
        width: f32,
        color: [f32; 4],
    ) {
        Sugarloaf::arc(
            self, center.0, center.1, radius, angles.0, angles.1, width, 0.0, color,
        );
    }
}
pub(super) fn color_swatch(
    canvas: &mut impl Canvas,
    bounds: Rect,
    color: [u8; 4],
    theme: UiTheme,
    clip: Rect,
) {
    control(canvas, bounds, false, theme, clip);
    let inner = Rect {
        x: bounds.x + 2.0,
        y: bounds.y + 2.0,
        width: (bounds.width - 4.0).max(0.0),
        height: (bounds.height - 4.0).max(0.0),
    };
    for y in 0..2 {
        for x in 0..2 {
            rect(
                canvas,
                Rect {
                    x: inner.x + inner.width * x as f32 * 0.5,
                    y: inner.y + inner.height * y as f32 * 0.5,
                    width: inner.width * 0.5,
                    height: inner.height * 0.5,
                },
                if (x + y) % 2 == 0 {
                    [0.75, 0.75, 0.75, 1.0]
                } else {
                    [0.3, 0.3, 0.3, 1.0]
                },
                clip,
            );
        }
    }
    rect(
        canvas,
        inner,
        color.map(|channel| f32::from(channel) / 255.0),
        clip,
    );
}
pub(super) fn wrapped(
    value: &str,
    width: f32,
    text: &mut Text,
    opts: &DrawOpts,
) -> Vec<String> {
    let mut result = Vec::new();
    let mut line = String::new();
    for word in value.split_inclusive(char::is_whitespace) {
        let mut next = line.clone();
        next.push_str(word);
        if text.measure(&next, opts) <= width {
            line = next;
            continue;
        }
        if !line.trim_end().is_empty() {
            result.push(line.trim_end().to_owned());
        }
        line.clear();
        let word = word.trim_start();
        if text.measure(word, opts) <= width {
            line = word.into();
            continue;
        }
        for grapheme in word.graphemes(true) {
            let mut next = line.clone();
            next.push_str(grapheme);
            if !line.is_empty() && text.measure(&next, opts) > width {
                result.push(line);
                line = grapheme.into();
            } else {
                line = next;
            }
        }
    }
    if !line.trim_end().is_empty() {
        result.push(line.trim_end().to_owned());
    }
    result
}
pub(super) fn rect(canvas: &mut impl Canvas, bounds: Rect, color: [f32; 4], clip: Rect) {
    if let Some(bounds) = bounds.intersect(clip) {
        canvas.rect(bounds.array(), color);
    }
}
pub(super) fn rounded_fill(
    canvas: &mut impl Canvas,
    bounds: Rect,
    radius: f32,
    color: [f32; 4],
    clip: Rect,
) {
    if let Some(visible) = bounds.intersect(clip) {
        // Subtracting intersected edges can change a fully contained f32 width
        // by one ULP. Test containment directly so fractional DPI stays rounded.
        if bounds.x >= clip.x
            && bounds.y >= clip.y
            && bounds.x + bounds.width <= clip.x + clip.width
            && bounds.y + bounds.height <= clip.y + clip.height
        {
            canvas.rounded_rect(
                bounds.array(),
                radius.min(bounds.height * 0.5).min(bounds.width * 0.5),
                color,
            );
        } else {
            // Canvas rounded primitives have no scissor. Keep a partially
            // scrolled control inside its panel instead of leaking its corners.
            canvas.rect(visible.array(), color);
        }
    }
}
pub(super) fn rounded_surface(
    canvas: &mut impl Canvas,
    bounds: Rect,
    color: [f32; 4],
    clip: Rect,
) {
    rounded_fill(
        canvas,
        bounds,
        crate::renderer::ui_theme::CONTROL_RADIUS,
        color,
        clip,
    );
}
pub(super) fn centered_label(bounds: Rect, font: f32) -> Rect {
    Rect {
        y: bounds.y + ((bounds.height - font * 1.45) * 0.5).max(0.0),
        height: (font * 1.45).min(bounds.height),
        ..bounds
    }
}
pub(super) fn control(
    canvas: &mut impl Canvas,
    bounds: Rect,
    focused: bool,
    theme: UiTheme,
    clip: Rect,
) {
    rounded_surface(
        canvas,
        bounds,
        if focused { theme.outline } else { theme.raised },
        clip,
    );
    let border = if focused { 2.0 } else { 1.0 };
    rounded_fill(
        canvas,
        Rect {
            x: bounds.x + border,
            y: bounds.y + border,
            width: (bounds.width - 2.0 * border).max(0.0),
            height: (bounds.height - 2.0 * border).max(0.0),
        },
        crate::renderer::ui_theme::CONTROL_RADIUS - border,
        theme.background,
        clip,
    );
}
pub(super) fn hint_accent(theme: UiTheme, color: [f32; 4]) -> [f32; 4] {
    automexia_ui_model::ensure_contrast(
        color,
        theme.raised,
        automexia_ui_model::MIN_TEXT_CONTRAST + 0.1,
    )
}
pub(super) fn action_button(
    canvas: &mut impl Canvas,
    bounds: Rect,
    text: (&str, &str),
    font: f32,
    state: (bool, bool),
    theme: UiTheme,
    clip: Rect,
) {
    control(canvas, bounds, state.0, theme, clip);
    let font = font * 0.9;
    let opts = DrawOpts {
        font_size: font * 0.8,
        bold: true,
        ..DrawOpts::default()
    };
    let key_width = canvas.text().measure(text.1, &opts) + 12.0;
    let caption_width = (bounds.width - key_width - 20.0).max(0.0);
    let mut caption = text.0;
    let caption_opts = DrawOpts {
        font_size: font,
        ..DrawOpts::default()
    };
    if canvas.text().measure(caption, &caption_opts) + 8.0 > caption_width {
        caption = match caption {
            "Reset all" | "Reset default" | "Reset to inherit" | "Reset tag"
            | "Reset colors" => "Reset",
            "Export patch" => "Export",
            "Restore saved" => "Restore",
            other => other,
        };
    }
    let measured = canvas.text().measure(caption, &caption_opts) + 8.0;
    let caption_font = (font * (caption_width / measured).min(1.0))
        .max(9.0)
        .min(font);
    label(
        canvas,
        centered_label(
            Rect {
                x: bounds.x + 6.0,
                width: caption_width,
                ..bounds
            },
            caption_font,
        ),
        caption,
        caption_font,
        if state.1 {
            theme.text
        } else {
            theme.muted_text
        },
        false,
        clip,
    );
    let key = Rect {
        x: bounds.x + (bounds.width - key_width - 7.0).max(0.0),
        y: bounds.y + (bounds.height - font * 1.4) * 0.5,
        width: key_width.min(bounds.width),
        height: font * 1.4,
    };
    rounded_fill(
        canvas,
        key,
        crate::renderer::ui_theme::KEYCAP_RADIUS,
        theme.surface,
        clip,
    );
    label(
        canvas,
        centered_label(key, font * 0.8),
        text.1,
        font * 0.8,
        if state.1 {
            hint_accent(theme, theme.accent)
        } else {
            theme.muted_text
        },
        true,
        clip,
    );
}
// Only call with UI-owned hints; save errors and other feedback stay ordinary text.
pub(super) fn shortcut_hint(
    canvas: &mut impl Canvas,
    bounds: Rect,
    value: &str,
    font: f32,
    theme: UiTheme,
    clip: Rect,
) {
    if let Some(bounds) = bounds.intersect(clip) {
        crate::renderer::ui_theme::draw_shortcut_hint(
            canvas.text(),
            [
                bounds.x + 4.0,
                bounds.y + 2.0,
                (bounds.width - 4.0).max(0.0),
                (bounds.height - 2.0).max(0.0),
            ],
            value,
            font,
            theme,
        );
    }
}
pub(super) fn label(
    canvas: &mut impl Canvas,
    bounds: Rect,
    value: &str,
    font: f32,
    color: [f32; 4],
    bold: bool,
    clip: Rect,
) {
    if let Some(clip) = bounds.intersect(clip) {
        let opts = DrawOpts {
            font_size: font,
            color: color_u8(color),
            bold,
            ..DrawOpts::default()
        };
        canvas.text().draw_clipped(
            bounds.x + 4.0,
            bounds.y + 2.0,
            value,
            &opts,
            clip.array(),
        );
    }
}
