//! Soft wraps across erase and scroll commands.
//!
//! A soft wrap says that a row continues on the one below it. Text copied from
//! the screen and text reflowed by a resize use it to rejoin lines, so a wrap
//! must end when the row below it stops being the row it continued into. Rows
//! that move together keep their wraps.
//!
//! The expectations are the Ghostty ones for the same behaviour (bfd40c84,
//! d7c36d2e and df293fe8) and, like them, the one xterm does not share: xterm
//! keeps a stale wrap after a line is erased or scrolled away, but it also
//! never reflows rows when it is resized.

use super::*;
use crate::event::VoidListener;
use crate::performer::handler::Processor;

fn terminal(columns: usize, lines: usize) -> (Crosswords<VoidListener>, Processor) {
    let term = Crosswords::new(
        CrosswordsSize::new(columns, lines),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        128,
    );
    (term, Processor::default())
}

fn row_text(term: &Crosswords<VoidListener>, row: i32) -> String {
    let text: String = (0..term.grid.columns())
        .map(|column| term.grid[Line(row)][Column(column)].c())
        .map(|c| if c == '\0' { ' ' } else { c })
        .collect();
    text.trim_end().to_string()
}

fn wraps(term: &Crosswords<VoidListener>, row: i32) -> bool {
    term.grid[Line(row)][term.grid.last_column()].wrapline()
}

#[test]
fn erasing_the_whole_line_ends_its_soft_wrap() {
    let (mut term, mut parser) = terminal(5, 5);
    parser.advance(&mut term, b"ABCDE123");
    assert!(wraps(&term, 0));
    assert_eq!(row_text(&term, 1), "123");

    parser.advance(&mut term, b"\x1b[1;1H\x1b[2K");

    assert!(!wraps(&term, 0));
    // The new text on that row must not be rejoined with the row below.
    parser.advance(&mut term, b"X");
    term.resize(CrosswordsSize::new(10, 5));
    assert_eq!(row_text(&term, 0), "X");
    assert_eq!(row_text(&term, 1), "123");
}

#[test]
fn a_wrapped_line_that_is_not_erased_reflows_into_one_row() {
    let (mut term, mut parser) = terminal(5, 5);
    parser.advance(&mut term, b"ABCDE123");

    term.resize(CrosswordsSize::new(10, 5));

    assert_eq!(row_text(&term, 0), "ABCDE123");
}

#[test]
fn erasing_to_the_end_of_the_line_ends_its_soft_wrap() {
    let (mut term, mut parser) = terminal(5, 5);
    parser.advance(&mut term, b"ABCDE123");
    assert!(wraps(&term, 0));

    parser.advance(&mut term, b"\x1b[1;3H\x1b[K");

    assert!(!wraps(&term, 0));
    assert_eq!(row_text(&term, 0), "AB");
}

/// Ten columns by eight rows holding four lines of thirteen characters, so rows
/// 0, 2, 4 and 6 wrap into rows 1, 3, 5 and 7.
const FILL: &[u8] = b"\x1b[H\
    aaaaaaaaaaAAA\r\n\
    bbbbbbbbbbBBB\r\n\
    ccccccccccCCC\r\n\
    ddddddddddDDD";

/// Each case is the sequence to run and the rows that wrap afterwards. `w`
/// marks a row that wraps into the next, `c` one that continues the row above,
/// and `.` neither. Only `w` is stored on a row here; `c` follows from the row
/// above it, and is kept so the table reads like the Ghostty one it comes from.
const CASES: &[(&str, &str)] = &[
    ("", "wcwcwcwc"),
    // Rows that move together keep their state. A row stops wrapping when the
    // row it continued into is pushed out of the region.
    ("\x1b[3;1H\x1b[L", "wc.wcwc."),
    ("\x1b[3;1H\x1b[3L", "wc...wc."),
    ("\x1b[3;1H\x1b[99L", "wc......"),
    ("\x1b[3;1H\x1b[2M", "wcwcwc.."),
    ("\x1b[3;1H\x1b[99M", "wc......"),
    // Inserting between the two rows of a pair splits it.
    ("\x1b[2;1H\x1b[L", "...wcwc."),
    ("\x1b[3;6r\x1b[4;1H\x1b[L", "wc....wc"),
    // Deleting one row of a pair leaves the other on its own.
    ("\x1b[3;1H\x1b[M", "wc.wcwc."),
    ("\x1b[2;1H\x1b[M", ".wcwcwc."),
    ("\x1b[4;1H\x1b[2M", "wc..wc.."),
    ("\x1b[3;6r\x1b[4;1H\x1b[M", "wc.wc.wc"),
    // A region with a pair on each side of both edges. The pairs inside it move
    // whole.
    ("\x1b[3;6r\x1b[3;1H\x1b[L", "wc.wc.wc"),
    ("\x1b[3;6r\x1b[3;1H\x1b[M", "wc.wc.wc"),
    // A region whose top and bottom edges each split a pair. The rows outside it
    // lose the row they wrapped into or continued.
    ("\x1b[2;5r\x1b[2;1H\x1b[L", "...wc.wc"),
    ("\x1b[2;5r\x1b[2;1H\x1b[M", ".wc...wc"),
    // SU, SD and RI go through the same rows.
    ("\x1b[2;5r\x1b[S", ".wc...wc"),
    ("\x1b[2;5r\x1b[T", "...wc.wc"),
    ("\x1b[2;5r\x1b[2;1H\x1bM", "...wc.wc"),
];

#[test]
fn line_scrolling_commands_end_the_wraps_they_orphan() {
    for (operation, rows) in CASES {
        let (mut term, mut parser) = terminal(10, 8);
        parser.advance(&mut term, FILL);
        parser.advance(&mut term, operation.as_bytes());

        let actual: String = (0..8)
            .map(|row| if wraps(&term, row) { 'w' } else { '.' })
            .collect();
        let expected: String = rows
            .chars()
            .map(|state| if state == 'w' { 'w' } else { '.' })
            .collect();
        assert_eq!(actual, expected, "after {operation:?}");
    }
}

#[test]
fn rows_that_move_together_stay_joined_when_lines_are_inserted() {
    let (mut term, mut parser) = terminal(3, 4);
    parser.advance(&mut term, b"ABCDE\x1b[1;3r\x1b[1;1H");

    parser.advance(&mut term, b"\x1b[L");

    assert_eq!(row_text(&term, 0), "");
    assert_eq!(row_text(&term, 1), "ABC");
    assert_eq!(row_text(&term, 2), "DE");
    assert!(!wraps(&term, 0));
    assert!(wraps(&term, 1));
}

#[test]
fn rows_that_move_together_stay_joined_when_lines_are_deleted() {
    let (mut term, mut parser) = terminal(3, 4);
    parser.advance(&mut term, b"1\r\nABCDE\x1b[1;3r\x1b[1;1H");

    parser.advance(&mut term, b"\x1b[M");

    assert_eq!(row_text(&term, 0), "ABC");
    assert_eq!(row_text(&term, 1), "DE");
    assert_eq!(row_text(&term, 2), "");
    assert!(wraps(&term, 0));
}

#[test]
fn inserting_or_deleting_a_line_clears_the_spacer_of_the_wrap_it_ends() {
    for operation in [&b"\x1b[L"[..], b"\x1b[M"] {
        let (mut term, mut parser) = terminal(5, 4);
        // The wide character does not fit after four columns, so row 0 ends in a
        // spacer and wraps, and the character starts row 1.
        parser.advance(&mut term, "AAAA\u{1F600}B".as_bytes());
        assert!(wraps(&term, 0));
        assert!(matches!(
            term.grid[Line(0)][Column(4)].wide(),
            Wide::LeadingSpacer
        ));

        // Both commands take away the row the wide character wrapped to.
        parser.advance(&mut term, b"\x1b[2;1H");
        parser.advance(&mut term, operation);

        assert!(!wraps(&term, 0), "{operation:?}");
        assert!(
            matches!(term.grid[Line(0)][Column(4)].wide(), Wide::Narrow),
            "{operation:?}"
        );
        assert_eq!(row_text(&term, 0), "AAAA", "{operation:?}");
    }
}

#[test]
fn a_wrap_that_scrolls_with_the_text_is_kept() {
    let (mut term, mut parser) = terminal(5, 3);
    // The line wraps on the bottom row, which scrolls the screen by a linefeed
    // on the way. The wrap must travel with the row it ends.
    parser.advance(&mut term, b"p\r\nq\r\nABCDEFGH");

    assert_eq!(row_text(&term, 0), "q");
    assert_eq!(row_text(&term, 1), "ABCDE");
    assert_eq!(row_text(&term, 2), "FGH");
    assert!(wraps(&term, 1));
}

// A wide character that does not fit at the end of a row leaves a leading spacer
// there and goes to the start of the next row. Copying up to that spacer takes
// the character from the next row, never from the row above.

fn copied(
    term: &mut Crosswords<VoidListener>,
    ty: SelectionType,
    row: i32,
    last_column: usize,
) -> Option<String> {
    let mut selection = Selection::new(ty, Pos::new(Line(row), Column(0)), Side::Left);
    selection.update(Pos::new(Line(row), Column(last_column)), Side::Right);
    term.selection = Some(selection);
    term.selection_to_string()
}

#[test]
fn a_wrapped_wide_character_is_copied_from_the_next_row() {
    // "qrstu" fills the first row, so the wrong row would show as a 'q'.
    for ty in [SelectionType::Simple, SelectionType::Block] {
        let (mut term, mut parser) = terminal(5, 4);
        parser.advance(&mut term, "qrstu\r\nabcd\u{754c}".as_bytes());
        assert_eq!(
            copied(&mut term, ty, 1, 4).as_deref(),
            Some("abcd\u{754c}"),
            "{ty:?}"
        );
    }
}

#[test]
fn a_wrapped_wide_character_on_the_top_row_needs_no_row_above() {
    let (mut term, mut parser) = terminal(5, 4);
    parser.advance(&mut term, "abcd\u{754c}".as_bytes());
    assert_eq!(
        copied(&mut term, SelectionType::Simple, 0, 4).as_deref(),
        Some("abcd\u{754c}")
    );
    // The size-limited copy walks the same cells.
    let bounded = term.bounds_to_string_bounded(
        Pos::new(Line(0), Column(0)),
        Pos::new(Line(0), Column(4)),
        64,
    );
    assert_eq!(bounded.ok().as_deref(), Some("abcd\u{754c}"));
}
