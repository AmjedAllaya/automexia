//! Shared-edge inline table paint. Geometry and glyphs are clipped to the pane.
use super::table_style::{Rule, TableStyle};
use super::ui_theme::{self, color_u8, UiTheme};
use crate::automexia::api::SemanticSeverity;
use crate::automexia::output_semantics::{OutputClassification, OutputDomain};
use crate::context::renderable::RenderableContent;
use automexia_ui_model::tables::{CellRole, TableRowKind, ELLIPSIS};
use rio_backend::config::{
    colors::{AnsiColor, NamedColor},
    presentation::{
        CommandOutputAppearance, HighlightAppearance, HighlightStyle, TableAppearance,
    },
};
use rio_backend::crosswords::style::{Style, StyleFlags};
use rio_backend::{
    config::colors::Colors,
    sugarloaf::{
        text::{DrawOpts, Text, TextCellAnchor, TextCellLayout},
        Sugarloaf,
    },
};
use smallvec::SmallVec;
use unicode_segmentation::UnicodeSegmentation;

pub(super) trait Canvas {
    fn text(&mut self) -> &mut Text;
    fn rect(&mut self, bounds: [f32; 4], color: [f32; 4]);
}
impl Canvas for Sugarloaf<'_> {
    fn text(&mut self) -> &mut Text {
        self.text_mut()
    }
    fn rect(&mut self, [x, y, w, h]: [f32; 4], color: [f32; 4]) {
        Sugarloaf::rect(self, None, x, y, w, h, color, 0.0, 4);
    }
}

fn clipped_rect(
    [x, y, w, h]: [f32; 4],
    [left, top, right, bottom]: [f32; 4],
) -> Option<[f32; 4]> {
    let x1 = x.max(left);
    let y1 = y.max(top);
    let x2 = (x + w).min(right);
    let y2 = (y + h).min(bottom);
    (x2 > x1 && y2 > y1).then_some([x1, y1, x2 - x1, y2 - y1])
}

/// Typographic colors for value shapes, derived from the terminal palette so a
/// theme change retargets them. Explicit table, status, ANSI and selection
/// colors always keep priority over these.
pub(crate) struct RoleColors {
    muted: [f32; 4],
    number: [f32; 4],
    network: [f32; 4],
    path: [f32; 4],
}

impl RoleColors {
    pub(crate) fn new(theme: &UiTheme) -> Self {
        // A path is mostly plain text with a cool lean toward the accent, so it
        // reads as one unit without competing with status and number colors.
        let path = std::array::from_fn(|channel| {
            theme.text[channel] * 0.62 + theme.accent[channel] * 0.38
        });
        Self {
            muted: theme.muted_text,
            number: theme.blue,
            network: theme.purple,
            path,
        }
    }
    pub(crate) fn color(&self, role: CellRole) -> Option<[f32; 4]> {
        match role {
            CellRole::Plain => None,
            CellRole::Id | CellRole::Time => Some(self.muted),
            CellRole::Number => Some(self.number),
            CellRole::Network => Some(self.network),
            CellRole::Path => Some(self.path),
        }
    }
}

/// The status color a classified row gets under the user's highlight settings.
#[derive(Clone, Copy)]
pub(crate) struct RowStatus {
    pub foreground: Option<[f32; 4]>,
    /// Still translucent; composite it over the terminal background.
    pub background: Option<[f32; 4]>,
    pub severity: SemanticSeverity,
}

impl RowStatus {
    /// A calm status marks only the cells that carry it; alerts keep the whole
    /// row.
    pub(crate) fn is_calm(&self) -> bool {
        matches!(
            self.severity,
            SemanticSeverity::Success | SemanticSeverity::Info | SemanticSeverity::Debug
        )
    }
}

/// Every table surface derives a row's status the same way.
pub(crate) fn status_row_colors(
    classification: Option<OutputClassification>,
    highlight: Option<HighlightAppearance>,
    kubernetes_highlight: Option<HighlightAppearance>,
    colors: &Colors,
) -> Option<RowStatus> {
    let classification = classification?;
    let appearance = match classification.domain {
        OutputDomain::General => highlight,
        OutputDomain::Kubernetes => kubernetes_highlight,
        OutputDomain::Uncertain => None,
    }?;
    let severity = classification.severity?;
    let tint = (appearance.style != HighlightStyle::Foreground)
        .then(|| {
            crate::automexia::presentation::output_background(
                &appearance,
                colors,
                severity,
            )
        })
        .flatten();
    let foreground = (appearance.style != HighlightStyle::Background).then(|| {
        crate::automexia::presentation::output_ink(&appearance, colors, severity, tint)
            .map(|channel| f32::from(channel) / 255.0)
    });
    let background = tint.map(|color| color.map(|channel| f32::from(channel) / 255.0));
    Some(RowStatus {
        foreground,
        background,
        severity,
    })
}

/// One generated ellipsis cell. It has no source text: it never joins the
/// copied selection and never changes where the clipped value starts.
#[allow(clippy::too_many_arguments)]
fn draw_ellipsis(
    canvas: &mut impl Canvas,
    run_clip: [f32; 4],
    left: f32,
    line_top: f32,
    cell: [f32; 2],
    font: f32,
    baseline: Option<f32>,
    color: [f32; 4],
    background: [f32; 4],
) {
    let [cell_w, cell_h] = cell;
    canvas.rect(run_clip, background);
    let opts = DrawOpts {
        font_size: font,
        color: color_u8(color),
        ..DrawOpts::default()
    };
    let anchors = [TextCellAnchor {
        byte_offset: 0,
        column: 0,
    }];
    let layout = TextCellLayout {
        cell_width: cell_w,
        anchors: &anchors,
    };
    if let Some(baseline) =
        baseline.filter(|v| v.is_finite() && *v >= 0.0 && *v <= cell_h)
    {
        canvas.text().draw_cells_baseline_clipped(
            left,
            line_top + cell_h - baseline,
            ELLIPSIS,
            &opts,
            layout,
            run_clip,
        );
    } else {
        canvas.text().draw_cells_clipped(
            left,
            line_top + (cell_h - font).max(0.0) / 2.0,
            ELLIPSIS,
            &opts,
            layout,
            run_clip,
        );
    }
}

#[derive(Clone, Copy)]
pub(super) struct PaintOptions<'a> {
    pub colors: Colors,
    pub tables: TableAppearance,
    /// Canonical terminal baseline, logical pixels measured from cell bottom.
    pub cell_baseline: Option<f32>,
    pub highlight: Option<HighlightAppearance>,
    pub kubernetes_highlight: Option<HighlightAppearance>,
    pub preserve_selection_foreground: bool,
    pub active: bool,
    pub command_output: Option<CommandOutputAppearance>,
    /// Normalized, ordered, pane-local completion anchors from command_info.
    pub command_results: &'a [crate::automexia::ui::CommandResultAnchor],
    pub pulse: Option<&'a super::command_results::CommandResults>,
}

impl Default for PaintOptions<'_> {
    fn default() -> Self {
        Self {
            colors: Colors::default(),
            tables: TableAppearance::default(),
            cell_baseline: None,
            highlight: None,
            kubernetes_highlight: None,
            preserve_selection_foreground: false,
            active: true,
            command_output: None,
            command_results: &[],
            pulse: None,
        }
    }
}

/// Where one line of one cell starts and ends, and whether its first and last
/// grapheme are selected. Only gathered while a selection exists: it lets the
/// gutter between two selected cells be filled so a selection reads as one band.
struct SelectionEdge {
    line: usize,
    left: f32,
    right: f32,
    top: f32,
    height: f32,
    first: bool,
    last: bool,
}

pub(super) fn draw(
    canvas: &mut impl Canvas,
    content: &RenderableContent,
    [x, y, cell_w, cell_h]: [f32; 4],
    font: f32,
    scale: f32,
    options: PaintOptions<'_>,
    source_colors: impl Fn(&Style) -> ([f32; 4], [f32; 4]),
) {
    if ![x, y, cell_w, cell_h, font, scale]
        .iter()
        .all(|v| v.is_finite())
        || cell_w <= 0.0
        || cell_h <= 0.0
        || scale <= 0.0
    {
        return;
    }
    let colors = options.colors;
    let now = std::time::Instant::now();
    let theme = UiTheme::from_colors(&colors);
    let clip = [
        x,
        y,
        x + content.columns as f32 * cell_w,
        y + content.screen_lines as f32 * cell_h,
    ];
    let table_style = TableStyle::new(options.tables, colors);
    let semantic = options.tables.semantic_colors_on();
    let role_colors = RoleColors::new(&theme);
    let stroke = table_style.stroke(scale);
    let snap = |v: f32| (v * scale).round() / scale;
    let mut selection_edges: Vec<SelectionEdge> = Vec::new();
    for (si, surface) in content.inline_tables.surfaces.iter().enumerate() {
        let mut classifier = crate::automexia::output_semantics::RowClassifier::default();
        let width = surface.layout.width as f32 * cell_w;
        let mut extent: Option<(f32, f32)> = None;
        let mut data_rows = 0;
        for (ri, row) in surface.layout.rows.iter().enumerate() {
            let data_row = data_rows;
            if row.kind != TableRowKind::Header && row.kind != TableRowKind::Rule {
                data_rows += 1;
            }
            // Visit retained headers even when their painted rows are offscreen.
            // One pane-local classifier owns both raw and tabulated output.
            let classification = classifier.classify(&surface.table.source()[ri]);
            let Some((first, height)) =
                content
                    .inline_tables
                    .row_geometry(si, ri, &content.command_rows)
            else {
                continue;
            };
            let top = y + first as f32 * cell_h;
            let bottom = top + height as f32 * cell_h;
            if bottom <= clip[1] || top >= clip[3] {
                continue;
            }
            let is_header = row.kind == TableRowKind::Header;
            let is_rule = row.kind == TableRowKind::Rule;
            // One bounded classification per visible logical source row, never
            // a wrapped fragment. Explicit ANSI and selection still win below.
            // Headers and rulers are structure, never a status: every table's header
            // looks the same whatever its first words classify as.
            let classification =
                (!is_rule && !is_header).then_some(classification).flatten();
            let status = status_row_colors(
                classification,
                options.highlight,
                options.kubernetes_highlight,
                &colors,
            );
            let row_foreground = status.and_then(|status| status.foreground);
            let status_background = status.and_then(|status| status.background);
            // A calm status narrows to the cells whose own text carries it.
            // When no cell does, the whole row keeps the status color.
            let status_cells = status
                .filter(|status| semantic && !is_header && status.is_calm())
                .and_then(|status| {
                    surface
                        .cell_severities()
                        .get(ri)
                        .filter(|cells| cells.contains(&Some(status.severity)))
                        .map(|cells| (cells.as_slice(), status.severity))
                });
            let command_background = (!is_header
                && !is_rule
                && content.hint_matches.is_none()
                && content.hint_labels.is_none()
                && !crate::automexia::output_semantics::protects_command_background(
                    classification,
                    options.highlight.is_some(),
                ))
            .then(|| {
                let appearance = options.command_output?;
                // Command projection and row layout reach the same physical
                // edge through different floating-point sums. Compare painted
                // pixel boundaries so fractional scale cannot drop the last row.
                let visible_top = snap(top.max(clip[1]));
                let visible_bottom = snap(bottom.min(clip[3]));
                // Lookup in the owner's sorted anchors is logarithmic; never
                // scan terminal history or rebuild table recognition here.
                let index = options
                    .command_results
                    .partition_point(|anchor| snap(anchor.y) <= visible_top);
                let anchor = options.command_results.get(index)?;
                let start = anchor.output_top?;
                if !start.is_finite()
                    || snap(start) > visible_top
                    || visible_bottom > snap(anchor.y)
                {
                    return None;
                }
                Some(super::command_results::command_background_color(
                    anchor,
                    appearance,
                    &colors,
                    options
                        .pulse
                        .map_or(0.0, |pulse| pulse.pulse_alpha_for(anchor, now)),
                ))
            })
            .flatten();
            let edge = snap((top + bottom) / 2.0);
            let extent_top = if is_rule { edge } else { top };
            let extent_bottom = if is_rule { edge + stroke } else { bottom };
            extent = Some(
                extent.map_or((extent_top, extent_bottom), |(a, _)| (a, extent_bottom)),
            );
            if let Some(rect) = clipped_rect([x, top, width, bottom - top], clip) {
                canvas.rect(
                    rect,
                    if is_rule {
                        theme.background
                    } else if is_header && options.tables.header_background.is_some() {
                        table_style.background(true, data_row, 0)
                    } else if let Some(color) = status_background.or(command_background) {
                        ui_theme::over(colors.background.0, color)
                    } else {
                        table_style.background(is_header, data_row, 0)
                    },
                );
            }
            if is_rule {
                let after_header = ri
                    .checked_sub(1)
                    .and_then(|previous| surface.layout.rows.get(previous))
                    .is_some_and(|previous| previous.kind == TableRowKind::Header);
                let framing = ri == 0 || ri + 1 == surface.layout.rows.len();
                if if framing {
                    options.tables.outer_border_on()
                } else if after_header {
                    options.tables.header_separator_on()
                } else {
                    options.tables.row_lines_on()
                } {
                    table_style.line(
                        [x, edge, width, stroke],
                        clip,
                        false,
                        if framing {
                            Rule::Frame
                        } else if after_header {
                            Rule::Header
                        } else {
                            Rule::Hairline
                        },
                        |rect, color| canvas.rect(rect, color),
                    );
                }
                continue;
            }
            // Structural ruler rows own their shared horizontal edge. Ordinary
            // rows draw one boundary only when no explicit ruler follows them.
            let next_is_rule = surface
                .layout
                .rows
                .get(ri + 1)
                .is_some_and(|next| next.kind == TableRowKind::Rule);
            for (ci, cell) in row.cells.iter().enumerate() {
                let column = &surface.layout.columns[ci];
                let cell_left =
                    x + (column.content_x + cell.leading_cells) as f32 * cell_w;
                let cell_right =
                    x + (column.content_x + column.content_width) as f32 * cell_w;
                let decoration = table_style.background(is_header, data_row, ci);
                let custom_foreground = table_style.foreground(is_header, data_row, ci);
                let cell_background =
                    if is_header && options.tables.header_background.is_some() {
                        decoration
                    } else if let Some(color) = status_background {
                        ui_theme::over(colors.background.0, color)
                    } else if let Some(color) = command_background {
                        ui_theme::over(decoration, color)
                    } else {
                        decoration
                    };
                // Precedence: a status color, then the user's explicit cell
                // color, then the value's typographic role. ANSI and
                // selection are applied per run below and always win.
                let status_tint = match status_cells {
                    Some((cells, severity)) => (cells.get(ci).copied().flatten()
                        == Some(severity))
                    .then_some(row_foreground)
                    .flatten(),
                    None => row_foreground,
                };
                let foreground_override = if is_header {
                    custom_foreground
                } else {
                    status_tint.or(custom_foreground).or_else(|| {
                        semantic
                            .then(|| role_colors.color(cell.role))
                            .flatten()
                            .map(|color| {
                                table_style.inherited_foreground(color, cell_background)
                            })
                    })
                };
                if let Some(bounds) = clipped_rect(
                    [
                        x + column.x as f32 * cell_w,
                        top,
                        column.width as f32 * cell_w,
                        bottom - top,
                    ],
                    clip,
                ) {
                    canvas.rect(bounds, cell_background);
                }
                for (line, fragment) in cell.fragments.iter().enumerate() {
                    let line_top = top + line as f32 * cell_h;
                    if line_top + cell_h <= clip[1] || line_top >= clip[3] {
                        continue;
                    }
                    let Some(bounds) = clipped_rect(
                        [
                            cell_left,
                            line_top + 1.0 / scale,
                            cell_right - cell_left,
                            cell_h - 2.0 / scale,
                        ],
                        clip,
                    ) else {
                        continue;
                    };
                    let value = &surface.table.source()[ri][fragment.bytes.clone()];
                    let mut paint_run =
                        |bytes: std::ops::Range<usize>,
                         start: usize,
                         width: usize,
                         style: Style,
                         selected: bool,
                         hovered: bool| {
                            let left = cell_left + start as f32 * cell_w;
                            let Some(run_clip) = clipped_rect(
                                [left, bounds[1], width as f32 * cell_w, bounds[3]],
                                [
                                    bounds[0],
                                    bounds[1],
                                    bounds[0] + bounds[2],
                                    bounds[1] + bounds[3],
                                ],
                            ) else {
                                return;
                            };
                            let (mut fg, mut bg) = source_colors(&style);
                            if selected {
                                if !options.preserve_selection_foreground {
                                    fg = colors.selection_foreground;
                                }
                                bg = colors.selection_background;
                            } else {
                                // Keep source ANSI colors and inverse video.
                                // Selection above retains its configured
                                // foreground-preservation and background rules.
                                if !style.flags.contains(StyleFlags::INVERSE) {
                                    if matches!(
                                        style.fg,
                                        AnsiColor::Named(NamedColor::Foreground)
                                    ) {
                                        if let Some(color) = foreground_override {
                                            fg = color;
                                        }
                                    }
                                    if matches!(
                                        style.bg,
                                        AnsiColor::Named(NamedColor::Background)
                                    ) {
                                        bg = cell_background;
                                        if foreground_override.is_none()
                                            && matches!(
                                                style.fg,
                                                AnsiColor::Named(NamedColor::Foreground)
                                            )
                                        {
                                            fg = table_style.inherited_foreground(fg, bg);
                                        }
                                    }
                                }
                            }
                            canvas.rect(run_clip, bg);
                            if style.flags.contains(StyleFlags::HIDDEN) {
                                return;
                            }
                            let opts = DrawOpts {
                                font_size: font,
                                color: color_u8(fg),
                                bold: style.flags.contains(StyleFlags::BOLD)
                                    || (is_header && options.tables.header_bold_on()),
                                italic: style.flags.contains(StyleFlags::ITALIC),
                                ..DrawOpts::default()
                            };
                            // Keep the VT stride while shaping adjacent text together:
                            // contextual scripts and ligatures need the whole font run.
                            let run_text = &value[bytes];
                            let mut anchors: SmallVec<[TextCellAnchor; 64]> =
                                SmallVec::new();
                            let mut glyph_column = 0usize;
                            for (byte_offset, grapheme) in run_text.grapheme_indices(true)
                            {
                                anchors.push(TextCellAnchor {
                                    byte_offset,
                                    column: glyph_column,
                                });
                                glyph_column +=
                                    crate::automexia::inline_tables::cell_width(grapheme);
                            }
                            let layout = TextCellLayout {
                                cell_width: cell_w,
                                anchors: &anchors,
                            };
                            if let Some(baseline) = options
                                .cell_baseline
                                .filter(|v| v.is_finite() && *v >= 0.0 && *v <= cell_h)
                            {
                                canvas.text().draw_cells_baseline_clipped(
                                    left,
                                    line_top + cell_h - baseline,
                                    run_text,
                                    &opts,
                                    layout,
                                    run_clip,
                                );
                            } else {
                                canvas.text().draw_cells_clipped(
                                    left,
                                    line_top + (cell_h - font).max(0.0) / 2.0,
                                    run_text,
                                    &opts,
                                    layout,
                                    run_clip,
                                );
                            }
                            if hovered {
                                if let Some(underline) = clipped_rect(
                                    [
                                        left,
                                        line_top + cell_h - 2.0 * stroke,
                                        width as f32 * cell_w,
                                        stroke,
                                    ],
                                    [
                                        run_clip[0],
                                        run_clip[1],
                                        run_clip[0] + run_clip[2],
                                        run_clip[1] + run_clip[3],
                                    ],
                                ) {
                                    canvas.rect(underline, fg);
                                }
                            }
                        };
                    let mut cells = 0usize;
                    let mut first_selected: Option<bool> = None;
                    let mut last_selected = false;
                    let mut run: Option<(usize, usize, Style, bool, bool)> = None;
                    for (byte, grapheme) in value.grapheme_indices(true) {
                        let Some((mut pos, style)) = content.inline_tables.source_cell(
                            si,
                            ri,
                            fragment.source_cells.start + cells,
                        ) else {
                            continue;
                        };
                        pos.row.0 -= content.display_offset as i32;
                        let width = crate::automexia::inline_tables::cell_width(grapheme);
                        let selected = content.selection_range.is_some_and(|selection| {
                            (0..width.max(1)).any(|offset| {
                                content
                                    .inline_tables
                                    .source_cell(
                                        si,
                                        ri,
                                        fragment.source_cells.start + cells + offset,
                                    )
                                    .is_some_and(|(mut cell, _)| {
                                        cell.row.0 -= content.display_offset as i32;
                                        selection.contains(cell)
                                    })
                            })
                        });
                        first_selected.get_or_insert(selected);
                        last_selected = selected;
                        let hovered = options.active
                            && content
                                .highlighted_hint
                                .as_ref()
                                .is_some_and(|hint| hint.start <= pos && pos <= hint.end);
                        if let Some((start, at, previous, was_selected, was_hovered)) =
                            run
                        {
                            if previous != style
                                || was_selected != selected
                                || was_hovered != hovered
                            {
                                paint_run(
                                    start..byte,
                                    at,
                                    cells - at,
                                    previous,
                                    was_selected,
                                    was_hovered,
                                );
                                run = Some((byte, cells, style, selected, hovered));
                            }
                        } else {
                            run = Some((byte, cells, style, selected, hovered));
                        }
                        cells += width;
                    }
                    if let Some((start, at, style, selected, hovered)) = run {
                        paint_run(
                            start..value.len(),
                            at,
                            cells - at,
                            style,
                            selected,
                            hovered,
                        );
                    }
                    if let Some(first) = first_selected {
                        selection_edges.push(SelectionEdge {
                            line,
                            left: cell_left,
                            right: cell_left + cells as f32 * cell_w,
                            top: bounds[1],
                            height: bounds[3],
                            first,
                            last: last_selected,
                        });
                    }
                    // A clipped value ends with one generated cell. It stands in
                    // for hidden source text and shares its selection state.
                    if cell.ellipsis && line + 1 == cell.fragments.len() {
                        let left = cell_left
                            + (fragment.source_cells.end - fragment.source_cells.start)
                                as f32
                                * cell_w;
                        let selected = content.selection_range.is_some_and(|selection| {
                            content
                                .inline_tables
                                .source_cell(si, ri, fragment.source_cells.end)
                                .is_some_and(|(mut hidden, _)| {
                                    hidden.row.0 -= content.display_offset as i32;
                                    selection.contains(hidden)
                                })
                        });
                        let muted = table_style
                            .inherited_foreground(role_colors.muted, cell_background);
                        if let Some(clip) = clipped_rect(
                            [left, bounds[1], cell_w, bounds[3]],
                            [
                                bounds[0],
                                bounds[1],
                                bounds[0] + bounds[2],
                                bounds[1] + bounds[3],
                            ],
                        ) {
                            draw_ellipsis(
                                canvas,
                                clip,
                                left,
                                line_top,
                                [cell_w, cell_h],
                                font,
                                options.cell_baseline,
                                if selected && !options.preserve_selection_foreground {
                                    colors.selection_foreground
                                } else {
                                    muted
                                },
                                if selected {
                                    colors.selection_background
                                } else {
                                    cell_background
                                },
                            );
                        }
                    }
                }
            }
            // Fill the gutter between two neighbouring selected cells, and the
            // empty cells between them, so a selected row is one band instead
            // of one chip per column. Nothing here is source text.
            for line in 0..row.height {
                let mut carry: Option<f32> = None;
                for edge in selection_edges.iter().filter(|edge| edge.line == line) {
                    if let Some(end) = carry.filter(|end| edge.first && edge.left > *end)
                    {
                        if let Some(rect) = clipped_rect(
                            [end, edge.top, edge.left - end, edge.height],
                            clip,
                        ) {
                            canvas.rect(rect, colors.selection_background);
                        }
                    }
                    carry = edge.last.then_some(edge.right);
                }
            }
            selection_edges.clear();
            let last = ri + 1 == surface.layout.rows.len();
            let boundary_enabled = if last {
                options.tables.outer_border_on()
            } else if is_header {
                options.tables.header_separator_on()
            } else {
                options.tables.row_lines_on()
            };
            if !next_is_rule && boundary_enabled {
                table_style.line(
                    [x, snap(bottom - stroke), width, stroke],
                    clip,
                    false,
                    if last {
                        Rule::Frame
                    } else if is_header {
                        Rule::Header
                    } else {
                        Rule::Hairline
                    },
                    |rect, color| canvas.rect(rect, color),
                );
            }
            if ri == 0 && options.tables.outer_border_on() {
                table_style.line(
                    [x, snap(top), width, stroke],
                    clip,
                    false,
                    Rule::Frame,
                    |rect, color| canvas.rect(rect, color),
                );
            }
        }
        if let Some((top, bottom)) = extent {
            for boundary in std::iter::once(0)
                .chain(surface.layout.columns.iter().map(|c| c.x + c.width))
            {
                let outer = boundary == 0 || boundary == surface.layout.width;
                if !if outer {
                    options.tables.outer_border_on()
                } else {
                    options.tables.column_lines_on()
                } {
                    continue;
                }
                let border_x = snap(
                    x + boundary as f32 * cell_w
                        - (if boundary == surface.layout.width {
                            stroke
                        } else {
                            0.0
                        }),
                );
                table_style.line(
                    [border_x, top, stroke, bottom - top],
                    clip,
                    true,
                    if outer { Rule::Frame } else { Rule::Hairline },
                    |rect, color| canvas.rect(rect, color),
                );
            }
        }
    }
}
