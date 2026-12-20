//! DECOM (`CSI ? 6 h` / `CSI ? 6 l`), origin mode.
//!
//! On a VT100, and in xterm, setting or resetting the mode sends the cursor
//! home: to the top-left of the scrolling region while the mode is set, to the
//! top-left of the screen while it is reset. Programs rely on it to start from
//! a known position after switching the addressing frame.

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

fn cursor(term: &Crosswords<VoidListener>) -> (i32, usize) {
    (term.grid.cursor.pos.row.0, term.grid.cursor.pos.col.0)
}

/// Rows 3 to 7 (1-based) form the scrolling region, then the cursor is parked
/// well away from any corner while origin mode is still off.
fn with_region_and_cursor_parked(
    term: &mut Crosswords<VoidListener>,
    parser: &mut Processor,
) {
    parser.advance(term, b"\x1b[3;7r\x1b[5;6H");
    assert_eq!(cursor(term), (4, 5));
}

#[test]
fn setting_origin_mode_homes_to_the_top_of_the_region() {
    let (mut term, mut parser) = terminal(10, 10);
    with_region_and_cursor_parked(&mut term, &mut parser);

    parser.advance(&mut term, b"\x1b[?6h");

    assert!(term.mode.contains(Mode::ORIGIN));
    assert_eq!(cursor(&term), (2, 0));
}

#[test]
fn resetting_origin_mode_homes_to_the_top_of_the_screen() {
    let (mut term, mut parser) = terminal(10, 10);
    parser.advance(&mut term, b"\x1b[3;7r\x1b[?6h\x1b[3;4H");
    assert_eq!(cursor(&term), (4, 3));

    parser.advance(&mut term, b"\x1b[?6l");

    assert!(!term.mode.contains(Mode::ORIGIN));
    assert_eq!(cursor(&term), (0, 0));
}

#[test]
fn a_full_screen_region_homes_to_the_corner() {
    let (mut term, mut parser) = terminal(10, 10);
    parser.advance(&mut term, b"\x1b[8;8H");

    parser.advance(&mut term, b"\x1b[?6h");

    assert_eq!(cursor(&term), (0, 0));
}

#[test]
fn setting_the_mode_again_still_homes() {
    let (mut term, mut parser) = terminal(10, 10);
    parser.advance(&mut term, b"\x1b[3;7r\x1b[?6h\x1b[4;5H");
    assert_eq!(cursor(&term), (5, 4));

    parser.advance(&mut term, b"\x1b[?6h");

    assert_eq!(cursor(&term), (2, 0));
}

#[test]
fn resetting_the_mode_when_it_is_already_off_still_homes() {
    let (mut term, mut parser) = terminal(10, 10);
    parser.advance(&mut term, b"\x1b[6;6H");

    parser.advance(&mut term, b"\x1b[?6l");

    assert_eq!(cursor(&term), (0, 0));
}

#[test]
fn homing_ends_a_pending_wrap() {
    let (mut term, mut parser) = terminal(10, 5);
    parser.advance(&mut term, b"0123456789");
    assert!(term.grid.cursor.should_wrap);

    parser.advance(&mut term, b"\x1b[?6h");

    assert!(!term.grid.cursor.should_wrap);
    assert_eq!(cursor(&term), (0, 0));
    // The next character lands in the first cell, not after a wrap.
    parser.advance(&mut term, b"X");
    assert_eq!(term.grid[Line(0)][Column(0)].c(), 'X');
}

#[test]
fn positions_are_relative_to_the_region_after_homing() {
    let (mut term, mut parser) = terminal(10, 10);
    parser.advance(&mut term, b"\x1b[3;7r\x1b[?6h");
    assert_eq!(cursor(&term), (2, 0));
    assert_eq!(term.reported_cursor_position(), (1, 1));

    parser.advance(&mut term, b"\x1b[2;3H");

    assert_eq!(cursor(&term), (3, 2));
    assert_eq!(term.reported_cursor_position(), (2, 3));
}

#[test]
fn changing_the_mode_leaves_the_screen_alone() {
    let (mut term, mut parser) = terminal(10, 5);
    parser.advance(&mut term, b"abc\r\ndef\x1b[?6h\x1b[?6l");

    assert_eq!(term.grid[Line(0)][Column(0)].c(), 'a');
    assert_eq!(term.grid[Line(1)][Column(2)].c(), 'f');
}

#[test]
fn a_soft_reset_clears_the_mode_without_moving_the_cursor() {
    let (mut term, mut parser) = terminal(10, 10);
    parser.advance(&mut term, b"\x1b[3;7r\x1b[?6h\x1b[3;4H");
    assert_eq!(cursor(&term), (4, 3));

    parser.advance(&mut term, b"\x1b[!p");

    assert!(!term.mode.contains(Mode::ORIGIN));
    assert_eq!(cursor(&term), (4, 3));
}
