//! A character written in the last column leaves the cursor on it with a wrap
//! pending. A command that moves the cursor to another line, or edits the line,
//! drops that wrap, as xterm does. Otherwise the next character lands one row
//! below the one the program put the cursor on.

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

fn position_of(term: &Crosswords<VoidListener>, wanted: char) -> Vec<(i32, usize)> {
    let mut found = Vec::new();
    for row in 0..term.grid.screen_lines() as i32 {
        for column in 0..term.grid.columns() {
            if term.grid[Line(row)][Column(column)].c() == wanted {
                found.push((row, column));
            }
        }
    }
    found
}

#[test]
fn line_and_character_editing_drop_a_pending_wrap() {
    // The cursor waits on the last column of the second row; each case gives the
    // cell the next character must land in.
    let cases: &[(&str, &[u8], (i32, usize))] = &[
        ("LF", b"\n", (2, 3)),
        ("VT", b"\x0b", (2, 3)),
        ("FF", b"\x0c", (2, 3)),
        ("IND", b"\x1bD", (2, 3)),
        ("RI", b"\x1bM", (0, 3)),
        ("ICH", b"\x1b[@", (1, 3)),
        ("DCH", b"\x1b[P", (1, 3)),
        ("ECH", b"\x1b[X", (1, 3)),
        ("IL", b"\x1b[L", (1, 3)),
        ("DL", b"\x1b[M", (1, 3)),
    ];

    for (name, operation, expected) in cases {
        let (mut term, mut parser) = terminal(4, 3);
        parser.advance(&mut term, b"\x1b[2;1Habcd");
        assert!(term.grid.cursor.should_wrap, "{name}");

        parser.advance(&mut term, operation);
        assert!(!term.grid.cursor.should_wrap, "{name}");
        parser.advance(&mut term, b"x");

        assert_eq!(position_of(&term, 'x'), [*expected], "{name}");
    }
}

#[test]
fn a_line_feed_on_the_bottom_row_scrolls_once() {
    let (mut term, mut parser) = terminal(4, 2);
    parser.advance(&mut term, b"\x1b[2;1Habcd\nx");

    assert_eq!(term.grid.history_size(), 1);
    assert_eq!(position_of(&term, 'a'), [(0, 0)]);
    assert_eq!(position_of(&term, 'x'), [(1, 3)]);
    // The two rows were never one line.
    assert!(!term.grid[Line(0)][Column(3)].wrapline());
}

#[test]
fn text_that_runs_past_the_last_column_still_wraps() {
    let (mut term, mut parser) = terminal(4, 3);
    parser.advance(&mut term, b"abcdx");

    assert_eq!(position_of(&term, 'x'), [(1, 0)]);
    assert!(term.grid[Line(0)][Column(3)].wrapline());
}

#[test]
fn deleting_characters_ends_the_soft_wrap_of_the_line() {
    let (mut term, mut parser) = terminal(5, 3);
    parser.advance(&mut term, b"ABCDE123\x1b[1;1H");

    parser.advance(&mut term, b"\x1b[P");
    // The old end of the line lands in the last column of a narrower window.
    term.resize(CrosswordsSize::new(4, 3));
    term.resize(CrosswordsSize::new(10, 3));

    // The shortened row no longer runs into the one below it.
    assert_eq!(position_of(&term, 'B'), [(0, 0)]);
    assert_eq!(position_of(&term, '1'), [(1, 0)]);
}
