use super::*;
use crate::automexia::table_output::cell_width;
use crate::renderer::ui_theme::color_u8;
use automexia_ui_model::tables::{TableLimits, MAX_TABLE_ROWS, MAX_VIEWER_TABLE_ROWS};
use rio_backend::sugarloaf::text::{Text, TextCellAnchor, TextCellLayout};

const CELL: [f32; 2] = [9.0, 19.0];

fn geometry(columns: usize, rows: usize) -> Geometry {
    Geometry {
        origin: [18.0, 10.0],
        cell: CELL,
        baseline: Some(5.0),
        font: 15.0,
        columns,
        rows,
    }
}

fn fit(view: &mut TableView, columns: usize, rows: usize) {
    view.fit(geometry(columns, rows), LayoutOptions::default());
}

fn table(lines: &[&str]) -> Table {
    Table::detect(lines.iter().map(|l| (*l).to_owned()).collect(), cell_width).unwrap()
}

fn open(lines: &[&str]) -> TableView {
    let mut view = TableView::default();
    view.open(7, Ok(table(lines)));
    fit(&mut view, 90, 24);
    view
}

/// Forty aligned rows with no header: rows can be used, columns cannot.
fn view() -> TableView {
    let rows: Vec<String> = (0..40)
        .map(|row| format!("row{row:02}     value-{row:02}       detail-{row:02}"))
        .collect();
    let mut view = open(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    fit(&mut view, 24, 12);
    view
}

const PODS: [&str; 6] = [
    "NAME      READY  STATUS            RESTARTS  AGE",
    "api-10    1/1    Running           0         3d4h",
    "api-2     1/1    Running           12        27h",
    "api-1     0/1    CrashLoopBackOff  105       5m",
    "cache-0   2/2    Running           3         12s",
    "batch-7   0/1    Completed         0         -",
];

fn pods_view() -> TableView {
    open(&PODS)
}

fn headed_view() -> TableView {
    open(&[
        "NAME      STATUS     NOTE",
        "api       Ready      said \"hi\", then left",
        "batch     NotReady   <none>",
    ])
}

fn long_view(rows: usize) -> (TableView, Vec<String>) {
    let source: Vec<String> =
        std::iter::once(format!("{:<8}{:<8}{}", "USER", "PID", "COMMAND"))
            .chain((1..rows).map(|row| format!("{:<8}{:<8}job-{row}", "svc", row)))
            .collect();
    let table =
        Table::detect_within(source.clone(), cell_width, TableLimits::VIEWER).unwrap();
    let mut view = TableView::default();
    view.open(7, Ok(table));
    fit(&mut view, 80, 24);
    (view, source)
}

fn press(view: &mut TableView, key: &str, mods: ModifiersState) -> Effect {
    view.key(&Key::Character(key.into()), mods, true)
}

fn tap(view: &mut TableView, key: NamedKey) -> Effect {
    view.key(&Key::Named(key), ModifiersState::empty(), true)
}

fn type_text(view: &mut TableView, text: &str) {
    for c in text.chars() {
        press(view, &c.to_string(), ModifiersState::empty());
    }
}

fn shown(view: &TableView) -> Vec<usize> {
    view.explorer.as_ref().unwrap().shown().to_vec()
}

fn cursor(view: &TableView) -> (usize, usize) {
    let explorer = view.explorer.as_ref().unwrap();
    (explorer.cursor(), explorer.cursor_column())
}

fn mouse(state: ElementState, button: MouseButton) -> WindowEvent {
    WindowEvent::MouseInput {
        device_id: unsafe { rio_window::event::DeviceId::dummy() },
        state,
        button,
    }
}

/// Point at the middle of a pane cell.
fn point(view: &mut TableView, column: usize, row: usize) {
    let g = view.geometry;
    view.pointer = (
        g.origin[0] + (column as f32 + 0.5) * g.cell[0],
        g.origin[1] + (row as f32 + 0.5) * g.cell[1],
    );
}

fn click_with(view: &mut TableView, button: MouseButton) -> Effect {
    let mods = ModifiersState::empty();
    view.event(&mouse(ElementState::Pressed, button), mods, 1.0);
    view.event(&mouse(ElementState::Released, button), mods, 1.0)
}

fn click(view: &mut TableView, column: usize, row: usize) -> Effect {
    point(view, column, row);
    click_with(view, MouseButton::Left)
}

/// The pane row and column where a shown row and table column are drawn.
fn cell_of(view: &TableView, position: usize, column: usize) -> (usize, usize) {
    let placement = view.placement().unwrap();
    let line = placement
        .lines
        .iter()
        .find(|line| line.position == Some(position))
        .unwrap();
    let (start, _) = view.shape.column(view.table().unwrap(), column).unwrap();
    (start - view.left + 1, line.y)
}

#[test]
fn a_closed_table_mode_holds_draws_and_consumes_nothing() {
    let mut view = TableView::default();
    assert!(!view.is_open() && view.content.is_none() && view.explorer.is_none());
    assert!(!view.scan.has_others() && view.shape.laid.is_none());
    assert_eq!(press(&mut view, "j", ModifiersState::empty()), Effect::Pass);
    assert_eq!(
        view.event(
            &WindowEvent::HoveredFileCancelled,
            ModifiersState::empty(),
            1.0
        ),
        Effect::Pass
    );
    let mut canvas = Canvas::new();
    view.draw(&mut canvas, &PaintOptions::default());
    assert!(canvas.rects.is_empty() && canvas.text.instances().is_empty());

    // Closing releases everything the visit held.
    let mut view = pods_view();
    view.menu = Some(0);
    view.close();
    assert!(!view.is_open() && view.content.is_none() && view.explorer.is_none());
    assert!(view.shape.laid.is_none() && view.formats.is_empty());
    assert_eq!(view.geometry, Geometry::default());
}

#[test]
fn navigation_is_local_bounded_and_reversible() {
    let mut view = view();
    let original = view.copy_text().unwrap();
    let mods = ModifiersState::empty();
    for _ in 0..200 {
        assert_eq!(tap(&mut view, NamedKey::ArrowRight), Effect::Consumed);
        tap(&mut view, NamedKey::ArrowDown);
    }
    assert!(view.left > 0 && view.first > 0);
    assert_eq!(view.left, view.max_left());
    view.key(&Key::Named(NamedKey::Home), ModifiersState::CONTROL, true);
    for _ in 0..100 {
        tap(&mut view, NamedKey::ArrowLeft);
    }
    assert_eq!((view.left, view.first), (0, 0));
    assert_eq!(view.copy_text().unwrap(), original);
    assert!(!original.contains('│'));
    // Paste and other chords never leave the mode or reach the shell.
    assert_eq!(
        press(&mut view, "v", ModifiersState::CONTROL),
        Effect::Consumed
    );
    assert_eq!(
        view.key(&Key::Named(NamedKey::Escape), mods, false),
        Effect::Consumed
    );
    assert_eq!(tap(&mut view, NamedKey::Escape), Effect::Close);
}

#[test]
fn every_way_back_leaves_the_table_untouched() {
    let mut view = view();
    let original = view.copy_text();
    for (key, modifiers) in [
        (Key::Named(NamedKey::ArrowLeft), ModifiersState::ALT),
        (Key::Named(NamedKey::Backspace), ModifiersState::empty()),
        (Key::Named(NamedKey::Escape), ModifiersState::empty()),
        (Key::Character("q".into()), ModifiersState::empty()),
    ] {
        assert_eq!(view.key(&key, modifiers, true), Effect::Close, "{key:?}");
        assert_eq!((view.left, view.first), (0, 0));
        assert_eq!(view.copy_text(), original);
    }
}

#[test]
fn the_key_list_opens_and_any_key_closes_it() {
    let mut view = pods_view();
    press(&mut view, "?", ModifiersState::SHIFT);
    assert!(view.help);
    assert!(view.help_box().is_some());
    // Modifier keys alone do not close it; the next real key only closes it.
    assert_eq!(tap(&mut view, NamedKey::Shift), Effect::Consumed);
    assert!(view.help);
    assert_eq!(tap(&mut view, NamedKey::ArrowDown), Effect::Consumed);
    assert!(!view.help);
    assert_eq!(cursor(&view), (0, 0));
}

#[test]
fn fractional_scroll_hostile_deltas_and_route_cleanup() {
    let mut view = view();
    for _ in 0..4 {
        let [columns, rows] = view.wheel_steps(0.25, 0.25);
        view.pan(columns);
        view.scroll_rows(rows);
    }
    assert_eq!((view.left, view.first), (1, 1));
    assert_eq!(view.wheel_steps(f32::NAN, f32::INFINITY), [0, 0]);
    assert_eq!(view.wheel_steps(1.0e30, -1.0e30), [64, -64]);
    view.retain_route(7);
    assert!(view.is_open());
    view.retain_route(8);
    assert!(!view.is_open());
    assert_eq!(view.wheel, [0.0; 2]);
}

#[test]
fn any_pane_size_draws_inside_the_pane_and_keeps_the_text() {
    for mut view in [view(), pods_view(), long_view(400).0] {
        let source = view.copy_text().unwrap();
        for (columns, rows) in [
            (0, 0),
            (1, 1),
            (2, 2),
            (8, 3),
            (24, 6),
            (80, 24),
            (400, 120),
        ] {
            fit(&mut view, columns, rows);
            for state in 0..3 {
                view.menu = (state == 1).then_some(0);
                view.help = state == 2;
                let mut canvas = Canvas::new();
                view.draw(&mut canvas, &PaintOptions::default());
                let pane = view.geometry.pane();
                for (rect, _) in &canvas.rects {
                    // The accent and mark bars sit just left of the cells.
                    assert!(rect.x >= pane.x - 8.0, "{columns}x{rows} {rect:?}");
                    assert!(rect.y >= pane.y - 0.01, "{columns}x{rows} {rect:?}");
                    assert!(
                        rect.x + rect.w <= pane.x + pane.w + 0.01,
                        "{columns}x{rows} {state} {rect:?}"
                    );
                    assert!(
                        rect.y + rect.h <= pane.y + pane.h + 0.01,
                        "{columns}x{rows} {state} {rect:?}"
                    );
                }
                if columns == 0 || rows == 0 {
                    assert!(canvas.rects.is_empty());
                }
            }
            view.menu = None;
            view.help = false;
            view.key(&Key::Named(NamedKey::End), ModifiersState::CONTROL, true);
            view.key(&Key::Named(NamedKey::Home), ModifiersState::CONTROL, true);
            assert_eq!(view.copy_text().unwrap(), source);
        }
    }
    // Non-finite geometry becomes an empty pane, never a panic.
    let mut view = pods_view();
    view.fit(
        Geometry {
            origin: [f32::NAN, -4.0],
            cell: [f32::INFINITY, 0.0],
            baseline: Some(f32::NAN),
            font: f32::NAN,
            columns: usize::MAX,
            rows: usize::MAX,
        },
        LayoutOptions::default(),
    );
    view.draw(&mut Canvas::new(), &PaintOptions::default());
}

#[test]
fn ime_and_file_drop_cannot_reach_the_shell() {
    let mut view = view();
    for event in [
        WindowEvent::Ime(rio_window::event::Ime::Commit("untrusted input".into())),
        WindowEvent::HoveredFileCancelled,
    ] {
        assert_eq!(
            view.event(&event, ModifiersState::empty(), 1.0),
            Effect::Consumed
        );
    }
    view.pressed = Some(Target::Outside);
    assert_eq!(
        view.event(&WindowEvent::Focused(false), ModifiersState::empty(), 1.0),
        Effect::Pass
    );
    assert_eq!(view.pressed, None);
}

#[test]
fn copy_format_cycles_only_through_what_the_table_supports() {
    // Rows with no header evidence can only be copied as the terminal's text.
    let mut bare = view();
    assert!(!bare.can_format());
    let original = bare.copy_text().unwrap();
    assert_eq!(
        press(&mut bare, "f", ModifiersState::empty()),
        Effect::Consumed
    );
    assert_eq!(bare.format, ExportFormat::Plain);
    assert_eq!(bare.copy_text().unwrap(), original);
    let summary = bare.accessibility_summary();
    assert!(summary.starts_with("Table mode. Row 1 of 40."), "{summary}");
    assert!(
        !summary.contains("S sorts"),
        "no columns, no sort: {summary}"
    );

    let mut view = headed_view();
    assert!(view.can_format());
    let plain = view.copy_text().unwrap();
    assert_eq!(plain, view.table().unwrap().source().join("\n"));
    let mut seen = vec![view.format];
    for _ in 0..5 {
        press(&mut view, "f", ModifiersState::empty());
        seen.push(view.format);
    }
    assert_eq!(
        seen,
        [
            ExportFormat::Plain,
            ExportFormat::Tsv,
            ExportFormat::Csv,
            ExportFormat::Markdown,
            ExportFormat::Json,
            ExportFormat::Plain,
        ]
    );
    // Shift reverses, and a control or Alt chord is never a format change.
    press(&mut view, "F", ModifiersState::SHIFT);
    assert_eq!(view.format, ExportFormat::Json);
    press(&mut view, "f", ModifiersState::CONTROL);
    press(&mut view, "f", ModifiersState::ALT);
    assert_eq!(view.format, ExportFormat::Json);
    press(&mut view, "F", ModifiersState::SHIFT);
    assert_eq!(view.format, ExportFormat::Markdown);
}

#[test]
fn copies_use_the_chosen_format_and_reopening_returns_to_plain_text() {
    let mut view = headed_view();
    press(&mut view, "f", ModifiersState::empty());
    assert_eq!(
        view.copy_text().unwrap(),
        "NAME\tSTATUS\tNOTE\napi\tReady\tsaid \"hi\", then left\nbatch\tNotReady\t<none>"
    );
    press(&mut view, "f", ModifiersState::empty());
    assert_eq!(
        view.copy_text().unwrap(),
        "NAME,STATUS,NOTE\napi,Ready,\"said \"\"hi\"\", then left\"\nbatch,NotReady,<none>"
    );
    press(&mut view, "f", ModifiersState::empty());
    assert!(view
        .copy_text()
        .unwrap()
        .contains("| batch | NotReady | \\<none> |"));
    assert!(view
        .accessibility_summary()
        .contains("Copy format Markdown"));
    assert_eq!(press(&mut view, "c", ModifiersState::CONTROL), Effect::Copy);
    // A fresh capture always starts as the terminal's own text.
    view.open(7, Ok(table(&["NAME   READY", "api    1/1", "db     0/1"])));
    assert_eq!(view.format, ExportFormat::Plain);
    assert_eq!(
        view.copy_text().unwrap(),
        "NAME   READY\napi    1/1\ndb     0/1"
    );
}

#[test]
fn a_capture_error_says_why_and_offers_nothing_else() {
    for error in [
        TableError::NotTable,
        TableError::InvalidText,
        TableError::Capacity,
    ] {
        let mut view = TableView::default();
        view.open(7, Err(error));
        fit(&mut view, 90, 24);
        assert!(view.explorer.is_none() && !view.can_format());
        assert!(view.copy_text().is_none() && view.row_context().is_none());
        assert!(view.accessibility_summary().contains(view.message()));
        let mut canvas = Canvas::new();
        view.draw(&mut canvas, &PaintOptions::default());
        // Only the last rows are painted: the terminal stays readable.
        let bottom = view.geometry.band(22, 2);
        assert!(canvas.rects.iter().all(|(r, _)| r.y >= bottom.y));
        assert!(!canvas.rects.is_empty());
        // A key that means nothing here closes the message and travels on.
        assert_eq!(
            press(&mut view, "l", ModifiersState::empty()),
            Effect::Dismiss
        );
        assert_eq!(
            press(&mut view, "c", ModifiersState::CONTROL),
            Effect::Dismiss
        );
        assert_eq!(tap(&mut view, NamedKey::Control), Effect::Consumed);
        assert_eq!(tap(&mut view, NamedKey::Escape), Effect::Close);
        assert_eq!(tap(&mut view, NamedKey::Backspace), Effect::Close);
        assert_eq!(click(&mut view, 1, 1), Effect::Close);
    }
    // A narrow pane wraps the message instead of cutting it.
    let mut view = TableView::default();
    view.open(7, Err(TableError::Capacity));
    fit(&mut view, 30, 12);
    let mut canvas = Canvas::new();
    view.draw(&mut canvas, &PaintOptions::default());
    let band = canvas.rects[0].0;
    assert!(band.h >= 3.0 * CELL[1], "{band:?}");
}

#[test]
fn the_cursor_stays_on_screen() {
    let mut view = view();
    for _ in 0..30 {
        tap(&mut view, NamedKey::ArrowDown);
    }
    assert_eq!(cursor(&view).0, 30);
    let (top, rows) = (view.first, view.data_rows());
    assert!((top..top + rows).contains(&30), "{top} {rows}");
    // Shift scrolls without moving the cursor.
    view.key(&Key::Named(NamedKey::ArrowUp), ModifiersState::SHIFT, true);
    assert_eq!(cursor(&view).0, 30);
    assert_eq!(view.first, top - 1);
    // Paging moves by what is shown; Home and End jump.
    tap(&mut view, NamedKey::PageUp);
    assert_eq!(cursor(&view).0, 30 - view.data_rows());
    tap(&mut view, NamedKey::End);
    assert_eq!(cursor(&view).0, 39);
    tap(&mut view, NamedKey::Home);
    assert_eq!(cursor(&view).0, 0);
    assert_eq!(view.first, 0);
    // h, j, k and l move like the arrows.
    for key in ["j", "j", "k"] {
        press(&mut view, key, ModifiersState::empty());
    }
    assert_eq!(cursor(&view).0, 1);
}

#[test]
fn sorts_filters_marks_and_resets_from_the_keyboard() {
    let mut view = pods_view();
    assert!(view.has_columns());
    assert_eq!(
        view.action_label(Action::CopyTable),
        "Copy table as < Plain text >"
    );
    // Sort by RESTARTS: ascending, descending, then the printed order.
    for _ in 0..3 {
        tap(&mut view, NamedKey::ArrowRight);
    }
    press(&mut view, "s", ModifiersState::empty());
    assert_eq!(shown(&view), [1, 5, 4, 2, 3]);
    assert!(view
        .action_label(Action::CopyTable)
        .starts_with("Copy shown rows"));
    press(&mut view, "S", ModifiersState::SHIFT);
    assert_eq!(shown(&view), [3, 2, 4, 1, 5]);
    press(&mut view, "s", ModifiersState::empty());
    assert_eq!(shown(&view), [1, 2, 3, 4, 5]);
    // Typing a filter applies as it changes. Backspace and Escape belong to it:
    // neither leaves table mode.
    assert_eq!(
        press(&mut view, "/", ModifiersState::empty()),
        Effect::Consumed
    );
    assert!(view.editing.is_some());
    type_text(&mut view, "run");
    assert_eq!(shown(&view), [1, 2, 4]);
    assert_eq!(tap(&mut view, NamedKey::Backspace), Effect::Consumed);
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "ru");
    assert_eq!(tap(&mut view, NamedKey::Escape), Effect::Consumed);
    assert!(view.editing.is_none());
    assert_eq!(shown(&view), [1, 2, 3, 4, 5]);
    press(&mut view, "/", ModifiersState::empty());
    type_text(&mut view, "running");
    tap(&mut view, NamedKey::Space);
    type_text(&mut view, "api");
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "running api");
    tap(&mut view, NamedKey::Enter);
    assert!(view.editing.is_none());
    assert_eq!(shown(&view), [1, 2]);
    // Mark everything shown; the table copies as those rows.
    press(&mut view, "a", ModifiersState::empty());
    assert_eq!(view.explorer.as_ref().unwrap().marked_count(), 2);
    assert!(view
        .action_label(Action::CopyTable)
        .starts_with("Copy marked rows"));
    press(&mut view, "f", ModifiersState::empty());
    press(&mut view, "f", ModifiersState::empty());
    assert_eq!(view.format, ExportFormat::Csv);
    assert_eq!(press(&mut view, "c", ModifiersState::CONTROL), Effect::Copy);
    assert_eq!(
        view.copy_text().unwrap(),
        "NAME,READY,STATUS,RESTARTS,AGE\napi-10,1/1,Running,0,3d4h\napi-2,1/1,Running,12,27h"
    );
    assert_eq!(view.copy_summary(), "Copied 2 marked rows as CSV");
    // R returns to the printed view with nothing marked.
    press(&mut view, "r", ModifiersState::empty());
    let explorer = view.explorer.as_ref().unwrap();
    assert!(explorer.is_original_view());
    assert_eq!(explorer.marked_count(), 0);
    assert_eq!(shown(&view), [1, 2, 3, 4, 5]);
    assert_eq!(tap(&mut view, NamedKey::Escape), Effect::Close);
}

#[test]
fn copies_exact_pieces_of_the_printed_rows() {
    let mut view = pods_view();
    assert_eq!(press(&mut view, "y", ModifiersState::empty()), Effect::Copy);
    assert_eq!(view.copy_text().as_deref(), Some("api-10"));
    assert_eq!(view.copy_summary(), "Copied the cell");
    assert_eq!(press(&mut view, "c", ModifiersState::empty()), Effect::Copy);
    assert_eq!(
        view.copy_text().as_deref(),
        Some("api-10\napi-2\napi-1\ncache-0\nbatch-7")
    );
    assert_eq!(view.copy_summary(), "Copied the NAME column");
    assert_eq!(press(&mut view, "Y", ModifiersState::SHIFT), Effect::Copy);
    assert_eq!(
        view.copy_text().as_deref(),
        Some("api-10    1/1    Running           0         3d4h")
    );
    assert_eq!(view.copy_summary(), "Copied 1 row");
    // The next key forgets the piece: Ctrl+C is the whole table again.
    tap(&mut view, NamedKey::ArrowDown);
    assert_eq!(press(&mut view, "c", ModifiersState::CONTROL), Effect::Copy);
    assert_eq!(
        view.copy_text().unwrap(),
        view.table().unwrap().source().join("\n")
    );
}

#[test]
fn without_a_header_rows_work_and_columns_are_refused_with_a_reason() {
    let mut view = view();
    for key in ["y", "c", "i", "s", "=", "o", "x"] {
        assert_eq!(
            press(&mut view, key, ModifiersState::empty()),
            Effect::Consumed,
            "{key}"
        );
        assert!(
            view.notice.as_deref().unwrap().contains("no header"),
            "{key}"
        );
    }
    assert_eq!(press(&mut view, "Y", ModifiersState::SHIFT), Effect::Copy);
    assert_eq!(
        view.copy_text().as_deref(),
        Some("row00     value-00       detail-00")
    );
    assert!(view.explorer.as_ref().unwrap().sort().is_none());
    assert_eq!(view.actions(), [Action::CopyRows, Action::CopyTable]);
}

#[test]
fn insert_is_one_line_of_cells_and_never_a_newline() {
    let mut view = pods_view();
    assert_eq!(
        press(&mut view, "i", ModifiersState::empty()),
        Effect::Insert
    );
    assert_eq!(view.insert_text().as_deref(), Some("api-10"));
    // Space marks the row and moves down; marked cells go in one line.
    tap(&mut view, NamedKey::Space);
    tap(&mut view, NamedKey::Space);
    assert_eq!(view.explorer.as_ref().unwrap().marked_count(), 2);
    assert_eq!(press(&mut view, "I", ModifiersState::SHIFT), Effect::Insert);
    let text = view.insert_text().unwrap();
    assert_eq!(text, "api-10 api-2");
    assert!(!text.contains(['\n', '\r']));
    // Enter only opens the list; nothing is inserted until an entry is chosen.
    assert_eq!(tap(&mut view, NamedKey::Enter), Effect::Consumed);
    assert_eq!(view.menu, Some(0));
}

#[test]
fn the_actions_list_runs_what_it_offers() {
    let mut view = pods_view();
    tap(&mut view, NamedKey::Enter);
    let actions = view.actions();
    assert_eq!(
        actions,
        [
            Action::CopyCell,
            Action::CopyRows,
            Action::CopyColumn,
            Action::CopyTable,
            Action::Insert,
            Action::FilterValue,
            Action::Sort,
            Action::RowActions,
        ]
    );
    assert!(view.accessibility_summary().contains("Copy cell, 1 of 8"));
    // Arrows wrap, and the arrows left and right pick the table's format.
    tap(&mut view, NamedKey::ArrowUp);
    assert_eq!(view.menu, Some(actions.len() - 1));
    for _ in 0..4 {
        tap(&mut view, NamedKey::ArrowDown);
    }
    assert_eq!(view.menu, Some(3));
    tap(&mut view, NamedKey::ArrowRight);
    assert_eq!(view.format, ExportFormat::Tsv);
    assert_eq!(view.menu, Some(3), "choosing a format keeps the list open");
    assert_eq!(tap(&mut view, NamedKey::Enter), Effect::Copy);
    assert_eq!(view.menu, None);
    assert!(view.copy_text().unwrap().starts_with("NAME\tREADY"));
    // An entry's key works while the list is open.
    tap(&mut view, NamedKey::Enter);
    assert_eq!(press(&mut view, "y", ModifiersState::empty()), Effect::Copy);
    assert_eq!(view.menu, None);
    assert_eq!(view.copy_text().as_deref(), Some("api-10"));
    // Escape and Backspace close only the list.
    for key in [NamedKey::Escape, NamedKey::Backspace] {
        tap(&mut view, NamedKey::Enter);
        assert_eq!(tap(&mut view, key), Effect::Consumed);
        assert!(view.is_open() && view.menu.is_none());
    }
    // Row actions hand over the row under the cursor.
    tap(&mut view, NamedKey::Enter);
    tap(&mut view, NamedKey::End);
    assert_eq!(tap(&mut view, NamedKey::Enter), Effect::RowActions);
    let row = view.row_context().expect("a header and a row");
    assert_eq!(row.header, ["NAME", "READY", "STATUS", "RESTARTS", "AGE"]);
    assert_eq!(row.cells[0], "api-10");
}

#[test]
fn only_this_value_filters_to_the_cell_and_refuses_what_it_cannot_mean() {
    let mut view = pods_view();
    tap(&mut view, NamedKey::ArrowRight);
    tap(&mut view, NamedKey::ArrowRight);
    assert_eq!(
        press(&mut view, "=", ModifiersState::empty()),
        Effect::Consumed
    );
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "Running");
    assert_eq!(shown(&view), [1, 2, 4]);
    // A value starting with ! would mean "not this", so it is not offered.
    let mut negated = open(&["NAME     FLAG", "alpha    !x", "beta     y"]);
    tap(&mut negated, NamedKey::ArrowRight);
    assert!(!negated.actions().contains(&Action::FilterValue));
    press(&mut negated, "=", ModifiersState::empty());
    assert_eq!(negated.explorer.as_ref().unwrap().filter(), "");
    assert!(negated.notice.is_some());
}

#[test]
fn only_a_safe_web_link_can_be_opened() {
    let mut view = open(&[
        "NAME     URL",
        "docs     https://example.com/a",
        "disk     file:///etc/passwd",
        "plain    example.com",
    ]);
    assert!(!view.actions().contains(&Action::OpenLink), "a name");
    assert_eq!(
        press(&mut view, "o", ModifiersState::empty()),
        Effect::Consumed
    );
    tap(&mut view, NamedKey::ArrowRight);
    assert_eq!(view.link().as_deref(), Some("https://example.com/a"));
    assert_eq!(view.actions()[0], Action::OpenLink);
    assert_eq!(
        press(&mut view, "o", ModifiersState::empty()),
        Effect::OpenLink
    );
    for _ in 0..2 {
        tap(&mut view, NamedKey::ArrowDown);
        assert_eq!(view.link(), None);
        assert_eq!(
            press(&mut view, "o", ModifiersState::empty()),
            Effect::Consumed
        );
    }
}

#[test]
fn filter_typing_owns_keys_and_accepts_composed_text() {
    let mut view = pods_view();
    press(&mut view, "/", ModifiersState::empty());
    type_text(&mut view, "ab");
    // The back shortcuts and control chords do not leave while typing.
    for (key, mods) in [
        (Key::Named(NamedKey::Backspace), ModifiersState::empty()),
        (Key::Named(NamedKey::ArrowLeft), ModifiersState::ALT),
        (Key::Character("c".into()), ModifiersState::CONTROL),
    ] {
        assert_eq!(view.key(&key, mods, true), Effect::Consumed);
        assert!(view.is_open() && view.editing.is_some());
    }
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "a");
    // Composed text commits; control characters are dropped.
    assert_eq!(
        view.event(
            &WindowEvent::Ime(rio_window::event::Ime::Commit("b\u{fc}\n\u{7}".into())),
            ModifiersState::empty(),
            1.0
        ),
        Effect::Consumed
    );
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "ab\u{fc}");
    // A paste that would pass the limit is refused, not cut.
    view.event(
        &WindowEvent::Ime(rio_window::event::Ime::Commit("x".repeat(400))),
        ModifiersState::empty(),
        1.0,
    );
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "ab\u{fc}");
    press(&mut view, "u", ModifiersState::CONTROL);
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "");
    // Outside typing, composed text still never reaches the shell.
    tap(&mut view, NamedKey::Enter);
    assert_eq!(
        view.event(
            &WindowEvent::Ime(rio_window::event::Ime::Commit("ignored".into())),
            ModifiersState::empty(),
            1.0
        ),
        Effect::Consumed
    );
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "");
}

#[test]
fn filter_shows_composing_text_until_it_is_committed() {
    let mut view = pods_view();
    let compose = |view: &mut TableView, ime: rio_window::event::Ime| {
        view.event(&WindowEvent::Ime(ime), ModifiersState::empty(), 1.0)
    };
    use rio_window::event::Ime;
    // Outside typing there is no field to show it in.
    compose(&mut view, Ime::Preedit("x".into(), None));
    assert_eq!(view.composing, "");
    press(&mut view, "/", ModifiersState::empty());
    assert_eq!(
        compose(&mut view, Ime::Preedit("に\u{7}ほ".into(), None)),
        Effect::Consumed
    );
    assert_eq!(view.composing, "にほ");
    // It is not part of the filter yet.
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "");
    compose(&mut view, Ime::Preedit(String::new(), None));
    compose(&mut view, Ime::Commit("日".into()));
    assert_eq!(view.composing, "");
    assert_eq!(view.explorer.as_ref().unwrap().filter(), "日");
}

#[test]
fn the_pointer_sorts_selects_opens_the_list_and_leaves() {
    let mut view = pods_view();
    let header = view.placement().unwrap().lines[0].y;
    let (restarts, _) = view.shape.column(view.table().unwrap(), 3).unwrap();
    click(&mut view, restarts + 1, header);
    assert_eq!(shown(&view), [1, 5, 4, 2, 3]);
    assert_eq!(cursor(&view).1, 3);
    // A click selects the cell; a second click on it asks what to do.
    let (column, row) = cell_of(&view, 2, 0);
    click(&mut view, column, row);
    assert_eq!(cursor(&view), (2, 0));
    assert_eq!(view.menu, None);
    click(&mut view, column, row);
    assert_eq!(view.menu, Some(0));
    // Clicking an entry runs it.
    let (actions, _, popup) = view.menu_box().unwrap();
    let copy_cell = actions.iter().position(|a| *a == Action::CopyCell).unwrap();
    point(&mut view, popup.column + 1, popup.row + copy_cell);
    view.event(
        &WindowEvent::CursorMoved {
            device_id: unsafe { rio_window::event::DeviceId::dummy() },
            position: rio_window::dpi::PhysicalPosition::new(
                f64::from(view.pointer.0),
                f64::from(view.pointer.1),
            ),
        },
        ModifiersState::empty(),
        1.0,
    );
    assert_eq!(view.menu, Some(copy_cell), "hover selects");
    assert_eq!(click_with(&mut view, MouseButton::Left), Effect::Copy);
    assert_eq!(view.copy_text().as_deref(), Some("cache-0"));
    // A right click selects and opens the list at once.
    let (column, row) = cell_of(&view, 0, 2);
    point(&mut view, column, row);
    click_with(&mut view, MouseButton::Right);
    assert_eq!((cursor(&view), view.menu), ((0, 2), Some(0)));
    // A click elsewhere in the table only closes the list.
    let (column, row) = cell_of(&view, 4, 0);
    click(&mut view, column, row);
    assert_eq!(view.menu, None);
    assert!(view.is_open());
    // The bar shows the keys; any click closes them.
    assert_eq!(click(&mut view, 20, 23), Effect::Consumed);
    assert!(view.help);
    click(&mut view, 20, 23);
    assert!(!view.help);
    // Releasing somewhere else cancels; the dimmed area leaves table mode.
    point(&mut view, 70, 5);
    view.event(
        &mouse(ElementState::Pressed, MouseButton::Left),
        ModifiersState::empty(),
        1.0,
    );
    point(&mut view, 20, 23);
    assert_eq!(
        view.event(
            &mouse(ElementState::Released, MouseButton::Left),
            ModifiersState::empty(),
            1.0
        ),
        Effect::Consumed
    );
    assert!(!view.help);
    assert_eq!(click(&mut view, 70, 5), Effect::Close);
}

#[test]
fn the_wheel_scrolls_rows_and_shift_pans() {
    let mut view = view();
    let wheel = |y: f32| WindowEvent::MouseWheel {
        device_id: unsafe { rio_window::event::DeviceId::dummy() },
        delta: MouseScrollDelta::LineDelta(0.0, y),
        phase: TouchPhase::Moved,
    };
    view.event(&wheel(-2.0), ModifiersState::empty(), 1.0);
    assert_eq!((view.first, view.left), (6, 0));
    view.event(&wheel(-1.0), ModifiersState::SHIFT, 1.0);
    assert_eq!((view.first, view.left), (6, 3));
    assert_eq!(cursor(&view).0, 0, "the wheel never moves the cursor");
}

#[test]
fn reaches_the_last_row_of_a_table_longer_than_inline_presentation() {
    for rows in [MAX_TABLE_ROWS + 50, 1000, MAX_VIEWER_TABLE_ROWS] {
        let (mut view, source) = long_view(rows);
        assert!(view.can_format());
        tap(&mut view, NamedKey::End);
        let explorer = view.explorer.as_ref().unwrap();
        assert_eq!(explorer.cursor(), rows - 2, "{rows} rows");
        assert_eq!(explorer.cursor_row(), Some(rows - 1));
        let (top, body) = (view.first, view.data_rows());
        assert!(
            (top..top + body).contains(&(rows - 2)),
            "{rows}: {top} {body}"
        );
        assert_eq!(view.copy_text().unwrap(), source.join("\n"));
        tap(&mut view, NamedKey::Home);
        assert_eq!((cursor(&view).0, view.first), (0, 0));
        press(&mut view, "s", ModifiersState::empty());
        press(&mut view, "s", ModifiersState::empty());
        assert_eq!(shown(&view).len(), rows - 1);
        tap(&mut view, NamedKey::End);
        assert_eq!(cursor(&view).0, rows - 2);
        // Painting visits only the rows on screen.
        let mut canvas = Canvas::new();
        view.draw(&mut canvas, &PaintOptions::default());
        assert!(canvas.rects.len() < 400, "{}", canvas.rects.len());
    }
}

#[test]
fn names_the_limits_it_enforces_when_a_capture_is_too_long() {
    use automexia_ui_model::tables::MAX_VIEWER_TABLE_BYTES;
    assert_eq!(MAX_VIEWER_TABLE_ROWS, 4096);
    assert_eq!(MAX_VIEWER_TABLE_BYTES, 1024 * 1024);
    assert!(CAPACITY_MESSAGE.contains("4,096 rows"));
    assert!(CAPACITY_MESSAGE.contains("1 MiB"));
}

fn located(terminal_text: &str, pointer_row: Option<i32>) -> TableView {
    use rio_backend::{
        ansi::CursorShape,
        crosswords::{Crosswords, CrosswordsSize},
        event::{VoidListener, WindowId},
        performer::handler::Processor,
    };
    let mut terminal = Crosswords::new(
        CrosswordsSize::new(90, 24),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        2000,
    );
    Processor::default().advance(&mut terminal, terminal_text.as_bytes());
    let (scan, found) =
        crate::automexia::table_output::locate(&terminal, pointer_row).unwrap();
    let screen = ScreenRows {
        display_offset: 0,
        lines: 24,
        projection: Default::default(),
    };
    let mut view = TableView::default();
    view.open_located(7, scan, found, screen);
    fit(&mut view, 90, 24);
    view
}

const TWO_TABLES: &str = "$ first\r\nNAME     SIZE\r\nalpha    10\r\nbeta     20\r\n\r\n$ second\r\nSERVICE    PORT\r\nweb        80\r\ndb         5432\r\n\r\n$ ";

#[test]
fn opens_where_the_table_is_and_tab_steps_to_the_others() {
    // The newest table on screen, drawn on its own rows.
    let mut view = located(TWO_TABLES, None);
    assert_eq!(cell_text(&view), "web");
    assert_eq!(view.spot.anchor, Some(6));
    assert_eq!(view.placement().unwrap().top, 6);
    // Tab goes to the older one, on its rows; it wraps both ways.
    tap(&mut view, NamedKey::Tab);
    assert_eq!(cell_text(&view), "alpha");
    assert_eq!(view.placement().unwrap().top, 1);
    tap(&mut view, NamedKey::Tab);
    assert_eq!(cell_text(&view), "web");
    view.key(&Key::Named(NamedKey::Tab), ModifiersState::SHIFT, true);
    assert_eq!(cell_text(&view), "alpha");
    // The pointer picks the table it is over.
    let view = located(TWO_TABLES, Some(2));
    assert_eq!(cell_text(&view), "alpha");
    // With one table there is nowhere to step to.
    let mut view = located("NAME     SIZE\r\nalpha    10\r\n", None);
    tap(&mut view, NamedKey::Tab);
    assert_eq!(cell_text(&view), "alpha");
    assert!(view.notice.is_some());
}

fn cell_text(view: &TableView) -> &str {
    view.cell().unwrap_or_default()
}

/// A rectangle and text recorder. Every label of a frame is painted after every
/// rectangle, as the compositor does for a modal layer.
struct Canvas {
    text: Text,
    rects: Vec<(Rect, [f32; 4])>,
}

fn fonts() -> rio_backend::sugarloaf::font::FontLibrary {
    use rio_backend::sugarloaf::font::{
        constants, FontData, FontLibrary, FontLibraryData,
    };
    let mut data = FontLibraryData::default();
    data.insert(FontData::from_static_slice(constants::FONT_CASCADIA_CODE_NF).unwrap());
    FontLibrary {
        inner: std::sync::Arc::new(parking_lot::RwLock::new(data)),
    }
}

impl Canvas {
    fn new() -> Self {
        let mut text = Text::new(&fonts());
        text.init_cpu();
        Self {
            text,
            rects: Vec::new(),
        }
    }

    /// Rectangles blended over `pixels`, then the labels.
    fn composite(&self, pixels: &mut [u32], width: u32, height: u32) {
        // Independent pixel-centre rasterizer; no production helper computes
        // coverage. The real font shaper paints the labels.
        for (rect, color) in &self.rects {
            let c = color_u8(*color);
            let alpha = u32::from(c[3]);
            let blend = |under: u32, shift: u32, over: u8| {
                let under = (under >> shift) & 0xff;
                (u32::from(over) * alpha + under * (255 - alpha)) / 255
            };
            let x0 = (rect.x - 0.5).ceil().max(0.0) as u32;
            let x1 = ((rect.x + rect.w - 0.5).ceil().max(0.0) as u32).min(width);
            let y0 = (rect.y - 0.5).ceil().max(0.0) as u32;
            let y1 = ((rect.y + rect.h - 0.5).ceil().max(0.0) as u32).min(height);
            for y in y0..y1 {
                for x in x0..x1 {
                    let at = (y * width + x) as usize;
                    let under = pixels[at];
                    pixels[at] = blend(under, 16, c[0]) << 16
                        | blend(under, 8, c[1]) << 8
                        | blend(under, 0, c[2]);
                }
            }
        }
        self.text.render_cpu_modal(pixels, width, height);
    }

    fn pixels(&self, width: u32, height: u32) -> Vec<u32> {
        let mut pixels = vec![0; width as usize * height as usize];
        self.composite(&mut pixels, width, height);
        pixels
    }
}

impl TableCanvas for Canvas {
    fn text_mut(&mut self) -> &mut Text {
        &mut self.text
    }
    fn begin_modal_layer(&mut self) {}
    fn end_modal_layer(&mut self) {}
    fn paint_rect(&mut self, rect: Rect, color: [f32; 4]) {
        self.rects.push((rect, color));
    }
}

/// The terminal's own cells, so previews show what table mode sits on.
fn terminal_pixels(lines: &[&str], width: u32, height: u32) -> Vec<u32> {
    let colors = rio_backend::config::colors::Colors::default();
    let background = color_u8(colors.background.0);
    let background = u32::from(background[0]) << 16
        | u32::from(background[1]) << 8
        | u32::from(background[2]);
    let mut pixels = vec![background; width as usize * height as usize];
    let mut text = Text::new(&fonts());
    text.init_cpu();
    let g = geometry(100, lines.len());
    for (row, line) in lines.iter().enumerate() {
        let anchors: Vec<TextCellAnchor> = line
            .char_indices()
            .enumerate()
            .map(|(column, (byte_offset, _))| TextCellAnchor {
                byte_offset,
                column,
            })
            .collect();
        text.draw_cells_baseline_clipped(
            g.origin[0],
            g.origin[1] + (row + 1) as f32 * g.cell[1] - 5.0,
            line,
            &rio_backend::sugarloaf::text::DrawOpts {
                font_size: g.font,
                color: color_u8(colors.foreground),
                ..Default::default()
            },
            TextCellLayout {
                cell_width: g.cell[0],
                anchors: &anchors,
            },
            [0.0, 0.0, width as f32, height as f32],
        );
    }
    text.render_cpu_modal(&mut pixels, width, height);
    pixels
}

#[test]
fn draws_each_state_visibly_and_deterministically() {
    const WIDTH: u32 = 940;
    const HEIGHT: u32 = 480;
    let screen: Vec<&str> = std::iter::once("$ kubectl get pods")
        .chain(PODS)
        .chain(["", "$ echo done", "done", "$ "])
        .collect();
    let terminal = terminal_pixels(&screen, WIDTH, HEIGHT);
    // The product's default appearance, status colors included.
    let presentation = rio_backend::config::presentation::Presentation::default();
    let options = PaintOptions {
        highlight: Some(presentation.highlight),
        kubernetes_highlight: Some(presentation.kubernetes),
        ..PaintOptions::default()
    };
    let render = |view: &TableView| {
        let mut canvas = Canvas::new();
        view.draw(&mut canvas, &options);
        let mut pixels = terminal.clone();
        canvas.composite(&mut pixels, WIDTH, HEIGHT);
        pixels
    };
    let mut text = String::from("$ kubectl get pods\r\n");
    for line in PODS {
        text.push_str(line);
        text.push_str("\r\n");
    }
    text.push_str("\r\n$ echo done\r\ndone\r\n$ ");
    let mut view = located(&text, None);
    fit(&mut view, 100, 24);
    let mut frames = vec![("open", render(&view))];
    assert_eq!(frames[0].1, render(&view), "deterministic");
    for _ in 0..3 {
        tap(&mut view, NamedKey::ArrowRight);
    }
    frames.push(("moved", render(&view)));
    press(&mut view, "s", ModifiersState::empty());
    frames.push(("sorted", render(&view)));
    tap(&mut view, NamedKey::Space);
    frames.push(("marked", render(&view)));
    tap(&mut view, NamedKey::Enter);
    frames.push(("actions", render(&view)));
    tap(&mut view, NamedKey::Escape);
    press(&mut view, "/", ModifiersState::empty());
    type_text(&mut view, "run");
    frames.push(("filtering", render(&view)));
    tap(&mut view, NamedKey::Enter);
    press(&mut view, "?", ModifiersState::SHIFT);
    frames.push(("help", render(&view)));
    for pair in frames.windows(2) {
        assert_ne!(pair[0].1, pair[1].1, "{} -> {}", pair[0].0, pair[1].0);
    }
    assert_ne!(terminal, frames[0].1, "the mode must be visible");
    if let Some(directory) = std::env::var_os("AUTOMEXIA_TABLE_MODE_PREVIEW") {
        let directory = std::path::PathBuf::from(directory);
        frames.push(("terminal", terminal.clone()));
        for (name, pixels) in &frames {
            image_rs::RgbImage::from_fn(WIDTH, HEIGHT, |x, y| {
                let pixel = pixels[(y * WIDTH + x) as usize];
                image_rs::Rgb([(pixel >> 16) as u8, (pixel >> 8) as u8, pixel as u8])
            })
            .save(directory.join(format!("table-mode-{name}.png")))
            .expect("write table mode preview");
        }
    }
}

#[test]
fn table_text_never_shows_through_the_actions_list() {
    let mut view = long_view(40).0;
    tap(&mut view, NamedKey::Enter);
    let (_, _, popup) = view.menu_box().unwrap();
    let area = view.popup_rect(&popup);
    let mut with_text = Canvas::new();
    view.draw(&mut with_text, &PaintOptions::default());
    // Painting the same frame with every rectangle but no text outside the
    // list would leave the list's pixels unchanged only if nothing else inks
    // there. Compare against a frame whose table has different text.
    let other: Vec<String> =
        std::iter::once(format!("{:<8}{:<8}{}", "USER", "PID", "COMMAND"))
            .chain((1..40).map(|row| format!("{:<8}{:<8}zzz-{row}", "svc", row)))
            .collect();
    let mut replaced = TableView::default();
    replaced.open(
        7,
        Ok(table(&other.iter().map(String::as_str).collect::<Vec<_>>())),
    );
    fit(&mut replaced, 80, 24);
    tap(&mut replaced, NamedKey::Enter);
    let mut other_text = Canvas::new();
    replaced.draw(&mut other_text, &PaintOptions::default());
    let (first, second) = (with_text.pixels(900, 480), other_text.pixels(900, 480));
    assert_ne!(first, second, "the tables differ outside the list");
    for y in (area.y.ceil() as u32)..((area.y + area.h) as u32) {
        for x in (area.x.ceil() as u32)..((area.x + area.w) as u32) {
            let at = (y * 900 + x) as usize;
            assert_eq!(first[at], second[at], "table text in the list at {x},{y}");
        }
    }
}

#[test]
fn table_mode_parser_to_pixels_restores_exact_columns_after_extreme_navigation() {
    let mut view = located(
        "NAME                 READY    STATUS       RESTARTS    AGE\r\nexample-api          1/1      Running      0           2d\r\nexample-job          0/1      Completed    0           1d\r\nexample-cache        0/1      Pending      1           1d\r\n\r\nlambda ",
        None,
    );
    let source = view.copy_text().unwrap();
    let options = PaintOptions::default();
    let mut before = Canvas::new();
    view.draw(&mut before, &options);
    // Independent fixture geometry: cells are 9 by 19 from (18, 10), and the
    // table starts on the pane's first row where the terminal printed it.
    let width = view.shape.width(view.table().unwrap()) as f32 * CELL[0];
    let mut rows: Vec<f32> = before
        .rects
        .iter()
        .filter(|(r, _)| r.x == 18.0 && r.w == width && r.h == 19.0)
        .map(|(r, _)| r.y)
        .collect();
    rows.dedup();
    assert_eq!(rows, [10.0, 29.0, 48.0, 67.0]);
    let pixels = before.pixels(940, 480);
    for (columns, rows) in [(1, 1), (14, 10), (850, 230), (36, 10)] {
        fit(&mut view, columns, rows);
        view.key(&Key::Named(NamedKey::End), ModifiersState::CONTROL, true);
    }
    view.key(&Key::Named(NamedKey::Home), ModifiersState::CONTROL, true);
    fit(&mut view, 90, 24);
    let mut after = Canvas::new();
    view.draw(&mut after, &options);
    assert_eq!(pixels, after.pixels(940, 480));
    assert_eq!(view.copy_text().unwrap(), source);
    // The header rule is one pixel high, on the header row's last pixel.
    let line = after
        .rects
        .iter_mut()
        .find(|(r, _)| r.y == 28.0 && r.h == 1.0)
        .unwrap();
    line.0.y += 1.0;
    assert_ne!(
        pixels,
        after.pixels(940, 480),
        "one-pixel separator mutation must be visible"
    );
}

#[test]
fn live_terminal_backdrop_table_mode_dims_the_rest_and_keeps_the_table_opaque() {
    let mut view = pods_view();
    let colors = rio_backend::config::colors::Colors::default();
    for (columns, rows) in [(60, 14), (100, 30), (220, 60)] {
        fit(&mut view, columns, rows);
        let mut canvas = Canvas::new();
        view.draw(&mut canvas, &PaintOptions::default());
        let pane = view.geometry.pane();
        let placement = view.placement().unwrap();
        let band = view
            .geometry
            .band(placement.top, placement.band_end - placement.top);
        // Everything above the table is only dimmed, so it stays readable.
        let (above, color) = canvas.rects[0];
        assert_eq!(above, view.geometry.band(0, placement.top));
        assert!(color[3] > 0.0 && color[3] < 1.0);
        // Where the table is, the old cells are fully covered.
        assert!(canvas
            .rects
            .iter()
            .any(|(rect, color)| *rect == band && *color == colors.background.0));
        assert_eq!(colors.background.0[3], 1.0);
        for (rect, _) in &canvas.rects {
            assert!(rect.x >= pane.x - 8.0 && rect.y >= pane.y);
            assert!(rect.x + rect.w <= pane.x + pane.w + 0.01);
            assert!(rect.y + rect.h <= pane.y + pane.h + 0.01);
        }
    }
}
