//! `OSC 133;A` at the first column ends a soft wrap from the row above, so a
//! resize never joins a new prompt onto earlier output.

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
        1000,
    );
    (term, Processor::default())
}

fn row_text(term: &Crosswords<VoidListener>, line: i32) -> String {
    (0..term.grid.columns())
        .map(|column| term.grid[Line(line)][Column(column)].c())
        .collect::<String>()
        .trim_end_matches(['\0', ' '])
        .to_string()
}

fn wraps(term: &Crosswords<VoidListener>, line: i32) -> bool {
    term.grid[Line(line)][term.grid.last_column()].wrapline()
}

/// 30 characters on 20 columns without a newline, the return to column zero
/// and the erase that zsh does for `PROMPT_SP`, then the prompt.
fn unterminated_output_then(mark: &str) -> (Crosswords<VoidListener>, Processor) {
    let (mut term, mut parser) = terminal(20, 5);
    parser.advance(&mut term, b"aaaaaaaaaabbbbbbbbbbcccccccccc\r\x1b[2K");
    assert!(wraps(&term, 0), "the output must soft wrap");
    parser.advance(&mut term, format!("\x1b]133;{mark}\x07$ ").as_bytes());
    (term, parser)
}

#[test]
fn prompt_start_ends_the_wrap_above_it() {
    let (mut term, _) = unterminated_output_then("A");

    assert!(!wraps(&term, 0));
    term.resize(CrosswordsSize::new(40, 5));

    assert_eq!(row_text(&term, 0), "aaaaaaaaaabbbbbbbbbb");
    assert_eq!(row_text(&term, 1), "$");
}

#[test]
fn prompt_start_with_an_identity_ends_the_wrap_above_it() {
    let (term, _) = unterminated_output_then("A;aid=7");

    assert!(!wraps(&term, 0));
}

#[test]
fn prompt_repaint_mark_keeps_the_wrap_above_it() {
    let (term, _) = unterminated_output_then("P;k=i");

    assert!(wraps(&term, 0), "P repaints rows of a prompt already shown");
}

#[test]
fn wrapped_prompt_repainted_with_p_stays_one_line() {
    let (mut term, mut parser) = terminal(12, 5);
    parser.advance(&mut term, b"\x1b]133;A\x070123456789abcdef");
    parser.advance(&mut term, b"\r\x1b]133;P;k=i\x07cdef");

    term.resize(CrosswordsSize::new(20, 5));

    assert_eq!(row_text(&term, 0), "0123456789abcdef");
}

#[test]
fn prompt_start_after_the_first_column_keeps_the_wrap_above() {
    let (mut term, mut parser) = terminal(20, 5);
    parser.advance(&mut term, b"aaaaaaaaaabbbbbbbbbbccc\x1b]133;A\x07$ ");

    assert!(wraps(&term, 0));
}

#[test]
fn prompt_start_ends_a_wrap_left_by_a_wide_character() {
    let (mut term, mut parser) = terminal(12, 5);
    // The wide character does not fit, so it wraps and leaves a spacer behind.
    parser.advance(&mut term, "0123456789a中\r\x1b]133;A\x07".as_bytes());

    let last = term.grid.last_column();
    assert!(!wraps(&term, 0));
    assert!(!term.grid[Line(0)][last].is_leading_spacer());
}

#[test]
fn prompt_start_on_the_top_row_ends_a_wrap_in_history() {
    let (mut term, mut parser) = terminal(20, 3);
    parser.advance(&mut term, b"aaaaaaaaaabbbbbbbbbbcc\r\n\r\n");
    assert_eq!(term.grid.history_size(), 1);
    assert!(
        wraps(&term, -1),
        "the wrapped row is the newest history row"
    );

    parser.advance(&mut term, b"\x1b[H\x1b]133;A\x07");

    assert!(!wraps(&term, -1));
}

#[test]
fn prompt_start_on_the_top_row_without_history_is_harmless() {
    let (mut term, mut parser) = terminal(20, 3);
    parser.advance(&mut term, b"\x1b]133;A\x07$ ");

    assert_eq!(row_text(&term, 0), "$");
}

#[test]
fn zsh_prompt_sp_padding_is_not_joined_to_the_next_prompt() {
    let (mut term, mut parser) = terminal(20, 5);
    // Captured from zsh at 20 columns after `printf hello`: the end-of-line
    // mark, one row of padding, two returns, then the hook's mark and prompt.
    parser.advance(
        &mut term,
        b"hello\x1b[1m\x1b[7m#\x1b[27m\x1b[1m\x1b[0m                   \r \r\
          \x1b]133;A\x07\r\x1b[0m\x1b[J$ ",
    );

    term.resize(CrosswordsSize::new(60, 5));

    assert_eq!(row_text(&term, 0), "hello#");
    assert_eq!(row_text(&term, 1), "$");
}
