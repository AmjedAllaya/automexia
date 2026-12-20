//! Relative cursor movement against the scrolling margins and origin mode.
//!
//! CUU and CUD stop at the margin of the scrolling region the cursor is in, and
//! at the edge of the screen when it is outside the region. CHA, HPA and VPA
//! address a position in the same frame CUP does: the whole screen, or the
//! scrolling region while origin mode is set. A relative move therefore must
//! not add the top margin to a row the cursor already holds as an absolute one.
//!
//! The expectations follow the DEC and xterm descriptions of each sequence, and
//! the Ghostty change that fixed the same defect (746c895c); esctest checks
//! several of them (CHA, VPR, CUU and CUD against the margins).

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

/// A ten by ten screen whose scrolling region is rows 3 to 7 (1-based), which
/// is rows 2 to 6 counting from zero.
fn with_region() -> (Crosswords<VoidListener>, Processor) {
    let (mut term, mut parser) = terminal(10, 10);
    parser.advance(&mut term, b"\x1b[3;7r");
    (term, parser)
}

/// The same screen with origin mode set, so the cursor starts on the first row
/// of the region.
fn with_region_in_origin_mode() -> (Crosswords<VoidListener>, Processor) {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[?6h");
    assert_eq!(cursor(&term), (2, 0));
    (term, parser)
}

#[test]
fn cha_in_origin_mode_keeps_the_row() {
    let (mut term, mut parser) = with_region_in_origin_mode();
    parser.advance(&mut term, b"\x1b[3;4H");
    assert_eq!(cursor(&term), (4, 3));

    parser.advance(&mut term, b"\x1b[1G");

    assert_eq!(cursor(&term), (4, 0));
    assert_eq!(term.reported_cursor_position(), (3, 1));
}

#[test]
fn cha_outside_origin_mode_keeps_the_row() {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[5;4H");
    assert_eq!(cursor(&term), (4, 3));

    parser.advance(&mut term, b"\x1b[9G");

    assert_eq!(cursor(&term), (4, 8));
}

#[test]
fn hpa_in_origin_mode_keeps_the_row() {
    let (mut term, mut parser) = with_region_in_origin_mode();
    parser.advance(&mut term, b"\x1b[3;4H");

    parser.advance(&mut term, b"\x1b[6`");

    assert_eq!(cursor(&term), (4, 5));
}

#[test]
fn cha_ends_a_pending_wrap() {
    let (mut term, mut parser) = terminal(10, 5);
    parser.advance(&mut term, b"0123456789");
    assert!(term.grid.cursor.should_wrap);

    parser.advance(&mut term, b"\x1b[3G");

    assert!(!term.grid.cursor.should_wrap);
    assert_eq!(cursor(&term), (0, 2));
}

#[test]
fn vpa_in_origin_mode_counts_from_the_top_margin() {
    let (mut term, mut parser) = with_region_in_origin_mode();
    parser.advance(&mut term, b"\x1b[3;4H");

    parser.advance(&mut term, b"\x1b[2d");

    assert_eq!(cursor(&term), (3, 3));
    // The region ends at row 7 (1-based), so a larger row stops there.
    parser.advance(&mut term, b"\x1b[99d");
    assert_eq!(cursor(&term), (6, 3));
}

#[test]
fn vpr_in_origin_mode_moves_down_by_the_count() {
    let (mut term, mut parser) = with_region_in_origin_mode();
    parser.advance(&mut term, b"\x1b[2;4H");
    assert_eq!(cursor(&term), (3, 3));

    parser.advance(&mut term, b"\x1b[1e");
    assert_eq!(cursor(&term), (4, 3));

    parser.advance(&mut term, b"\x1b[99e");
    assert_eq!(cursor(&term), (6, 3));
}

#[test]
fn vpr_outside_origin_mode_ignores_the_bottom_margin() {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[5;4H");
    assert_eq!(cursor(&term), (4, 3));

    parser.advance(&mut term, b"\x1b[99e");

    // CUD would stop at row 7 (1-based), the bottom of the region.
    assert_eq!(cursor(&term), (9, 3));
}

#[test]
fn cud_stops_at_the_bottom_margin() {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[5;6H");
    assert_eq!(cursor(&term), (4, 5));

    parser.advance(&mut term, b"\x1b[99B");

    assert_eq!(cursor(&term), (6, 5));
}

#[test]
fn cud_from_above_the_region_stops_at_the_bottom_margin() {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[1;1H");

    parser.advance(&mut term, b"\x1b[99B");

    assert_eq!(cursor(&term), (6, 0));
}

#[test]
fn cud_from_below_the_region_stops_at_the_bottom_of_the_screen() {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[9;3H");
    assert_eq!(cursor(&term), (8, 2));

    parser.advance(&mut term, b"\x1b[99B");

    assert_eq!(cursor(&term), (9, 2));
}

#[test]
fn cuu_stops_at_the_top_margin() {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[5;6H");
    assert_eq!(cursor(&term), (4, 5));

    parser.advance(&mut term, b"\x1b[99A");

    assert_eq!(cursor(&term), (2, 5));
}

#[test]
fn cuu_from_below_the_region_stops_at_the_top_margin() {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[9;3H");

    parser.advance(&mut term, b"\x1b[99A");

    assert_eq!(cursor(&term), (2, 2));
}

#[test]
fn cuu_from_above_the_region_stops_at_the_top_of_the_screen() {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[2;3H");
    assert_eq!(cursor(&term), (1, 2));

    parser.advance(&mut term, b"\x1b[99A");

    assert_eq!(cursor(&term), (0, 2));
}

#[test]
fn cuu_and_cud_in_origin_mode_move_by_the_requested_count() {
    let (mut term, mut parser) = with_region_in_origin_mode();
    parser.advance(&mut term, b"\x1b[3;4H");
    assert_eq!(cursor(&term), (4, 3));

    parser.advance(&mut term, b"\x1b[A");
    assert_eq!(cursor(&term), (3, 3));

    parser.advance(&mut term, b"\x1b[2B");
    assert_eq!(cursor(&term), (5, 3));

    parser.advance(&mut term, b"\x1b[3A");
    assert_eq!(cursor(&term), (2, 3));

    parser.advance(&mut term, b"\x1b[99B");
    assert_eq!(cursor(&term), (6, 3));
}

#[test]
fn cnl_and_cpl_stop_at_the_margins_and_return_to_the_first_column() {
    let (mut term, mut parser) = with_region();
    parser.advance(&mut term, b"\x1b[5;6H");

    parser.advance(&mut term, b"\x1b[99E");
    assert_eq!(cursor(&term), (6, 0));

    parser.advance(&mut term, b"\x1b[3;8H\x1b[99F");
    assert_eq!(cursor(&term), (2, 0));
}

#[test]
fn cnl_and_cpl_in_origin_mode_move_by_the_requested_count() {
    let (mut term, mut parser) = with_region_in_origin_mode();
    parser.advance(&mut term, b"\x1b[2;5H");
    assert_eq!(cursor(&term), (3, 4));

    parser.advance(&mut term, b"\x1b[2E");
    assert_eq!(cursor(&term), (5, 0));

    parser.advance(&mut term, b"\x1b[3;4H\x1b[1F");
    assert_eq!(cursor(&term), (3, 0));
}

#[test]
fn relative_moves_end_a_pending_wrap() {
    for sequence in [&b"\x1b[A"[..], b"\x1b[B", b"\x1b[E", b"\x1b[F", b"\x1b[e"] {
        let (mut term, mut parser) = terminal(10, 5);
        parser.advance(&mut term, b"\r\n\r\n0123456789");
        assert!(term.grid.cursor.should_wrap, "{sequence:?}");

        parser.advance(&mut term, sequence);

        assert!(!term.grid.cursor.should_wrap, "{sequence:?}");
    }
}

#[test]
fn moves_without_a_region_still_cover_the_whole_screen() {
    let (mut term, mut parser) = terminal(10, 10);
    parser.advance(&mut term, b"\x1b[5;5H\x1b[99A");
    assert_eq!(cursor(&term), (0, 4));

    parser.advance(&mut term, b"\x1b[99B");
    assert_eq!(cursor(&term), (9, 4));

    parser.advance(&mut term, b"\x1b[99E");
    assert_eq!(cursor(&term), (9, 0));

    parser.advance(&mut term, b"\x1b[99F");
    assert_eq!(cursor(&term), (0, 0));
}
