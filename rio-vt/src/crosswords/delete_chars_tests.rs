//! `DCH` (`CSI P`) removes characters from the cursor to the right. It never
//! touches what is left of the cursor, however large the count is.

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

#[test]
fn a_large_count_keeps_the_text_before_the_cursor() {
    for count in [1, 2, 3, 4, 5, 6, 7, 100, 65535] {
        let (mut term, mut parser) = terminal(6, 2);
        parser.advance(&mut term, b"abcdef\x1b[1;4H");
        parser.advance(&mut term, format!("\x1b[{count}P").as_bytes());

        let kept = "def".get(count.min(3)..).unwrap_or_default();
        assert_eq!(row_text(&term, 0), format!("abc{kept}"), "CSI {count} P");
        assert_eq!(term.grid.cursor.pos.col, Column(3), "CSI {count} P");
    }
}

#[test]
fn deleting_from_the_first_and_last_columns_stays_inside_the_line() {
    let (mut term, mut parser) = terminal(6, 2);
    parser.advance(&mut term, b"abcdef\x1b[1;1H\x1b[2P");
    assert_eq!(row_text(&term, 0), "cdef");

    let (mut term, mut parser) = terminal(6, 2);
    parser.advance(&mut term, b"abcdef\x1b[1;6H\x1b[99P");
    assert_eq!(row_text(&term, 0), "abcde");
}

#[test]
fn only_the_cells_after_the_cursor_take_the_new_background() {
    let (mut term, mut parser) = terminal(6, 2);
    parser.advance(&mut term, b"abcdef\x1b[1;4H\x1b[44m\x1b[99P");

    for column in 0..3 {
        assert!(!term.grid[Line(0)][Column(column)].is_bg_only(), "{column}");
    }
    for column in 3..6 {
        assert!(term.grid[Line(0)][Column(column)].is_bg_only(), "{column}");
    }
}
