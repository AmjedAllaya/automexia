//! Inline table layout through the real parser, capture, layout and raster
//! path: long values show in full and broken values, like clipped ones, keep
//! their source, pointer mapping and copy semantics, and the typography never
//! overrides status, explicit or terminal colors.
use super::*;
use crate::automexia::inline_tables::layout_options;
use automexia_ui_model::tables::{LayoutOptions, OverflowPolicy};
use rio_backend::config::presentation::{TableAppearance, TableOverflow};

/// Fictional container listing in the default column order of common tools.
fn listing() -> Vec<String> {
    let rows: [[&str; 7]; 4] = [
        [
            "CONTAINER ID",
            "IMAGE",
            "COMMAND",
            "CREATED",
            "STATUS",
            "PORTS",
            "NAMES",
        ],
        [
            "3af0e3249391",
            "web-frontend",
            "\"nginx -g 'daemon of…\"",
            "2 weeks ago",
            "Up 2 hours (healthy)",
            "127.0.0.1:5173->80/tcp",
            "web-frontend-1",
        ],
        [
            "1ae832a28c42",
            "api-backend",
            "\"uvicorn main:app --…\"",
            "2 weeks ago",
            "Exited (1) 3 days ago",
            "",
            "api-backend-1",
        ],
        [
            "5e6c86424e21",
            "registry.example.com/team/broker/broker:v1.2.3",
            "\"/entrypoint.sh redp…\"",
            "5 weeks ago",
            "Up 2 hours",
            "8081-8082/tcp, 127.0.0.1:9644->9644/tcp, 9092/tcp",
            "broker-1",
        ],
    ];
    let widths: Vec<usize> = (0..7)
        .map(|column| {
            rows.iter()
                .map(|row| row[column].chars().count())
                .max()
                .unwrap()
        })
        .collect();
    rows.iter()
        .map(|row| {
            let mut line = String::new();
            for (column, value) in row.iter().enumerate() {
                line.push_str(value);
                if column + 1 < row.len() {
                    let pad = widths[column] + 3 - value.chars().count();
                    line.push_str(&" ".repeat(pad));
                }
            }
            line.trim_end().to_string()
        })
        .collect()
}

/// The opt-in compact layout: one line per cell, clipped with an ellipsis.
fn truncate() -> LayoutOptions {
    LayoutOptions {
        overflow: OverflowPolicy::Truncate,
        max_cell_lines: 1,
    }
}

/// Feed the listing at a wide width, then narrow the pane as a user would.
fn listing_terminal(columns: usize) -> Crosswords<VoidListener> {
    let mut output = listing().join("\r\n");
    output.push_str("\r\n\r\nprompt ");
    let mut terminal = Crosswords::new(
        CrosswordsSize::new(220, 40),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        2000,
    );
    Processor::default().advance(&mut terminal, output.as_bytes());
    terminal.resize(CrosswordsSize::new(columns, 40));
    terminal.scroll_display(Scroll::Top);
    terminal
}

fn content_with(
    terminal: &mut Crosswords<VoidListener>,
    layout: Option<LayoutOptions>,
) -> RenderableContent {
    let mut content = RenderableContent {
        columns: terminal.columns(),
        screen_lines: terminal.screen_lines(),
        display_offset: terminal.display_offset(),
        ..RenderableContent::default()
    };
    terminal.snapshot_visible(
        &TerminalDamage::Full,
        terminal.columns(),
        &mut content.visible_rows,
        &mut content.style_table,
        &mut content.extras,
    );
    content.term_colors = terminal.colors;
    let snapshot = Snapshot::capture(terminal);
    content.inline_tables.refresh(match layout {
        Some(layout) => snapshot.with_layout(layout),
        None => snapshot,
    });
    content
        .command_rows
        .rebuild(content.screen_lines, &content.inline_tables.bands());
    content
}

fn ink(
    pixels: &[u32],
    width: u32,
    [left, top, right, bottom]: [f32; 4],
    matches: impl Fn(u32, u32, u32) -> bool,
) -> usize {
    let mut count = 0;
    for y in top.max(0.0) as u32..bottom.max(0.0) as u32 {
        for x in left.max(0.0) as u32..(right.max(0.0) as u32).min(width) {
            let pixel = pixels[(y * width + x) as usize];
            if pixel != SENTINEL
                && matches(pixel >> 16 & 255, pixel >> 8 & 255, pixel & 255)
            {
                count += 1;
            }
        }
    }
    count
}

/// Pixel box of one cell column in a table row, for the 8x20 cell raster.
fn column_box(content: &RenderableContent, row: usize, column: usize) -> [f32; 4] {
    let surface = &content.inline_tables.surfaces[0];
    let (first, height) = content
        .inline_tables
        .row_geometry(0, row, &content.command_rows)
        .unwrap();
    let column = &surface.layout.columns[column];
    [
        8.0 + column.x as f32 * 8.0 + 1.0,
        8.0 + first as f32 * 20.0 + 1.0,
        8.0 + (column.x + column.width) as f32 * 8.0 - 1.0,
        8.0 + (first + height as isize) as f32 * 20.0 - 1.0,
    ]
}

fn raster(content: &RenderableContent, options: PaintOptions) -> (Vec<u32>, u32) {
    let width = (content.columns * 8 + 16) as u32;
    let height = (content.screen_lines * 20 + 16) as u32;
    let mut canvas = render_with_options(content, 1.0, 8.0, 14.0, options);
    (canvas.pixels(width, height, true), width)
}

#[test]
fn configured_overflow_selects_the_layout_policy() {
    assert_eq!(
        layout_options(&TableAppearance::default()).overflow,
        OverflowPolicy::Smart,
        "unset follows the product default, which shows every value in full"
    );
    for (choice, policy) in [
        (TableOverflow::Smart, OverflowPolicy::Smart),
        (TableOverflow::Wrap, OverflowPolicy::Wrap),
        (TableOverflow::Truncate, OverflowPolicy::Truncate),
    ] {
        let tables = TableAppearance {
            overflow: Some(choice),
            ..TableAppearance::default()
        };
        assert_eq!(layout_options(&tables).overflow, policy);
        assert_eq!(layout_options(&tables).max_cell_lines, 2);
    }
}

#[test]
fn pipeline_applies_the_layout_policy_and_refits_when_it_changes() {
    let mut terminal = listing_terminal(100);
    let classic = content_with(&mut terminal, None);
    let wrap = content_with(&mut terminal, Some(LayoutOptions::CLASSIC));
    let smart = content_with(&mut terminal, Some(LayoutOptions::default()));
    let compact = content_with(&mut terminal, Some(truncate()));
    let layout = |content: &RenderableContent| {
        assert_eq!(content.inline_tables.surfaces.len(), 1);
        content.inline_tables.surfaces[0].layout.clone()
    };
    assert_eq!(
        layout(&classic),
        layout(&wrap),
        "Wrap is the classic layout"
    );
    assert_ne!(layout(&classic), layout(&smart));
    let smart_layout = layout(&smart);
    assert!(
        smart_layout
            .rows
            .iter()
            .flat_map(|row| &row.cells)
            .all(|cell| !cell.ellipsis),
        "the default layout never clips"
    );
    let compact_layout = layout(&compact);
    assert!(compact_layout
        .rows
        .iter()
        .flat_map(|row| &row.cells)
        .any(|cell| cell.ellipsis));
    assert!(compact_layout.rows.iter().all(|row| row.height == 1));
    assert_ne!(smart_layout, compact_layout);
    // A settings change refits the same captured text without new output.
    assert!(!smart.inline_tables.layout_changed(LayoutOptions::default()));
    assert!(smart.inline_tables.layout_changed(LayoutOptions::CLASSIC));
    assert!(!classic.inline_tables.layout_changed(LayoutOptions::CLASSIC));
    let mut refit = content_with(&mut terminal, Some(LayoutOptions::default()));
    assert!(!refit
        .inline_tables
        .refresh(Snapshot::capture(&terminal).with_layout(LayoutOptions::default())));
    assert!(refit
        .inline_tables
        .refresh(Snapshot::capture(&terminal).with_layout(LayoutOptions::CLASSIC)));
    assert_eq!(layout(&refit), layout(&classic));
}

#[test]
fn clipped_values_keep_the_terminal_source_for_copy_and_pointer_mapping() {
    let source = listing();
    let mut terminal = listing_terminal(100);
    let content = content_with(&mut terminal, Some(truncate()));
    let surface = &content.inline_tables.surfaces[0];
    assert_eq!(surface.table.source(), source);
    // The VT still holds every original character, including clipped text.
    let native_rows: usize = source
        .iter()
        .map(|line| line.chars().count().div_ceil(100))
        .sum();
    let copied = terminal.bounds_to_string(
        Pos::new(Line(-(terminal.display_offset() as i32)), Column(0)),
        Pos::new(
            Line(native_rows as i32 - 1 - terminal.display_offset() as i32),
            Column((source[3].chars().count() - 1) % 100),
        ),
    );
    assert_eq!(
        copied,
        source.join("\n"),
        "copy never contains a generated ellipsis"
    );
    assert!(copied.contains("registry.example.com/team/broker/broker:v1.2.3"));

    let (row, column) = surface
        .layout
        .rows
        .iter()
        .enumerate()
        .find_map(|(row, laid)| {
            laid.cells
                .iter()
                .position(|cell| cell.ellipsis)
                .map(|column| (row, column))
        })
        .expect("a 100-cell pane must clip the registry path in one-line mode");
    let cell = &surface.layout.rows[row].cells[column];
    let fragment = cell.fragments.last().unwrap();
    let visible = &surface.table.source()[row][fragment.bytes.clone()];
    let (top, _) = content
        .inline_tables
        .row_geometry(0, row, &content.command_rows)
        .unwrap();
    let ellipsis_column = surface.layout.columns[column].content_x
        + fragment.source_cells.end
        - fragment.source_cells.start;
    // Clicking the generated ellipsis lands on the last visible source cell.
    assert_eq!(
        source_character(
            &content,
            &terminal,
            (top + cell.fragments.len() as isize - 1) as usize,
            ellipsis_column,
        ),
        visible.chars().last().unwrap()
    );
    assert!(cell.leading_cells == 0 && !visible.is_empty());
}

#[test]
fn a_clipped_cell_paints_one_ellipsis_cell_and_no_hidden_text() {
    let mut terminal = listing_terminal(100);
    let content = content_with(&mut terminal, Some(truncate()));
    let surface = &content.inline_tables.surfaces[0];
    let (row, column) = surface
        .layout
        .rows
        .iter()
        .enumerate()
        .find_map(|(row, laid)| {
            laid.cells
                .iter()
                .position(|cell| cell.ellipsis)
                .map(|column| (row, column))
        })
        .unwrap();
    let cell = &surface.layout.rows[row].cells[column];
    let fragment = cell.fragments.last().unwrap();
    let used = fragment.source_cells.end - fragment.source_cells.start;
    let layout_column = &surface.layout.columns[column];
    let (first, _) = content
        .inline_tables
        .row_geometry(0, row, &content.command_rows)
        .unwrap();
    let top = 8.0 + (first + cell.fragments.len() as isize - 1) as f32 * 20.0;
    let ellipsis_left = 8.0 + (layout_column.content_x + used) as f32 * 8.0;
    let (with_glyphs, width) = raster(&content, PaintOptions::default());
    let mut canvas =
        render_with_options(&content, 1.0, 8.0, 14.0, PaintOptions::default());
    let without_glyphs =
        canvas.pixels(width, (content.screen_lines * 20 + 16) as u32, false);
    let changed = |pixels: &[u32], [left, top, right, bottom]: [f32; 4]| {
        let mut count = 0;
        for y in top as u32..bottom as u32 {
            for x in left as u32..right as u32 {
                let index = (y * width + x) as usize;
                count += usize::from(pixels[index] != without_glyphs[index]);
            }
        }
        count
    };
    let ellipsis_box = [ellipsis_left, top + 1.0, ellipsis_left + 8.0, top + 19.0];
    assert!(
        changed(&with_glyphs, ellipsis_box) > 0,
        "the ellipsis glyph reaches the raster"
    );
    // The column's right padding cell stays blank: hidden text is not drawn.
    let padding_box = [
        ellipsis_left + 8.0,
        top + 1.0,
        ellipsis_left + 16.0,
        top + 19.0,
    ];
    assert_eq!(
        changed(&with_glyphs, padding_box),
        0,
        "hidden text must not paint"
    );
}

#[test]
fn a_long_value_shows_in_full_and_every_line_maps_back_to_the_terminal_source() {
    let source = listing();
    let mut terminal = listing_terminal(100);
    let content = content_with(&mut terminal, Some(LayoutOptions::default()));
    let surface = &content.inline_tables.surfaces[0];
    assert_eq!(surface.table.source(), source);
    // The registry path is the widest word of its column: at 100 cells it
    // breaks at its separators across lines, and nothing is clipped.
    let (row, column) = (3, 1);
    let cell = &surface.layout.rows[row].cells[column];
    assert!(!cell.ellipsis);
    assert!(
        cell.fragments.len() > 1,
        "the path needs more than one line"
    );
    let pieces: Vec<&str> = cell
        .fragments
        .iter()
        .map(|fragment| &source[row][fragment.bytes.clone()])
        .collect();
    assert_eq!(
        pieces.concat(),
        "registry.example.com/team/broker/broker:v1.2.3"
    );
    // Clicking the first cell of every line lands on the matching source cell,
    // and the line after a break starts the next piece, not a repeat.
    let (top, _) = content
        .inline_tables
        .row_geometry(0, row, &content.command_rows)
        .unwrap();
    for (line, fragment) in cell.fragments.iter().enumerate() {
        let x = surface.layout.columns[column].content_x;
        assert_eq!(
            source_character(&content, &terminal, (top + line as isize) as usize, x),
            source[row][fragment.bytes.clone()].chars().next().unwrap(),
            "line {line}"
        );
    }
    // Copy still reads the VT, which holds the complete original text.
    let native_rows: usize = source
        .iter()
        .map(|line| line.chars().count().div_ceil(100))
        .sum();
    let copied = terminal.bounds_to_string(
        Pos::new(Line(-(terminal.display_offset() as i32)), Column(0)),
        Pos::new(
            Line(native_rows as i32 - 1 - terminal.display_offset() as i32),
            Column((source[3].chars().count() - 1) % 100),
        ),
    );
    assert_eq!(copied, source.join("\n"));
}

#[test]
fn a_full_layout_paints_text_on_every_line_of_a_broken_value() {
    let mut terminal = listing_terminal(100);
    let content = content_with(&mut terminal, Some(LayoutOptions::default()));
    let surface = &content.inline_tables.surfaces[0];
    let cell = &surface.layout.rows[3].cells[1];
    let (top, _) = content
        .inline_tables
        .row_geometry(0, 3, &content.command_rows)
        .unwrap();
    let column = &surface.layout.columns[1];
    let (with_glyphs, width) = raster(&content, PaintOptions::default());
    let mut canvas =
        render_with_options(&content, 1.0, 8.0, 14.0, PaintOptions::default());
    let without_glyphs =
        canvas.pixels(width, (content.screen_lines * 20 + 16) as u32, false);
    for (line, fragment) in cell.fragments.iter().enumerate() {
        let used = fragment.source_cells.end - fragment.source_cells.start;
        let left = 8.0 + column.content_x as f32 * 8.0;
        let band_top = 8.0 + (top + line as isize) as f32 * 20.0 + 1.0;
        let mut changed = 0;
        for y in band_top as u32..(band_top + 18.0) as u32 {
            for x in left as u32..(left + used as f32 * 8.0) as u32 {
                let index = (y * width + x) as usize;
                changed += usize::from(with_glyphs[index] != without_glyphs[index]);
            }
        }
        assert!(changed > 0, "line {line} of the broken value must paint");
    }
}

fn highlighted(style: HighlightStyle, tables: TableAppearance) -> PaintOptions<'static> {
    PaintOptions {
        highlight: Some(configured_highlight(style)),
        kubernetes_highlight: Some(configured_highlight(style)),
        tables,
        ..PaintOptions::default()
    }
}

#[test]
fn a_calm_status_tints_only_its_cell_while_alerts_keep_the_whole_row() {
    // Success is the configured orange, error the configured cyan. Neither
    // appears in the unhighlighted palette's table text.
    let orange = |r: u32, g: u32, b: u32| r > b + 50 && g > b + 20 && r > 100;
    let cyan = |r: u32, g: u32, b: u32| g > r + 35 && b > r + 35 && b > 100;
    let mut terminal = listing_terminal(160);
    let content = content_with(&mut terminal, Some(LayoutOptions::default()));
    assert_eq!(content.inline_tables.surfaces.len(), 1);
    let rows = content.inline_tables.surfaces[0].table.source();
    assert_eq!(
        crate::automexia::output_semantics::classify_row_text(&rows[1]),
        Some(SemanticSeverity::Success)
    );
    assert_eq!(
        crate::automexia::output_semantics::classify_row_text(&rows[2]),
        Some(SemanticSeverity::Error)
    );
    for (semantic, calm_cells, alert_cells) in [
        (None, 1usize, 7usize),
        (Some(true), 1, 7),
        (Some(false), 7, 7),
    ] {
        let tables = TableAppearance {
            semantic_colors: semantic,
            ..TableAppearance::default()
        };
        let (pixels, width) =
            raster(&content, highlighted(HighlightStyle::Foreground, tables));
        let tinted_cells = |row: usize, pred: &dyn Fn(u32, u32, u32) -> bool| {
            (0..7)
                .filter(|column| {
                    ink(&pixels, width, column_box(&content, row, *column), pred) > 0
                })
                .count()
        };
        assert_eq!(
            tinted_cells(1, &orange),
            calm_cells,
            "calm success row, semantic colors {semantic:?}"
        );
        assert!(
            tinted_cells(2, &cyan) >= alert_cells - 1,
            "an alert tints every populated cell, semantic colors {semantic:?}"
        );
    }
}

#[test]
fn value_shapes_use_palette_colors_unless_disabled_or_explicitly_overridden() {
    let blue = |r: u32, g: u32, b: u32| b > r + 40 && b > g + 10 && b > 120;
    let purple = |r: u32, g: u32, b: u32| r > g + 30 && b > g + 30 && r > 100;
    let rows = "NAME     SIZE   PORTS\r\nalpha    128K   10.0.0.1:80\r\nbeta     5.9G   127.0.0.1:8080\r\n\r\nprompt ";
    let mut terminal = terminal(rows, 60, 12);
    terminal.scroll_display(Scroll::Top);
    let content = content_with(&mut terminal, Some(LayoutOptions::default()));
    assert_eq!(content.inline_tables.surfaces.len(), 1);
    let colors = Colors::default();
    for (tables, size_blue, ports_purple) in [
        (TableAppearance::default(), true, true),
        (
            TableAppearance {
                semantic_colors: Some(false),
                ..TableAppearance::default()
            },
            false,
            false,
        ),
        (
            TableAppearance {
                body_foreground: Some(Rgb::from_bytes([250, 250, 250])),
                ..TableAppearance::default()
            },
            false,
            false,
        ),
    ] {
        let (pixels, width) = raster(
            &content,
            PaintOptions {
                colors,
                tables,
                ..PaintOptions::default()
            },
        );
        for row in [1, 2] {
            assert_eq!(
                ink(&pixels, width, column_box(&content, row, 1), blue) > 0,
                size_blue,
                "size cell, row {row}, {tables:?}"
            );
            assert_eq!(
                ink(&pixels, width, column_box(&content, row, 2), purple) > 0,
                ports_purple,
                "address cell, row {row}, {tables:?}"
            );
            assert_eq!(
                ink(&pixels, width, column_box(&content, row, 0), |r, g, b| {
                    blue(r, g, b) || purple(r, g, b)
                }),
                0,
                "plain names keep the terminal foreground"
            );
        }
    }
}

#[test]
fn explicit_ansi_color_and_selection_keep_priority_over_value_roles() {
    let rows =
        "NAME     SIZE\r\nalpha    \x1b[31m128K\x1b[0m\r\nbeta     5.9G\r\n\r\nprompt ";
    let mut terminal = terminal(rows, 40, 12);
    terminal.scroll_display(Scroll::Top);
    let content = content_with(&mut terminal, Some(LayoutOptions::default()));
    assert_eq!(content.inline_tables.surfaces.len(), 1);
    let (pixels, width) = raster(&content, PaintOptions::default());
    let blue = |r: u32, g: u32, b: u32| b > r + 40 && b > g + 10 && b > 120;
    let red = |r: u32, g: u32, b: u32| r > g + 120 && r > b + 120;
    assert_eq!(ink(&pixels, width, column_box(&content, 1, 1), blue), 0);
    assert!(ink(&pixels, width, column_box(&content, 1, 1), red) > 0);
    assert!(ink(&pixels, width, column_box(&content, 2, 1), blue) > 0);
}
