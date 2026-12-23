//! What the host previews while the editor is open, and the small picture of the
//! thing the edited color belongs to. Both use the colors Apply would produce,
//! and nothing here is saved.
use super::*;
use crate::automexia::font_preferences::FontColor;
use crate::automexia::presentation::{
    self, CommandOutputKind, COMMAND_OUTPUT_BACKGROUND_BINDINGS, OUTPUT_COLOR_BINDINGS,
    TAG_COLOR_BINDINGS,
};
use crate::context::TabColorTarget;
use crate::renderer::island::{
    header_theme, tab_background_defaults, tab_title_color, ChromeAction,
};
use crate::renderer::session_footer::footer_theme;
use automexia_extension_api::SemanticSeverity;
use rio_backend::config::colors::Colors;
use rio_backend::config::presentation::{
    HighlightAppearance, HighlightStyle, Presentation, Rgb, Rgba, TagStyle, UiPixels,
    WindowControlStyle,
};

/// What the open color editor shows, for the host to preview without saving.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ColorPreview {
    Setting {
        id: SettingId,
        revision: u64,
        /// The draft, when it differs from the color the editor opened with.
        draft: Option<[u8; 4]>,
    },
    Tab {
        target: TabColorTarget,
        draft: Option<[u8; 4]>,
    },
}

/// Resolved colors the host previews. The editor's sample draws from them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ColorSample {
    pub colors: Colors,
    pub presentation: Presentation,
    /// A saved choice sets this color, so it no longer follows the theme.
    pub overridden: bool,
}

/// Where the edited color comes from, as the title chip says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::settings_view) enum ColorState {
    Theme,
    Configuration,
    Profile,
    Saved,
    Preview,
}

impl ColorState {
    pub(in crate::settings_view) fn label(self) -> &'static str {
        match self {
            Self::Theme => "Following theme",
            Self::Configuration => "From config.toml",
            Self::Profile => "From profile",
            Self::Saved => "Custom color",
            Self::Preview => "Preview, not saved",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampleKind {
    Terminal,
    Chrome,
    WindowButtons,
    Tables,
    Timestamps,
    Output,
    Kubernetes,
    Commands,
    Tags,
    Tab,
}

impl SampleKind {
    /// Lines of text that show this kind well. Three is the least drawn.
    pub(super) fn lines(self) -> usize {
        match self {
            Self::Tables | Self::Terminal => 4,
            Self::Chrome | Self::Timestamps | Self::Output | Self::Kubernetes => 5,
            Self::WindowButtons | Self::Commands | Self::Tags | Self::Tab => 3,
        }
    }
}

/// The sample that belongs to a setting. A setting without one gets none.
pub(crate) fn sample_kind(id: &str) -> Option<SampleKind> {
    if id == "tab.color" {
        return Some(SampleKind::Tab);
    }
    [
        ("fonts.colors.", SampleKind::Terminal),
        ("interface.", SampleKind::Chrome),
        ("window-controls.", SampleKind::WindowButtons),
        ("tables.", SampleKind::Tables),
        ("timestamps.", SampleKind::Timestamps),
        ("output.", SampleKind::Output),
        ("kubernetes.", SampleKind::Kubernetes),
        ("command_output.", SampleKind::Commands),
        ("tags.", SampleKind::Tags),
    ]
    .into_iter()
    .find_map(|(prefix, kind)| id.starts_with(prefix).then_some(kind))
}

fn rgba(color: [u8; 4]) -> [f32; 4] {
    color.map(|channel| f32::from(channel) / 255.0)
}

fn setting_rgba(color: Rgba) -> [f32; 4] {
    rgba(color.bytes())
}

fn setting_rgb(color: Rgb) -> [f32; 4] {
    rgba(color.rgba_bytes())
}

/// Equal rows from the top of a sample; rows that do not fit are not drawn.
#[derive(Clone, Copy)]
struct Rows {
    area: Rect,
    font: f32,
    line: f32,
}

impl Rows {
    fn new(area: Rect, font: f32) -> Self {
        Self {
            area,
            font,
            line: font * 1.6,
        }
    }

    fn count(self) -> usize {
        ((self.area.height / self.line).floor().max(0.0)) as usize
    }

    fn row(self, index: usize) -> Option<Rect> {
        (index < self.count()).then_some(Rect {
            y: self.area.y + index as f32 * self.line,
            height: self.line,
            ..self.area
        })
    }

    /// First row to draw so that `focus` is one of the visible rows.
    fn first(self, focus: usize, total: usize) -> usize {
        let visible = self.count().max(1);
        focus
            .saturating_sub(visible / 2)
            .min(total.saturating_sub(visible))
    }

    fn width(self, canvas: &mut impl Canvas, value: &str) -> f32 {
        canvas.text().measure(
            value,
            &DrawOpts {
                font_size: self.font,
                ..DrawOpts::default()
            },
        )
    }

    fn text(
        self,
        canvas: &mut impl Canvas,
        row: Rect,
        x: f32,
        value: &str,
        color: [f32; 4],
    ) {
        let bounds = Rect {
            x: row.x + x,
            width: (row.width - x).max(0.0),
            ..row
        };
        label(canvas, bounds, value, self.font, color, false, self.area);
    }
}

fn severity_of(id: &str) -> usize {
    let name = id.rsplit('.').next().unwrap_or_default();
    ["error", "warning", "success", "info", "debug"]
        .iter()
        .position(|severity| *severity == name)
        .unwrap_or(0)
}

/// Log or status lines, painted by the rules the terminal highlights with.
fn status_lines(
    canvas: &mut impl Canvas,
    rows: Rows,
    lines: [&str; 5],
    focus: usize,
    appearance: &HighlightAppearance,
    colors: &Colors,
) {
    let first = rows.first(focus, lines.len());
    for (position, index) in (first..lines.len()).enumerate() {
        let Some(row) = rows.row(position) else {
            break;
        };
        let severity: SemanticSeverity = OUTPUT_COLOR_BINDINGS[index].severity;
        let tint = (appearance.style != HighlightStyle::Foreground)
            .then(|| presentation::output_background(appearance, colors, severity))
            .flatten();
        if let Some(fill) = tint {
            rect(canvas, row, rgba(fill), rows.area);
        }
        let foreground = if appearance.style == HighlightStyle::Background {
            colors.foreground
        } else {
            rgba(presentation::output_ink(appearance, colors, severity, tint))
        };
        rows.text(canvas, row, 4.0, lines[index], foreground);
    }
}

fn command_lines(canvas: &mut impl Canvas, rows: Rows, id: &str, sample: &ColorSample) {
    let examples = [
        "make build   exit 0",
        "make test    exit 1",
        "make watch   status unknown",
    ];
    let focus = COMMAND_OUTPUT_BACKGROUND_BINDINGS
        .iter()
        .position(|binding| binding.id == id)
        .unwrap_or(0);
    let first = rows.first(focus, examples.len());
    for (position, index) in (first..examples.len()).enumerate() {
        let Some(row) = rows.row(position) else {
            break;
        };
        let kind: CommandOutputKind = COMMAND_OUTPUT_BACKGROUND_BINDINGS[index].kind;
        let band = presentation::command_output_background(
            &sample.presentation.command_output,
            &sample.colors,
            kind,
        );
        rect(canvas, row, band, rows.area);
        rows.text(canvas, row, 4.0, examples[index], sample.colors.foreground);
    }
}

/// A prompt, both ANSI rows and the other default colors.
fn terminal_lines(canvas: &mut impl Canvas, rows: Rows, id: &str, colors: &Colors) {
    let edited = id
        .strip_prefix("fonts.colors.")
        .and_then(FontColor::from_id);
    let color = |key: FontColor| key.get(colors);
    let ansi = FontColor::ALL
        .iter()
        .position(|key| *key == FontColor::Black)
        .map(|start| &FontColor::ALL[start..])
        .unwrap_or_default();
    let focus = match edited {
        Some(
            FontColor::Foreground
            | FontColor::Background
            | FontColor::SelectionText
            | FontColor::SelectionBackground
            | FontColor::Cursor,
        )
        | None => 0,
        Some(FontColor::BrightText | FontColor::DimText) => 1,
        Some(key) => {
            2 + usize::from(ansi.iter().position(|k| *k == key).unwrap_or(0) >= 8)
        }
    };
    let first = rows.first(focus, 4);
    for (position, index) in (first..4).enumerate() {
        let Some(row) = rows.row(position) else {
            break;
        };
        match index {
            0 => {
                let prompt = "$ echo ";
                let word = "selected text";
                rows.text(canvas, row, 0.0, prompt, color(FontColor::Foreground));
                let x = rows.width(canvas, prompt);
                let width = rows.width(canvas, word);
                let selection = Rect {
                    x: row.x + x + 4.0,
                    width,
                    ..row
                };
                rect(
                    canvas,
                    selection,
                    color(FontColor::SelectionBackground),
                    rows.area,
                );
                rows.text(canvas, row, x, word, color(FontColor::SelectionText));
                let cursor = Rect {
                    x: selection.x + width + rows.font * 0.5,
                    y: row.y + 2.0,
                    width: rows.font * 0.6,
                    height: rows.font * 1.25,
                };
                rect(canvas, cursor, color(FontColor::Cursor), rows.area);
            }
            1 => {
                let parts = [
                    ("plain text  ", FontColor::Foreground),
                    ("bright text  ", FontColor::BrightText),
                    ("dim text", FontColor::DimText),
                ];
                let mut x = 0.0;
                for (value, key) in parts {
                    rows.text(canvas, row, x, value, color(key));
                    x += rows.width(canvas, value);
                }
            }
            _ => {
                let start = (index - 2) * 8;
                let step = row.width / 8.0;
                for (cell, key) in ansi.iter().skip(start).take(8).enumerate() {
                    let x = cell as f32 * step;
                    rows.text(canvas, row, x, "Aa", color(*key));
                    if edited == Some(*key) {
                        let underline = Rect {
                            x: row.x + x + 4.0,
                            y: row.y + row.height - 2.0,
                            width: rows.width(canvas, "Aa"),
                            height: 1.5,
                        };
                        rect(canvas, underline, colors.foreground, rows.area);
                    }
                }
            }
        }
    }
}

/// A header with two tabs, two panes and a footer in the sizes they keep
/// relative to each other. `tab_color` fills the active tab.
fn chrome(
    canvas: &mut impl Canvas,
    rows: Rows,
    sample: &ColorSample,
    tab_color: Option<[u8; 4]>,
) {
    let area = rows.area;
    let colors = &sample.colors;
    let header = sample.presentation.interface.header;
    let footer = sample.presentation.interface.footer;
    let background = colors.background.0;
    let theme = UiTheme::from_colors(colors);
    let bar = header_theme(&theme, header, background);
    let strip = Rect {
        height: (rows.line * 1.6).min(area.height * 0.45),
        ..area
    };
    rect(canvas, strip, bar.surface, area);
    let border = header.border_width.map_or(1.0, UiPixels::get);
    rect(
        canvas,
        Rect {
            y: strip.y + strip.height - border,
            height: border,
            ..strip
        },
        bar.border,
        area,
    );
    let (mut active, mut inactive) = tab_background_defaults(background);
    active = header.active_tab.map_or(active, setting_rgba);
    inactive = header.inactive_tab.map_or(inactive, setting_rgba);
    active = tab_color.map_or(active, rgba);
    let radius = header.tab_radius.map_or(8.0, UiPixels::get);
    let gap = header.tab_gap.map_or(4.0, UiPixels::get);
    let width = ((strip.width - gap * 3.0) * 0.4).max(0.0);
    for (index, (name, fill, text)) in [
        ("build", active, header.text.map_or(bar.text, setting_rgb)),
        (
            "logs",
            inactive,
            header.inactive_text.map_or(bar.muted_text, setting_rgb),
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let tab = Rect {
            x: strip.x + gap + index as f32 * (width + gap),
            y: strip.y + 3.0,
            width,
            height: (strip.height - 6.0 - border).max(0.0),
        };
        rounded_fill(canvas, tab, radius, fill, area);
        label(
            canvas,
            centered_label(tab, rows.font),
            name,
            rows.font,
            tab_title_color(text, background, fill),
            false,
            tab,
        );
    }
    let foot_height = if footer.is_visible() {
        (rows.line * 1.2).min(area.height * 0.3)
    } else {
        0.0
    };
    let body = Rect {
        y: strip.y + strip.height,
        height: (area.height - strip.height - foot_height).max(0.0),
        ..area
    };
    let half = body.width * 0.5;
    for (index, value) in ["$ cargo build", "$ tail -f app.log"].iter().enumerate() {
        label(
            canvas,
            Rect {
                x: body.x + index as f32 * half,
                width: half,
                ..body
            },
            value,
            rows.font,
            colors.foreground,
            false,
            body,
        );
    }
    rect(
        canvas,
        Rect {
            x: body.x + half - 1.0,
            width: 2.0,
            ..body
        },
        colors.split,
        body,
    );
    if foot_height <= 0.0 {
        return;
    }
    let status = footer_theme(theme, footer);
    let foot = Rect {
        y: body.y + body.height,
        height: foot_height,
        ..area
    };
    rect(canvas, foot, status.surface, area);
    let border = footer.border_width.map_or(1.0, UiPixels::get);
    rect(
        canvas,
        Rect {
            height: border,
            ..foot
        },
        status.border,
        area,
    );
    let mut x = 4.0;
    for (value, color) in [
        ("main  ", status.text),
        ("80×24  UTF-8  ", status.muted_text),
        ("SELECTED", status.warning),
    ] {
        label(
            canvas,
            Rect {
                x: foot.x + x,
                width: (foot.width - x).max(0.0),
                ..centered_label(foot, rows.font)
            },
            value,
            rows.font,
            color,
            false,
            foot,
        );
        x += rows.width(canvas, value);
    }
}

/// The window buttons on a focused and an unfocused header, the edited one
/// shown under the pointer.
fn window_buttons(canvas: &mut impl Canvas, rows: Rows, id: &str, sample: &ColorSample) {
    let area = rows.area;
    let appearance = sample.presentation.window_controls;
    let style = id
        .split('.')
        .nth(1)
        .and_then(WindowControlStyle::from_id)
        .unwrap_or_else(|| appearance.style.unwrap_or_default());
    let hover = match id.rsplit('.').next() {
        Some("minimize") => Some(ChromeAction::Minimize),
        Some("maximize") => Some(ChromeAction::Maximize),
        Some("close") => Some(ChromeAction::CloseWindow),
        _ => None,
    };
    let theme = UiTheme::from_colors(&sample.colors);
    let height = (area.height * 0.5).min(rows.line * 2.2);
    for (index, (title, focused)) in [("Focused", true), ("Unfocused", false)]
        .into_iter()
        .enumerate()
    {
        let strip = Rect {
            y: area.y + index as f32 * height,
            height,
            ..area
        };
        rect(canvas, strip, theme.surface, area);
        label(
            canvas,
            centered_label(strip, rows.font),
            title,
            rows.font,
            theme.muted_text,
            false,
            strip,
        );
        let width = (strip.width * 0.6).min(138.0);
        window_controls_preview::draw_sample(
            canvas,
            Rect {
                x: strip.x + strip.width - width,
                width,
                ..strip
            },
            appearance,
            style,
            theme,
            window_controls_preview::PreviewState {
                hover: hover.filter(|_| focused),
                pressed: None,
                focused,
                maximized: false,
            },
        );
    }
}

impl SettingsView {
    /// What the open color editor would apply right now. `None` when no color
    /// editor is open; an unchanged color has no draft.
    pub(crate) fn color_preview(&self) -> Option<ColorPreview> {
        let editor = self
            .color_editor
            .as_ref()
            .filter(|editor| editor.text_limits.is_none())?;
        // While picking, the terminal shows its own colors.
        let draft = self.changed_color().filter(|_| editor.pick.is_none());
        Some(match &self.standalone_color_route {
            Some(target) if editor.id.as_str() == "tab.color" => ColorPreview::Tab {
                target: target.clone(),
                draft,
            },
            _ => ColorPreview::Setting {
                id: editor.id.clone(),
                revision: editor.revision,
                draft,
            },
        })
    }

    /// The draft when it is not the color the editor opened with. A field that
    /// is being typed keeps showing its last valid color, and a pending reset
    /// question shows the saved one.
    fn changed_color(&self) -> Option<[u8; 4]> {
        let editor = self.color_editor.as_ref()?;
        editor.color.or(editor.last_valid_color).filter(|color| {
            self.confirmation.is_none()
                && editor.original != Some(SettingValue::Color(*color))
        })
    }

    /// Colors to draw the sample with, resolved by the host.
    pub(crate) fn set_color_sample(&mut self, sample: Option<ColorSample>) {
        if sample.is_some() != self.color_sample.is_some() {
            self.pressed = None;
            self.layout_dirty = true;
        }
        self.color_sample = sample;
    }

    pub(in crate::settings_view) fn color_state(&self) -> Option<ColorState> {
        let editor = self
            .color_editor
            .as_ref()
            .filter(|editor| editor.text_limits.is_none())?;
        if self.changed_color().is_some() {
            return Some(ColorState::Preview);
        }
        if self.standalone_color_route.is_some() {
            return Some(if editor.original.is_some() {
                ColorState::Saved
            } else {
                ColorState::Theme
            });
        }
        if self.color_sample?.overridden {
            return Some(ColorState::Saved);
        }
        let origin = self.catalog.as_ref()?.get(&editor.id)?.origin;
        Some(match origin {
            ValueOrigin::Configuration => ColorState::Configuration,
            ValueOrigin::Profile => ColorState::Profile,
            // A theme chosen in the gallery reports a user origin for every
            // color it supplies; without an override the color still follows it.
            _ => ColorState::Theme,
        })
    }

    /// The draft as the sample shows it: the last valid color while typing.
    fn sample_color(&self) -> Option<[u8; 4]> {
        let editor = self.color_editor.as_ref()?;
        editor.color.or(editor.last_valid_color)
    }

    /// The kind of sample the open editor has room to ask for.
    pub(super) fn color_sample_kind(&self) -> Option<SampleKind> {
        self.color_sample.as_ref()?;
        sample_kind(self.color_editor.as_ref()?.id.as_str())
    }

    pub(in crate::settings_view) fn paint_color_sample(
        &self,
        canvas: &mut impl Canvas,
        theme: UiTheme,
    ) {
        let bounds = self.color_geometry.sample;
        let (Some(editor), Some(sample), Some(kind)) = (
            self.color_editor.as_ref(),
            self.color_sample.as_ref(),
            self.color_sample_kind(),
        ) else {
            return;
        };
        if bounds.height <= 0.0 {
            return;
        }
        let id = editor.id.as_str();
        let card = self.color_geometry.card;
        let font = (self.font.max(10.0) * 0.76).clamp(9.0, 15.0);
        let presentation = &sample.presentation;
        // Say when the terminal will not show this color at all.
        let off = match kind {
            SampleKind::Output => !presentation.output_highlighting,
            SampleKind::Kubernetes => !presentation.kubernetes_highlighting,
            SampleKind::Commands => !presentation.command_output_highlighting,
            SampleKind::Timestamps => !presentation.command_timestamps,
            SampleKind::Tables => !presentation.inline_tables,
            SampleKind::Tags => !presentation.tags.enabled,
            _ => false,
        };
        let caption_height = font * 1.6;
        label(
            canvas,
            Rect {
                height: caption_height,
                ..bounds
            },
            if off {
                "Preview (this feature is turned off)"
            } else {
                "Preview"
            },
            font,
            hint_accent(theme, theme.accent),
            true,
            card,
        );
        let frame = Rect {
            y: bounds.y + caption_height,
            height: (bounds.height - caption_height).max(0.0),
            ..bounds
        };
        rounded_surface(canvas, frame, theme.border, card);
        let inner = Rect {
            x: frame.x + 1.0,
            y: frame.y + 1.0,
            width: (frame.width - 2.0).max(0.0),
            height: (frame.height - 2.0).max(0.0),
        };
        let colors = &sample.colors;
        rect(canvas, inner, colors.background.0, card);
        let area = Rect {
            x: inner.x + 4.0,
            y: inner.y + 3.0,
            width: (inner.width - 8.0).max(0.0),
            height: (inner.height - 6.0).max(0.0),
        };
        let rows = Rows::new(area, font);
        match kind {
            SampleKind::Terminal => terminal_lines(canvas, rows, id, colors),
            SampleKind::Output => status_lines(
                canvas,
                rows,
                [
                    "error: connection refused",
                    "warning: retrying in 5s",
                    "success: rollback finished",
                    "info: 3 files changed",
                    "debug: cache hit in 4ms",
                ],
                severity_of(id),
                &presentation.highlight,
                colors,
            ),
            SampleKind::Kubernetes => status_lines(
                canvas,
                rows,
                [
                    "pod-a   0/1  CrashLoopBackOff",
                    "worker  0/1  Running",
                    "api     1/1  Running",
                    "NAME    READY  STATUS",
                    "debug palette sample",
                ],
                severity_of(id),
                &presentation.kubernetes,
                colors,
            ),
            SampleKind::Commands => command_lines(canvas, rows, id, sample),
            SampleKind::Chrome => chrome(canvas, rows, sample, None),
            SampleKind::Tab => chrome(canvas, rows, sample, self.sample_color()),
            SampleKind::WindowButtons => window_buttons(canvas, rows, id, sample),
            SampleKind::Tables => table_preview::paint_table_sample(
                canvas,
                area,
                self.font,
                presentation.tables,
                *colors,
                presentation.inline_tables,
            ),
            SampleKind::Timestamps => timestamp_preview::paint_timestamp_sample(
                canvas,
                area,
                self.font,
                presentation.timestamps,
                *colors,
                presentation.command_timestamps,
            ),
            SampleKind::Tags => self.tag_lines(canvas, rows, id, sample),
        }
    }

    /// The edited tag beside two others, above the command they describe.
    fn tag_lines(
        &self,
        canvas: &mut impl Canvas,
        rows: Rows,
        id: &str,
        sample: &ColorSample,
    ) {
        let tags = &sample.presentation.tags;
        let visual = self
            .customizations
            .as_ref()
            .and_then(|navigation| navigation.slot_pages.as_ref())
            .map_or(BarVisualStyle::Capsule, |snapshot| {
                snapshot.preview_recipe().visual
            });
        let opacity =
            if tags.style == TagStyle::Plain || visual == BarVisualStyle::Underline {
                0
            } else {
                tags.opacity.get()
            };
        let edited = self
            .sample_color()
            .map(|[r, g, b, _]| (tag_color_graphic_name(id), [r, g, b]));
        let others = TAG_COLOR_BINDINGS
            .iter()
            .filter(|binding| binding.id != id)
            .take(2)
            .map(|binding| {
                (
                    tag_color_graphic_name(binding.id),
                    presentation::tag_anchor(tags, binding.role),
                )
            });
        let Some(row) = rows.row(0) else {
            return;
        };
        let mut x = row.x;
        for (name, color) in edited.into_iter().chain(others) {
            let width = rows.width(canvas, &name) + 16.0;
            if x + width > row.x + row.width {
                break;
            }
            let paint = automexia_ui_model::context_tag_colors(
                sample.colors.background.0,
                color,
                opacity,
            );
            let chip = Rect {
                x,
                y: row.y + 1.0,
                width,
                height: row.height - 2.0,
            };
            paint_sample_tag_surface(canvas, chip, visual, paint);
            label(
                canvas,
                Rect {
                    x: chip.x + 4.0,
                    ..chip
                },
                &name,
                rows.font,
                paint.foreground,
                false,
                rows.area,
            );
            x += width + 6.0;
        }
        if let Some(command) = rows.row(1) {
            rows.text(
                canvas,
                command,
                0.0,
                "λ cargo test",
                sample.colors.foreground,
            );
        }
    }
}
