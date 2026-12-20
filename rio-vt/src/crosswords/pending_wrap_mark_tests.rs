//! Combining marks and variation selectors written after a character in the
//! last column, and after one that shares a cell with a joiner.
//!
//! A character written in the last column leaves the cursor on it with a wrap
//! pending, so a zero-width character that follows belongs to that character,
//! not to the one to its left. Ghostty fixed the second case in c20fcfa1 and a
//! related variation selector one in 3f11e695; Automexia keeps one cell per
//! `wcwidth` width, so a selector never changes width and belongs to the cell
//! its base character was written in.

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

fn marks(term: &Crosswords<VoidListener>, row: i32, column: usize) -> Vec<char> {
    term.grid[Line(row)][Column(column)]
        .extras_id()
        .and_then(|id| term.grid.extras_table.get(id))
        .map(|extras| extras.zerowidth.clone())
        .unwrap_or_default()
}

#[test]
fn a_mark_after_the_character_in_the_last_column_attaches_to_it() {
    let (mut term, mut parser) = terminal(2, 2);

    // The mark arrives in its own read, after the base character left a wrap
    // pending.
    parser.advance(&mut term, "x\u{e5}".as_bytes());
    assert!(term.grid.cursor.should_wrap);
    parser.advance(&mut term, "\u{332}".as_bytes());

    assert_eq!(term.grid[Line(0)][Column(0)].c(), 'x');
    assert_eq!(term.grid[Line(0)][Column(1)].c(), '\u{e5}');
    assert_eq!(marks(&term, 0, 1), ['\u{332}']);
    assert!(marks(&term, 0, 0).is_empty());
    assert!(term.grid.cursor.should_wrap);
}

#[test]
fn a_mark_in_the_same_read_attaches_to_the_character_in_the_last_column() {
    let (mut term, mut parser) = terminal(2, 2);

    parser.advance(&mut term, "x\u{e5}\u{332}".as_bytes());

    assert_eq!(marks(&term, 0, 1), ['\u{332}']);
    assert!(marks(&term, 0, 0).is_empty());
}

#[test]
fn a_mark_does_not_end_the_pending_wrap() {
    let (mut term, mut parser) = terminal(2, 2);
    parser.advance(&mut term, "x\u{e5}\u{332}".as_bytes());

    parser.advance(&mut term, b"z");

    assert_eq!(term.grid[Line(1)][Column(0)].c(), 'z');
    assert_eq!(marks(&term, 0, 1), ['\u{332}']);
    assert!(marks(&term, 1, 0).is_empty());
}

#[test]
fn a_mark_after_a_wide_character_in_the_last_columns_attaches_to_its_first_cell() {
    let (mut term, mut parser) = terminal(4, 2);

    parser.advance(&mut term, "ab\u{1F600}".as_bytes());
    assert!(term.grid.cursor.should_wrap);
    parser.advance(&mut term, "\u{332}".as_bytes());

    assert_eq!(term.grid[Line(0)][Column(2)].c(), '\u{1F600}');
    assert!(matches!(term.grid[Line(0)][Column(2)].wide(), Wide::Wide));
    assert!(matches!(term.grid[Line(0)][Column(3)].wide(), Wide::Spacer));
    assert_eq!(marks(&term, 0, 2), ['\u{332}']);
    assert!(marks(&term, 0, 3).is_empty());
}

#[test]
fn a_mark_between_columns_attaches_to_the_character_on_its_left() {
    let (mut term, mut parser) = terminal(4, 2);

    parser.advance(&mut term, "ab\u{332}".as_bytes());

    assert_eq!(marks(&term, 0, 1), ['\u{332}']);
    assert!(marks(&term, 0, 0).is_empty());
    assert!(marks(&term, 0, 2).is_empty());
}

#[test]
fn a_variation_selector_after_a_joiner_sequence_stays_with_its_own_base() {
    let (mut term, mut parser) = terminal(8, 2);

    // Black flag, zero width joiner, skull and crossbones, VS16. Automexia lays
    // the flag out in two cells and the skull in the next one, so the joiner
    // belongs to the flag and the selector to the skull.
    parser.advance(&mut term, "\u{1F3F4}\u{200D}\u{2620}\u{FE0F}".as_bytes());

    assert_eq!(term.grid[Line(0)][Column(0)].c(), '\u{1F3F4}');
    assert!(matches!(term.grid[Line(0)][Column(0)].wide(), Wide::Wide));
    assert_eq!(marks(&term, 0, 0), ['\u{200D}']);
    assert_eq!(term.grid[Line(0)][Column(2)].c(), '\u{2620}');
    assert!(matches!(term.grid[Line(0)][Column(2)].wide(), Wide::Narrow));
    assert_eq!(marks(&term, 0, 2), ['\u{FE0F}']);
    assert_eq!(term.grid.cursor.pos.col, Column(3));
}

#[test]
fn a_variation_selector_after_a_non_emoji_base_is_dropped() {
    let (mut term, mut parser) = terminal(8, 2);

    // `A`, then a joiner and a selector: the selector has no emoji base before
    // it, whatever else the cell holds.
    parser.advance(&mut term, "A\u{200D}\u{FE0F}".as_bytes());

    assert_eq!(term.grid[Line(0)][Column(0)].c(), 'A');
    assert_eq!(marks(&term, 0, 0), ['\u{200D}']);
}
