//! Painting table mode: the rest of the pane is dimmed, the table is drawn on
//! the terminal's own cell grid where it was, and the last pane row says what
//! the keys do.
//!
//! Every label of a frame is painted after every rectangle, so a popup cannot
//! cover text by being drawn later: table text is clipped around it instead.
//! Work per frame is bounded by the pane: only rows on screen are visited.

use super::place::{Placed, Placement, Popup, Rect};
use super::{Action, TableView};
use crate::automexia::output_semantics::{classify_row, RowClassifier};
use crate::automexia::table_output::cell_width;
use crate::renderer::table_style::{Rule, TableStyle};
use crate::renderer::ui_theme::{self, color_u8, UiTheme};
use crate::renderer::{status_row_colors, RoleColors, RowStatus};
use automexia_ui_model::tables::{Explorer, SortDirection, Table, ELLIPSIS};
use rio_backend::config::{
    colors::Colors,
    presentation::{HighlightAppearance, TableAppearance},
};
use rio_backend::sugarloaf::{
    text::{DrawOpts, Text, TextCellAnchor, TextCellLayout},
    Sugarloaf,
};
use smallvec::SmallVec;
use unicode_segmentation::UnicodeSegmentation;

/// How much of the background color is laid over everything but the table.
const DIM: f32 = 0.62;
/// The keys, shown by `?`.
const HELP: [(&str, &str); 11] = [
    ("Arrows, hjkl", "Move"),
    ("Shift+Arrows", "Scroll without moving"),
    ("Enter", "Actions (or right click)"),
    ("/  s", "Filter, sort by column"),
    ("Space  a  r", "Mark row, mark all, reset"),
    ("y  Y  c", "Copy cell, rows, column"),
    ("Ctrl+C  f", "Copy table, choose format"),
    ("i  =  o  x", "Insert, only this value, link, actions"),
    ("Tab", "Older table (Shift+Tab: newer)"),
    ("Esc  q", "Leave table mode"),
    ("", "The terminal's text is never changed."),
];

pub(crate) trait TableCanvas {
    fn text_mut(&mut self) -> &mut Text;
    fn begin_modal_layer(&mut self);
    fn end_modal_layer(&mut self);
    fn paint_rect(&mut self, rect: Rect, color: [f32; 4]);
}

impl TableCanvas for Sugarloaf<'_> {
    fn text_mut(&mut self) -> &mut Text {
        Sugarloaf::text_mut(self)
    }
    fn begin_modal_layer(&mut self) {
        Sugarloaf::begin_modal_layer(self);
    }
    fn end_modal_layer(&mut self) {
        Sugarloaf::end_modal_layer(self);
    }
    fn paint_rect(&mut self, r: Rect, color: [f32; 4]) {
        self.rect(None, r.x, r.y, r.w, r.h, color, 0.0, 48);
    }
}

/// The user's table appearance, the same one inline tables use.
#[derive(Default)]
pub(crate) struct PaintOptions {
    pub colors: Colors,
    pub tables: TableAppearance,
    pub highlight: Option<HighlightAppearance>,
    pub kubernetes_highlight: Option<HighlightAppearance>,
}

#[derive(Clone, Copy)]
struct Ink {
    color: [f32; 4],
    bold: bool,
}

impl Ink {
    fn plain(color: [f32; 4]) -> Self {
        Self { color, bold: false }
    }
    fn bold(color: [f32; 4]) -> Self {
        Self { color, bold: true }
    }
}

fn alpha(color: [f32; 4], alpha: f32) -> [f32; 4] {
    [color[0], color[1], color[2], alpha]
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect {
        x,
        y,
        w: ((a.x + a.w).min(b.x + b.w) - x).max(0.0),
        h: ((a.y + a.h).min(b.y + b.h) - y).max(0.0),
    }
}

struct Pen<'a, C> {
    canvas: &'a mut C,
    view: &'a TableView,
    theme: UiTheme,
    /// Where a popup will be; text painted before it must stay out.
    hole: Option<Rect>,
}

impl<C: TableCanvas> Pen<'_, C> {
    fn rect(&mut self, rect: Rect, color: [f32; 4]) {
        if rect.w > 0.0 && rect.h > 0.0 && color[3] > 0.0 {
            self.canvas.paint_rect(rect, color);
        }
    }

    /// A one-pixel-or-so edge of a rectangle.
    fn outline(&mut self, r: Rect, weight: f32, color: [f32; 4]) {
        let w = weight.min(r.w / 2.0);
        let h = weight.min(r.h / 2.0);
        self.rect(Rect { h, ..r }, color);
        self.rect(
            Rect {
                y: r.y + r.h - h,
                h,
                ..r
            },
            color,
        );
        self.rect(Rect { w, ..r }, color);
        self.rect(
            Rect {
                x: r.x + r.w - w,
                w,
                ..r
            },
            color,
        );
    }

    /// Text on the cell grid. `x` is the left of its first cell, `top` the top
    /// of its row and `clip` the area it may ink.
    fn text(&mut self, x: f32, top: f32, text: &str, ink: Ink, clip: Rect) {
        let geometry = &self.view.geometry;
        let clip = intersect(clip, geometry.pane());
        let [cell_w, cell_h] = geometry.cell;
        if text.is_empty() || clip.w <= 0.0 || clip.h <= 0.0 {
            return;
        }
        // Split the clip around the popup, so no label shows through it.
        let mut pieces: SmallVec<[Rect; 2]> = SmallVec::new();
        match self
            .hole
            .filter(|hole| top < hole.y + hole.h - 0.5 && top + cell_h > hole.y + 0.5)
        {
            Some(hole) => {
                let left = Rect {
                    w: (hole.x - clip.x).min(clip.w),
                    ..clip
                };
                let start = (hole.x + hole.w).max(clip.x);
                let right = Rect {
                    x: start,
                    w: clip.x + clip.w - start,
                    ..clip
                };
                pieces.extend([left, right].into_iter().filter(|r| r.w > 0.0));
            }
            None => pieces.push(clip),
        }
        if pieces.is_empty() {
            return;
        }
        let mut anchors: SmallVec<[TextCellAnchor; 64]> = SmallVec::new();
        let mut column = 0usize;
        let mut end = 0usize;
        for (byte_offset, grapheme) in text.grapheme_indices(true) {
            // Nothing past the right edge of the clip is shaped.
            if x + column as f32 * cell_w >= clip.x + clip.w {
                break;
            }
            anchors.push(TextCellAnchor {
                byte_offset,
                column,
            });
            column += cell_width(grapheme);
            end = byte_offset + grapheme.len();
        }
        let text = &text[..end];
        let opts = DrawOpts {
            font_size: geometry.font,
            color: color_u8(ink.color),
            bold: ink.bold,
            ..DrawOpts::default()
        };
        for piece in pieces {
            let bounds = [piece.x, piece.y, piece.w, piece.h];
            let layout = TextCellLayout {
                cell_width: cell_w,
                anchors: &anchors,
            };
            match geometry.baseline {
                Some(baseline) => {
                    self.canvas.text_mut().draw_cells_baseline_clipped(
                        x,
                        top + cell_h - baseline,
                        text,
                        &opts,
                        layout,
                        bounds,
                    );
                }
                None => {
                    self.canvas.text_mut().draw_cells_clipped(
                        x,
                        top + (cell_h - geometry.font).max(0.0) / 2.0,
                        text,
                        &opts,
                        layout,
                        bounds,
                    );
                }
            }
        }
    }

    /// Text starting at a pane column, clipped to `width` cells.
    fn label(&mut self, column: usize, row: usize, width: usize, text: &str, ink: Ink) {
        let g = self.view.geometry;
        let clip = g.cells(column, width.min(g.columns.saturating_sub(column)), row, 1);
        self.text(clip.x, clip.y, text, ink, clip);
    }
}

/// What a row and its cells are painted with.
struct RowPaint {
    header: bool,
    /// Position among the shown rows, for banding.
    index: usize,
    status: Option<RowStatus>,
    /// A calm status stays on the cells that say it; when none does, the
    /// whole row keeps it, as inline tables do.
    narrow: bool,
    marked: bool,
    current: bool,
}

struct Tables<'a> {
    table: &'a Table,
    explorer: &'a Explorer,
    placement: Placement,
    style: TableStyle,
    roles: RoleColors,
    options: &'a PaintOptions,
}

impl TableView {
    pub(crate) fn draw(&self, canvas: &mut impl TableCanvas, options: &PaintOptions) {
        if !self.is_open() || self.geometry.columns == 0 || self.geometry.rows == 0 {
            return;
        }
        let theme = UiTheme::from_colors(&options.colors);
        canvas.begin_modal_layer();
        let menu = self.menu_box();
        let help = self.help_box();
        let mut pen = Pen {
            canvas,
            view: self,
            theme,
            hole: menu.as_ref().map(|(_, _, popup)| self.popup_rect(popup)),
        };
        match (self.table(), &self.explorer) {
            (Some(table), Some(explorer)) => {
                let tables = Tables {
                    table,
                    explorer,
                    placement: self.placement().unwrap_or_default(),
                    style: TableStyle::new(options.tables, options.colors),
                    roles: RoleColors::new(&theme),
                    options,
                };
                // The key list takes the table's place while it is read.
                if help.is_some() {
                    pen.dim(&Placement::default());
                } else {
                    pen.dim(&tables.placement);
                    pen.table(&tables);
                }
                pen.bar(table, explorer);
            }
            _ => pen.message(),
        }
        if let Some((actions, selected, popup)) = menu {
            pen.hole = None;
            pen.menu(&actions, selected, popup);
        }
        if let Some(help) = help {
            pen.help(help);
        }
        canvas.end_modal_layer();
    }

    pub(super) fn popup_rect(&self, popup: &Popup) -> Rect {
        self.geometry
            .cells(popup.column, popup.width, popup.row, popup.height)
    }

    /// Where the key list is shown, in pane cells: column, row, width, height.
    pub(super) fn help_box(&self) -> Option<[usize; 4]> {
        if !self.help {
            return None;
        }
        let keys = HELP.iter().map(|(key, _)| cell_width(key)).max()?;
        let words = HELP.iter().map(|(_, word)| cell_width(word)).max()?;
        let width = (keys + words + 6).min(self.geometry.columns);
        let height = (HELP.len() + 2).min(self.geometry.table_area());
        Some([
            (self.geometry.columns - width) / 2,
            (self.geometry.table_area() - height) / 2,
            width,
            height,
        ])
    }
}

impl<C: TableCanvas> Pen<'_, C> {
    /// Dim everything the table does not cover.
    fn dim(&mut self, placement: &Placement) {
        let g = self.view.geometry;
        let color = alpha(self.theme.background, DIM);
        let top = placement.top.min(g.table_area());
        let end = placement.band_end.clamp(top, g.table_area());
        self.rect(g.band(0, top), color);
        self.rect(g.band(end, g.table_area() - end), color);
    }

    fn table(&mut self, t: &Tables<'_>) {
        let view = self.view;
        let g = view.geometry;
        let top = t.placement.top;
        if t.placement.band_end <= top {
            return; // The pane has only room for the mode bar.
        }
        let band = g.band(top, t.placement.band_end - top);
        self.rect(band, t.options.colors.background.0);
        // The accent strip says these rows are live.
        self.rect(
            Rect {
                x: (g.origin[0] - 4.0).max(0.0),
                w: 2.0,
                ..band
            },
            self.theme.accent,
        );
        let width = view.shape.width(t.table);
        let columns = width.saturating_sub(view.left).min(g.columns);
        let stroke = t.style.stroke(1.0);
        let mut classifier = RowClassifier::default();
        // The header teaches the classifier the columns before any row does.
        if let Some(row) = t.explorer.header_row() {
            classifier.classify(&t.table.source()[row]);
        }
        let starts = t.table.column_starts();
        for line in &t.placement.lines {
            let status = line.position.and_then(|_| {
                status_row_colors(
                    classifier.classify(&t.table.source()[line.row]),
                    t.options.highlight,
                    t.options.kubernetes_highlight,
                    &t.options.colors,
                )
            });
            let narrow = t.options.tables.semantic_colors_on()
                && status.is_some_and(|status| {
                    status.is_calm()
                        && starts.iter().enumerate().any(|(column, start)| {
                            let end = starts
                                .get(column + 1)
                                .copied()
                                .unwrap_or(t.table.width());
                            t.table
                                .visible_range(
                                    line.row,
                                    *start,
                                    end.saturating_sub(*start),
                                    cell_width,
                                )
                                .is_some_and(|range| {
                                    says(&t.table.source()[line.row][range.bytes], status)
                                })
                        })
                });
            let paint = RowPaint {
                header: line.position.is_none(),
                index: line.position.unwrap_or(0),
                status,
                narrow,
                marked: line.position.is_some() && t.explorer.is_marked(line.row),
                current: line.position == Some(t.explorer.cursor()),
            };
            self.row(t, line, &paint, columns);
        }
        if t.options.tables.column_lines_on() {
            for boundary in self.boundaries(t) {
                if let Some(column) = boundary
                    .checked_sub(view.left)
                    .filter(|c| *c > 0 && *c < columns)
                {
                    let x = g.origin[0] + column as f32 * g.cell[0];
                    let height = t.placement.lines.last().map_or(0, |l| l.y + l.height);
                    t.style.line(
                        [
                            x,
                            band.y,
                            stroke,
                            (height.saturating_sub(top)) as f32 * g.cell[1],
                        ],
                        edges(band),
                        true,
                        Rule::Hairline,
                        |[x, y, w, h], color| self.rect(Rect { x, y, w, h }, color),
                    );
                }
            }
        }
        self.thumbs(t, band);
        if t.explorer.shown().is_empty() {
            let row = t.placement.lines.last().map_or(top, |l| l.y + l.height);
            if row < g.table_area() {
                self.label(
                    0,
                    row,
                    g.columns,
                    "No rows match the filter.",
                    Ink::plain(self.theme.muted_text),
                );
            }
        }
    }

    /// Cells where one column ends and the next begins.
    fn boundaries(&self, t: &Tables<'_>) -> SmallVec<[usize; 16]> {
        match &self.view.shape.laid {
            Some(laid) => laid.columns.iter().map(|c| c.x + c.width).collect(),
            None => t.table.separators().iter().copied().collect(),
        }
    }

    fn row(&mut self, t: &Tables<'_>, line: &Placed, paint: &RowPaint, columns: usize) {
        let view = self.view;
        let g = view.geometry;
        let background = t.options.colors.background.0;
        let status_background = paint.status.and_then(|status| status.background);
        let row_rect = g.cells(0, columns, line.y, line.height);
        let base = |column: usize| {
            if paint.header {
                t.style.background(true, 0, column)
            } else if let Some(color) = status_background {
                ui_theme::over(background, color)
            } else {
                t.style.background(false, paint.index, column)
            }
        };
        self.rect(row_rect, base(0));
        if let Some(laid) = &view.shape.laid {
            for (column, cell) in laid.columns.iter().enumerate().skip(1) {
                self.rect(
                    g.cells(cell.x, cell.width, line.y, line.height),
                    base(column),
                );
            }
        }
        if paint.marked {
            self.rect(row_rect, alpha(self.theme.accent, 0.18));
            // A bar in the margin marks a row without relying on color.
            self.rect(
                Rect {
                    x: (g.origin[0] - 8.0).max(0.0),
                    w: 3.0,
                    ..row_rect
                },
                self.theme.accent,
            );
        }
        if paint.current {
            self.rect(row_rect, alpha(self.theme.outline, 0.16));
        }
        let cursor = (paint.current && t.explorer.has_columns())
            .then(|| view.shape.column(t.table, t.explorer.cursor_column()))
            .flatten()
            .and_then(|(start, width)| {
                let end = (start + width).min(view.left + g.columns);
                let start = start.max(view.left);
                (start < end)
                    .then(|| g.cells(start - view.left, end - start, line.y, line.height))
            });
        if let Some(cell) = cursor {
            self.rect(cell, alpha(self.theme.outline, 0.28));
            self.outline(cell, 1.5, self.theme.outline);
        }
        let tables = &t.options.tables;
        let stroke = t.style.stroke(1.0);
        // The rule under this row: the header edge, or a line between rows.
        let edge = if paint.header {
            tables.header_separator_on().then_some(Rule::Header)
        } else {
            tables.row_lines_on().then_some(Rule::Hairline)
        };
        if let Some(rule) = edge {
            t.style.line(
                [
                    row_rect.x,
                    row_rect.y + row_rect.h - stroke,
                    row_rect.w,
                    stroke,
                ],
                edges(row_rect),
                false,
                rule,
                |[x, y, w, h], color| self.rect(Rect { x, y, w, h }, color),
            );
        }
        self.row_text(t, line, paint, &base);
    }

    /// The color of one cell's text: a status, then the user's table colors,
    /// then the shape of the value, then the terminal's foreground.
    fn cell_ink(
        &self,
        t: &Tables<'_>,
        paint: &RowPaint,
        column: usize,
        value: &str,
        role: Option<[f32; 4]>,
        background: [f32; 4],
    ) -> Ink {
        let tables = &t.options.tables;
        let custom = t.style.foreground(paint.header, paint.index, column);
        let foreground = t.options.colors.foreground;
        if paint.header {
            return Ink {
                color: custom.unwrap_or_else(|| {
                    t.style.inherited_foreground(foreground, background)
                }),
                bold: tables.header_bold_on(),
            };
        }
        let status = paint.status.and_then(|status| {
            (!paint.narrow || says(value, status))
                .then_some(status.foreground)
                .flatten()
        });
        Ink::plain(status.or(custom).unwrap_or_else(|| {
            let color = role
                .filter(|_| tables.semantic_colors_on())
                .unwrap_or(foreground);
            t.style.inherited_foreground(color, background)
        }))
    }

    fn row_text(
        &mut self,
        t: &Tables<'_>,
        line: &Placed,
        paint: &RowPaint,
        base: &impl Fn(usize) -> [f32; 4],
    ) {
        let view = self.view;
        let g = view.geometry;
        let [cell_w, cell_h] = g.cell;
        let top = g.origin[1] + line.y as f32 * cell_h;
        let row_clip = g.band(line.y, line.height);
        let source = &t.table.source()[line.row];
        let sort = t.explorer.sort().filter(|_| paint.header);
        let arrow = |direction| match direction {
            SortDirection::Ascending => "↑",
            SortDirection::Descending => "↓",
        };
        let x_at = |cell: usize| g.origin[0] + (cell as f32 - view.left as f32) * cell_w;
        if let Some(laid) = &view.shape.laid {
            let Some(row) = laid.rows.get(line.row) else {
                return;
            };
            for (column, (cell, at)) in row.cells.iter().zip(&laid.columns).enumerate() {
                let left = x_at(at.content_x + cell.leading_cells);
                let right = x_at(at.content_x + at.content_width);
                let clip = intersect(
                    Rect {
                        x: left,
                        w: right - left,
                        ..row_clip
                    },
                    row_clip,
                );
                let value = source.get(cell.source_bytes.clone()).unwrap_or_default();
                let ink = self.cell_ink(
                    t,
                    paint,
                    column,
                    value,
                    t.roles.color(cell.role),
                    base(column),
                );
                let mut end = 0;
                for (index, fragment) in
                    cell.fragments.iter().take(line.height).enumerate()
                {
                    let Some(text) = source.get(fragment.bytes.clone()) else {
                        continue;
                    };
                    let row_top = top + index as f32 * cell_h;
                    self.text(left, row_top, text, ink, clip);
                    end = fragment.source_cells.len();
                    // A clipped value ends with one generated cell.
                    if cell.ellipsis && index + 1 == cell.fragments.len() {
                        self.text(
                            left + end as f32 * cell_w,
                            row_top,
                            ELLIPSIS,
                            Ink::plain(self.theme.muted_text),
                            clip,
                        );
                    }
                }
                if let Some(sort) = sort.filter(|sort| sort.column == column) {
                    // After the name, in the column's padding when the name
                    // fills the content, with one cell of air when it fits.
                    let edge = at.x + at.width;
                    let after = at.content_x + cell.leading_cells + end;
                    let at_cell = (after + usize::from(after + 2 <= edge))
                        .min(edge.saturating_sub(1));
                    self.text(
                        x_at(at_cell),
                        top,
                        arrow(sort.direction),
                        Ink::bold(self.theme.accent),
                        Rect {
                            x: x_at(at.x),
                            w: at.width as f32 * cell_w,
                            ..row_clip
                        },
                    );
                }
            }
            return;
        }
        // The rows as printed, panned horizontally.
        let starts = t.table.column_starts();
        let right = view.left + g.columns;
        for (column, start) in starts.iter().copied().enumerate() {
            let next = starts.get(column + 1).copied().unwrap_or(t.table.width());
            let (from, to) = (start.max(view.left), next.min(right));
            if from >= to {
                continue;
            }
            let Some(range) =
                t.table.visible_range(line.row, from, to - from, cell_width)
            else {
                continue;
            };
            let value = &source[range.bytes];
            let ink = self.cell_ink(t, paint, column, value, None, base(column));
            let at = from - view.left + range.leading_cells;
            let clip =
                intersect(g.cells(from - view.left, to - from, line.y, 1), g.pane());
            self.text(g.origin[0] + at as f32 * cell_w, top, value, ink, clip);
            if let Some(sort) = sort.filter(|sort| sort.column == column) {
                let end = at + cell_width(value.trim_end());
                let limit = to - view.left;
                let gap = usize::from(end + 2 < limit);
                if end + gap < limit {
                    self.text(
                        g.origin[0] + (end + gap) as f32 * cell_w,
                        top,
                        arrow(sort.direction),
                        Ink::bold(self.theme.accent),
                        clip,
                    );
                }
            }
        }
    }

    /// Where more rows or columns are, when they do not all fit.
    fn thumbs(&mut self, t: &Tables<'_>, band: Rect) {
        let view = self.view;
        let g = view.geometry;
        let shown = t.explorer.shown().len();
        let data_lines = t
            .placement
            .lines
            .iter()
            .filter(|line| line.position.is_some())
            .count();
        if data_lines < shown && shown > 0 {
            let start = t
                .placement
                .lines
                .iter()
                .find(|line| line.position.is_some())
                .map_or(t.placement.top, |line| line.y);
            let track = g.band(start, g.table_area().saturating_sub(start));
            let size = (track.h * data_lines as f32 / shown as f32)
                .max(8.0)
                .min(track.h);
            let travel = track.h - size;
            let last = shown.saturating_sub(data_lines).max(1);
            let y = track.y + travel * (view.first as f32 / last as f32).min(1.0);
            self.rect(
                Rect {
                    x: track.x + track.w - 3.0,
                    y,
                    w: 3.0,
                    h: size,
                },
                alpha(self.theme.outline, 0.8),
            );
        }
        let max_left = view.max_left();
        if max_left > 0 {
            let total = view.shape.width(t.table) as f32;
            let size = (band.w * g.columns as f32 / total).max(8.0).min(band.w);
            self.rect(
                Rect {
                    x: band.x + (band.w - size) * view.left as f32 / max_left as f32,
                    y: band.y + band.h - 2.0,
                    w: size,
                    h: 2.0,
                },
                alpha(self.theme.outline, 0.8),
            );
        }
    }

    /// The badge naming the mode, then its width in cells.
    fn badge(&mut self, row: usize) -> usize {
        const BADGE: &str = " TABLE ";
        let g = self.view.geometry;
        let width = BADGE.len().min(g.columns);
        self.rect(g.cells(0, width, row, 1), self.theme.accent);
        self.label(0, row, width, BADGE, Ink::bold(self.theme.background));
        width + 1
    }

    fn bar_background(&mut self, row: usize, height: usize) {
        let band = self.view.geometry.band(row, height);
        self.rect(band, self.theme.surface);
        self.rect(Rect { h: 1.0, ..band }, self.theme.border);
    }

    /// The last pane row: what is shown on the left, the keys on the right.
    fn bar(&mut self, table: &Table, explorer: &Explorer) {
        let view = self.view;
        let g = view.geometry;
        let row = g.rows - 1;
        self.bar_background(row, 1);
        let mut left = self.badge(row);
        let (status, ink) = if view.editing.is_some() {
            (
                format!(
                    "/{}{}▏  {} of {} rows",
                    explorer.filter(),
                    view.composing,
                    explorer.shown().len(),
                    explorer.total()
                ),
                Ink::bold(self.theme.text),
            )
        } else if let Some(notice) = &view.notice {
            (notice.clone(), Ink::bold(self.theme.text))
        } else {
            (
                explorer.status(table, g.columns >= 120),
                Ink::plain(self.theme.text),
            )
        };
        // Keep the end of a long filter on screen, where the typing is.
        let room = g.columns.saturating_sub(left);
        let status = if view.editing.is_some() {
            tail(&status, room)
        } else {
            status.as_str()
        };
        self.label(left, row, room, status, ink);
        left += cell_width(status) + 2;
        let hints: &[&str] = if view.editing.is_some() {
            &["Enter keep", "Esc cancel", "Ctrl+U clear"]
        } else if view.menu.is_some() {
            &["Enter run", "Esc close"]
        } else if view.help {
            &["Any_key close"]
        } else if view.scan.has_others() {
            &[
                "Esc exit",
                "? keys",
                "Enter actions",
                "/ filter",
                "Tab other_table",
                "s sort",
            ]
        } else {
            &["Esc exit", "? keys", "Enter actions", "/ filter", "s sort"]
        };
        self.hints(row, left, hints);
    }

    /// Right-aligned `key word` pairs, dropping the last ones that do not fit.
    /// An underscore stands for a space that does not separate key and word.
    fn hints(&mut self, row: usize, from: usize, hints: &[&str]) {
        let columns = self.view.geometry.columns;
        let room = columns.saturating_sub(from + 1);
        let mut used = 0;
        let count = hints
            .iter()
            .take_while(|hint| {
                used += cell_width(hint) + usize::from(used > 0) * 3;
                used <= room
            })
            .count();
        let width: usize = hints[..count].iter().map(|h| cell_width(h)).sum::<usize>()
            + count.saturating_sub(1) * 3;
        let mut column = columns.saturating_sub(width + 1);
        for hint in &hints[..count] {
            let (key, word) = hint.split_once(' ').unwrap_or((hint, ""));
            let (key, word) = (key.replace('_', " "), word.replace('_', " "));
            self.label(
                column,
                row,
                cell_width(&key),
                &key,
                Ink::bold(self.theme.text),
            );
            column += cell_width(&key) + 1;
            self.label(
                column,
                row,
                cell_width(&word),
                &word,
                Ink::plain(self.theme.muted_text),
            );
            column += cell_width(&word) + 2;
        }
    }

    /// No table to act on: say why on the last rows, and leave the rest alone.
    fn message(&mut self) {
        let g = self.view.geometry;
        let lines = wrap(self.view.message(), g.columns.saturating_sub(8).max(1));
        let height = lines.len().min(g.rows).min(4);
        let top = g.rows - height;
        self.bar_background(top, height);
        self.badge(top);
        for (index, line) in lines.iter().take(height).enumerate() {
            self.label(8, top + index, g.columns, line, Ink::plain(self.theme.text));
        }
        let last = lines
            .get(height.saturating_sub(1))
            .map_or(0, |l| cell_width(l));
        self.hints(g.rows - 1, 8 + last + 2, &["Esc close"]);
    }

    fn menu(&mut self, actions: &[Action], selected: usize, popup: Popup) {
        let view = self.view;
        let area = view.popup_rect(&popup);
        self.rect(area, self.theme.raised);
        for (line, (index, action)) in actions
            .iter()
            .enumerate()
            .skip(popup.first)
            .take(popup.height)
            .enumerate()
        {
            let row = popup.row + line;
            if index == selected {
                self.rect(
                    view.geometry.cells(popup.column, popup.width, row, 1),
                    alpha(self.theme.accent, 0.32),
                );
            }
            let key = action.key();
            let label_width = popup.width.saturating_sub(cell_width(key) + 3);
            self.label(
                popup.column + 1,
                row,
                label_width,
                &view.action_label(*action),
                Ink::plain(self.theme.text),
            );
            self.label(
                popup.column + popup.width.saturating_sub(cell_width(key) + 1),
                row,
                cell_width(key),
                key,
                Ink::plain(self.theme.muted_text),
            );
        }
        self.outline(area, 1.0, self.theme.outline);
    }

    fn help(&mut self, [column, row, width, height]: [usize; 4]) {
        let area = self.view.geometry.cells(column, width, row, height);
        self.rect(area, self.theme.raised);
        self.outline(area, 1.0, self.theme.outline);
        let keys = HELP
            .iter()
            .map(|(key, _)| cell_width(key))
            .max()
            .unwrap_or(0);
        for (line, (key, word)) in HELP.iter().take(height.saturating_sub(2)).enumerate()
        {
            let y = row + 1 + line;
            self.label(column + 2, y, keys, key, Ink::bold(self.theme.text));
            self.label(
                column + keys + 4,
                y,
                width.saturating_sub(keys + 5),
                word,
                Ink::plain(self.theme.muted_text),
            );
        }
    }
}

/// A rectangle as the left, top, right and bottom that table rules clip to.
fn edges(r: Rect) -> [f32; 4] {
    [r.x, r.y, r.x + r.w, r.y + r.h]
}

/// Whether a cell's own text carries the row's status.
fn says(value: &str, status: RowStatus) -> bool {
    classify_row(value).and_then(|c| c.severity) == Some(status.severity)
}

/// The end of `text` that fits in `cells`.
fn tail(text: &str, cells: usize) -> &str {
    let mut width = cell_width(text);
    let mut start = 0;
    for (index, grapheme) in text.grapheme_indices(true) {
        if width <= cells {
            break;
        }
        width = width.saturating_sub(cell_width(grapheme));
        start = index + grapheme.len();
    }
    &text[start..]
}

/// Greedy word wrap for the short fixed messages.
fn wrap(message: &str, width: usize) -> SmallVec<[String; 4]> {
    let mut lines: SmallVec<[String; 4]> = SmallVec::new();
    for word in message.split(' ') {
        match lines.last_mut() {
            Some(line) if cell_width(line) + 1 + cell_width(word) <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}
