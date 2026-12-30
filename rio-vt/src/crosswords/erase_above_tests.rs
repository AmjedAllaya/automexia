//! `ED 1` (`CSI 1 J`) erases from the top of the screen through the cursor.

use super::*;
use crate::event::VoidListener;
use crate::performer::handler::Processor;

fn row_text(term: &Crosswords<VoidListener>, row: i32) -> String {
    let text: String = (0..term.grid.columns())
        .map(|column| term.grid[Line(row)][Column(column)].c())
        .map(|c| if c == '\0' { ' ' } else { c })
        .collect();
    text.trim_end().to_string()
}

#[test]
fn erasing_above_clears_every_row_over_the_cursor() {
    const ROWS: [&str; 4] = ["aaaa", "bbbb", "cccc", "dddd"];
    for cursor in 0..ROWS.len() {
        let mut term = Crosswords::new(
            CrosswordsSize::new(5, 4),
            CursorShape::Block,
            VoidListener {},
            crate::event::WindowId::from(0),
            0,
            128,
        );
        let mut parser = Processor::default();
        parser.advance(&mut term, b"aaaa\r\nbbbb\r\ncccc\r\ndddd");
        let sequence = format!("\x1b[{};2H\x1b[1J", cursor + 1);
        parser.advance(&mut term, sequence.as_bytes());

        for (row, text) in ROWS.iter().enumerate() {
            let expected = match row.cmp(&cursor) {
                std::cmp::Ordering::Less => String::new(),
                // The cursor cell is erased too.
                std::cmp::Ordering::Equal => format!("  {}", &text[2..]),
                std::cmp::Ordering::Greater => (*text).to_string(),
            };
            assert_eq!(
                row_text(&term, row as i32),
                expected,
                "cursor on row {cursor}, row {row}"
            );
        }
    }
}
