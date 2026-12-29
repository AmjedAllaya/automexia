//! Shared layout and painting for the settings sheet.
//!
//! Rows, controls and page chrome of every Customizations page come from this
//! module, so spacing, control size and alignment have one owner. Layout
//! functions are pure: they return rectangles and wrapped text. Paint
//! functions draw those rectangles on [`Canvas`], which the real renderer and
//! the test rasters both implement.
use crate::renderer::ui_theme::{color_u8, UiTheme};
use automexia_ui_model::settings::{
    ChangeScope, SettingDescriptor, SettingId, SettingKind, SettingOwner, ValueOrigin,
};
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
    /// Caption size relative to the interface font; below 1.0 when a long value
    /// was shrunk to fit its control instead of wrapping.
    pub(super) value_scale: f32,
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
/// The card behind every Settings screen, framed like the command menu's card.
pub(super) fn card_surface(
    canvas: &mut impl Canvas,
    card: Rect,
    theme: UiTheme,
    clip: Rect,
) {
    use crate::renderer::ui_theme::CARD_RADIUS;
    rounded_fill(canvas, card, CARD_RADIUS, theme.border, clip);
    let inner = Rect {
        x: card.x + 1.0,
        y: card.y + 1.0,
        width: (card.width - 2.0).max(0.0),
        height: (card.height - 2.0).max(0.0),
    };
    rounded_fill(canvas, inner, CARD_RADIUS - 1.0, theme.surface, clip);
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
    // A button with no shortcut centres its caption across the whole button.
    let has_key = !text.1.is_empty();
    let key_width = if has_key {
        canvas.text().measure(text.1, &opts) + 12.0
    } else {
        0.0
    };
    let caption_width =
        (bounds.width - key_width - if has_key { 20.0 } else { 12.0 }).max(0.0);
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
    if !has_key {
        return;
    }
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
/// Opacity for a line the viewport cuts through: 1.0 when fully visible, and
/// falling off with the hidden part so a scrolled list ends in a soft edge.
pub(super) fn edge_fade(bounds: Rect, clip: Rect) -> f32 {
    let shown = bounds
        .intersect(clip)
        .map_or(0.0, |visible| visible.height / bounds.height.max(1.0))
        .clamp(0.0, 1.0);
    if shown >= 0.999 {
        1.0
    } else {
        shown * shown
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
        // A line the viewport cuts through fades with what is hidden, so a
        // scrolled list ends in a soft edge instead of half a line of text.
        let color = [
            color[0],
            color[1],
            color[2],
            color[3] * edge_fade(bounds, clip),
        ];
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

/// Spacing, type and control sizes for one layout pass. Every row and control
/// derives from the interface font and the card width, so nothing is sized
/// against a machine or a fixed window.
#[derive(Clone, Copy, Debug)]
pub(super) struct Metrics {
    pub(super) font: f32,
    pub(super) line: f32,
    pub(super) help_font: f32,
    pub(super) help_line: f32,
    pub(super) pad: f32,
    pub(super) control_height: f32,
}
impl Metrics {
    pub(super) fn new(font: f32, card_width: f32) -> Self {
        let font = font.max(10.0);
        let line = font * 1.45;
        let help_font = (font * 0.76).max(9.0);
        Self {
            font,
            line,
            help_font,
            help_line: help_font * 1.35,
            pad: 12.0_f32.min(card_width * 0.1),
            control_height: (line + 8.0).max(32.0),
        }
    }
    /// One chevron or step zone at the end of a select or stepper.
    pub(super) fn zone(self) -> f32 {
        self.font
    }
    pub(super) fn text_options(self) -> DrawOpts {
        DrawOpts {
            font_size: self.font,
            ..DrawOpts::default()
        }
    }
    pub(super) fn help_options(self) -> DrawOpts {
        DrawOpts {
            font_size: self.help_font,
            ..DrawOpts::default()
        }
    }
}

/// How a setting is edited. Every style shares one control height, frame and
/// focus outline; only the contents differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ControlStyle {
    Toggle,
    Select,
    Stepper,
    Color,
    Text,
    Button,
}
impl ControlStyle {
    pub(super) fn of(entry: &SettingDescriptor) -> Self {
        match &entry.kind {
            SettingKind::Boolean => Self::Toggle,
            SettingKind::Choice { .. } => Self::Select,
            SettingKind::Number { .. } | SettingKind::ContinuousNumber { .. } => {
                Self::Stepper
            }
            SettingKind::Color { .. } => Self::Color,
            SettingKind::Text { .. } => Self::Text,
            SettingKind::Action => Self::Button,
        }
    }
}

/// Width of the one control column shared by every row of a page. It depends
/// only on the kinds and option labels of the page's settings, never on their
/// current values, so cycling a choice never moves the other controls. Kinds
/// that cannot wrap (switch, stepper, color, button) set the floor; free text
/// and choice labels may take more, up to half of the row.
pub(super) fn control_column<'a>(
    text: &mut Text,
    m: &Metrics,
    entries: impl Iterator<Item = &'a SettingDescriptor>,
    row_width: f32,
) -> f32 {
    let opts = m.text_options();
    let mut required = m.font * 9.0;
    let mut preferred = 0.0_f32;
    for entry in entries {
        match &entry.kind {
            SettingKind::Boolean => required = required.max(m.font * 5.2 + 16.0),
            SettingKind::Number { .. } | SettingKind::ContinuousNumber { .. } => {
                required = required.max(m.font * 10.0)
            }
            SettingKind::Color { alpha } => {
                let sample = if *alpha { "#00000000" } else { "#000000" };
                required =
                    required.max(text.measure(sample, &opts) + m.line + m.pad + 12.0)
            }
            SettingKind::Choice { options } => {
                let widest = options
                    .iter()
                    .map(|option| text.measure(&option.label, &opts))
                    .fold(0.0_f32, f32::max);
                preferred = preferred.max(widest + 2.0 * m.zone() + 8.0)
            }
            SettingKind::Text { .. } => preferred = preferred.max(m.font * 12.0),
            SettingKind::Action => required = required.max(m.font * 7.0),
        }
    }
    // Long choice labels and free text may widen the column, but never take
    // more than about two fifths of the row; the caption shrinks to fit.
    let preferred_cap = (row_width * 0.45).min(m.font * 15.0);
    required.max(preferred.min(preferred_cap))
}

/// The smallest caption size relative to the interface font before a long
/// value wraps instead of shrinking.
const MIN_CAPTION_SCALE: f32 = 0.8;

/// Fit a control caption into `width`: unchanged if it fits, shrunk down to
/// [`MIN_CAPTION_SCALE`] if that is enough, otherwise wrapped at that size.
fn fit_caption(
    text: &mut Text,
    opts: &DrawOpts,
    caption: &str,
    width: f32,
) -> (Vec<String>, f32) {
    if text.measure(caption, opts) <= width {
        return (vec![caption.to_owned()], 1.0);
    }
    // Glyph advances round with the size, so step down until it really fits.
    let mut scale = 1.0_f32;
    while scale > MIN_CAPTION_SCALE {
        scale = (scale * 0.96).max(MIN_CAPTION_SCALE);
        let shrunk = DrawOpts {
            font_size: opts.font_size * scale,
            ..*opts
        };
        if text.measure(caption, &shrunk) <= width {
            break;
        }
    }
    let shrunk = DrawOpts {
        font_size: opts.font_size * scale,
        ..*opts
    };
    (wrapped(caption, width, text, &shrunk), scale)
}

/// Keep untrusted extension prose compact in the sheet while retaining the
/// complete descriptor for search and accessibility. Availability reasons are
/// laid out separately and never clipped by this helper.
pub(super) fn visual_description_lines(
    entry: &SettingDescriptor,
    width: f32,
    text: &mut Text,
    opts: &DrawOpts,
) -> Vec<String> {
    let is_extension = matches!(&entry.owner, SettingOwner::Extension(_));
    let mut lines = wrapped(&entry.description, width, text, opts);
    if is_extension && lines.len() > 2 {
        lines.truncate(2);
        if let Some(last) = lines.last_mut() {
            while !last.is_empty() && text.measure(&format!("{last}…"), opts) > width {
                let end = last
                    .grapheme_indices(true)
                    .next_back()
                    .map_or(0, |(start, _)| start);
                last.truncate(end);
            }
            if text.measure("…", opts) <= width {
                last.push('…');
            }
        }
    }
    lines
}

/// Everything the row layout needs to know about one setting.
pub(super) struct RowInput<'a> {
    pub(super) entry: &'a SettingDescriptor,
    /// Text painted inside the control. The accessible value is separate.
    pub(super) caption: &'a str,
    /// A navigation row opens a page and shows a trailing chevron.
    pub(super) navigation: bool,
    pub(super) column: f32,
}

/// Lay out one row: label and help on the left, the control in the shared
/// column on the right, and the origin and scope on one meta line under the
/// help. A row that cannot keep a readable text column stacks the control
/// under its label instead (label, control, meta, help).
pub(super) fn layout_row(
    text: &mut Text,
    m: &Metrics,
    body: Rect,
    top: f32,
    input: &RowInput<'_>,
) -> Row {
    let entry = input.entry;
    let opts = m.text_options();
    let help_opts = m.help_options();
    let navigation = input.navigation;
    let style = ControlStyle::of(entry);
    let width = (body.width - 2.0 * m.pad).max(1.0);
    let desired = if navigation { 36.0 } else { input.column };
    let inline = navigation || width - desired - m.pad >= m.font * 8.0;
    let control_width = if inline { desired.min(width) } else { width };
    let text_width = if inline {
        (width - control_width - m.pad).max(1.0)
    } else {
        width
    };
    let label_opts = DrawOpts {
        bold: navigation,
        ..opts
    };
    let mut lines = wrapped(&entry.label, text_width - 8.0, text, &label_opts);
    let label_lines = lines.len();
    lines.extend(visual_description_lines(
        entry,
        text_width - 8.0,
        text,
        &help_opts,
    ));
    if let Some(reason) = entry.availability.reason() {
        lines.extend(wrapped(reason, text_width - 8.0, text, &help_opts));
    }
    let value_width = match style {
        ControlStyle::Color => control_width - m.line - m.pad - 8.0,
        ControlStyle::Toggle => control_width - 40.0,
        ControlStyle::Select => control_width - 2.0 * m.zone() - 8.0,
        ControlStyle::Stepper => control_width * 0.5 - 8.0,
        ControlStyle::Text | ControlStyle::Button => control_width - 16.0,
    }
    .max(1.0);
    let (value_lines, value_scale) = match style {
        ControlStyle::Select | ControlStyle::Text | ControlStyle::Button => {
            fit_caption(text, &opts, input.caption, value_width)
        }
        _ => (wrapped(input.caption, value_width, text, &opts), 1.0),
    };
    let control_height =
        (value_lines.len().max(1) as f32 * m.line + 8.0).max(m.control_height);
    let help_count = lines.len().saturating_sub(label_lines);
    let meta_lines = if matches!(entry.kind, SettingKind::Action)
        && entry.scope != ChangeScope::ConfigOnly
    {
        Vec::new()
    } else {
        wrapped(&meta_text(entry), text_width - 8.0, text, &help_opts)
    };
    let meta_count = meta_lines.len();
    lines.extend(meta_lines);
    let label_height = label_lines as f32 * m.line;
    let help_height = help_count as f32 * m.help_line;
    let meta_height = meta_count as f32 * m.help_line;
    let meta_gap = if meta_count == 0 { 0.0 } else { 4.0 };
    let block_height = if inline {
        let meta_extra = if meta_count == 0 {
            0.0
        } else {
            2.0 + meta_height
        };
        (label_height + 4.0 + help_height + meta_extra).max(control_height)
    } else {
        // Keep the input and its origin ahead of secondary prose.
        label_height + m.pad + control_height + meta_gap + meta_height + 4.0 + help_height
    };
    let height = block_height + m.pad * 2.0;
    let text_x = body.x + m.pad;
    let (control, help, ownership) = if inline {
        let help_y = top + m.pad + label_height + 4.0;
        (
            Rect {
                x: body.x + body.width - m.pad - control_width,
                y: top + m.pad,
                width: control_width,
                height: control_height,
            },
            Rect {
                x: text_x,
                y: help_y,
                width: text_width,
                height: help_height,
            },
            Rect {
                x: text_x,
                y: help_y + help_height + 2.0,
                width: text_width,
                height: meta_height,
            },
        )
    } else {
        let control_y = top + m.pad * 2.0 + label_height;
        let meta_y = control_y + control_height + 4.0;
        (
            Rect {
                x: text_x,
                y: control_y,
                width: control_width,
                height: control_height,
            },
            Rect {
                x: text_x,
                y: meta_y + meta_height + meta_gap,
                width: text_width,
                height: help_height,
            },
            Rect {
                x: text_x,
                y: meta_y,
                width: text_width,
                height: meta_height,
            },
        )
    };
    Row {
        id: entry.id.clone(),
        section: None,
        bounds: Rect {
            x: body.x,
            y: top,
            width: body.width,
            height,
        },
        control,
        label: Rect {
            x: text_x,
            y: top + m.pad,
            width: text_width,
            height: label_height,
        },
        help,
        ownership,
        ownership_lines: meta_count,
        navigation,
        lines,
        label_lines,
        value_lines,
        value_scale,
        help_line: m.help_line,
    }
}

/// "Origin · scope", for example "UI override · Live". The words come from the
/// catalogue, so the painted line and the accessible summary agree.
pub(super) fn meta_text(entry: &SettingDescriptor) -> String {
    format!("{} · {}", entry.origin.label(), entry.scope.compact_label())
}

/// Paint a row's label, help and meta lines.
pub(super) fn paint_row_text(
    canvas: &mut impl Canvas,
    theme: UiTheme,
    m: &Metrics,
    row: &Row,
    origin: ValueOrigin,
    clip: Rect,
) {
    let ownership_start = row.lines.len() - row.ownership_lines;
    for (index, value) in row.lines.iter().enumerate() {
        let heading = index < row.label_lines;
        let meta = index >= ownership_start;
        let area = if heading {
            row.label
        } else if meta {
            row.ownership
        } else {
            row.help
        };
        let bounds = if heading {
            Rect {
                y: area.y + index as f32 * m.line,
                height: m.line,
                ..area
            }
        } else {
            let start = if meta {
                ownership_start
            } else {
                row.label_lines
            };
            Rect {
                y: area.y + (index - start) as f32 * row.help_line,
                height: row.help_line,
                ..area
            }
        };
        // A value you changed reads in the accent colour; inherited and
        // default values stay muted. The words are identical either way.
        let color = if heading {
            theme.text
        } else if meta && origin == ValueOrigin::User {
            hint_accent(theme, theme.accent)
        } else {
            theme.muted_text
        };
        label(
            canvas,
            bounds,
            value,
            if heading { m.font } else { m.help_font },
            color,
            heading && row.navigation,
            clip,
        );
    }
}

/// A chevron drawn from two strokes, so it needs no glyph from the font.
pub(super) fn paint_chevron(
    canvas: &mut impl Canvas,
    center: (f32, f32),
    size: f32,
    pointing_right: bool,
    color: [f32; 4],
    clip: Rect,
) {
    let half = size * 0.5;
    // Strokes have no scissor, so draw a chevron only when it is fully visible.
    if center.0 - half < clip.x
        || center.1 - half < clip.y
        || center.0 + half > clip.x + clip.width
        || center.1 + half > clip.y + clip.height
    {
        return;
    }
    let reach = half * 0.55;
    let (tip, tail) = if pointing_right {
        (center.0 + reach, center.0 - reach)
    } else {
        (center.0 - reach, center.0 + reach)
    };
    canvas.line((tail, center.1 - half), (tip, center.1), 1.6, color);
    canvas.line((tip, center.1), (tail, center.1 + half), 1.6, color);
}

/// `value` cut to at most `max_chars` characters with an ellipsis, on a
/// character boundary, so a long query never stretches a message.
pub(super) fn abbreviated(value: &str, max_chars: usize) -> String {
    if value.chars().count() <= max_chars {
        return value.to_string();
    }
    let mut cut: String = value.chars().take(max_chars.saturating_sub(1)).collect();
    cut.push('\u{2026}');
    cut
}

/// A magnifier drawn from strokes, so the search field needs no icon glyph.
pub(super) fn paint_search_icon(
    canvas: &mut impl Canvas,
    bounds: Rect,
    color: [f32; 4],
    clip: Rect,
) {
    // Strokes have no scissor, so draw the icon only when it is fully visible.
    if bounds.width <= 0.0
        || bounds.height <= 0.0
        || bounds.x < clip.x
        || bounds.y < clip.y
        || bounds.x + bounds.width > clip.x + clip.width
        || bounds.y + bounds.height > clip.y + clip.height
    {
        return;
    }
    let size = bounds.width.min(bounds.height);
    let radius = size * 0.3;
    let center = (
        bounds.x + bounds.width * 0.5 - size * 0.1,
        bounds.y + bounds.height * 0.5 - size * 0.1,
    );
    const SEGMENTS: usize = 12;
    let point = |step: usize| {
        let angle = step as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        (
            center.0 + radius * angle.cos(),
            center.1 + radius * angle.sin(),
        )
    };
    for step in 0..SEGMENTS {
        canvas.line(point(step), point(step + 1), 1.4, color);
    }
    let edge = radius * std::f32::consts::FRAC_1_SQRT_2;
    let handle = size * 0.28;
    canvas.line(
        (center.0 + edge, center.1 + edge),
        (center.0 + edge + handle, center.1 + edge + handle),
        1.8,
        color,
    );
}

/// A calm message for a list with nothing to show: a headline and one line
/// that says what to do next, centred in the list area and wrapped to fit.
pub(super) fn paint_empty_state(
    canvas: &mut impl Canvas,
    theme: UiTheme,
    m: &Metrics,
    body: Rect,
    headline: &str,
    detail: &str,
    clip: Rect,
) {
    let width = (body.width - 2.0 * m.pad).max(0.0);
    let headline_opts = DrawOpts {
        color: color_u8(theme.text),
        bold: true,
        ..m.text_options()
    };
    let detail_opts = DrawOpts {
        color: color_u8(theme.muted_text),
        ..m.help_options()
    };
    let mut lines: Vec<(String, bool)> =
        wrapped(headline, width, canvas.text(), &headline_opts)
            .into_iter()
            .map(|line| (line, true))
            .collect();
    lines.extend(
        wrapped(detail, width, canvas.text(), &detail_opts)
            .into_iter()
            .map(|line| (line, false)),
    );
    let height: f32 = lines
        .iter()
        .map(|(_, primary)| if *primary { m.line } else { m.help_line })
        .sum();
    let mut y = body.y + ((body.height - height) * 0.35).max(0.0);
    let Some(visible) = body.intersect(clip) else {
        return;
    };
    for (line, primary) in lines {
        let opts = if primary {
            &headline_opts
        } else {
            &detail_opts
        };
        let line_width = canvas.text().measure(&line, opts);
        canvas.text().draw_clipped(
            body.x + ((body.width - line_width) * 0.5).max(m.pad * 0.5),
            y,
            &line,
            opts,
            visible.array(),
        );
        y += if primary { m.line } else { m.help_line };
    }
}

/// Caption text inside a control, optionally centered between two insets.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_caption(
    canvas: &mut impl Canvas,
    theme: UiTheme,
    m: &Metrics,
    bounds: Rect,
    lines: &[String],
    scale: f32,
    insets: (f32, f32),
    centered: bool,
    clip: Rect,
) {
    let opts = DrawOpts {
        font_size: m.font * scale,
        color: color_u8(theme.text),
        ..DrawOpts::default()
    };
    let area = Rect {
        x: bounds.x + insets.0,
        width: (bounds.width - insets.0 - insets.1).max(0.0),
        ..bounds
    };
    let Some(visible) = area.intersect(clip) else {
        return;
    };
    let block = lines.len() as f32 * m.line;
    for (index, value) in lines.iter().enumerate() {
        let measured = canvas.text().measure(value, &opts);
        let x = if centered {
            area.x + ((area.width - measured) * 0.5).max(0.0)
        } else {
            area.x + 4.0
        };
        let y = bounds.y + (bounds.height - block) * 0.5 + index as f32 * m.line;
        let fade = edge_fade(
            Rect {
                y,
                height: m.line,
                ..area
            },
            clip,
        );
        let opts = DrawOpts {
            color: color_u8([
                theme.text[0],
                theme.text[1],
                theme.text[2],
                theme.text[3] * fade,
            ]),
            ..opts
        };
        canvas
            .text()
            .draw_clipped(x, y + 2.0, value, &opts, visible.array());
    }
}

/// The switch and its On or Off caption, centered as one group so toggling
/// never moves either.
pub(super) fn paint_toggle(
    canvas: &mut impl Canvas,
    theme: UiTheme,
    m: &Metrics,
    bounds: Rect,
    enabled: bool,
    clip: Rect,
) {
    let opts = m.text_options();
    let caption_width = canvas.text().measure("Off", &opts);
    let group = 26.0 + 8.0 + caption_width;
    let left = bounds.x + ((bounds.width - group) * 0.5).max(8.0);
    let switch = Rect {
        x: left,
        y: bounds.y + (bounds.height - 14.0) * 0.5,
        width: 26.0,
        height: 14.0,
    };
    rounded_fill(
        canvas,
        switch,
        7.0,
        if enabled { theme.outline } else { theme.raised },
        clip,
    );
    rounded_fill(
        canvas,
        Rect {
            x: switch.x + if enabled { 14.0 } else { 2.0 },
            y: switch.y + 2.0,
            width: 10.0,
            height: 10.0,
        },
        5.0,
        if enabled {
            theme.background
        } else {
            theme.muted_text
        },
        clip,
    );
    label(
        canvas,
        centered_label(
            Rect {
                x: switch.x + 26.0 + 4.0,
                width: (bounds.x + bounds.width - switch.x - 30.0).max(0.0),
                ..bounds
            },
            m.font,
        ),
        if enabled { "On" } else { "Off" },
        m.font,
        theme.text,
        false,
        clip,
    );
}

/// Chevrons at both ends; the value is painted between them by the caller.
pub(super) fn paint_select_chevrons(
    canvas: &mut impl Canvas,
    theme: UiTheme,
    m: &Metrics,
    bounds: Rect,
    active: bool,
    clip: Rect,
) {
    let color = if active {
        theme.outline
    } else {
        theme.muted_text
    };
    let zone = m.zone();
    let cy = bounds.y + bounds.height * 0.5;
    let size = m.font * 0.62;
    paint_chevron(
        canvas,
        (bounds.x + zone * 0.5 + 2.0, cy),
        size,
        false,
        color,
        clip,
    );
    paint_chevron(
        canvas,
        (bounds.x + bounds.width - zone * 0.5 - 2.0, cy),
        size,
        true,
        color,
        clip,
    );
}

/// Step buttons and their separators; the value is painted by the caller.
pub(super) fn paint_stepper_frame(
    canvas: &mut impl Canvas,
    theme: UiTheme,
    m: &Metrics,
    bounds: Rect,
    clip: Rect,
) {
    let (decrement, _, increment) = numeric_zones(bounds, m.font);
    let opts = m.text_options();
    for (zone, sign) in [(decrement, "−"), (increment, "+")] {
        // `label` insets by 4 px, so center on the measured glyph.
        let width = canvas.text().measure(sign, &opts);
        label(
            canvas,
            centered_label(
                Rect {
                    x: zone.x + (zone.width - width) * 0.5 - 4.0,
                    ..zone
                },
                m.font,
            ),
            sign,
            m.font,
            theme.text,
            false,
            clip,
        );
    }
    for x in [decrement.x + decrement.width, increment.x] {
        rect(
            canvas,
            Rect {
                x,
                y: bounds.y + 7.0,
                width: 1.0,
                height: (bounds.height - 14.0).max(0.0),
            },
            theme.border,
            clip,
        );
    }
}

/// Edge hairlines and a slim thumb when a list scrolls, so a cut-off row reads
/// as "more this way" instead of as a drawing error. Text that the edge cuts
/// through fades in [`label`].
pub(super) fn paint_scroll_cue(
    canvas: &mut impl Canvas,
    theme: UiTheme,
    body: Rect,
    scroll: f32,
    content_height: f32,
) {
    let max_scroll = content_height - body.height;
    if max_scroll < 1.0 || body.width <= 0.0 || body.height <= 0.0 {
        return;
    }
    for (visible, y) in [
        (scroll > 0.5, body.y),
        (scroll < max_scroll - 0.5, body.y + body.height - 1.0),
    ] {
        if visible {
            rect(
                canvas,
                Rect {
                    x: body.x + 4.0,
                    y,
                    width: (body.width - 8.0).max(0.0),
                    height: 1.0,
                },
                theme.border,
                body,
            );
        }
    }
    let thumb = (body.height * body.height / content_height).clamp(24.0, body.height);
    let travel = (body.height - thumb).max(0.0);
    let y = body.y + travel * (scroll / max_scroll).clamp(0.0, 1.0);
    rounded_fill(
        canvas,
        Rect {
            x: body.x + body.width - 5.0,
            y,
            width: 3.0,
            height: thumb,
        },
        1.5,
        [
            theme.muted_text[0],
            theme.muted_text[1],
            theme.muted_text[2],
            0.55,
        ],
        body,
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn abbreviated_cuts_on_character_boundaries_and_keeps_short_values() {
        assert_eq!(abbreviated("kube", 8), "kube");
        assert_eq!(abbreviated("exactly8", 8), "exactly8");
        assert_eq!(abbreviated("longer than eight", 8), "longer \u{2026}");
        // Multi-byte characters are never split.
        assert_eq!(
            abbreviated("\u{754c}\u{754c}\u{754c}\u{754c}", 3),
            "\u{754c}\u{754c}\u{2026}"
        );
        assert_eq!(abbreviated("anything", 0), "\u{2026}");
    }

    use super::*;

    fn line() -> Rect {
        Rect {
            x: 10.0,
            y: 100.0,
            width: 200.0,
            height: 20.0,
        }
    }

    #[test]
    fn edge_fade_dims_only_lines_the_viewport_cuts_through() {
        let viewport = Rect {
            x: 0.0,
            y: 0.0,
            width: 400.0,
            height: 110.0,
        };
        let whole = Rect { y: 80.0, ..line() };
        assert_eq!(edge_fade(whole, viewport), 1.0, "fully visible");
        assert!(
            (edge_fade(line(), viewport) - 0.25).abs() < 1e-6,
            "half of the line is hidden"
        );
        let beyond = Rect { y: 110.0, ..line() };
        assert_eq!(edge_fade(beyond, viewport), 0.0, "fully hidden");
        // Cutting a long line at the side is not a scroll edge.
        let narrow = Rect {
            width: 50.0,
            height: 110.0,
            ..viewport
        };
        assert_eq!(edge_fade(whole, narrow), 1.0, "only vertical cuts fade");
        assert!(edge_fade(line(), viewport) < edge_fade(whole, viewport));
    }

    #[test]
    fn metrics_derive_every_size_from_the_font_and_the_card() {
        let small = Metrics::new(10.0, 300.0);
        let large = Metrics::new(32.0, 960.0);
        assert!(small.line < large.line && small.control_height <= large.control_height);
        assert!(
            small.control_height >= 32.0,
            "controls keep a touch-sized floor"
        );
        assert_eq!(small.pad, 12.0_f32.min(30.0));
        assert_eq!(Metrics::new(f32::NAN.max(0.0), 0.0).font, 10.0);
        assert!(large.help_font >= 9.0 && large.help_line > large.help_font);
    }
}
