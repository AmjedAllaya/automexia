//! Explicit, read-only table capture from the authoritative terminal grid.
//! No shell execution, extension access, persistent history or background scan.

use automexia_ui_model::tables::{
    is_candidate_line, is_rule_line, CandidateSchema, DetectionError, Table,
    TableDetectionBudget, TableError, TableLimits,
};
use rio_backend::{
    crosswords::{
        grid::Dimensions,
        pos::{Column, Line, Pos},
        Crosswords, Mode,
    },
    event::EventListener,
};
use std::ops::RangeInclusive;
use unicode_width::UnicodeWidthStr;

pub fn cell_width(text: &str) -> usize {
    UnicodeWidthStr::width(text)
}

/// Native rows an unselected scan may cover beyond the longest table the
/// viewer accepts, so the prompt and any output printed after a table do not
/// push its header out of reach.
const SCAN_SLACK_ROWS: usize = 256;

/// The terminal's own text for a captured table: one source row per line, with
/// no borders, colors or presentation line breaks. The focused viewer and the
/// direct copy command share this so both always copy the same text.
pub fn plain_text(table: &Table) -> String {
    table.source().join("\n")
}

/// Capture the selected or most recent table and return its plain text. The
/// terminal grid, selection and cursor are left untouched. This is an explicit
/// action, so it uses the viewer's limits, not inline presentation's.
pub fn capture_plain_text<T: EventListener>(
    terminal: &Crosswords<T>,
) -> Result<String, TableError> {
    capture(terminal).map(|table| plain_text(&table))
}

/// Capture the selected or most recent table for Copy Table Output. This runs
/// once per explicit action, so it accepts a table up to
/// [`TableLimits::VIEWER`]; one over the limit is reported as
/// [`TableError::Capacity`], never cut short.
pub fn capture<T: EventListener>(terminal: &Crosswords<T>) -> Result<Table, TableError> {
    if let Some((table, _)) = capture_selection(terminal)? {
        return Ok(table);
    }
    let limits = TableLimits::VIEWER;
    let mut budget = TableDetectionBudget::with_limits(limits);
    for block in scan_blocks(terminal, &mut budget)?.into_iter().rev() {
        match budget.detect(block.source, cell_width) {
            // Over-limit, not cut: the whole table is not in reach, so say so.
            Ok(_) if block.cut_at_top => return Err(TableError::Capacity),
            Ok(table) => return Ok(table),
            Err(DetectionError::Table(TableError::NotTable)) => (),
            Err(DetectionError::Table(error)) => return Err(error),
            Err(DetectionError::Budget) => break,
        }
    }
    Err(TableError::NotTable)
}

/// A captured table and the grid rows its source lines occupy.
pub struct Located {
    pub table: Table,
    /// First and last physical grid row of the source lines, relative to the
    /// top of the live screen. Rows in history are negative.
    pub rows: RangeInclusive<i32>,
}

/// What table mode can step through: the blocks one explicit scan found.
/// Recognition runs only for the blocks actually asked for, the retained text
/// is bounded by the scan's byte limit, and dropping it releases everything.
#[derive(Default)]
pub struct Scan {
    /// Candidate blocks, oldest first. Empty for a selection, which is the
    /// only table the user asked for.
    blocks: Vec<Block>,
    current: usize,
}

struct Block {
    source: Vec<String>,
    rows: RangeInclusive<i32>,
    /// The block starts on the scan window's first line with history above, so
    /// it may be the tail of a longer table.
    cut_at_top: bool,
}

impl Block {
    fn detect(&self) -> Result<Located, TableError> {
        let table =
            Table::detect_within(self.source.clone(), cell_width, TableLimits::VIEWER)?;
        if self.cut_at_top {
            return Err(TableError::Capacity);
        }
        Ok(Located {
            table,
            rows: self.rows.clone(),
        })
    }
}

impl Scan {
    /// Whether another block could hold a table.
    pub fn has_others(&self) -> bool {
        self.blocks.len() > 1
    }

    /// The next table above (`older`) or below the current one, wrapping
    /// around. `None` when the current one is the only table.
    pub fn step(&mut self, older: bool) -> Option<Located> {
        let count = self.blocks.len();
        for offset in 1..count {
            let index = if older {
                (self.current + count - offset) % count
            } else {
                (self.current + offset) % count
            };
            if let Ok(located) = self.blocks.get(index)?.detect() {
                self.current = index;
                return Some(located);
            }
        }
        None
    }
}

/// The table to act on for table mode, and the others that can be stepped to.
///
/// The selection wins. Otherwise it is the table under `pointer_row` (a grid
/// row, when the pointer is over the pane), else the newest table on screen,
/// else the newest one above it.
pub fn locate<T: EventListener>(
    terminal: &Crosswords<T>,
    pointer_row: Option<i32>,
) -> Result<(Scan, Located), TableError> {
    if let Some((table, rows)) = capture_selection(terminal)? {
        return Ok((Scan::default(), Located { table, rows }));
    }
    let mut budget = TableDetectionBudget::with_limits(TableLimits::VIEWER);
    let blocks = scan_blocks(terminal, &mut budget)?;
    let top = -(terminal.display_offset() as i32);
    let bottom = top + terminal.screen_lines() as i32 - 1;
    let under_pointer = blocks
        .iter()
        .enumerate()
        .filter(|(_, block)| pointer_row.is_some_and(|row| block.rows.contains(&row)));
    let on_screen =
        blocks.iter().enumerate().rev().filter(|(_, block)| {
            *block.rows.start() <= bottom && *block.rows.end() >= top
        });
    let all = blocks.iter().enumerate().rev();
    let mut failure = TableError::NotTable;
    let mut tried = vec![false; blocks.len()];
    let mut found = None;
    for (index, block) in under_pointer.chain(on_screen).chain(all) {
        if std::mem::replace(&mut tried[index], true) {
            continue;
        }
        match block.detect() {
            Ok(located) => {
                found = Some((index, located));
                break;
            }
            Err(TableError::NotTable) => (),
            Err(error) => failure = error,
        }
    }
    let Some((current, located)) = found else {
        return Err(failure);
    };
    Ok((Scan { blocks, current }, located))
}

/// The selected table, when there is a selection.
fn capture_selection<T: EventListener>(
    terminal: &Crosswords<T>,
) -> Result<Option<(Table, RangeInclusive<i32>)>, TableError> {
    let limits = TableLimits::VIEWER;
    if terminal
        .mode()
        .intersects(Mode::ALT_SCREEN | Mode::MOUSE_MODE)
    {
        return Err(TableError::NotTable);
    }
    let Some(range) = terminal
        .selection
        .as_ref()
        .and_then(|s| s.to_range(terminal))
    else {
        return Ok(None);
    };
    let text = if range.is_block {
        let rows = (range.end.row.0 as i64 - range.start.row.0 as i64 + 1) as usize;
        if rows > limits.rows()
            || rows.saturating_mul(terminal.columns()) > limits.bytes()
        {
            return Err(TableError::Capacity);
        }
        let mut text = String::new();
        for row in range.start.row.0..=range.end.row.0 {
            if row != range.start.row.0 {
                text.push('\n');
            }
            let line = terminal
                .bounds_to_display_string_bounded(
                    Pos::new(Line(row), range.start.col),
                    Pos::new(Line(row), range.end.col),
                    limits.bytes().saturating_sub(text.len()),
                )
                .map_err(|_| TableError::Capacity)?;
            text.push_str(&line);
        }
        text
    } else {
        terminal
            .bounds_to_display_string_bounded(range.start, range.end, limits.bytes())
            .map_err(|_| TableError::Capacity)?
    };
    let table = Table::detect_within(
        text.lines().map(str::to_owned).collect(),
        cell_width,
        limits,
    )?;
    Ok(Some((table, range.start.row.0..=range.end.row.0)))
}

/// Every candidate block at or above the bottom of the viewport, oldest first.
fn scan_blocks<T: EventListener>(
    terminal: &Crosswords<T>,
    budget: &mut TableDetectionBudget,
) -> Result<Vec<Block>, TableError> {
    let limits = TableLimits::VIEWER;
    // Scan only after an explicit user action. Bound native cells as well as
    // bytes and rows; an 8K pane must not multiply a history-sized operation.
    let columns = terminal.columns();
    let count = (limits.bytes() / columns.max(1)).min(limits.rows() + SCAN_SLACK_ROWS);
    if count == 0 {
        return Err(TableError::Capacity);
    }
    let end = terminal.grid.bottommost_line() - terminal.display_offset();
    let start = (end - count.saturating_sub(1)).max(terminal.grid.topmost_line());
    let partial = start > terminal.grid.topmost_line()
        && terminal.grid[start - 1i32][terminal.grid.last_column()].wrapline();
    let text = terminal
        .bounds_to_display_string_bounded(
            Pos::new(start, Column(0)),
            Pos::new(end, terminal.grid.last_column()),
            limits.bytes(),
        )
        .map_err(|_| TableError::Capacity)?;
    // The first grid row of every line of `text`: a row starts a line unless
    // the row above it soft-wraps into it.
    let line_starts: Vec<i32> = (start.0..=end.0)
        .filter(|row| {
            *row == start.0
                || !terminal.grid[Line(*row - 1)][terminal.grid.last_column()].wrapline()
        })
        .collect();
    let block_rows = |first: usize, len: usize| {
        let at = |index: usize| line_starts.get(index).copied();
        let top = at(first).unwrap_or(end.0);
        let bottom = at(first + len).map_or(end.0, |next| next - 1);
        top..=bottom.max(top)
    };
    // The scan covers a fixed number of native rows. When history continues
    // above it, a table that starts on the window's first line may have begun
    // earlier, and showing only its tail would look complete when it is not.
    let history_above = start > terminal.grid.topmost_line();
    let mut candidate: Vec<String> = Vec::new();
    let mut candidate_first = 0usize;
    let mut candidate_at_top = false;
    let mut blocks = Vec::new();
    let mut schema = CandidateSchema::default();
    let mut single_column_ruled = false;
    let mut lines = text
        .lines()
        .skip(usize::from(partial))
        .chain(std::iter::once(""))
        .peekable();
    let mut index = 0usize;
    while let Some(line) = lines.next() {
        index += 1;
        let ordinary = is_candidate_line(line);
        let followed_by_rule =
            !is_rule_line(line) && lines.peek().is_some_and(|next| is_rule_line(next));
        if followed_by_rule && !ordinary {
            single_column_ruled = true;
        }
        let continues = !line.trim().is_empty()
            && (ordinary
                || followed_by_rule
                || single_column_ruled
                || match schema.admits_row(
                    candidate.iter().map(String::as_str),
                    line,
                    cell_width,
                    budget,
                ) {
                    Ok(accepted) => accepted,
                    Err(DetectionError::Table(TableError::Capacity)) => {
                        return Err(TableError::Capacity);
                    }
                    // Ambiguous, invalid, or exhausted candidate admission never
                    // alters terminal output; final models use the reserved budget.
                    Err(_) => false,
                });
        if continues {
            if candidate.len() >= limits.rows() {
                return Err(TableError::Capacity);
            }
            if candidate.is_empty() {
                candidate_at_top = index == 1 && history_above;
                candidate_first = usize::from(partial) + index - 1;
            }
            candidate.push(line.to_owned());
        } else {
            if candidate.len() >= 2 {
                blocks.push(Block {
                    rows: block_rows(candidate_first, candidate.len()),
                    source: std::mem::take(&mut candidate),
                    cut_at_top: candidate_at_top,
                });
            } else {
                candidate.clear();
            }
            schema = CandidateSchema::default();
            single_column_ruled = false;
        }
    }
    Ok(blocks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rio_backend::{
        ansi::CursorShape,
        crosswords::pos::Side,
        crosswords::CrosswordsSize,
        event::{VoidListener, WindowId},
        performer::handler::Processor,
        selection::{Selection, SelectionType},
    };

    fn terminal() -> Crosswords<VoidListener> {
        terminal_with_history(2000)
    }

    fn terminal_with_history(history: usize) -> Crosswords<VoidListener> {
        Crosswords::new(
            CrosswordsSize::new(80, 24),
            CursorShape::Block,
            VoidListener {},
            WindowId::from(0),
            0,
            history,
        )
    }

    /// A `ps`-shaped table of `rows` source rows (one header and `rows - 1`
    /// data rows), as the terminal would print it.
    fn long_table(rows: usize) -> Vec<String> {
        std::iter::once(format!("{:<8}{:<8}{}", "USER", "PID", "COMMAND"))
            .chain((1..rows).map(|row| format!("{:<8}{:<8}job-{row}", "svc", row)))
            .collect()
    }

    fn print(terminal: &mut Crosswords<VoidListener>, text: &str) {
        let mut parser = Processor::default();
        for chunk in text.as_bytes().chunks(4096) {
            parser.advance(terminal, chunk);
        }
    }

    #[test]
    fn compact_disk_capture_keeps_six_fields_after_extreme_resize() {
        mod fixture {
            include!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../automexia-ui-model/tests/support/compact_table_fixture.rs"
            ));
        }
        let source = fixture::disk_rows();
        let mut terminal = terminal();
        let output = format!("{}\r\n\r\nprompt ", source.join("\r\n"));
        let mut parser = Processor::default();
        for chunk in output.as_bytes().chunks(7) {
            parser.advance(&mut terminal, chunk);
        }
        for (columns, rows) in [(80, 24), (12, 8), (2, 4), (160, 48), (80, 24)] {
            terminal.resize(CrosswordsSize::new(columns, rows));
            let table = capture(&terminal).unwrap();
            assert_eq!(table.source(), source);
            let wrapped = table.wrap(100, cell_width).unwrap();
            assert_eq!(wrapped.columns.len(), 6);
            assert_eq!(
                &source[4][wrapped.rows[4].cells[5].source_bytes.clone()],
                "/mnt/archive volume"
            );
        }
        assert!(terminal.selection.is_none());
    }

    #[test]
    fn core_table_capture_uses_real_tab_stops_and_retains_cursor_history_and_copy() {
        let mut terminal = terminal();
        let mut parser = Processor::default();
        for byte in b"NAME\tREADY\tSTATUS\r\napi\t1/1\tRunning\r\nbatch\t0/1\tCompleted\r\n\r\nlambda " {
            parser.advance(&mut terminal, &[*byte]);
        }
        let cursor = terminal.cursor();
        let text = terminal.bounds_to_string(
            Pos::new(Line(0), Column(0)),
            Pos::new(Line(4), Column(79)),
        );
        for (columns, rows) in [(1, 2), (512, 96), (8, 4), (80, 24)] {
            terminal.resize(CrosswordsSize::new(columns, rows));
            let table = capture(&terminal).unwrap();
            assert_eq!(table.column_starts(), &[0, 8, 16]);
            assert_eq!(
                table.source(),
                &[
                    "NAME    READY   STATUS",
                    "api     1/1     Running",
                    "batch   0/1     Completed"
                ]
            );
        }
        assert_eq!(terminal.cursor(), cursor);
        assert!(terminal.selection.is_none());
        assert_eq!(
            terminal.bounds_to_string(
                Pos::new(Line(0), Column(0)),
                Pos::new(Line(4), Column(79))
            ),
            text
        );
    }

    #[test]
    fn bounded_range_capture_does_not_use_or_replace_a_block_selection() {
        let mut terminal = terminal();
        Processor::default().advance(&mut terminal, b"NAME  VALUE\r\nalpha item");
        let mut selection = Selection::new(
            SelectionType::Block,
            Pos::new(Line(0), Column(0)),
            Side::Left,
        );
        selection.update(Pos::new(Line(1), Column(1)), Side::Right);
        terminal.selection = Some(selection);
        let selected = terminal.selection_to_string();
        assert_eq!(
            terminal
                .bounds_to_string_bounded(
                    Pos::new(Line(0), Column(0)),
                    Pos::new(Line(1), Column(79)),
                    22
                )
                .unwrap(),
            "NAME  VALUE\nalpha item"
        );
        assert!(terminal
            .bounds_to_string_bounded(
                Pos::new(Line(0), Column(0)),
                Pos::new(Line(1), Column(79)),
                10
            )
            .is_err());
        assert_eq!(terminal.selection_to_string(), selected);
    }

    #[test]
    fn plain_text_is_the_original_grid_text_and_leaves_the_terminal_untouched() {
        let mut terminal = terminal();
        let mut parser = Processor::default();
        let output = "NAME  STATUS   AGE\r\napi   Running  3d\r\nweb   Pending  17s\r\n\r\nprompt ";
        parser.advance(&mut terminal, output.as_bytes());
        let cursor = terminal.cursor();
        let grid = terminal.bounds_to_string(
            Pos::new(Line(0), Column(0)),
            Pos::new(Line(4), Column(79)),
        );
        let text = capture_plain_text(&terminal).unwrap();
        assert_eq!(
            text,
            "NAME  STATUS   AGE\napi   Running  3d\nweb   Pending  17s"
        );
        assert!(!text.contains(['│', '─', '┌', '…']));
        assert!(!text.contains('\r'));
        assert_eq!(terminal.cursor(), cursor);
        assert!(terminal.selection.is_none());
        assert_eq!(
            terminal.bounds_to_string(
                Pos::new(Line(0), Column(0)),
                Pos::new(Line(4), Column(79))
            ),
            grid
        );
    }

    #[test]
    fn plain_text_is_identical_at_every_width_and_with_a_selection() {
        let source = "NAME       IMAGE                                     PORTS\n\
                      web        registry.example.test/team/web:1.2.3      0.0.0.0:8080->80/tcp\n\
                      worker     registry.example.test/team/worker:1.2.3   -";
        let mut terminal = terminal();
        let mut parser = Processor::default();
        parser.advance(&mut terminal, source.replace('\n', "\r\n").as_bytes());
        terminal.resize(CrosswordsSize::new(200, 24));
        let expected = capture_plain_text(&terminal).unwrap();
        assert_eq!(expected, source);
        // The layout width never reaches the copied text: only the grid does.
        for columns in [200, 240, 400] {
            terminal.resize(CrosswordsSize::new(columns, 24));
            assert_eq!(capture_plain_text(&terminal).unwrap(), expected);
        }
        let mut selected = Selection::new(
            SelectionType::Simple,
            Pos::new(Line(0), Column(0)),
            Side::Left,
        );
        selected.update(Pos::new(Line(1), Column(79)), Side::Right);
        terminal.selection = Some(selected);
        let copied = capture_plain_text(&terminal).unwrap();
        let lines: Vec<_> = copied.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("NAME"));
        assert!(terminal.selection.is_some());
    }

    #[test]
    fn plain_text_reports_why_nothing_was_copied() {
        let mut terminal = terminal();
        let mut parser = Processor::default();
        parser.advance(&mut terminal, b"ordinary output\r\nsecond line");
        assert_eq!(capture_plain_text(&terminal), Err(TableError::NotTable));
        parser.advance(&mut terminal, b"\x1b[?1049hNAME  READY\r\napi   1/1");
        assert_eq!(capture_plain_text(&terminal), Err(TableError::NotTable));
    }

    #[test]
    fn core_table_capture_rejects_plain_output_and_fullscreen_applications() {
        let mut terminal = terminal();
        let mut parser = Processor::default();
        parser.advance(&mut terminal, b"ordinary output\r\nsecond line");
        assert_eq!(capture(&terminal).unwrap_err(), TableError::NotTable);
        parser.advance(&mut terminal, b"\x1b[?1049hNAME  READY\r\napi   1/1");
        assert_eq!(capture(&terminal).unwrap_err(), TableError::NotTable);
    }

    #[test]
    fn core_table_capture_honours_custom_tabs_and_explicit_selection() {
        let mut terminal = terminal();
        // Replace the default tab stops. Guessing eight-cell tabs would shift
        // this table even though the underlying native grid is correct.
        Processor::default().advance(&mut terminal, b"\x1b[3g\x1b[7G\x1bH\rNAME\tVALUE\r\nrow\titem\r\n\r\nNEW   DATA\r\nlast  cell");
        assert_eq!(
            capture(&terminal).unwrap().source(),
            &["NEW   DATA", "last  cell"]
        );
        let mut selected = Selection::new(
            SelectionType::Simple,
            Pos::new(Line(0), Column(0)),
            Side::Left,
        );
        selected.update(Pos::new(Line(1), Column(79)), Side::Right);
        terminal.selection = Some(selected);
        let original = terminal.selection_to_string();
        let table = capture(&terminal).unwrap();
        assert_eq!(table.column_starts(), &[0, 6]);
        assert_eq!(table.source(), &["NAME  VALUE", "row   item"]);
        assert_eq!(terminal.selection_to_string(), original);
    }

    #[test]
    fn core_table_capture_bounds_blank_rectangular_history_before_scanning() {
        let mut terminal = terminal_with_history(6000);
        print(
            &mut terminal,
            &"\r\n".repeat(automexia_ui_model::tables::MAX_VIEWER_TABLE_ROWS + 100),
        );
        let mut selected = Selection::new(
            SelectionType::Block,
            Pos::new(terminal.grid.topmost_line(), Column(0)),
            Side::Left,
        );
        selected.update(
            Pos::new(terminal.grid.bottommost_line(), Column(79)),
            Side::Right,
        );
        terminal.selection = Some(selected);
        assert_eq!(capture(&terminal).unwrap_err(), TableError::Capacity);
    }

    #[test]
    fn core_table_capture_discovers_generic_header_formats_without_selection() {
        for output in [
            "Name|Value\r\n----|-----\r\nalpha|beta",
            "+-----+-----+\r\n|Name |Value|\r\n+-----+-----+\r\n|alpha|beta |\r\n+-----+-----+",
            "Name\r\n----\r\nalpha",
            "NAME VALUE\r\naaaa 1\r\nbbbb 2",
            "NAME     VALUE\r\n         beta",
        ] {
            let mut term = terminal();
            let text = format!("{output}\r\n\r\nprompt ");
            Processor::default().advance(&mut term, text.as_bytes());
            let cursor = term.cursor();
            let expected: Vec<_> = output.split("\r\n").collect();
            let table =
                capture(&term).unwrap_or_else(|error| panic!("{output:?}: {error:?}"));
            assert_eq!(table.source(), expected);
            assert_eq!(term.cursor(), cursor);
            assert!(term.selection.is_none());
        }
    }

    #[test]
    fn core_table_capture_preserves_vt_scalar_width_for_emoji_clusters() {
        for (value, padding) in
            [("\u{1f469}\u{200d}\u{1f4bb}", 8), ("\u{2708}\u{fe0f}", 11)]
        {
            let mut term = terminal();
            let output = format!(
                "NAME        VALUE\r\n{value}{}item\r\n\r\nprompt ",
                " ".repeat(padding)
            );
            Processor::default().advance(&mut term, output.as_bytes());
            assert_eq!(
                term.grid[Line(1)][Column(12)].c(),
                'i',
                "fixture native columns must independently anchor the value"
            );
            let table = capture(&term).unwrap();
            assert_eq!(table.column_starts(), [0, 12]);
            assert_eq!(
                &table.source()[1]
                    [table.visible_range(1, 12, 4, cell_width).unwrap().bytes],
                "item"
            );
        }
    }

    #[test]
    fn core_table_capture_discovers_right_aligned_numeric_sparse_fields() {
        let mut term = terminal();
        Processor::default().advance(
            &mut term,
            b"Name     Count\r\n            1\r\n           23\r\n\r\nprompt ",
        );
        let table = capture(&term).unwrap();
        assert_eq!(table.column_starts(), [0, 9]);
        assert_eq!(
            table.source(),
            ["Name     Count", "            1", "           23"]
        );
    }

    #[test]
    fn viewer_capture_holds_a_table_longer_than_inline_presentation() {
        let source = long_table(1000);
        let mut terminal = terminal_with_history(6000);
        print(
            &mut terminal,
            &format!("{}\r\n\r\nprompt ", source.join("\r\n")),
        );
        let cursor = terminal.cursor();

        // Discovery without a selection.
        let table = capture(&terminal).unwrap();
        assert_eq!(table.source(), source);
        assert_eq!(table.column_starts(), &[0, 8, 16]);
        assert_eq!(capture_plain_text(&terminal).unwrap(), source.join("\n"));

        // An explicit selection of the same rows gives the same table.
        let first = 22 - source.len() as i32;
        let mut selected = Selection::new(
            SelectionType::Simple,
            Pos::new(Line(first), Column(0)),
            Side::Left,
        );
        selected.update(Pos::new(Line(21), Column(79)), Side::Right);
        terminal.selection = Some(selected);
        assert_eq!(capture(&terminal).unwrap().source(), source);
        assert!(terminal.selection.is_some());
        assert_eq!(terminal.cursor(), cursor);
    }

    #[test]
    fn viewer_capture_finds_the_longest_table_behind_trailing_output() {
        use automexia_ui_model::tables::MAX_VIEWER_TABLE_ROWS;
        let source = long_table(MAX_VIEWER_TABLE_ROWS);
        let mut terminal = terminal_with_history(8000);
        let trailing: String = (0..100).map(|n| format!("done {n}\r\n")).collect();
        print(
            &mut terminal,
            &format!("{}\r\n\r\n{trailing}\r\nprompt ", source.join("\r\n")),
        );
        let table = capture(&terminal).unwrap();
        assert_eq!(table.source().len(), MAX_VIEWER_TABLE_ROWS);
        assert_eq!(table.source(), source);
    }

    #[test]
    fn viewer_capture_refuses_a_table_over_the_limit_instead_of_cutting_it() {
        use automexia_ui_model::tables::MAX_VIEWER_TABLE_ROWS;
        let source = long_table(MAX_VIEWER_TABLE_ROWS + 1);
        let mut terminal = terminal_with_history(8000);
        print(
            &mut terminal,
            &format!("{}\r\n\r\nprompt ", source.join("\r\n")),
        );
        assert_eq!(capture(&terminal).unwrap_err(), TableError::Capacity);
        assert_eq!(capture_plain_text(&terminal), Err(TableError::Capacity));

        let first = 22 - source.len() as i32;
        let mut selected = Selection::new(
            SelectionType::Simple,
            Pos::new(Line(first), Column(0)),
            Side::Left,
        );
        selected.update(Pos::new(Line(21), Column(79)), Side::Right);
        terminal.selection = Some(selected);
        assert_eq!(capture(&terminal).unwrap_err(), TableError::Capacity);
        // Nothing is cut: the same table is accepted once it fits.
        let mut terminal = terminal_with_history(8000);
        let source = long_table(MAX_VIEWER_TABLE_ROWS);
        print(
            &mut terminal,
            &format!("{}\r\n\r\nprompt ", source.join("\r\n")),
        );
        assert_eq!(capture(&terminal).unwrap().source(), source);
    }

    #[test]
    fn viewer_capture_never_shows_the_tail_of_a_table_cut_by_the_scan_window() {
        use automexia_ui_model::tables::MAX_VIEWER_TABLE_ROWS;
        // 4,000 rows are inside the viewer's limit, but 600 lines of output
        // after them push the header out of the 4,352-row scan window.
        let source = long_table(4000);
        assert!(source.len() < MAX_VIEWER_TABLE_ROWS);
        let mut terminal = terminal_with_history(8000);
        let trailing: String = (0..600).map(|n| format!("done {n}\r\n")).collect();
        print(
            &mut terminal,
            &format!("{}\r\n\r\n{trailing}prompt ", source.join("\r\n")),
        );
        assert_eq!(capture(&terminal).unwrap_err(), TableError::Capacity);
        // Selecting the table's own rows still opens it, whole.
        let first = 22 - 600 - source.len() as i32;
        let mut selected = Selection::new(
            SelectionType::Simple,
            Pos::new(Line(first), Column(0)),
            Side::Left,
        );
        selected.update(
            Pos::new(Line(first + source.len() as i32 - 1), Column(79)),
            Side::Right,
        );
        terminal.selection = Some(selected);
        assert_eq!(capture(&terminal).unwrap().source(), source);
    }

    const PODS: &str =
        "NAME    STATUS     AGE\r\napi     Running    2d\r\njob     Pending    1h\r\n";
    const DISKS: &str =
        "DISK    SIZE    USED\r\nsda     100G    40G\r\nsdb     200G    10G\r\n";

    fn first_cell(located: &Located) -> &str {
        located.table.source()[1].split_whitespace().next().unwrap()
    }

    #[test]
    fn locate_prefers_the_pointer_then_the_newest_table_on_screen() {
        let mut terminal = terminal();
        print(
            &mut terminal,
            &format!("$ a\r\n{PODS}\r\n$ b\r\n{DISKS}\r\n$ "),
        );
        let (scan, newest) = locate(&terminal, None).unwrap();
        assert_eq!(first_cell(&newest), "sda");
        assert_eq!(newest.rows, 6..=8);
        assert!(scan.has_others());
        let (_, pointed) = locate(&terminal, Some(2)).unwrap();
        assert_eq!(first_cell(&pointed), "api");
        assert_eq!(pointed.rows, 1..=3);
        // A pointer over no table falls back to the newest one.
        let (_, fallback) = locate(&terminal, Some(4)).unwrap();
        assert_eq!(first_cell(&fallback), "sda");
        // Capturing changes nothing in the terminal.
        assert!(terminal.selection.is_none());
        assert_eq!(terminal.display_offset(), 0);
    }

    #[test]
    fn stepping_walks_the_tables_of_one_scan_and_wraps() {
        let mut terminal = terminal();
        print(&mut terminal, &format!("{PODS}\r\n$ \r\n\r\n{DISKS}\r\n$ "));
        let (mut scan, _) = locate(&terminal, None).unwrap();
        assert_eq!(first_cell(&scan.step(true).unwrap()), "api");
        assert_eq!(first_cell(&scan.step(true).unwrap()), "sda");
        assert_eq!(first_cell(&scan.step(false).unwrap()), "api");
        // One table has nowhere to go, and neither does a selection.
        let mut one = self::terminal();
        print(&mut one, PODS);
        let (mut scan, _) = locate(&one, None).unwrap();
        assert!(!scan.has_others());
        assert!(scan.step(true).is_none() && scan.step(false).is_none());
        let mut selection = Selection::new(
            SelectionType::Lines,
            Pos::new(Line(0), Column(0)),
            Side::Left,
        );
        selection.update(Pos::new(Line(2), Column(10)), Side::Right);
        terminal.selection = Some(selection);
        let (scan, selected) = locate(&terminal, Some(8)).unwrap();
        assert_eq!(first_cell(&selected), "api");
        assert_eq!(selected.rows, 0..=2);
        assert!(!scan.has_others());
    }

    #[test]
    fn located_rows_count_soft_wrapped_lines_and_scrolled_history() {
        let mut terminal = terminal();
        // One line wider than the pane takes two grid rows above the table.
        print(&mut terminal, &format!("{}\r\n{PODS}\r\n", "x".repeat(100)));
        let (_, located) = locate(&terminal, None).unwrap();
        assert_eq!(located.rows, 2..=4);
        // Output that scrolls the table into history moves its rows up.
        print(&mut terminal, &"filler\r\n".repeat(30));
        let (_, scrolled) = locate(&terminal, None).unwrap();
        assert!(*scrolled.rows.end() < 0, "{:?}", scrolled.rows);
        let rows = scrolled.rows.clone();
        assert_eq!(rows.end() - rows.start(), 2);
    }

    #[test]
    fn locate_reports_why_there_is_nothing_to_open() {
        let mut terminal = terminal();
        print(&mut terminal, "just a sentence\r\n$ ");
        assert_eq!(locate(&terminal, None).err(), Some(TableError::NotTable));
        // A full-screen program owns its screen; its text is not scanned.
        print(&mut terminal, &format!("\x1b[?1049h{PODS}"));
        assert_eq!(locate(&terminal, Some(1)).err(), Some(TableError::NotTable));
    }
}
