//! The explorer shows, orders, filters and marks rows of a recognized table
//! without owning any text: every copy is a substring of the printed rows.
//! Fixtures use fictional values; no real host, user or path appears.

use automexia_command_productivity::actions::{ColumnBinding, TableRowBinding};
use automexia_ui_model::tables::{
    ColumnKind, CopyScope, Explorer, ExportError, ExportFormat, RowContext,
    SortDirection, Table, TableLimits, MAX_FILTER_BYTES, MAX_TABLE_ROWS,
    MAX_VIEWER_TABLE_ROWS,
};
use proptest::prelude::*;

fn cells(text: &str) -> usize {
    text.chars().count()
}

fn table<S: AsRef<str>>(rows: &[S]) -> Table {
    Table::detect(
        rows.iter().map(|row| row.as_ref().to_owned()).collect(),
        cells,
    )
    .unwrap_or_else(|error| panic!("fixture is not a table: {error:?}"))
}

/// Rows aligned on fixed column widths. The last column is not padded.
fn grid(widths: &[usize], rows: &[&[&str]]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            row.iter()
                .enumerate()
                .map(|(column, text)| match widths.get(column) {
                    Some(width) => format!("{text:<width$}"),
                    None => (*text).to_owned(),
                })
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

fn pods() -> Table {
    table(&grid(
        &[10, 7, 18, 11],
        &[
            &["NAME", "READY", "STATUS", "RESTARTS", "AGE"],
            &["api-10", "1/1", "Running", "0", "3d4h"],
            &["api-2", "1/1", "Running", "12", "27h"],
            &["api-1", "0/1", "CrashLoopBackOff", "105", "5m"],
            &["cache-0", "2/2", "Running", "3", "12s"],
            &["batch-7", "0/1", "Completed", "0", "-"],
        ],
    ))
}

fn disks() -> Table {
    table(&grid(
        &[12, 7, 7, 7, 6],
        &[
            &["FILESYSTEM", "SIZE", "USED", "AVAIL", "USE%", "MOUNT"],
            &["/dev/vda1", "100G", "62G", "38G", "62%", "/"],
            &["tmpfs", "3.9G", "0", "3.9G", "0%", "/shm"],
            &["/dev/vdb1", "512M", "128M", "384M", "25%", "/data"],
            &["overlay", "20G", "4.0K", "20G", "1%", "/cache"],
        ],
    ))
}

fn processes() -> Table {
    table(&grid(
        &[7, 7, 14],
        &[
            &["PID", "%CPU", "TIME", "COMMAND"],
            &["900", "0.5", "00:01:30", "worker"],
            &["12", "12.0", "1-02:03:04", "indexer"],
            &["4000", "3.25", "10:02:03", "Proxy"],
            &["77", "100", "00:00:09", "agent"],
        ],
    ))
}

fn names(explorer: &Explorer, table: &Table, column: usize) -> Vec<String> {
    explorer
        .shown()
        .iter()
        .map(|row| table.export_rows(ExportFormat::Tsv, &[*row]).unwrap())
        .map(|tsv| {
            tsv.lines()
                .nth(1)
                .unwrap()
                .split('\t')
                .nth(column)
                .unwrap()
                .to_owned()
        })
        .collect()
}

fn sorted(table: &Table, column: usize, direction: SortDirection) -> Vec<String> {
    let mut explorer = Explorer::new(table).unwrap();
    explorer.toggle_sort(table, column);
    if direction == SortDirection::Descending {
        explorer.toggle_sort(table, column);
    }
    names(&explorer, table, column)
}

#[test]
fn a_new_explorer_shows_every_data_row_in_printed_order() {
    let table = pods();
    let explorer = Explorer::new(&table).unwrap();
    assert_eq!(explorer.total(), 5);
    assert_eq!(explorer.shown(), [1, 2, 3, 4, 5]);
    assert_eq!(explorer.header_row(), Some(0));
    assert!(explorer.has_columns());
    assert!(explorer.is_original_view());
    assert_eq!(explorer.scope(), CopyScope::All);
    assert_eq!(explorer.cursor_row(), Some(1));
    assert_eq!(
        names(&explorer, &table, 0),
        ["api-10", "api-2", "api-1", "cache-0", "batch-7"]
    );
}

#[test]
fn rule_rows_are_never_shown_or_exported() {
    let table = table(&[
        "Package    Version",
        "---------- -------",
        "alpha      1.0.0",
        "beta       2.1",
    ]);
    let explorer = Explorer::new(&table).unwrap();
    assert_eq!(explorer.shown(), [2, 3]);
    assert_eq!(
        table
            .export_rows(ExportFormat::Plain, explorer.shown())
            .unwrap(),
        "Package    Version\nalpha      1.0.0\nbeta       2.1"
    );
}

#[test]
fn columns_sort_by_the_shape_of_their_values() {
    let table = pods();
    // Numbers by value, not by text: 105 is last, not second.
    assert_eq!(
        sorted(&table, 3, SortDirection::Ascending),
        ["0", "0", "3", "12", "105"]
    );
    assert_eq!(
        sorted(&table, 3, SortDirection::Descending),
        ["105", "12", "3", "0", "0"]
    );
    // Ratios by fraction: 0/1 < 1/1 < 2/2 is equal to 1/1, then printed order.
    assert_eq!(
        sorted(&table, 1, SortDirection::Ascending),
        ["0/1", "0/1", "1/1", "1/1", "2/2"]
    );
    // Durations by length of time; the unset age is last.
    assert_eq!(
        sorted(&table, 4, SortDirection::Ascending),
        ["12s", "5m", "27h", "3d4h", "-"]
    );
    // Text in natural order, case-insensitive: api-2 before api-10.
    assert_eq!(
        sorted(&table, 0, SortDirection::Ascending),
        ["api-1", "api-2", "api-10", "batch-7", "cache-0"]
    );
    assert_eq!(
        sorted(&table, 0, SortDirection::Descending),
        ["cache-0", "batch-7", "api-10", "api-2", "api-1"]
    );
}

#[test]
fn sizes_and_unsuffixed_numbers_compare_as_bytes() {
    let table = disks();
    assert_eq!(
        sorted(&table, 2, SortDirection::Ascending),
        ["0", "4.0K", "128M", "62G"]
    );
    assert_eq!(
        sorted(&table, 1, SortDirection::Descending),
        ["100G", "20G", "3.9G", "512M"]
    );
}

#[test]
fn percentages_and_clock_times_compare_by_value() {
    let disks = disks();
    assert_eq!(
        sorted(&disks, 4, SortDirection::Ascending),
        ["0%", "1%", "25%", "62%"]
    );
    let processes = processes();
    assert_eq!(
        sorted(&processes, 2, SortDirection::Ascending),
        ["00:00:09", "00:01:30", "10:02:03", "1-02:03:04"]
    );
    // 100 is larger than 12.0 although "1" sorts before "3" as text.
    assert_eq!(
        sorted(&processes, 1, SortDirection::Ascending),
        ["0.5", "3.25", "12.0", "100"]
    );
}

#[test]
fn a_column_is_classified_from_its_values_never_its_header() {
    let table = pods();
    let explorer = Explorer::new(&table).unwrap();
    assert_eq!(explorer.column_kind(&table, 0), ColumnKind::Text);
    assert_eq!(explorer.column_kind(&table, 1), ColumnKind::Ratio);
    assert_eq!(explorer.column_kind(&table, 2), ColumnKind::Text);
    assert_eq!(explorer.column_kind(&table, 3), ColumnKind::Number);
    assert_eq!(explorer.column_kind(&table, 4), ColumnKind::Duration);
    let disks = disks();
    let explorer = Explorer::new(&disks).unwrap();
    assert_eq!(explorer.column_kind(&disks, 2), ColumnKind::Size);
    assert_eq!(explorer.column_kind(&disks, 4), ColumnKind::Percent);
    // A column named AGE that holds words stays text.
    let words = table_with_header_age();
    let explorer = Explorer::new(&words).unwrap();
    assert_eq!(explorer.column_kind(&words, 1), ColumnKind::Text);
}

fn table_with_header_age() -> Table {
    table(&grid(
        &[8, 10],
        &[&["NAME", "AGE"], &["alpha", "recent"], &["beta", "old"]],
    ))
}

#[test]
fn mixed_value_shapes_fall_back_to_text() {
    let table = table(&grid(
        &[8, 10],
        &[&["NAME", "VALUE"], &["a", "10"], &["b", "9s"], &["c", "2"]],
    ));
    let explorer = Explorer::new(&table).unwrap();
    assert_eq!(explorer.column_kind(&table, 1), ColumnKind::Text);
    // Text order is natural: 2 < 9s < 10.
    assert_eq!(
        sorted(&table, 1, SortDirection::Ascending),
        ["2", "9s", "10"]
    );
}

#[test]
fn unset_values_sort_last_in_both_directions_and_ties_keep_printed_order() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.toggle_sort(&table, 4);
    assert_eq!(explorer.shown().last(), Some(&5));
    explorer.toggle_sort(&table, 4);
    assert_eq!(explorer.shown().last(), Some(&5));
    // Two rows have 0 restarts (rows 1 and 5): printed order in both directions.
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.toggle_sort(&table, 3);
    assert_eq!(&explorer.shown()[..2], [1, 5]);
    explorer.toggle_sort(&table, 3);
    assert_eq!(&explorer.shown()[3..], [1, 5]);
}

#[test]
fn sort_cycles_ascending_descending_then_the_printed_order() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.toggle_sort(&table, 3);
    assert_eq!(
        explorer.sort().map(|s| (s.column, s.direction)),
        Some((3, SortDirection::Ascending))
    );
    explorer.toggle_sort(&table, 3);
    assert_eq!(
        explorer.sort().map(|s| s.direction),
        Some(SortDirection::Descending)
    );
    explorer.toggle_sort(&table, 3);
    assert_eq!(explorer.sort(), None);
    assert_eq!(explorer.shown(), [1, 2, 3, 4, 5]);
    // A different column starts at ascending.
    explorer.toggle_sort(&table, 3);
    explorer.toggle_sort(&table, 0);
    assert_eq!(
        explorer.sort().map(|s| (s.column, s.direction)),
        Some((0, SortDirection::Ascending))
    );
    // A column that does not exist is ignored.
    explorer.toggle_sort(&table, 99);
    assert_eq!(explorer.sort().map(|s| s.column), Some(0));
}

#[test]
fn filter_terms_all_have_to_match_case_insensitively() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.set_filter(&table, "RUNNING");
    assert_eq!(explorer.shown(), [1, 2, 4]);
    explorer.set_filter(&table, "running api");
    assert_eq!(explorer.shown(), [1, 2]);
    explorer.set_filter(&table, "  running   api-2 ");
    assert_eq!(explorer.shown(), [2]);
    explorer.set_filter(&table, "nothing-like-this");
    assert!(explorer.shown().is_empty());
    assert_eq!(explorer.cursor_row(), None);
    assert!(!explorer.is_original_view());
    explorer.set_filter(&table, "");
    assert_eq!(explorer.shown(), [1, 2, 3, 4, 5]);
    assert!(explorer.is_original_view());
}

#[test]
fn a_leading_bang_shows_the_rows_that_do_not_match() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.set_filter(&table, "!running");
    assert_eq!(explorer.shown(), [3, 5]);
    explorer.set_filter(&table, "  ! running api");
    assert_eq!(explorer.shown(), [3, 4, 5]);
    // A lone bang filters nothing.
    explorer.set_filter(&table, "!");
    assert_eq!(explorer.shown(), [1, 2, 3, 4, 5]);
    assert!(explorer.is_original_view());
}

#[test]
fn a_filter_is_cut_at_the_limit_on_a_character_boundary() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.set_filter(&table, &"é".repeat(MAX_FILTER_BYTES));
    assert_eq!(explorer.filter().len(), MAX_FILTER_BYTES);
    explorer.set_filter(
        &table,
        &format!("running {}", "x ".repeat(MAX_FILTER_BYTES)),
    );
    assert!(explorer.filter().len() <= MAX_FILTER_BYTES);
    assert!(explorer.shown().is_empty());
}

#[test]
fn filter_and_sort_compose_and_clearing_the_filter_restores_the_order() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.toggle_sort(&table, 3);
    explorer.toggle_sort(&table, 3);
    explorer.set_filter(&table, "running");
    assert_eq!(names(&explorer, &table, 3), ["12", "3", "0"]);
    explorer.set_filter(&table, "");
    assert_eq!(names(&explorer, &table, 3), ["105", "12", "3", "0", "0"]);
}

#[test]
fn the_cursor_stays_on_its_row_while_the_view_changes() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.move_to(3); // cache-0, source row 4
    assert_eq!(explorer.cursor_row(), Some(4));
    explorer.set_filter(&table, "running");
    assert_eq!(explorer.cursor_row(), Some(4));
    explorer.toggle_sort(&table, 3);
    assert_eq!(explorer.cursor_row(), Some(4));
    // When the row is filtered out the cursor stays in range.
    explorer.set_filter(&table, "api");
    assert!(explorer.cursor() < explorer.shown().len());
    assert!(explorer.cursor_row().is_some());
}

#[test]
fn the_cursor_is_clamped_and_the_cell_cursor_follows_the_columns() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.move_cursor(-5);
    assert_eq!(explorer.cursor(), 0);
    explorer.move_cursor(100);
    assert_eq!(explorer.cursor(), 4);
    explorer.move_column(-1);
    assert_eq!(explorer.cursor_column(), 0);
    explorer.move_column(isize::MAX);
    assert_eq!(explorer.cursor_column(), explorer.columns() - 1);
    explorer.move_cursor(isize::MIN);
    assert_eq!(explorer.cursor(), 0);
}

#[test]
fn marks_follow_the_view_and_never_cover_hidden_rows() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    assert!(explorer.toggle_mark());
    explorer.move_cursor(2);
    assert!(explorer.toggle_mark());
    assert_eq!(explorer.marked_count(), 2);
    assert!(explorer.is_marked(1) && explorer.is_marked(3));
    assert_eq!(explorer.scope(), CopyScope::Marked);
    // Hiding a marked row unmarks it.
    explorer.set_filter(&table, "running");
    assert_eq!(explorer.marked_count(), 1);
    assert!(explorer.is_marked(1) && !explorer.is_marked(3));
    // Unmarking the last mark returns to the view's own scope.
    explorer.move_to(0);
    assert!(explorer.toggle_mark());
    assert_eq!(explorer.marked_count(), 0);
    assert_eq!(explorer.scope(), CopyScope::Shown);
}

#[test]
fn mark_all_toggles_between_every_shown_row_and_none() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.set_filter(&table, "running");
    explorer.toggle_all();
    assert_eq!(explorer.marked_count(), 3);
    explorer.toggle_all();
    assert_eq!(explorer.marked_count(), 0);
    explorer.toggle_mark();
    explorer.toggle_all();
    assert_eq!(explorer.marked_count(), 3);
    explorer.clear_marks();
    assert_eq!(explorer.marked_count(), 0);
}

#[test]
fn reset_returns_to_the_printed_view_without_losing_the_row_under_the_cursor() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.set_filter(&table, "running");
    explorer.toggle_sort(&table, 3);
    explorer.toggle_mark();
    let row = explorer.cursor_row();
    explorer.reset(&table);
    assert!(explorer.is_original_view());
    assert_eq!(explorer.marked_count(), 0);
    assert_eq!(explorer.filter(), "");
    assert_eq!(explorer.shown(), [1, 2, 3, 4, 5]);
    assert_eq!(explorer.cursor_row(), row);
}

#[test]
fn copies_are_exact_substrings_of_the_printed_rows() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.move_column(2);
    explorer.move_to(2);
    assert_eq!(explorer.cell(&table), Some("CrashLoopBackOff"));
    assert_eq!(
        explorer.rows_text(&table).as_deref(),
        Some("api-1     0/1    CrashLoopBackOff  105        5m")
    );
    // No marks: the column of every shown row.
    assert_eq!(
        explorer.column_text(&table).as_deref(),
        Some("Running\nRunning\nCrashLoopBackOff\nRunning\nCompleted")
    );
    explorer.set_filter(&table, "running");
    assert_eq!(
        explorer.column_text(&table).as_deref(),
        Some("Running\nRunning\nRunning")
    );
    // Marks narrow rows and columns to the marked rows, in display order.
    explorer.toggle_sort(&table, 3);
    explorer.toggle_sort(&table, 3);
    explorer.move_to(0);
    explorer.toggle_mark();
    explorer.move_to(2);
    explorer.toggle_mark();
    assert_eq!(
        explorer.rows_text(&table).as_deref(),
        Some("api-2     1/1    Running           12         27h\napi-10    1/1    Running           0          3d4h")
    );
    assert_eq!(
        explorer.column_text(&table).as_deref(),
        Some("Running\nRunning")
    );
}

#[test]
fn insert_text_is_the_cell_or_the_marked_cells_on_one_line_and_never_a_newline() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    assert_eq!(explorer.insert_text(&table).as_deref(), Some("api-10"));
    explorer.toggle_mark();
    explorer.move_cursor(2);
    explorer.toggle_mark();
    let text = explorer.insert_text(&table).unwrap();
    assert_eq!(text, "api-10 api-1");
    assert!(!text.contains(['\n', '\r']));
    // Empty cells are skipped rather than leaving a double space.
    let sparse = Table::detect(
        grid(
            &[8, 8],
            &[&["NAME", "NOTE"], &["a", ""], &["b", "x"], &["c", "y"]],
        ),
        cells,
    )
    .unwrap();
    let mut explorer = Explorer::new(&sparse).unwrap();
    explorer.set_column(1);
    explorer.toggle_all();
    assert_eq!(explorer.insert_text(&sparse).as_deref(), Some("x y"));
}

#[test]
fn exports_follow_the_scope_and_keep_the_header() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    assert_eq!(
        explorer.export(&table, ExportFormat::Plain).unwrap(),
        table.export(ExportFormat::Plain).unwrap()
    );
    explorer.set_filter(&table, "crash");
    assert_eq!(explorer.scope(), CopyScope::Shown);
    assert_eq!(
        explorer.export(&table, ExportFormat::Csv).unwrap(),
        "NAME,READY,STATUS,RESTARTS,AGE\napi-1,0/1,CrashLoopBackOff,105,5m"
    );
    explorer.set_filter(&table, "");
    explorer.toggle_sort(&table, 3);
    explorer.toggle_sort(&table, 3);
    explorer.toggle_mark();
    assert_eq!(explorer.scope(), CopyScope::Marked);
    // The marked row is the first one shown, api-1, 105 restarts.
    assert_eq!(
        explorer.export(&table, ExportFormat::Tsv).unwrap(),
        "NAME\tREADY\tSTATUS\tRESTARTS\tAGE\napi-1\t0/1\tCrashLoopBackOff\t105\t5m"
    );
    assert_eq!(
        explorer.export(&table, ExportFormat::Json).unwrap(),
        "[\n  {\"NAME\": \"api-1\", \"READY\": \"0/1\", \"STATUS\": \"CrashLoopBackOff\", \"RESTARTS\": \"105\", \"AGE\": \"5m\"}\n]"
    );
    // An empty selection still has a header; JSON is an empty array.
    explorer.clear_marks();
    explorer.set_filter(&table, "no row has this");
    assert_eq!(explorer.export(&table, ExportFormat::Json).unwrap(), "[]");
    assert_eq!(
        explorer.export(&table, ExportFormat::Plain).unwrap(),
        "NAME      READY  STATUS            RESTARTS   AGE"
    );
}

#[test]
fn row_export_ignores_indices_that_are_not_data_rows() {
    let table = table(&[
        "Package    Version",
        "---------- -------",
        "alpha      1.0.0",
        "beta       2.1",
    ]);
    // 0 is the header, 1 a rule, 9 does not exist; only 3 is a data row.
    assert_eq!(
        table.export_rows(ExportFormat::Csv, &[0, 1, 9, 3]).unwrap(),
        "Package,Version\nbeta,2.1"
    );
    assert_eq!(
        table.export_rows(ExportFormat::Csv, &[]).unwrap(),
        "Package,Version"
    );
}

#[test]
fn row_export_honors_the_ceiling_and_the_header_requirement() {
    let table = pods();
    assert_eq!(
        table.export_rows(ExportFormat::Plain, &[1, 2]).unwrap(),
        "NAME      READY  STATUS            RESTARTS   AGE\napi-10    1/1    Running           0          3d4h\napi-2     1/1    Running           12         27h"
    );
    let headerless = headerless();
    assert_eq!(
        headerless.export_rows(ExportFormat::Csv, &[0]),
        Err(ExportError::NeedsHeader)
    );
    assert_eq!(
        headerless
            .export_rows(ExportFormat::Plain, &[1, 0])
            .unwrap(),
        "beta   20  y\nalpha  10  x"
    );
}

fn headerless() -> Table {
    table(&grid(
        &[7, 4],
        &[
            &["alpha", "10", "x"],
            &["beta", "20", "y"],
            &["gamma", "30", "z"],
        ],
    ))
}

#[test]
fn a_table_without_header_evidence_gets_row_actions_only() {
    let table = headerless();
    let mut explorer = Explorer::new(&table).unwrap();
    assert!(!explorer.has_columns());
    assert_eq!(explorer.header_row(), None);
    assert_eq!(explorer.shown(), [0, 1, 2]);
    // Sorting, cells, columns and insert need real columns.
    explorer.toggle_sort(&table, 0);
    assert_eq!(explorer.sort(), None);
    explorer.move_column(1);
    assert_eq!(explorer.cursor_column(), 0);
    assert_eq!(explorer.cell(&table), None);
    assert_eq!(explorer.column_text(&table), None);
    assert_eq!(explorer.insert_text(&table), None);
    // Rows still filter, mark and copy.
    explorer.set_filter(&table, "BETA");
    assert_eq!(explorer.shown(), [1]);
    // Clearing the filter leaves the cursor on the row it was on.
    explorer.set_filter(&table, "");
    assert_eq!(explorer.rows_text(&table).as_deref(), Some("beta   20  y"));
    explorer.toggle_all();
    assert_eq!(
        explorer.export(&table, ExportFormat::Plain).unwrap(),
        "alpha  10  x\nbeta   20  y\ngamma  30  z"
    );
}

#[test]
fn the_status_line_and_screen_reader_text_state_what_the_view_is() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    assert_eq!(explorer.status(&table, true), "5 of 5 rows");
    explorer.set_filter(&table, "running");
    explorer.move_column(3);
    explorer.toggle_sort(&table, 3);
    explorer.toggle_sort(&table, 3);
    explorer.toggle_mark();
    assert_eq!(
        explorer.status(&table, true),
        "3 of 5 rows · sorted by RESTARTS (descending) · filter: running · 1 marked"
    );
    assert_eq!(
        explorer.status(&table, false),
        "3/5 · sorted by RESTARTS (desc) · filter: running · 1 marked"
    );
    assert_eq!(
        explorer.describe(&table),
        "Row 3 of 3. RESTARTS: 0. Sorted by RESTARTS descending. Filter running. 1 marked. This row is marked."
    );
    explorer.set_filter(&table, "nope");
    assert_eq!(
        explorer.describe(&table),
        "No rows match. Sorted by RESTARTS descending. Filter nope."
    );
}

#[test]
fn a_blank_header_cell_is_named_by_position() {
    let table = table(&grid(
        &[8, 8, 8],
        &[
            &["", "TOTAL", "USED"],
            &["Mem:", "15Gi", "2Gi"],
            &["Swap:", "2Gi", "0B"],
        ],
    ));
    let explorer = Explorer::new(&table).unwrap();
    assert!(explorer.has_columns());
    assert_eq!(explorer.column_label(&table, 0), "column 1");
    assert_eq!(explorer.column_label(&table, 1), "TOTAL");
}

#[test]
fn a_table_with_no_data_rows_has_no_explorer() {
    // Whether or not a header and rule alone are recognized as a table, there
    // is nothing to explore.
    let header_only = Table::detect(
        vec!["NAME   READY".to_owned(), "------ -----".to_owned()],
        cells,
    );
    assert!(header_only.ok().and_then(|t| Explorer::new(&t)).is_none());
}

/// An operation an interactive session can perform, applied in any order.
#[derive(Clone, Debug)]
enum Op {
    Move(isize),
    Column(isize),
    Sort(usize),
    Filter(String),
    Mark,
    MarkAll,
    ClearMarks,
    Reset,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (-8isize..8).prop_map(Op::Move),
        (-3isize..3).prop_map(Op::Column),
        (0usize..7).prop_map(Op::Sort),
        prop_oneof![
            Just(String::new()),
            Just("!".to_owned()),
            "[a-z0-9! /-]{0,8}",
            Just("running".to_owned()),
            Just("!running".to_owned()),
        ]
        .prop_map(Op::Filter),
        Just(Op::Mark),
        Just(Op::MarkAll),
        Just(Op::ClearMarks),
        Just(Op::Reset),
    ]
}

proptest! {
    #[test]
    fn any_sequence_of_operations_keeps_the_view_consistent(
        ops in proptest::collection::vec(op(), 0..40)
    ) {
        let table = pods();
        let mut explorer = Explorer::new(&table).unwrap();
        for op in ops {
            match op {
                Op::Move(delta) => explorer.move_cursor(delta),
                Op::Column(delta) => explorer.move_column(delta),
                Op::Sort(column) => explorer.toggle_sort(&table, column),
                Op::Filter(text) => explorer.set_filter(&table, &text),
                Op::Mark => { explorer.toggle_mark(); }
                Op::MarkAll => explorer.toggle_all(),
                Op::ClearMarks => explorer.clear_marks(),
                Op::Reset => explorer.reset(&table),
            }
            // Shown rows are distinct data rows.
            let mut seen = explorer.shown().to_vec();
            seen.sort_unstable();
            seen.dedup();
            prop_assert_eq!(seen.len(), explorer.shown().len());
            prop_assert!(seen.iter().all(|row| (1..=5).contains(row)));
            // The cursor is always on a shown row, when there is one.
            prop_assert_eq!(
                explorer.cursor_row().is_some(),
                !explorer.shown().is_empty()
            );
            prop_assert!(explorer.cursor_column() < explorer.columns());
            // Marks only ever cover rows that are shown.
            let marked: Vec<usize> = (0..table.source().len())
                .filter(|row| explorer.is_marked(*row))
                .collect();
            prop_assert_eq!(marked.len(), explorer.marked_count());
            prop_assert!(marked.iter().all(|row| explorer.shown().contains(row)));
            // An unfiltered, unsorted view is the table as printed.
            if explorer.is_original_view() {
                prop_assert_eq!(explorer.shown(), [1, 2, 3, 4, 5]);
            }
            // Every export and copy succeeds and stays within the table's rows.
            for format in ExportFormat::ALL {
                prop_assert!(explorer.export(&table, format).is_ok());
            }
            if let Some(text) = explorer.insert_text(&table) {
                prop_assert!(!text.contains('\n'));
            }
            prop_assert!(!explorer.describe(&table).is_empty());
        }
    }

    #[test]
    fn filtering_equals_an_independent_row_match(
        words in proptest::collection::vec("[a-c0-2-]{1,3}", 0..3),
        invert in any::<bool>(),
    ) {
        let table = pods();
        let mut explorer = Explorer::new(&table).unwrap();
        let text = format!("{}{}", if invert { "!" } else { "" }, words.join(" "));
        explorer.set_filter(&table, &text);
        let expected: Vec<usize> = (1..=5)
            .filter(|row| {
                if words.is_empty() {
                    return true;
                }
                let line = table.source()[*row].to_lowercase();
                words.iter().all(|word| line.contains(word.as_str())) != invert
            })
            .collect();
        prop_assert_eq!(explorer.shown(), expected.as_slice());
    }

    #[test]
    fn numeric_sorts_agree_with_an_independent_integer_sort(
        values in proptest::collection::vec(0u32..100_000, 1..24),
        descending in any::<bool>(),
    ) {
        let rows: Vec<Vec<String>> = std::iter::once(vec!["NAME".to_owned(), "COUNT".to_owned()])
            .chain(values.iter().enumerate().map(|(index, value)| {
                vec![format!("row{index:02}"), value.to_string()]
            }))
            .collect();
        let rows: Vec<Vec<&str>> = rows.iter().map(|row| row.iter().map(String::as_str).collect()).collect();
        let rows: Vec<&[&str]> = rows.iter().map(Vec::as_slice).collect();
        let table = table(&grid(&[8, 8], &rows));
        let mut explorer = Explorer::new(&table).unwrap();
        explorer.toggle_sort(&table, 1);
        if descending {
            explorer.toggle_sort(&table, 1);
        }
        let mut expected: Vec<(usize, u32)> = values.iter().copied().enumerate().collect();
        // Stable on the printed position in both directions.
        expected.sort_by(|a, b| if descending { b.1.cmp(&a.1) } else { a.1.cmp(&b.1) });
        let expected: Vec<usize> = expected.into_iter().map(|(index, _)| index + 1).collect();
        prop_assert_eq!(explorer.shown(), expected.as_slice());
    }
}

#[test]
fn a_row_context_is_the_header_and_the_cells_under_the_cursor() {
    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    let first = explorer.row_context(&table).unwrap();
    assert_eq!(first.header, ["NAME", "READY", "STATUS", "RESTARTS", "AGE"]);
    assert_eq!(first.cells, ["api-10", "1/1", "Running", "0", "3d4h"]);

    // It follows the cursor through a filter and a sort, and it is exactly
    // what a column-bound action needs.
    explorer.set_filter(&table, "crash");
    let crashing = explorer.row_context(&table).unwrap();
    assert_eq!(crashing.cells[0], "api-1");
    assert_eq!(crashing.cells[2], "CrashLoopBackOff");

    explorer.set_filter(&table, "");
    explorer.toggle_sort(&table, 3);
    explorer.move_to(usize::MAX);
    assert_eq!(explorer.row_context(&table).unwrap().cells[3], "105");
}

#[test]
fn a_row_context_feeds_a_row_action_without_reshaping_the_text() {
    let table = pods();
    let explorer = Explorer::new(&table).unwrap();
    let RowContext { header, cells } = explorer.row_context(&table).unwrap();
    let binding = TableRowBinding {
        requires: vec!["status".to_owned()],
        bindings: vec![ColumnBinding {
            placeholder: "pod".to_owned(),
            column: "Name".to_owned(),
        }],
    };
    assert!(binding.matches_header(&header));
    let bound = binding.bind_row(&header, &cells).unwrap();
    assert_eq!(bound.get("pod"), Some("api-10"));
    // A table that is not a pod table does not offer it.
    let disks = disks();
    let disk_context = Explorer::new(&disks).unwrap().row_context(&disks).unwrap();
    assert!(!binding.matches_header(&disk_context.header));
}

#[test]
fn a_row_context_needs_header_evidence_and_a_row() {
    let table = headerless();
    let explorer = Explorer::new(&table).unwrap();
    assert_eq!(explorer.row_context(&table), None);

    let table = pods();
    let mut explorer = Explorer::new(&table).unwrap();
    explorer.set_filter(&table, "no row says this");
    assert_eq!(explorer.row_context(&table), None);
}

#[test]
fn what_counts_as_unset_is_the_same_for_sorting_and_for_actions() {
    for text in [
        "-",
        "--",
        "<none>",
        "<None>",
        "<unknown>",
        "<nil>",
        "n/a",
        "N/A",
    ] {
        assert!(
            automexia_command_productivity::actions::is_unset_cell(text),
            "{text:?}"
        );
    }
}

/// The longest table the viewer holds: one header and 4,095 `ps`-shaped rows.
/// PIDs are distinct and deliberately out of order.
fn longest_viewer_rows() -> Vec<String> {
    std::iter::once(format!("{:<8}{:<8}{}", "USER", "PID", "MEM"))
        .chain((1..MAX_VIEWER_TABLE_ROWS).map(|n| {
            let pid = (n * 7919) % 100_003;
            format!(
                "{:<8}{:<8}{}.{}%",
                format!("u{}", n % 5),
                pid,
                n % 100,
                n % 10
            )
        }))
        .collect()
}

#[test]
fn the_longest_viewer_table_sorts_filters_marks_and_copies_like_a_short_one() {
    let source = longest_viewer_rows();
    assert_eq!(source.len(), MAX_VIEWER_TABLE_ROWS);
    let table = Table::detect_within(source.clone(), cells, TableLimits::VIEWER).unwrap();
    let mut explorer = Explorer::new(&table).unwrap();
    assert_eq!(explorer.total(), MAX_VIEWER_TABLE_ROWS - 1);
    assert_eq!(explorer.column_kind(&table, 1), ColumnKind::Number);

    // The cursor reaches the very last row, and that row is the last printed.
    explorer.move_to(usize::MAX);
    assert_eq!(explorer.cursor(), MAX_VIEWER_TABLE_ROWS - 2);
    assert_eq!(explorer.cursor_row(), Some(MAX_VIEWER_TABLE_ROWS - 1));
    explorer.move_to(0);

    // Sorting by PID agrees with an independent sort of the printed numbers.
    let pid = |row: usize| source[row][8..16].trim().parse::<u64>().unwrap();
    explorer.set_column(1);
    explorer.toggle_sort_at_cursor(&table);
    let mut expected: Vec<u64> = (1..MAX_VIEWER_TABLE_ROWS).map(pid).collect();
    expected.sort_unstable();
    let ascending: Vec<u64> = explorer.shown().iter().map(|row| pid(*row)).collect();
    assert_eq!(ascending, expected);
    explorer.toggle_sort_at_cursor(&table);
    expected.reverse();
    let descending: Vec<u64> = explorer.shown().iter().map(|row| pid(*row)).collect();
    assert_eq!(descending, expected);
    explorer.toggle_sort_at_cursor(&table);
    assert!(explorer.is_original_view());

    // A filter agrees with an independent substring search.
    explorer.set_filter(&table, "U3");
    let matching: Vec<usize> = (1..MAX_VIEWER_TABLE_ROWS)
        .filter(|row| source[*row].to_lowercase().contains("u3"))
        .collect();
    assert_eq!(explorer.shown(), matching);
    // More rows than inline recognition could ever have held in one table.
    assert!(explorer.shown().len() > MAX_TABLE_ROWS);

    // Marking the shown rows copies exactly them, as printed, in order.
    explorer.toggle_all();
    assert_eq!(explorer.marked_count(), matching.len());
    assert_eq!(explorer.scope(), CopyScope::Marked);
    let copied = explorer.rows_text(&table).unwrap();
    let expected_text: Vec<&str> =
        matching.iter().map(|row| source[*row].as_str()).collect();
    assert_eq!(copied, expected_text.join("\n"));
    let csv = explorer.export(&table, ExportFormat::Csv).unwrap();
    assert_eq!(csv.lines().count(), matching.len() + 1);
    assert!(csv.starts_with("USER,PID,MEM\n"));

    // A filter that hides every marked row leaves nothing marked behind.
    explorer.set_filter(&table, "u4");
    assert_eq!(explorer.marked_count(), 0);
    explorer.reset(&table);
    assert!(explorer.is_original_view());
    assert_eq!(explorer.shown().len(), MAX_VIEWER_TABLE_ROWS - 1);
}
