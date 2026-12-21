//! The recovery capture runs while the terminal lock is held, so what it
//! allocates there is part of how long output can stall. These tests pin that
//! cost to the size of the pane's cell buffer, not to its line count, and check
//! that the per-line facts still land on the line they belong to.
use rio_vt::{
    ansi::CursorShape,
    crosswords::{
        archive::{CaptureBuffers, DisplayArchive, MAX_CELLS, MAX_LINES},
        grid::row::SemanticPrompt,
        Crosswords, CrosswordsSize,
    },
    event::{VoidListener, WindowId},
    performer::handler::Processor,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

struct CountAllocations;
thread_local! {
    static TRACK: Cell<bool> = const { Cell::new(false) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}
fn record_allocation() {
    if TRACK.try_with(Cell::get).unwrap_or(false) {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));
    }
}
// Test-only forwarding preserves System's exact pointer/layout contract.
// Thread-local counters exclude unrelated parallel test activity.
unsafe impl GlobalAlloc for CountAllocations {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record_allocation();
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record_allocation();
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        record_allocation();
        unsafe { System.realloc(pointer, layout, size) }
    }
}
#[global_allocator]
static ALLOCATOR: CountAllocations = CountAllocations;

const COLUMNS: usize = 100;
const SCREEN_LINES: usize = 24;

fn terminal() -> Crosswords<VoidListener> {
    Crosswords::new(
        CrosswordsSize::new(COLUMNS, SCREEN_LINES),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        MAX_LINES + SCREEN_LINES,
    )
}

/// A pane holding `lines` numbered lines, every seventh one a shell prompt.
fn pane(lines: usize) -> Crosswords<VoidListener> {
    let mut term = terminal();
    let mut parser = Processor::default();
    for line in 0..lines {
        let text = if line % 7 == 0 {
            format!(
                "\x1b]133;A;aid={line}\x07\x1b[3{}m> line-{line:05}\x1b[0m\r\n",
                line % 8
            )
        } else {
            format!(
                "\x1b[1;3{}mline-{line:05}\x1b[0m wrapped-or-not\r\n",
                line % 8
            )
        };
        parser.advance(&mut term, text.as_bytes());
    }
    term
}

fn allocations_of_capture(term: &Crosswords<VoidListener>) -> (usize, DisplayArchive) {
    ALLOCATIONS.set(0);
    TRACK.set(true);
    let capture = black_box(term.capture_display(black_box(MAX_CELLS)));
    TRACK.set(false);
    let allocations = ALLOCATIONS.get();
    (allocations, capture.into_archive())
}

fn text_of(archive: &DisplayArchive, row: usize) -> String {
    archive.rows[row]
        .cells
        .iter()
        .map(|cell| {
            char::from_u32((cell & 0x1f_ffff) as u32)
                .map(|c| if c == '\0' { ' ' } else { c })
                .unwrap_or('?')
        })
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[test]
fn allocation_counter_detects_per_row_buffers() {
    ALLOCATIONS.set(0);
    TRACK.set(true);
    let rows: Vec<Vec<u8>> = (0..64)
        .map(|_| black_box(vec![0_u8; black_box(8)]))
        .collect();
    TRACK.set(false);
    assert!(ALLOCATIONS.get() >= 64);
    black_box(rows);
}

#[test]
fn capturing_a_full_pane_allocates_per_buffer_not_per_line() {
    let small = pane(200);
    let full = pane(MAX_LINES + 500);
    let (small_allocations, small_archive) = allocations_of_capture(&small);
    let (full_allocations, full_archive) = allocations_of_capture(&full);
    assert!(
        small_archive.rows.len() > 100,
        "the small fixture must hold history"
    );
    assert_eq!(
        full_archive.rows.len(),
        MAX_LINES,
        "the full fixture must fill the line budget"
    );
    // Cell buffer, row facts and style list, plus the colour-set work of a few
    // distinct styles: a handful, however many lines the pane holds.
    assert!(
        full_allocations <= small_allocations + 4,
        "capture allocated {full_allocations} times for {} lines but {small_allocations} for {}",
        full_archive.rows.len(),
        small_archive.rows.len(),
    );
    assert!(
        full_allocations <= 16,
        "capture allocated {full_allocations} times for {} lines",
        full_archive.rows.len()
    );
}

#[test]
fn every_line_keeps_its_own_text_and_prompt_mark() {
    let term = pane(300);
    let archive = term.archive_display(MAX_CELLS);
    assert!(archive.validate());
    // The newest numbered line sits just above the cursor row; walk back from
    // it and check that text and semantic mark still belong to the same line.
    let last = archive
        .rows
        .iter()
        .rposition(|row| row.cells.iter().any(|cell| cell & 0x1f_ffff != 0))
        .expect("the pane has content");
    let mut checked = 0;
    for (offset, row) in (0..=last).rev().enumerate().take(250) {
        let number = 299 - offset;
        let text = text_of(&archive, row);
        let expected = if number % 7 == 0 {
            format!("> line-{number:05}")
        } else {
            format!("line-{number:05} wrapped-or-not")
        };
        assert_eq!(text, expected, "row {row} must hold line {number}");
        assert_eq!(
            archive.rows[row].prompt != SemanticPrompt::None,
            number % 7 == 0,
            "row {row} must carry the prompt mark of line {number} only"
        );
        checked += 1;
    }
    assert_eq!(checked, 250);
}

#[test]
fn rows_cut_to_the_column_limit_keep_their_alignment() {
    // Every row of a pane wider than the archive allows is cut, so each row
    // owns fewer cells in the capture than in the grid. Later rows must not
    // slide into earlier ones.
    use rio_vt::crosswords::archive::MAX_COLUMNS;
    let columns = MAX_COLUMNS + 76;
    let mut term = Crosswords::new(
        CrosswordsSize::new(columns, SCREEN_LINES),
        CursorShape::Block,
        VoidListener {},
        WindowId::from(0),
        0,
        2_000,
    );
    let mut parser = Processor::default();
    for line in 0..400 {
        parser.advance(&mut term, format!("wide-{line:04}\r\n").as_bytes());
    }
    let archive = term.archive_display(MAX_CELLS);
    assert!(archive.validate());
    assert!(archive.truncated, "a cut pane must say it was cut");
    assert_eq!(archive.columns, MAX_COLUMNS);
    let last = (0..archive.rows.len())
        .rev()
        .find(|&row| !text_of(&archive, row).is_empty())
        .expect("the pane has content");
    let mut checked = 0;
    for (offset, row) in (0..=last).rev().enumerate() {
        let text = text_of(&archive, row);
        if text.is_empty() {
            continue;
        }
        let number = 399 - checked;
        assert_eq!(
            text,
            format!("wide-{number:04}"),
            "row {row} (offset {offset})"
        );
        checked += 1;
        if checked == 300 {
            break;
        }
    }
    assert_eq!(checked, 300);
}

fn prepared_capture(
    sized_for: &Crosswords<VoidListener>,
    captured_from: &Crosswords<VoidListener>,
    budget: usize,
) -> DisplayArchive {
    let buffers = CaptureBuffers::prefaulted(sized_for.capture_plan(budget));
    captured_from
        .capture_display_into(budget, buffers)
        .into_archive()
}

#[test]
fn prepared_buffers_archive_exactly_what_a_plain_capture_does() {
    for lines in [0, 1, 40, 700, MAX_LINES + 500] {
        let term = pane(lines);
        for budget in [MAX_CELLS, COLUMNS * 17, COLUMNS, 1] {
            assert_eq!(
                prepared_capture(&term, &term, budget),
                term.archive_display(budget),
                "{lines} lines, budget {budget}"
            );
        }
    }
}

#[test]
fn a_plan_names_the_rows_and_cells_the_capture_takes() {
    let term = pane(MAX_LINES + 500);
    let plan = term.capture_plan(MAX_CELLS);
    let archive = term.archive_display(MAX_CELLS);
    assert_eq!(plan.rows(), MAX_LINES, "the line limit applies");
    assert_eq!(plan.rows(), archive.rows.len());
    assert_eq!(plan.cells(), plan.rows() * archive.columns);
    assert!(plan.cells() <= MAX_CELLS);
    // The cell budget caps the rows the same way for the plan and the capture.
    let small = term.capture_plan(COLUMNS * 17);
    assert_eq!(small.rows(), 17);
    assert_eq!(small.rows(), term.archive_display(COLUMNS * 17).rows.len());
    // A budget smaller than one row takes no rows and plans no cells.
    let none = term.capture_plan(COLUMNS - 1);
    assert_eq!((none.rows(), none.cells()), (0, 0));
}

#[test]
fn buffers_sized_for_another_pane_still_give_the_right_archive() {
    let small = pane(10);
    let large = pane(900);
    // Too small: the capture grows them like any vector.
    assert_eq!(
        prepared_capture(&small, &large, MAX_CELLS),
        large.archive_display(MAX_CELLS)
    );
    // Too large: the capture uses what it needs and ignores the rest.
    assert_eq!(
        prepared_capture(&large, &small, MAX_CELLS),
        small.archive_display(MAX_CELLS)
    );
}

#[test]
fn prefaulted_buffers_hold_the_planned_cells_and_start_empty() {
    let term = pane(MAX_LINES + 500);
    let plan = term.capture_plan(MAX_CELLS);
    let buffers = CaptureBuffers::prefaulted(plan);
    assert!(buffers.cell_capacity() >= plan.cells());
    assert_eq!(CaptureBuffers::default().cell_capacity(), 0);
    // The empty plan of a zero-line budget allocates nothing to map.
    let none = CaptureBuffers::prefaulted(term.capture_plan(1));
    assert_eq!(none.cell_capacity(), 0);
}

#[test]
fn a_capture_into_prepared_buffers_allocates_less_than_a_plain_one() {
    let term = pane(MAX_LINES + 500);
    let (plain, _) = allocations_of_capture(&term);
    let buffers = CaptureBuffers::prefaulted(term.capture_plan(MAX_CELLS));
    ALLOCATIONS.set(0);
    TRACK.set(true);
    let capture = black_box(term.capture_display_into(black_box(MAX_CELLS), buffers));
    TRACK.set(false);
    let prepared = ALLOCATIONS.get();
    assert!(
        prepared + 2 <= plain,
        "the cell and row buffers are made before the lock: {prepared} against {plain}"
    );
    assert_eq!(capture.into_archive().rows.len(), MAX_LINES);
}
