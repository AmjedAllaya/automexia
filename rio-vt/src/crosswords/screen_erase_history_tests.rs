//! `ED 2` scrolls the screen into history, except right after a program erased
//! that history with `ED 3`, as macOS `clear` does.

use super::*;
use crate::event::VoidListener;
use crate::performer::handler::Processor;

const MACOS_CLEAR: &[u8] = b"\x1b[3J\x1b[H\x1b[2J";
const LINUX_CLEAR: &[u8] = b"\x1b[H\x1b[2J\x1b[3J";

fn terminal() -> (Crosswords<VoidListener>, Processor) {
    let term = Crosswords::new(
        CrosswordsSize::new(20, 5),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        1000,
    );
    (term, Processor::default())
}

/// Five rows on screen, with the command still running.
fn running_command() -> (Crosswords<VoidListener>, Processor) {
    let (mut term, mut parser) = terminal();
    parser.advance(
        &mut term,
        b"\x1b]133;A\x07$ \x1b]133;B\x07clear\r\n\x1b]133;C\x07",
    );
    parser.advance(&mut term, b"one\r\ntwo\r\nthree\r\nfour");
    (term, parser)
}

fn screen_is_blank(term: &Crosswords<VoidListener>) -> bool {
    (0..term.grid.screen_lines()).all(|line| {
        (0..term.grid.columns()).all(|column| {
            matches!(term.grid[Line(line as i32)][Column(column)].c(), '\0' | ' ')
        })
    })
}

#[test]
fn macos_clear_leaves_the_history_empty() {
    let (mut term, mut parser) = running_command();
    parser.advance(&mut term, MACOS_CLEAR);

    assert_eq!(term.grid.history_size(), 0);
    assert!(screen_is_blank(&term));
}

#[test]
fn macos_clear_needs_no_shell_integration() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7");
    assert_eq!(term.grid.history_size(), 2);
    parser.advance(&mut term, MACOS_CLEAR);

    assert_eq!(term.grid.history_size(), 0);
    assert!(screen_is_blank(&term));
}

#[test]
fn linux_clear_leaves_the_history_empty() {
    let (mut term, mut parser) = running_command();
    parser.advance(&mut term, LINUX_CLEAR);

    assert_eq!(term.grid.history_size(), 0);
    assert!(screen_is_blank(&term));
}

#[test]
fn screen_erase_alone_still_keeps_the_screen_in_history() {
    let (mut term, mut parser) = running_command();
    parser.advance(&mut term, b"\x1b[H\x1b[2J");

    assert_eq!(term.grid.history_size(), 5);
}

#[test]
fn a_second_screen_erase_behaves_as_usual() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, b"\x1b[3J\x1b[2J");
    parser.advance(&mut term, b"later\x1b[2J");

    assert_eq!(term.grid.history_size(), 1);
}

#[test]
fn text_printed_after_the_history_erase_is_kept() {
    // One byte of each print path: ASCII run, other text, single character.
    for text in ["ascii", "né", "中"] {
        let (mut term, mut parser) = terminal();
        parser.advance(&mut term, b"\x1b[3J\x1b[H");
        parser.advance(&mut term, text.as_bytes());
        parser.advance(&mut term, b"\x1b[2J");

        assert_eq!(term.grid.history_size(), 1, "{text}");
    }
}

#[test]
fn history_written_after_the_history_erase_is_kept_going() {
    let (mut term, mut parser) = running_command();
    parser.advance(&mut term, b"\x1b[3J\r\n\x1b[2J");

    assert!(term.grid.history_size() > 1);
}

#[test]
fn clear_history_action_does_not_change_the_next_screen_erase() {
    let (mut term, mut parser) = running_command();
    term.clear_saved_history();
    parser.advance(&mut term, b"\x1b[H\x1b[2J");

    assert_eq!(term.grid.history_size(), 5);
}

#[test]
fn history_erase_on_the_alternate_screen_leaves_the_primary_alone() {
    let (mut term, mut parser) = running_command();
    parser.advance(&mut term, b"\x1b[?1049h\x1b[3J\x1b[?1049l\x1b[H\x1b[2J");

    assert_eq!(term.grid.history_size(), 5);
}

#[test]
fn reset_forgets_the_history_erase() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, b"\x1b[3J\x1bc");

    assert!(!term.history_just_erased);
}
