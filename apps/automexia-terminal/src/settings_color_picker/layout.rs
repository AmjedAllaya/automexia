//! Where the editor's controls go, and what a pointer position hits.
//!
//! The picker puts the color area beside the value column when the window is
//! wide and stacks them when it is narrow. Swatch rows, then the area and the
//! description, give way as the window shrinks; the value field and the buttons
//! never do.
use super::draw::shows_contrast;
use super::*;

const GAP: f32 = 6.0;
const PAD: f32 = 10.0;
/// Smallest side of anything that is clicked or tapped.
const TARGET: f32 = 24.0;
const AREA_MIN: f32 = 80.0;
const AREA_WIDE_MIN: f32 = 110.0;
const AREA_MAX: f32 = 220.0;
const AREA_STACKED_MAX: f32 = 180.0;
/// Display order, with the rank that decides which rows a short window keeps.
const ROWS: [(SwatchRow, usize); 4] = [
    (SwatchRow::Shades, 2),
    (SwatchRow::Theme, 1),
    (SwatchRow::Saved, 0),
    (SwatchRow::Recent, 3),
];

/// Least and preferred heights of a sample with its caption.
#[derive(Clone, Copy)]
struct SampleSize {
    least: f32,
    preferred: f32,
}

/// Sizes that depend only on the font and the card width.
struct Measures {
    font: f32,
    line: f32,
    card_width: f32,
    inner: f32,
    available: f32,
    slider: f32,
    sliders: f32,
    footer: f32,
    swatch: f32,
    swatch_gap: f32,
    per_line: usize,
    /// Height of each row in display order; long rows wrap in narrow cards.
    row_heights: [f32; 4],
}

impl Measures {
    /// Space the `shown` highest ranked rows take.
    fn rows_height(&self, shown: usize) -> f32 {
        if shown == 0 {
            return 0.0;
        }
        4.0 + ROWS
            .iter()
            .zip(self.row_heights)
            .filter(|((_, rank), _)| *rank < shown)
            .map(|(_, height)| height + GAP)
            .sum::<f32>()
    }

    fn card(&self, width: f32, height: f32, card_height: f32) -> Rect {
        Rect {
            x: (width - self.card_width) * 0.5,
            y: (height - card_height) * 0.5,
            width: self.card_width,
            height: card_height,
        }
    }

    /// Where the label and the percentage leave room for a slider's bar.
    fn slider_rows(&self, x: f32, y: f32, width: f32, alpha: bool) -> (Rect, Rect) {
        let hue = Rect {
            x,
            y,
            width,
            height: self.slider,
        };
        let opacity = if alpha {
            Rect {
                y: y + self.slider + GAP,
                ..hue
            }
        } else {
            Rect::default()
        };
        (hue, opacity)
    }

    fn swatch_rows(
        &self,
        x: f32,
        y: f32,
        shown: usize,
    ) -> [Option<(SwatchRow, Rect)>; 4] {
        let mut rows = [None; 4];
        let mut y = y + 4.0;
        for ((slot, (row, rank)), height) in
            rows.iter_mut().zip(ROWS).zip(self.row_heights)
        {
            if rank < shown {
                *slot = Some((
                    row,
                    Rect {
                        x,
                        y,
                        width: self.inner,
                        height,
                    },
                ));
                y += height + GAP;
            }
        }
        rows
    }

    /// Reset on the left, Cancel and Apply on the right.
    fn buttons(&self, x: f32, y: f32) -> (Rect, Rect, Rect) {
        let width = (self.font * 9.0).min((self.inner - 16.0) / 3.0);
        let reset = Rect {
            x,
            y,
            width,
            height: self.footer,
        };
        let apply = Rect {
            x: x + self.inner - width,
            ..reset
        };
        let cancel = Rect {
            x: apply.x - width - 8.0,
            ..reset
        };
        (apply, cancel, reset)
    }
}

/// The pick control between Reset and Cancel, when the footer has room for
/// its caption.
fn footer_pick(reset: Rect, cancel: Rect, font: f32) -> Option<Rect> {
    let x = reset.x + reset.width + GAP;
    let width = cancel.x - GAP - x;
    (width >= font * 7.0).then_some(Rect {
        x,
        width: width.min(font * 14.0),
        ..reset
    })
}

/// Otherwise a square button beside Copy, which the value field makes room for.
fn pick_placement(
    input: &mut Rect,
    copy: &mut Rect,
    reset: Rect,
    cancel: Rect,
    font: f32,
) -> Rect {
    footer_pick(reset, cancel, font).unwrap_or_else(|| {
        input.width = (input.width - copy.width - GAP).max(0.0);
        copy.x = input.x + input.width + GAP;
        Rect {
            x: copy.x + copy.width + GAP,
            ..*copy
        }
    })
}

impl SettingsView {
    fn color_sample_size(&self) -> Option<SampleSize> {
        let lines = self.color_sample_kind()?.lines();
        let font = (self.font.max(10.0) * 0.76).clamp(9.0, 15.0);
        // A caption line, the sample lines and the frame around them.
        let height = |lines: usize| (lines + 1) as f32 * font * 1.6 + 8.0;
        Some(SampleSize {
            least: height(3),
            preferred: height(lines),
        })
    }

    pub(in crate::settings_view) fn color_requires_larger_window(&self) -> bool {
        let font = self.font.max(10.0);
        self.width < font * 13.0 + 32.0 || self.height < font * 1.45 * 10.0 + 72.0
    }

    /// While picking, only a short hint shows at the top of the window.
    fn pick_hint_geometry(&self) -> ColorGeometry {
        let font = self.font.max(10.0);
        let line = font * 1.45;
        let width = (font * 32.0).min(self.width - 16.0).max(0.0);
        let card = Rect {
            x: (self.width - width) * 0.5,
            y: 8.0,
            width,
            height: 2.0 * line + 16.0,
        };
        let title = Rect {
            x: card.x + PAD,
            y: card.y + 8.0,
            width: (width - 2.0 * PAD).max(0.0),
            height: line,
        };
        ColorGeometry {
            card,
            title,
            help: Rect {
                y: title.y + line,
                ..title
            },
            ..ColorGeometry::default()
        }
    }

    pub(in crate::settings_view) fn prepare_color(&mut self, viewport: Rect) {
        if self.picking_from_terminal() {
            self.color_geometry = self.pick_hint_geometry();
            self.geometry.viewport = viewport;
            self.rows.clear();
            self.caret_rect = Rect::default();
            return;
        }
        let alpha = self
            .color_editor
            .as_ref()
            .filter(|editor| editor.text_limits.is_none())
            .map(|editor| editor.alpha);
        self.color_geometry = alpha
            .and_then(|alpha| self.picker_geometry(alpha))
            .unwrap_or_else(|| self.compact_geometry());
        self.geometry.viewport = viewport;
        self.rows.clear();
        self.caret_rect = Rect::default();
        // A control the window no longer shows cannot keep the keyboard.
        let focus = self.color_editor.as_ref().map(|editor| editor.focus);
        if alpha.is_some()
            && focus.is_some_and(|focus| {
                !self
                    .color_controls()
                    .iter()
                    .any(|(shown, _)| *shown == focus)
            })
        {
            if let Some(editor) = &mut self.color_editor {
                editor.focus = ColorFocus::Value;
            }
            self.color_drag = None;
        }
    }

    fn measures(&self, alpha: bool) -> Option<Measures> {
        let font = self.font.max(10.0);
        let line = font * 1.45;
        let margin = if self.width < 360.0 || self.height < 300.0 {
            4.0
        } else {
            16.0
        };
        let card_width = (self.width - 2.0 * margin).min((font * 50.0).max(760.0));
        let inner = card_width - 2.0 * PAD;
        if inner < font * 13.0 {
            return None;
        }
        let label = (font * 4.8).ceil();
        let largest = (line + 4.0).clamp(TARGET, 30.0);
        // Room for sixteen cells and a worded Save button on one line, else
        // rows wrap and Save takes one cell.
        let roomy = (inner - label - font * 6.0 - 64.0) / 16.0;
        let (swatch, swatch_gap, per_line) = if roomy >= TARGET {
            (roomy.min(largest).floor(), 4.0, SWATCH_COUNT)
        } else {
            let fit = ((inner - label + 2.0) / (TARGET + 2.0)).floor();
            let per_line = (fit as usize).clamp(1, SWATCH_COUNT);
            let cell = (inner - label + 2.0) / per_line as f32 - 2.0;
            (cell.min(largest).floor(), 2.0, per_line)
        };
        let row_heights = std::array::from_fn(|index| {
            let row = ROWS[index].0;
            let save = row == SwatchRow::Saved && per_line < SWATCH_COUNT;
            let cells = self.swatch_colors(row).len() + usize::from(save);
            let lines = cells.div_ceil(per_line).max(1) as f32;
            lines * swatch + (lines - 1.0) * swatch_gap
        });
        let slider = line.max(TARGET);
        Some(Measures {
            font,
            line,
            card_width,
            inner,
            available: self.height - 2.0 * margin,
            slider,
            sliders: if alpha { 2.0 } else { 1.0 } * (slider + GAP),
            footer: (line + 8.0).max(TARGET),
            swatch,
            swatch_gap,
            per_line,
            row_heights,
        })
    }

    fn picker_geometry(&self, alpha: bool) -> Option<ColorGeometry> {
        let measures = self.measures(alpha)?;
        let two_columns = measures.inner >= (measures.font * 36.0).max(520.0);
        two_columns
            .then(|| self.column_geometry(&measures, alpha))
            .flatten()
            .or_else(|| self.stacked_geometry(&measures, alpha))
    }

    /// The color area and sliders on the left, the value column on the right.
    fn column_geometry(&self, m: &Measures, alpha: bool) -> Option<ColorGeometry> {
        let line = m.line;
        // Preview, contrast, notation chips, value field and two help lines.
        let values = 7.0 * line + 48.0;
        let fit = |values: f32, fewest: usize| {
            let least = values.max(AREA_WIDE_MIN + m.sliders);
            [true, false].into_iter().find_map(|described| {
                let header = if described { 2.0 * line } else { line };
                let fixed = 2.0 * PAD + header + 16.0 + m.footer;
                (fewest..=ROWS.len()).rev().find_map(|rows| {
                    let spare = m.available - fixed - m.rows_height(rows) - least;
                    (spare >= 0.0).then_some((described, rows, least, spare))
                })
            })
        };
        // The sample stays while the theme and saved rows still fit beside it.
        let sampled = self.color_sample_size().and_then(|size| {
            fit(values + size.least + GAP, 2).map(|fitted| (fitted, size))
        });
        let ((description, rows, least, spare), sample) = match sampled {
            Some((fitted, size)) => (fitted, Some(size)),
            None => (fit(values, 0)?, None),
        };
        let values = values + sample.map_or(0.0, |size| size.least + GAP);
        let growth = sample.map_or(0.0, |size| size.preferred - size.least);
        let main = (least + spare).min((values + growth).max(AREA_MAX + m.sliders));
        let sample_height =
            sample.map_or(0.0, |size| size.least + (main - values).clamp(0.0, growth));
        let header = if description { 2.0 * line } else { line };
        let height = 2.0 * PAD + header + 16.0 + m.footer + main + m.rows_height(rows);
        let card = m.card(self.width, self.height, height);
        let title = Rect {
            x: card.x + PAD,
            y: card.y + PAD,
            width: m.inner,
            height: line,
        };
        let name = Rect {
            y: title.y + line,
            height: if description { line } else { 0.0 },
            ..title
        };
        let top = title.y + header + 8.0;
        let left = ((m.inner - 16.0) * 0.5).floor();
        let area = Rect {
            x: title.x,
            y: top,
            width: left,
            height: main - m.sliders,
        };
        let (hue, opacity) =
            m.slider_rows(area.x, area.y + area.height + GAP, left, alpha);
        let sample = Rect {
            x: title.x + left + 16.0,
            y: top,
            width: m.inner - left - 16.0,
            height: sample_height,
        };
        let preview = Rect {
            y: top + sample.height + if sample.height > 0.0 { GAP } else { 0.0 },
            height: 2.0 * line + 6.0,
            ..sample
        };
        let contrast = Rect {
            y: preview.y + preview.height + GAP,
            height: line,
            ..preview
        };
        let chip_height = (line + 4.0).max(TARGET);
        let chip = chips(preview.x, contrast.y + line + GAP, m.font, chip_height);
        let copy_width = (line + 8.0).max(TARGET);
        let mut input = Rect {
            y: chip[0].y + chip[0].height + 4.0,
            width: preview.width - copy_width - GAP,
            height: copy_width,
            ..preview
        };
        let mut copy = Rect {
            x: input.x + input.width + GAP,
            width: copy_width,
            ..input
        };
        let help = Rect {
            y: input.y + input.height + 4.0,
            height: 2.0 * line,
            ..preview
        };
        let below = top + main;
        let footer = below + m.rows_height(rows) + 8.0;
        let (apply, cancel, reset) = m.buttons(title.x, footer);
        let pick = pick_placement(&mut input, &mut copy, reset, cancel, m.font);
        Some(ColorGeometry {
            card,
            title,
            name,
            input,
            preview,
            help,
            apply,
            cancel,
            reset,
            area,
            hue,
            opacity,
            contrast,
            sample,
            chips: chip,
            copy,
            pick,
            rows: m.swatch_rows(title.x, below, rows),
            swatch_size: m.swatch,
            swatch_gap: m.swatch_gap,
            swatch_per_line: m.per_line,
        })
    }

    /// One column, with the value field first.
    fn stacked_geometry(&self, m: &Measures, alpha: bool) -> Option<ColorGeometry> {
        let line = m.line;
        let chip_row = 3.0 * (m.font * 3.2) + 4.0;
        let copy_width = (line + 8.0).max(TARGET);
        // A second square button joins Copy when the footer cannot hold it.
        let (_, cancel, reset) = m.buttons(0.0, 0.0);
        let beside = match footer_pick(reset, cancel, m.font) {
            Some(_) => 0.0,
            None => copy_width + GAP,
        };
        let inline = m.inner >= chip_row + GAP + m.font * 9.0 + GAP + copy_width + beside;
        let chip_height = (line + 4.0).max(TARGET);
        let field = copy_width + if inline { 0.0 } else { chip_height + 4.0 };
        // Value field, preview, two help lines and, where text meets the
        // color, a contrast line.
        let contrast_line = self
            .color_editor
            .as_ref()
            .filter(|editor| shows_contrast(editor.id.as_str()))
            .map_or(0.0, |_| line);
        let core = field + GAP + copy_width + 4.0 + contrast_line + 2.0 * line;
        let picker = GAP + AREA_MIN + m.sliders;
        let fit = |fewest: usize, with_area: bool, sample: f32| {
            [true, false].into_iter().find_map(|described| {
                let header = if described { 2.0 * line } else { line };
                let fixed = 2.0 * PAD
                    + header
                    + 16.0
                    + m.footer
                    + core
                    + sample
                    + if with_area { picker } else { 0.0 };
                (fewest..=ROWS.len()).rev().find_map(|rows| {
                    let spare = m.available - fixed - m.rows_height(rows);
                    (spare >= 0.0).then_some((with_area, described, rows, spare))
                })
            })
        };
        // The sample needs room beside the color area and two swatch rows.
        let sampled = self
            .color_sample_size()
            .and_then(|size| fit(2, true, size.least + GAP).map(|fitted| (fitted, size)));
        let (choice, sample) = match sampled {
            Some((fitted, size)) => (fitted, Some(size)),
            // Keep at least one swatch row while anything else can give way.
            None => (
                [1, 0].into_iter().find_map(|fewest| {
                    [true, false]
                        .into_iter()
                        .find_map(|with_area| fit(fewest, with_area, 0.0))
                })?,
                None,
            ),
        };
        let (with_area, description, rows, spare) = choice;
        let header = if description { 2.0 * line } else { line };
        let area_height = if with_area {
            (AREA_MIN + spare).min(AREA_STACKED_MAX)
        } else {
            0.0
        };
        let picker_height = if with_area {
            GAP + area_height + m.sliders
        } else {
            0.0
        };
        let sample_height = sample.map_or(0.0, |size| {
            let left = spare - (area_height - AREA_MIN).max(0.0);
            size.least + left.clamp(0.0, size.preferred - size.least)
        });
        let sample_block = sample.map_or(0.0, |_| GAP + sample_height);
        let height = 2.0 * PAD
            + header
            + 16.0
            + m.footer
            + core
            + sample_block
            + picker_height
            + m.rows_height(rows);
        let card = m.card(self.width, self.height, height);
        let title = Rect {
            x: card.x + PAD,
            y: card.y + PAD,
            width: m.inner,
            height: line,
        };
        let name = Rect {
            y: title.y + line,
            height: if description { line } else { 0.0 },
            ..title
        };
        let top = title.y + header + 8.0;
        let chip = chips(
            title.x,
            top,
            m.font,
            if inline { copy_width } else { chip_height },
        );
        let (input_x, input_y) = if inline {
            (title.x + chip_row + GAP, top)
        } else {
            (title.x, top + chip_height + 4.0)
        };
        let mut input = Rect {
            x: input_x,
            y: input_y,
            width: title.x + m.inner - input_x - copy_width - GAP,
            height: copy_width,
        };
        let mut copy = Rect {
            x: input.x + input.width + GAP,
            width: copy_width,
            ..input
        };
        let preview = Rect {
            y: top + field + GAP,
            height: copy_width,
            ..title
        };
        let contrast = Rect {
            y: preview.y + preview.height + 4.0,
            height: contrast_line,
            ..title
        };
        let help = Rect {
            y: contrast.y + contrast_line,
            height: 2.0 * line,
            ..title
        };
        let mut below = help.y + help.height;
        let picture = sample.map_or_else(Rect::default, |_| Rect {
            y: below + GAP,
            height: sample_height,
            ..title
        });
        below += sample_block;
        let (area, hue, opacity) = if with_area {
            let area = Rect {
                y: below + GAP,
                height: area_height,
                ..title
            };
            let (hue, opacity) =
                m.slider_rows(area.x, area.y + area.height + GAP, m.inner, alpha);
            below += picker_height;
            (area, hue, opacity)
        } else {
            Default::default()
        };
        let footer = below + m.rows_height(rows) + 8.0;
        let (apply, cancel, reset) = m.buttons(title.x, footer);
        let pick = pick_placement(&mut input, &mut copy, reset, cancel, m.font);
        Some(ColorGeometry {
            card,
            title,
            name,
            input,
            preview,
            help,
            apply,
            cancel,
            reset,
            area,
            hue,
            opacity,
            contrast,
            sample: picture,
            chips: chip,
            copy,
            pick,
            rows: m.swatch_rows(title.x, below, rows),
            swatch_size: m.swatch,
            swatch_gap: m.swatch_gap,
            swatch_per_line: m.per_line,
        })
    }

    /// The plain card: the text editor, and colors in a very small window.
    fn compact_geometry(&self) -> ColorGeometry {
        let line = self.font.max(10.0) * 1.45;
        let width = (self.font.max(10.0) * 13.0 + 16.0)
            .max(520.0)
            .min(self.width - 32.0);
        let height = (line * 10.0 + 40.0).min(self.height - 32.0);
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
        ColorGeometry {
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
            ..ColorGeometry::default()
        }
    }

    /// The bar inside a slider row, between its label and its percentage.
    pub(super) fn slider_bar(&self, row: Rect) -> Rect {
        let font = self.font.max(10.0);
        let label = (font * 4.8).ceil();
        let value = (font * 3.2).ceil();
        let height = 12.0_f32.min(row.height);
        Rect {
            x: row.x + label,
            y: row.y + (row.height - height) * 0.5,
            width: (row.width - label - value).max(0.0),
            height,
        }
    }

    /// Cell `index` of a swatch row.
    pub(super) fn swatch_cell(&self, row: Rect, index: usize) -> Rect {
        let g = self.color_geometry;
        let label = (self.font.max(10.0) * 4.8).ceil();
        let per_line = g.swatch_per_line.max(1);
        let step = g.swatch_size + g.swatch_gap;
        Rect {
            x: row.x + label + (index % per_line) as f32 * step,
            y: row.y + (index / per_line) as f32 * step,
            width: g.swatch_size,
            height: g.swatch_size,
        }
    }

    /// The Save button, after the last saved color.
    pub(super) fn save_button(&self) -> Option<Rect> {
        let row = self
            .color_geometry
            .rows
            .iter()
            .flatten()
            .find(|(row, _)| *row == SwatchRow::Saved)?
            .1;
        let count = self.swatch_colors(SwatchRow::Saved).len();
        if self.color_geometry.swatch_per_line < SWATCH_COUNT {
            return Some(self.swatch_cell(row, count));
        }
        // One line with room for a word after sixteen cells.
        let cell = self.swatch_cell(row, count.min(SWATCH_COUNT - 1));
        let x = if count < SWATCH_COUNT {
            cell.x
        } else {
            cell.x + cell.width + self.color_geometry.swatch_gap
        };
        Some(Rect {
            x,
            width: self.font.max(10.0) * 6.0,
            ..cell
        })
    }

    /// Whether the color area sits beside the value field, not under it.
    fn color_columns(&self) -> bool {
        let g = self.color_geometry;
        g.area.width > 0.0 && g.area.x < g.input.x
    }

    /// Every control the editor shows, in the order Tab visits them.
    pub(in crate::settings_view) fn color_controls(&self) -> Vec<(ColorFocus, Rect)> {
        let Some(editor) = self
            .color_editor
            .as_ref()
            .filter(|editor| editor.text_limits.is_none() && editor.pick.is_none())
        else {
            return Vec::new();
        };
        let g = self.color_geometry;
        let mut picker = Vec::new();
        for (focus, bounds) in [
            (ColorFocus::Area, g.area),
            (ColorFocus::Hue, g.hue),
            (ColorFocus::Opacity, g.opacity),
        ] {
            if bounds.height > 0.0 {
                picker.push((focus, bounds));
            }
        }
        // The compact layout has no notation chips, and no way back by click.
        let full = g.chips[0].height > 0.0;
        let original = (full && editor.original.is_some()).then_some((
            ColorFocus::Original,
            Rect {
                width: g.preview.width * 0.5,
                ..g.preview
            },
        ));
        let mut field = Vec::new();
        if full {
            for (format, bounds) in [ValueFormat::Hex, ValueFormat::Rgb, ValueFormat::Hsl]
                .into_iter()
                .zip(g.chips)
            {
                field.push((ColorFocus::Format(format), bounds));
            }
        }
        field.push((ColorFocus::Value, g.input));
        if g.copy.height > 0.0 {
            field.push((ColorFocus::Copy, g.copy));
        }
        // The pick control sits beside Copy or else in the footer.
        let beside_copy = g.pick.width > 0.0 && g.pick.y == g.copy.y;
        if beside_copy {
            field.push((ColorFocus::Pick, g.pick));
        }
        let mut controls = Vec::new();
        if self.color_columns() {
            controls.extend(picker);
            controls.extend(original);
            controls.extend(field);
        } else {
            controls.extend(field);
            controls.extend(original);
            controls.extend(picker);
        }
        for (row, bounds) in g.rows.iter().flatten() {
            for index in 0..self.swatch_colors(*row).len() {
                controls.push((
                    ColorFocus::Swatch(*row, index),
                    self.swatch_cell(*bounds, index),
                ));
            }
        }
        if let Some(bounds) = self.save_button() {
            controls.push((ColorFocus::Save, bounds));
        }
        // Keyboard order follows the footer from left to right.
        controls.push((ColorFocus::Reset, g.reset));
        if !beside_copy && g.pick.width > 0.0 {
            controls.push((ColorFocus::Pick, g.pick));
        }
        controls.extend([(ColorFocus::Cancel, g.cancel), (ColorFocus::Apply, g.apply)]);
        controls
    }

    /// Whether activating a control would do anything.
    pub(in crate::settings_view) fn color_control_enabled(
        &self,
        focus: ColorFocus,
    ) -> bool {
        let Some(editor) = &self.color_editor else {
            return false;
        };
        match focus {
            ColorFocus::Apply => !editor.composing && editor_value(editor).is_some(),
            ColorFocus::Save | ColorFocus::Copy => editor.color.is_some(),
            _ => true,
        }
    }

    pub(in crate::settings_view) fn color_target(
        &self,
        x: f32,
        y: f32,
    ) -> Option<ColorFocus> {
        self.color_controls()
            .into_iter()
            .find(|(focus, rect)| {
                rect.contains(x, y) && self.color_control_enabled(*focus)
            })
            .map(|(focus, _)| focus)
    }
}

fn chips(x: f32, y: f32, font: f32, height: f32) -> [Rect; 3] {
    let width = font * 3.2;
    std::array::from_fn(|index| Rect {
        x: x + index as f32 * (width + 2.0),
        y,
        width,
        height,
    })
}
