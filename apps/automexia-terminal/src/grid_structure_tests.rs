//! Real-path tests for the general output structure engine: classification
//! pass, soft-wrap projection, ownership order, and glyph colors.

use super::*;
use crate::output_structure::{OutputStructure, StructureInk};
use automexia_ui_model::output_structure::{Analyzer, CredentialKind, FieldRole};
use rio_backend::config::presentation::StructureAppearance;
use rio_backend::crosswords::grid::Scroll;

const FETCH: &str = "Fetched widget 2.4.1 from https://repo.invalid/pkg in 3.2s (241 kB)";

fn engine() -> OutputStructure {
    let mut engine = OutputStructure::default();
    engine.setting = Some(StructureAppearance::default());
    engine
}

fn classify(
    rows: &[Row<Square>],
    cols: usize,
    first_row_continues: bool,
) -> (Vec<Option<OutputClassification>>, OutputAccents) {
    let mut classes = Vec::new();
    let mut accents = OutputAccents::default();
    classify_visible_output_structured(
        rows,
        cols,
        first_row_continues,
        &mut classes,
        &mut accents,
        &mut String::new(),
        &mut engine(),
    );
    (classes, accents)
}

fn ink_for(renderer: &Renderer, appearance: &StructureAppearance) -> StructureInk {
    StructureInk::new(&UiTheme::from_colors(&renderer.named_colors), appearance)
}

/// Role of every byte of `text`, as the independent engine reports it.
fn expected_roles(text: &str) -> Vec<Option<FieldRole>> {
    let mut analyzer = Analyzer::new();
    analyzer.push_row(text);
    analyzer.finish();
    let mut roles = vec![None; text.len()];
    for field in analyzer.fields(0) {
        for role in &mut roles[field.start as usize..field.end as usize] {
            *role = Some(field.role);
        }
    }
    roles
}

#[test]
fn structure_spans_are_identical_at_every_wrap_width_and_copy_stays_original() {
    let expected = expected_roles(FETCH);
    assert!(
        expected
            .iter()
            .flatten()
            .collect::<std::collections::HashSet<_>>()
            .len()
            >= 4,
        "fixture must exercise several roles: {expected:?}"
    );
    let mut term = terminal(&format!("{FETCH}\r\n"));
    let mut selection = Selection::new(
        SelectionType::Simple,
        Pos::new(Line(0), Column(0)),
        Side::Left,
    );
    selection.update(Pos::new(Line(0), Column(FETCH.len() - 1)), Side::Right);
    term.selection = Some(selection);

    for width in [80, 23, 11, 7, 80] {
        term.resize(CrosswordsSize::new(width, 24));
        term.scroll_display(Scroll::Top);
        let (rows, _, _) = snapshot(&mut term);
        let (classes, accents) = classify(&rows, width, false);
        let output_rows = FETCH.len().div_ceil(width);
        assert!(classes[..output_rows].iter().all(Option::is_none));
        for (offset, expected) in expected.iter().enumerate() {
            let column = (offset % width) as u16;
            let actual = accents.row(offset / width).and_then(|spans| {
                spans
                    .iter()
                    .find(|span| (span.start..span.end).contains(&column))
                    .map(|span| {
                        assert!(span.structure);
                        span.role
                    })
            });
            assert_eq!(actual, *expected, "width {width}, byte {offset}");
        }
        // Nothing outside the output is ever colored.
        for index in output_rows..rows.len() {
            assert_eq!(accents.row(index), None, "width {width}, row {index}");
        }
        // Painting never touches the text the user copies.
        assert_eq!(term.selection_to_string().as_deref(), Some(FETCH));
    }
}

#[test]
fn spans_never_cross_wide_characters_or_leave_the_row() {
    let text = "Saved 中文 notes.txt in 4.5s";
    let mut term = terminal(&format!("{text}\r\n"));
    for width in [80, 9, 6] {
        term.resize(CrosswordsSize::new(width, 24));
        term.scroll_display(Scroll::Top);
        let (rows, _, _) = snapshot(&mut term);
        let (_, accents) = classify(&rows, width, false);
        for index in 0..rows.len() {
            for span in accents.row(index).unwrap_or(&[]) {
                assert!(span.start < span.end, "width {width}");
                assert!(usize::from(span.end) <= width, "width {width}: {span:?}");
            }
        }
    }
}

#[test]
fn engine_defers_to_existing_owners_and_never_crosses_boundaries() {
    use rio_backend::crosswords::grid::row::SemanticPrompt;
    let mut term = terminal(concat!(
        "error: build failed in 3.2s\r\n",
        "Get:1 https://repo.invalid stable/main amd64 pkg-error amd64 1.2-3 [241 kB]\r\n",
        "Summary:\r\n",
        "  Download size: 2707 kB\r\n",
        "\x1b]133;A\x07$ \x1b]133;B\x07",
    ));
    let (rows, _, _) = snapshot(&mut term);
    let (classes, accents) = classify(&rows, 80, false);

    // Severity classification owns the error row: no structure spans.
    assert!(classes[0].is_some());
    assert_eq!(accents.row(0), None);
    // The package recognizer keeps its own, non-structure spans.
    let package = accents.row(1).expect("package row keeps its entry");
    assert!(!package.is_empty());
    assert!(package.iter().all(|span| !span.structure));
    // Plain rows get structure spans, including block context.
    let heading = accents.row(2).unwrap();
    assert!(heading
        .iter()
        .any(|span| span.structure && span.role == FieldRole::Heading));
    let fact = accents.row(3).unwrap();
    assert!(fact.iter().any(|span| span.role == FieldRole::Label));
    assert!(fact.iter().any(|span| span.role == FieldRole::Size));
    // Prompts own their rows.
    assert_eq!(rows[4].semantic_prompt, SemanticPrompt::Prompt);
    assert_eq!(accents.row(4), None);
    for index in 5..rows.len() {
        assert_eq!(accents.row(index), None);
    }
    // A clipped first fragment is uncertain, so nothing is colored.
    let (classes, accents) = classify(&rows[2..4], 80, true);
    assert!(classes[0].is_some_and(|class| class.domain == OutputDomain::Uncertain));
    assert_eq!(accents.row(0), None);
    assert!(accents.row(1).is_some());
}

#[test]
fn block_context_never_crosses_a_prompt() {
    let mut term = terminal(concat!(
        "Packages:\r\n",
        "\x1b]133;A\x07$ \x1b]133;B\x07\r\n",
        "  alpha beta gamma\r\n",
    ));
    let (rows, _, _) = snapshot(&mut term);
    let (_, accents) = classify(&rows, 80, false);
    // `Packages:` is followed by deeper text only across a prompt, so it is
    // not promoted to a heading.
    assert!(accents
        .row(0)
        .unwrap_or(&[])
        .iter()
        .all(|span| span.role != FieldRole::Heading));
}

#[test]
fn disabled_engine_produces_no_spans() {
    let mut term = terminal(&format!("{FETCH}\r\n"));
    let (rows, _, _) = snapshot(&mut term);
    let mut classes = Vec::new();
    let mut accents = OutputAccents::default();
    let mut off = OutputStructure::default();
    classify_visible_output_structured(
        &rows,
        80,
        false,
        &mut classes,
        &mut accents,
        &mut String::new(),
        &mut off,
    );
    assert!(accents.is_empty());
}

#[test]
fn rows_over_the_byte_budget_stay_plain() {
    // One logical row wider than the shared 32 KiB ceiling, with a value the
    // engine would otherwise color at its end.
    let columns = crate::automexia::output_semantics::MAX_ROW_BYTES + 500;
    let mut term = Crosswords::new(
        CrosswordsSize::new(columns, 3),
        rio_backend::ansi::CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        128,
    );
    let mut processor = Processor::default();
    let long = format!("{} 2707 kB\r\n", "x".repeat(columns - 100));
    processor.advance(&mut term, long.as_bytes());
    let (rows, _, _) = snapshot(&mut term);
    let (classes, accents) = classify(&rows, columns, false);
    assert!(classes[0].is_some_and(|class| class.domain == OutputDomain::Uncertain));
    // Nothing is guessed from a row the budget cut short, and the cell budget
    // that follows it keeps later rows of this oversized snapshot plain too.
    assert!(accents.is_empty(), "{} rows colored", accents.len());
}

fn classify_with(
    rows: &[Row<Square>],
    cols: usize,
    setting: StructureAppearance,
) -> OutputAccents {
    let mut accents = OutputAccents::default();
    let mut scratch = OutputStructure::default();
    scratch.setting = Some(setting);
    classify_visible_output_structured(
        rows,
        cols,
        false,
        &mut Vec::new(),
        &mut accents,
        &mut String::new(),
        &mut scratch,
    );
    accents
}

#[test]
fn a_credential_prompt_gets_one_icon_over_an_empty_cell_after_its_label() {
    let label = "[sudo] password for alice:";
    let mut term = terminal(&format!("{label} \r\nplain words only here\r\n"));
    let (rows, styles, extras) = snapshot(&mut term);
    let (_, accents) = classify(&rows, 80, false);

    let icon = accents.icon(0).expect("a prompt that asks is marked");
    assert_eq!(icon.kind, CredentialKind::Secret);
    let column = usize::from(icon.column);
    assert_eq!(column, label.len() - 1 + CREDENTIAL_ICON_GAP);
    assert_eq!(accents.icon(1), None, "prose never gets an icon");

    // The secret word and the icon cell take the same ink.
    let spans = accents.row(0).unwrap();
    let word = label.find("password").unwrap() as u16;
    assert!(spans.iter().any(|span| {
        span.role == FieldRole::Credential && span.start == word && span.end == word + 8
    }));
    assert_eq!(
        spans.last().map(|span| (span.start, span.end, span.role)),
        Some((icon.column, icon.column + 1, FieldRole::Credential))
    );

    // Painting uses a copy of the row. The terminal's own row never gets the
    // glyph, and no other cell of the copy differs.
    let painted = overlay_output_icon(&rows[0], Some(icon)).expect("empty cell");
    assert_eq!(painted[Column(column)].c(), icon.glyph());
    assert!(rows[0][Column(column)].is_default());
    for other in (0..80).filter(|other| *other != column) {
        assert_eq!(painted[Column(other)].raw(), rows[0][Column(other)].raw());
    }

    let renderer = fixture_renderer(true);
    let ink = ink_for(&renderer, &StructureAppearance::default());
    let paint = || Some(OutputPaint { spans, ink: &ink });
    let with_icon = glyph_colors(&painted, &styles, &extras, &renderer, None, paint());
    let without = glyph_colors(&rows[0], &styles, &extras, &renderer, None, paint());
    assert_eq!(
        with_icon.len(),
        without.len() + 1,
        "exactly one glyph is added"
    );
    let color_at = |glyphs: &[CellText], column: u16| {
        glyphs
            .iter()
            .find(|glyph| glyph.grid_pos[0] == column)
            .map(|glyph| glyph.color)
    };
    let secret = ink.color(FieldRole::Credential).unwrap();
    assert_eq!(color_at(&with_icon, icon.column), Some(secret));
    assert_eq!(color_at(&with_icon, word), Some(secret));
    assert_eq!(color_at(&without, icon.column), None);
}

#[test]
fn an_echoed_answer_is_never_colored_and_the_icon_never_lands_on_text() {
    for (text, icon) in [
        ("Password: hunter2", false),
        ("Authentication code: 482913", false),
        ("Username for 'https://git.example.invalid': alice", true),
    ] {
        let mut term = terminal(&format!("{text}\r\n"));
        let (rows, _, _) = snapshot(&mut term);
        let (_, accents) = classify(&rows, 80, false);
        let label_end = text.find(": ").unwrap() + 1;
        let icon_column = accents.icon(0).map(|icon| usize::from(icon.column));
        for span in accents.row(0).unwrap() {
            let in_label = usize::from(span.end) <= label_end;
            let is_icon = Some(usize::from(span.start)) == icon_column
                && span.end == span.start + 1;
            assert!(in_label || is_icon, "{text}: {span:?}");
        }
        assert_eq!(icon_column.is_some(), icon, "{text}");
        if let Some(column) = icon_column {
            assert!(column >= text.len() + 2, "{text}");
        }
    }
}

#[test]
fn the_icons_switch_and_the_headings_group_control_the_icon() {
    let mut term = terminal("Password: \r\n");
    let (rows, _, _) = snapshot(&mut term);
    let on = StructureAppearance::default();
    assert!(classify_with(&rows, 80, on).icon(0).is_some());
    for off in [
        StructureAppearance { icons: false, ..on },
        StructureAppearance {
            headings: false,
            ..on
        },
    ] {
        let accents = classify_with(&rows, 80, off);
        assert_eq!(accents.icon(0), None);
    }
}

#[test]
fn no_icon_is_drawn_where_it_does_not_fit_or_the_cell_is_taken() {
    let mut term = terminal("Password: \r\n");
    for (width, expected) in [(12, Some(11)), (11, None)] {
        term.resize(CrosswordsSize::new(width, 12));
        term.scroll_display(Scroll::Top);
        let (rows, _, _) = snapshot(&mut term);
        let (_, accents) = classify(&rows, width, false);
        assert_eq!(accents.icon(0).map(|icon| icon.column), expected, "{width}");
    }

    // A program that painted the cell (a background, a character) keeps it.
    let mut term = terminal("Password:\x1b[12G\x1b[41m \x1b[0m\r\n");
    let (rows, _, _) = snapshot(&mut term);
    let (_, accents) = classify(&rows, 80, false);
    assert_eq!(accents.icon(0), None);
    let spans = accents.row(0).unwrap();
    assert!(spans.iter().all(|span| span.end <= 9), "{spans:?}");

    let mut term = terminal("Password: \r\n");
    let (rows, _, _) = snapshot(&mut term);
    let taken = OutputIcon {
        column: 0,
        kind: CredentialKind::Secret,
    };
    assert!(overlay_output_icon(&rows[0], Some(taken)).is_none());
    let outside = OutputIcon {
        column: 200,
        ..taken
    };
    assert!(overlay_output_icon(&rows[0], Some(outside)).is_none());
    assert!(overlay_output_icon(&rows[0], None).is_none());
}

#[test]
fn a_wrapped_credential_prompt_puts_its_icon_on_the_last_row() {
    let label = "[sudo] password for alice:";
    let mut term = terminal(&format!("{label} \r\n"));
    term.resize(CrosswordsSize::new(20, 12));
    term.scroll_display(Scroll::Top);
    let (rows, _, _) = snapshot(&mut term);
    let (_, accents) = classify(&rows, 20, false);
    assert_eq!(accents.icon(0), None);
    assert_eq!(accents.icon(1).map(|icon| icon.column), Some(5 + 3));
    let first = accents.row(0).unwrap();
    assert!(first.iter().any(|span| span.role == FieldRole::Credential));
    let last = accents.row(1).unwrap();
    assert!(last.iter().any(|span| span.role == FieldRole::Subject));
}

fn glyph_colors(
    row: &Row<Square>,
    styles: &[Style],
    extras: &ExtrasMap,
    renderer: &Renderer,
    selection: Option<RowSelection>,
    paint: Option<OutputPaint<'_>>,
) -> Vec<CellText> {
    let fonts = crate::visual_quality::fonts();
    let mut glyphs = Vec::new();
    build_row_fg_classified(
        row,
        80,
        0,
        styles,
        extras,
        renderer,
        &TermColors::default(),
        &mut GridGlyphRasterizer::new(),
        &mut GridRenderer::Cpu(CpuGridRenderer::new(80, 12)),
        16.0,
        10.0,
        24.0,
        selection,
        &[],
        &fonts,
        0,
        None,
        &mut glyphs,
        None,
        None,
        paint,
    );
    glyphs
}

#[test]
fn plain_cells_take_structure_ink_while_application_colors_and_selection_win() {
    let source = "Download size: \x1b[38;2;9;19;29m2707\x1b[0m kB";
    let mut term = terminal(&format!("{source}\r\n"));
    let (rows, styles, extras) = snapshot(&mut term);
    let (_, accents) = classify(&rows, 80, false);
    let renderer = fixture_renderer(true);
    let ink = ink_for(&renderer, &StructureAppearance::default());
    let paint = accents.row(0).map(|spans| OutputPaint { spans, ink: &ink });
    assert!(paint.is_some());

    let plain = "Download size: 2707 kB";
    let label = plain.find("Download").unwrap() as u16;
    let value = plain.find("2707").unwrap() as u16;
    let unit = plain.find("kB").unwrap() as u16;
    let glyphs = glyph_colors(
        &rows[0],
        &styles,
        &extras,
        &renderer,
        Some(RowSelection { lo: 1, hi: 1 }),
        paint,
    );
    let color_at = |column: u16| {
        glyphs
            .iter()
            .find(|glyph| glyph.grid_pos[0] == column)
            .unwrap()
            .color
    };
    assert_eq!(color_at(label), ink.color(FieldRole::Label).unwrap());
    assert_eq!(color_at(unit), ink.color(FieldRole::Size).unwrap());
    // The application's explicit color is never replaced.
    assert_eq!(color_at(value), [9, 19, 29, 255]);
    // Selection stays authoritative over structure ink.
    assert_eq!(
        color_at(1),
        normalized_to_u8(renderer.named_colors.selection_foreground)
    );
    // Without spans the same row paints exactly as before.
    let baseline = glyph_colors(&rows[0], &styles, &extras, &renderer, None, None);
    assert!(baseline
        .iter()
        .filter(|glyph| glyph.grid_pos[0] == label)
        .all(|glyph| glyph.color != ink.color(FieldRole::Label).unwrap()));
}

#[test]
fn switches_remove_ink_without_touching_other_groups() {
    let mut term = terminal("Summary:\r\n  Download size: 2707 kB\r\n");
    let (rows, styles, extras) = snapshot(&mut term);
    let (_, accents) = classify(&rows, 80, false);
    let renderer = fixture_renderer(true);
    let paint_for = |appearance: &StructureAppearance, row: usize| {
        let ink = ink_for(&renderer, appearance);
        let paint = accents
            .row(row)
            .map(|spans| OutputPaint { spans, ink: &ink })
            .unwrap();
        glyph_colors(&rows[row], &styles, &extras, &renderer, None, Some(paint))
    };
    let size_column = "  Download size: 2707 kB".find("kB").unwrap() as u16;
    let all = StructureAppearance::default();
    let colored = paint_for(&all, 1);
    let no_values = paint_for(
        &StructureAppearance {
            values: false,
            ..all
        },
        1,
    );
    let at = |glyphs: &[CellText], column: u16| {
        glyphs
            .iter()
            .find(|glyph| glyph.grid_pos[0] == column)
            .unwrap()
            .color
    };
    assert_ne!(at(&colored, size_column), at(&no_values, size_column));
    // Labels are a structure role and keep their ink when values are off.
    assert_eq!(at(&colored, 2), at(&no_values, 2));
    let none = StructureAppearance {
        headings: false,
        values: false,
        status: false,
        diffs: false,
        emphasis: false,
        dim_zero: false,
        icons: false,
    };
    let plain = paint_for(&none, 1);
    let original = glyph_colors(&rows[1], &styles, &extras, &renderer, None, None);
    assert_eq!(
        plain.iter().map(|glyph| glyph.color).collect::<Vec<_>>(),
        original.iter().map(|glyph| glyph.color).collect::<Vec<_>>()
    );
}

#[test]
fn ink_lookup_finds_exact_span_edges_and_skips_gaps() {
    let ink = |start, end| AccentInk {
        start,
        end,
        color: [u8::try_from(start).unwrap(), 0, 0, 255],
        bold: start == 4,
    };
    let inks = [ink(0, 3), ink(4, 6), ink(9, 12)];
    let found = |column| ink_at(&inks, column).map(|ink| ink.start);
    assert_eq!(found(0), Some(0));
    assert_eq!(found(2), Some(0));
    assert_eq!(found(3), None);
    assert_eq!(found(4), Some(4));
    assert_eq!(found(5), Some(4));
    assert_eq!(found(6), None);
    assert_eq!(found(8), None);
    assert_eq!(found(11), Some(9));
    assert_eq!(found(12), None);
    assert_eq!(found(500), None);
    assert!(ink_at(&[], 0).is_none());
}

#[test]
fn emphasis_requests_bold_only_for_plain_cells() {
    let mut term = terminal("Summary: \x1b[2mdim\x1b[0m \x1b[31mred\x1b[0m\r\n");
    let (rows, styles, _) = snapshot(&mut term);
    let inks = [AccentInk {
        start: 0,
        end: 20,
        color: [1, 2, 3, 255],
        bold: true,
    }];
    let cell = |column: usize| {
        let square = rows[0][Column(column)];
        (square, resolve_style(&styles, square))
    };
    let (square, style) = cell(0);
    assert_eq!(
        structured_output_weight(&inks, 0, square, style),
        StyleFlags::BOLD.bits() as u8
    );
    // Dim and explicitly colored cells keep the application's styling.
    let dim = "Summary: ".len();
    let (square, style) = cell(dim);
    assert_eq!(structured_output_weight(&inks, dim, square, style), 0);
    let red = "Summary: dim ".len();
    let (square, style) = cell(red);
    assert_eq!(structured_output_weight(&inks, red, square, style), 0);
}

#[test]
fn emphasis_boundary_splits_shaping_runs_and_changes_the_glyph_face() {
    let mut term = terminal("Summary:\r\n  Total: 3 kB\r\n");
    let (rows, styles, extras) = snapshot(&mut term);
    let (_, accents) = classify(&rows, 80, false);
    let renderer = fixture_renderer(true);
    let emphasized = ink_for(&renderer, &StructureAppearance::default());
    let regular = ink_for(
        &renderer,
        &StructureAppearance {
            emphasis: false,
            ..StructureAppearance::default()
        },
    );
    let spans = accents.row(0).unwrap();
    assert!(spans.iter().any(|span| emphasized.bold(span.role)));
    let paint = |ink| Some(OutputPaint { spans, ink });
    let bold = glyph_colors(
        &rows[0],
        &styles,
        &extras,
        &renderer,
        None,
        paint(&emphasized),
    );
    let normal =
        glyph_colors(&rows[0], &styles, &extras, &renderer, None, paint(&regular));
    // The same cells are painted either way.
    let columns = |glyphs: &[CellText]| {
        glyphs
            .iter()
            .map(|glyph| glyph.grid_pos[0])
            .collect::<Vec<_>>()
    };
    assert_eq!(columns(&bold), columns(&normal));
    // The heavier face rasterizes differently from the regular one.
    let faces = |glyphs: &[CellText]| {
        glyphs
            .iter()
            .map(|glyph| (glyph.glyph_pos, glyph.glyph_size))
            .collect::<Vec<_>>()
    };
    assert_ne!(faces(&bold), faces(&normal));
}

/// Fixture screens (shared with the engine's corpus tests) rendered through the
/// production classification, background, glyph and CPU raster paths with the
/// engine off and on, in the reference dark and light themes and both Catppuccin
/// flavors.
mod preview {
    use super::*;

    const COLUMNS: usize = 100;
    const CELL: [u32; 2] = [10, 24];
    const GAP: u32 = 12;

    const SCENES: [(&str, &[&str]); 18] = [
        (
            "listings",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/listings.txt"
            ))],
        ),
        (
            "system",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/system.txt"
            ))],
        ),
        (
            "environment",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/environment.txt"
            ))],
        ),
        (
            "sql",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/sql.txt"
            ))],
        ),
        (
            "http",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/http.txt"
            ))],
        ),
        (
            "plans",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/plans.txt"
            ))],
        ),
        (
            "diagnostics",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/diagnostics.txt"
            ))],
        ),
        (
            "tables",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/tables.txt"
            ))],
        ),
        (
            "vcs",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/vcs.txt"
            ))],
        ),
        (
            "data",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/data.txt"
            ))],
        ),
        (
            "results",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/results.txt"
            ))],
        ),
        (
            "traces",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/traces.txt"
            ))],
        ),
        (
            "progress",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/progress.txt"
            ))],
        ),
        (
            "interactive-prompts",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/prompts.txt"
            ))],
        ),
        (
            "login-prompts",
            &[include_str!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/fixtures/output_structure/credentials.txt"
            ))],
        ),
        ("apt", &[include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../automexia-ui-model/tests/fixtures/output_structure/apt.txt"
        ))]),
        (
            "dev-tools",
            &[
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../automexia-ui-model/tests/fixtures/output_structure/cargo.txt"
                )),
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../automexia-ui-model/tests/fixtures/output_structure/git_diff.txt"
                )),
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../automexia-ui-model/tests/fixtures/output_structure/logs.txt"
                )),
            ],
        ),
        (
            "ops-tools",
            &[
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../automexia-ui-model/tests/fixtures/output_structure/docker.txt"
                )),
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../automexia-ui-model/tests/fixtures/output_structure/kubectl.txt"
                )),
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../automexia-ui-model/tests/fixtures/output_structure/package_managers.txt"
                )),
                include_str!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../automexia-ui-model/tests/fixtures/output_structure/python_traceback.txt"
                )),
            ],
        ),
    ];

    struct Frame {
        pixels: Vec<u32>,
        size: [u32; 2],
        /// Glyphs of the terminal's own text, as `(cell, color)`.
        glyphs: Vec<([u16; 2], [u8; 4])>,
        /// Cells that carry an icon the renderer added.
        icons: Vec<[u16; 2]>,
    }

    fn render(
        text: &str,
        colors: rio_backend::config::colors::Colors,
        engine_on: bool,
    ) -> Frame {
        let rows_wanted = text.lines().count().max(1) + 1;
        let mut term = Crosswords::new(
            CrosswordsSize::new(COLUMNS, rows_wanted),
            rio_backend::ansi::CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            128,
        );
        let mut processor = Processor::default();
        for bytes in text.replace('\n', "\r\n").as_bytes().chunks(3) {
            processor.advance(&mut term, bytes);
        }
        let (rows, styles, extras) = snapshot(&mut term);
        let mut renderer = Renderer::new(&Config {
            colors,
            ..Default::default()
        });
        renderer.named_colors = colors;
        renderer.colors = rio_backend::config::colors::term::List::from(&colors);
        renderer.presentation.output_highlighting = true;
        renderer.presentation.kubernetes_highlighting = true;
        renderer.presentation.output_structure = engine_on;

        let mut scratch = engine();
        scratch.setting = engine_on.then_some(renderer.presentation.structure);
        let mut classes = Vec::new();
        let mut accents = OutputAccents::default();
        classify_visible_output_structured(
            &rows,
            COLUMNS,
            false,
            &mut classes,
            &mut accents,
            &mut String::new(),
            &mut scratch,
        );
        let ink = ink_for(&renderer, &renderer.presentation.structure);

        let fonts = crate::visual_quality::fonts();
        let mut grid =
            GridRenderer::Cpu(CpuGridRenderer::new(COLUMNS as u32, rows_wanted as u32));
        let mut rasterizer = GridGlyphRasterizer::new();
        let mut backgrounds = Vec::new();
        let mut glyphs = Vec::new();
        let mut recorded = Vec::new();
        let mut icons = Vec::new();
        for (y, row) in rows.iter().enumerate() {
            // A credential prompt's icon is painted into a copy of its row.
            let icon = accents.icon(y);
            let painted = overlay_output_icon(row, icon);
            let icon_cell = painted
                .as_ref()
                .and(icon)
                .map(|icon| [icon.column, y as u16]);
            icons.extend(icon_cell);
            let row = painted.as_ref().unwrap_or(row);
            let classification = classes.get(y).copied().flatten();
            build_row_bg_classified(
                row,
                COLUMNS,
                &styles,
                &renderer,
                &TermColors::default(),
                None,
                &[],
                &mut rasterizer,
                &mut backgrounds,
                classification,
            );
            let paint = accents.row(y).map(|spans| OutputPaint { spans, ink: &ink });
            build_row_fg_classified(
                row,
                COLUMNS,
                y as u16,
                &styles,
                &extras,
                &renderer,
                &TermColors::default(),
                &mut rasterizer,
                &mut grid,
                16.0,
                CELL[0] as f32,
                CELL[1] as f32,
                None,
                &[],
                &fonts,
                0,
                None,
                &mut glyphs,
                classification,
                None,
                paint,
            );
            recorded.extend(
                glyphs
                    .iter()
                    .filter(|glyph| Some(glyph.grid_pos) != icon_cell)
                    .map(|glyph| (glyph.grid_pos, glyph.color)),
            );
            grid.write_row(y as u32, &backgrounds, &glyphs);
        }
        let size = [COLUMNS as u32 * CELL[0], rows_wanted as u32 * CELL[1]];
        let uniforms = GridUniforms {
            projection: [0.0; 16],
            grid_padding: [0.0; 4],
            cursor_color: [0.0; 4],
            cursor_bg_color: [0.0; 4],
            cell_size: [CELL[0] as f32, CELL[1] as f32],
            grid_size: [COLUMNS as u32, rows_wanted as u32],
            cursor_pos: [u32::MAX; 2],
            _pad_cursor: [0; 2],
            min_contrast: 0.0,
            flags: 0,
            padding_extend: 0,
            input_colorspace: 0,
        };
        let background = normalized_to_u8(colors.background.0);
        let packed = (u32::from(background[0]) << 16)
            | (u32::from(background[1]) << 8)
            | u32::from(background[2]);
        let mut pixels = vec![packed; (size[0] * size[1]) as usize];
        grid.render_bg_cpu(&mut pixels, size[0], size[1], &uniforms);
        grid.render_text_cpu(&mut pixels, size[0], size[1], &uniforms);
        Frame {
            pixels,
            size,
            glyphs: recorded,
            icons,
        }
    }

    fn side_by_side(before: &Frame, after: &Frame, gutter: u32) -> (Vec<u32>, [u32; 2]) {
        assert_eq!(before.size, after.size);
        let [width, height] = before.size;
        let total = width * 2 + GAP;
        let mut pixels = vec![gutter; (total * height) as usize];
        for y in 0..height {
            let row = (y * width) as usize;
            let out = (y * total) as usize;
            pixels[out..out + width as usize]
                .copy_from_slice(&before.pixels[row..row + width as usize]);
            let start = out + (width + GAP) as usize;
            pixels[start..start + width as usize]
                .copy_from_slice(&after.pixels[row..row + width as usize]);
        }
        (pixels, [total, height])
    }

    fn write_png(
        directory: &std::path::Path,
        name: &str,
        pixels: &[u32],
        size: [u32; 2],
    ) {
        let image = image_rs::RgbImage::from_fn(size[0], size[1], |x, y| {
            let pixel = pixels[(y * size[0] + x) as usize];
            image_rs::Rgb([(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
        });
        image.save(directory.join(format!("{name}.png"))).unwrap();
    }

    #[test]
    fn engine_recolors_without_moving_a_single_glyph_in_light_and_dark_themes() {
        let output = std::env::var_os("AUTOMEXIA_OUTPUT_PREVIEW_DIR")
            .map(std::path::PathBuf::from);
        let themes = crate::automexia::theme_gallery::builtins();
        for wanted in [
            "Aurora Night",
            "Arctic Day",
            "Catppuccin Mocha",
            "Catppuccin Latte",
        ] {
            let entry = themes
                .iter()
                .find(|entry| entry.name == wanted)
                .unwrap_or_else(|| panic!("built-in theme {wanted} is missing"));
            let colors = entry.theme.as_ref().unwrap().colors;
            let slug = wanted.to_ascii_lowercase().replace(' ', "-");
            for (scene, parts) in SCENES {
                let text = parts.join("\n");
                let before = render(&text, colors, false);
                let after = render(&text, colors, true);

                // Layout never changes: same glyphs in the same cells. The only
                // addition is an icon over an empty cell after a credential
                // prompt, and only with the engine on.
                assert!(before.icons.is_empty(), "{scene} in {wanted}");
                assert_eq!(
                    !after.icons.is_empty(),
                    scene == "login-prompts",
                    "{scene} in {wanted}"
                );
                let cells =
                    |frame: &Frame| frame.glyphs.iter().map(|g| g.0).collect::<Vec<_>>();
                assert_eq!(cells(&before), cells(&after), "{scene} in {wanted}");
                // ... but the engine did recolor part of them, on top of the
                // output the theme already paints.
                let changed = before
                    .glyphs
                    .iter()
                    .zip(&after.glyphs)
                    .filter(|(a, b)| a.1 != b.1)
                    .count();
                assert!(
                    changed * 20 > before.glyphs.len(),
                    "{scene} in {wanted}: only {changed}/{} glyphs recolored",
                    before.glyphs.len()
                );
                assert!(
                    changed < before.glyphs.len(),
                    "{scene} in {wanted}: prose must stay readable plain text"
                );
                assert_ne!(before.pixels, after.pixels);

                if let Some(directory) = &output {
                    let background = normalized_to_u8(colors.background.0);
                    let gutter = (u32::from(background[0]) << 16)
                        | (u32::from(background[1]) << 8)
                        | u32::from(background[2]);
                    // Frame the pair in a shade that separates it from the page.
                    let gutter = if entry.appearance
                        == rio_backend::config::theme::AppearanceTheme::Dark
                    {
                        gutter.saturating_add(0x202020)
                    } else {
                        gutter.saturating_sub(0x202020)
                    };
                    let (pixels, size) = side_by_side(&before, &after, gutter);
                    write_png(
                        directory,
                        &format!("{scene}-{slug}-before-after"),
                        &pixels,
                        size,
                    );
                }
            }
        }
    }
}
