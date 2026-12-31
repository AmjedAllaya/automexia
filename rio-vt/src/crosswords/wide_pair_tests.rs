//! A wide character takes two cells, or three with the spacer it leaves at the
//! end of a row it did not fit on. An edit that reaches one of those cells has
//! to deal with the others: half a character cannot be drawn or copied, and a
//! search that steps over one used to walk the scrollback for ever.
//!
//! As in xterm and Ghostty, an erase, insert or delete that cuts a character
//! erases all of it.

use super::*;
use crate::crosswords::search::{RegexIter, RegexSearch};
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

/// The row as it reads: a wide character once, erased cells as dots.
fn shown(term: &Crosswords<VoidListener>, row: i32) -> String {
    let text: String = (0..term.grid.columns())
        .filter_map(|column| {
            let cell = term.grid[Line(row)][Column(column)];
            match cell.wide() {
                Wide::Spacer => None,
                Wide::LeadingSpacer => Some('>'),
                _ => Some(match cell.c() {
                    '\0' | ' ' => '.',
                    c => c,
                }),
            }
        })
        .collect();
    text.trim_end_matches('.').to_string()
}

/// Every half on screen and in history has its other half.
fn assert_pairs_are_whole(term: &Crosswords<VoidListener>, context: &str) {
    let columns = term.grid.columns();
    for row in term.grid.topmost_line().0..term.grid.screen_lines() as i32 {
        for column in 0..columns {
            let wide =
                |row: i32, column: usize| term.grid[Line(row)][Column(column)].wide();
            let at = format!("{context}: row {row}, column {column}");
            match wide(row, column) {
                Wide::Wide => {
                    assert!(column + 1 < columns, "{at}: no room for the spacer");
                    assert_eq!(wide(row, column + 1), Wide::Spacer, "{at}");
                }
                Wide::Spacer => {
                    assert!(column > 0, "{at}: spacer in the first column");
                    assert_eq!(wide(row, column - 1), Wide::Wide, "{at}");
                }
                Wide::LeadingSpacer => {
                    assert_eq!(column, columns - 1, "{at}");
                    assert_eq!(wide(row + 1, 0), Wide::Wide, "{at}");
                }
                Wide::Narrow => {}
            }
        }
    }
}

#[test]
fn editing_half_of_a_wide_character_erases_all_of_it() {
    // Cells: a b 漢 漢 字 字 c d. The cursor column is 1-based.
    let cases: &[(&str, &str)] = &[
        // ECH, on either half.
        ("\x1b[1;3H\x1b[X", "ab..字cd"),
        ("\x1b[1;4H\x1b[X", "ab..字cd"),
        // ECH that stops between the halves of the second character.
        ("\x1b[1;4H\x1b[2X", "ab....cd"),
        // EL to the end, to the start, and ED, from inside a character.
        ("\x1b[1;4H\x1b[K", "ab"),
        ("\x1b[1;3H\x1b[1K", "....字cd"),
        ("\x1b[1;4H\x1b[J", "ab"),
        ("\x1b[1;3H\x1b[1J", "....字cd"),
        // DCH from either half, and a count that ends between two halves.
        ("\x1b[1;3H\x1b[P", "ab.字cd"),
        ("\x1b[1;4H\x1b[P", "ab.字cd"),
        ("\x1b[1;1H\x1b[3P", ".字cd"),
        // ICH from the second half.
        ("\x1b[1;4H\x1b[@", "ab...字c"),
        // Insert mode, from the second half.
        ("\x1b[1;4H\x1b[4hx", "ab.x.字c"),
    ];

    for (operation, expected) in cases {
        let (mut term, mut parser) = terminal(8, 2);
        parser.advance(&mut term, "ab漢字cd".as_bytes());
        parser.advance(&mut term, operation.as_bytes());

        assert_eq!(shown(&term, 0), *expected, "{operation:?}");
        assert_pairs_are_whole(&term, operation);
    }
}

#[test]
fn a_character_pushed_past_the_last_column_leaves_no_half() {
    for operation in ["\x1b[1;1H\x1b[@", "\x1b[1;1H\x1b[4hx"] {
        let (mut term, mut parser) = terminal(8, 2);
        parser.advance(&mut term, "abcdef漢".as_bytes());
        parser.advance(&mut term, operation.as_bytes());

        assert!(shown(&term, 0).ends_with("abcdef"), "{operation:?}");
        assert_pairs_are_whole(&term, operation);
    }
}

#[test]
fn insert_mode_keeps_the_text_left_of_the_cursor() {
    let (mut term, mut parser) = terminal(8, 2);
    // The wide character ends the line, so inserting rotates it to the cursor.
    parser.advance(&mut term, "abcdef漢\x1b[1;2H\x1b[4hx".as_bytes());

    assert_eq!(shown(&term, 0), "axbcdef");
    assert_pairs_are_whole(&term, "insert");
}

#[test]
fn a_leading_spacer_goes_with_the_character_it_made_room_for() {
    let operations = [
        // The row below is erased or edited at its first column.
        "\x1b[2;1H\x1b[K",
        "\x1b[2;1H\x1b[2K",
        "\x1b[2;2H\x1b[1K",
        "\x1b[2;1H\x1b[J",
        "\x1b[2;1H\x1b[2X",
        "\x1b[2;1H\x1b[2P",
        "\x1b[2;2H\x1b[P",
        "\x1b[2;1H\x1b[@",
        "\x1b[2;1H\x1b[4hx",
        "\x1b[2;1Hx",
    ];
    for operation in operations {
        let (mut term, mut parser) = terminal(5, 4);
        parser.advance(&mut term, "abcd漢e".as_bytes());
        assert_eq!(shown(&term, 0), "abcd>", "{operation:?}");

        parser.advance(&mut term, operation.as_bytes());

        assert_eq!(shown(&term, 0), "abcd", "{operation:?}");
        assert_pairs_are_whole(&term, operation);
    }
}

#[test]
fn an_erase_of_the_top_row_drops_the_leading_spacer_in_history() {
    for operation in ["\x1b[1;2H\x1b[1J", "\x1b[1;1H\x1b[J", "\x1b[1;1H\x1b[K"] {
        let (mut term, mut parser) = terminal(5, 2);
        parser.advance(&mut term, "abcd漢e\r\n".as_bytes());
        assert_eq!(term.grid.history_size(), 1);
        assert_eq!(shown(&term, -1), "abcd>");

        parser.advance(&mut term, operation.as_bytes());

        assert_eq!(shown(&term, -1), "abcd", "{operation:?}");
        assert_pairs_are_whole(&term, operation);
    }
}

#[test]
fn scrolling_down_from_the_top_ends_the_wrap_out_of_history() {
    for operation in ["\x1b[1;1H\x1bM", "\x1b[T", "\x1b[1;1H\x1b[L"] {
        let (mut term, mut parser) = terminal(5, 2);
        parser.advance(&mut term, "abcd漢\r\n".as_bytes());
        assert_eq!(term.grid.history_size(), 1);
        assert_eq!(shown(&term, -1), "abcd>");

        parser.advance(&mut term, operation.as_bytes());

        assert!(!term.grid[Line(-1)][Column(4)].wrapline(), "{operation:?}");
        assert_eq!(shown(&term, -1), "abcd", "{operation:?}");
        assert_pairs_are_whole(&term, operation);
    }
}

#[test]
fn narrowing_a_full_screen_program_leaves_no_half() {
    let (mut term, mut parser) = terminal(8, 2);
    // The alternate screen is cut, not reflowed, when the window narrows.
    parser.advance(&mut term, "\x1b[?1049habc漢".as_bytes());

    term.resize(CrosswordsSize::new(4, 2));

    assert_eq!(shown(&term, 0), "abc");
    assert_pairs_are_whole(&term, "resize");
}

fn pos(row: i32, column: usize) -> Pos {
    Pos::new(Line(row), Column(column))
}

// A search stops on one cell. Each of these limits is in the middle of a
// character, or of what used to be one, so a search that stepped over it did
// not stop.

#[test]
fn a_search_to_the_left_stops_inside_a_wrapped_character() {
    let (mut term, mut parser) = terminal(5, 4);
    parser.advance(&mut term, "abcd漢efg".as_bytes());
    let mut regex = RegexSearch::new("zzz").expect("regex");

    assert_eq!(
        term.regex_search_left(&mut regex, pos(1, 4), pos(1, 0)),
        None
    );
}

#[test]
fn a_search_stops_although_half_a_character_is_on_screen() {
    let (mut term, mut parser) = terminal(5, 4);
    parser.advance(&mut term, "abcdefgh".as_bytes());
    let mut regex = RegexSearch::new("zzz").expect("regex");

    // Cells that no edit leaves like this any more, such as ones restored from
    // an older session.
    term.grid[Line(0)][Column(4)].set_wide(Wide::LeadingSpacer);
    assert_eq!(
        term.regex_search_right(&mut regex, pos(0, 0), pos(1, 0)),
        None
    );

    term.grid[Line(1)][Column(0)].set_wide(Wide::Spacer);
    assert_eq!(
        term.regex_search_left(&mut regex, pos(1, 4), pos(1, 0)),
        None
    );
    // A half in the first column has nothing to its left to expand to.
    term.grid[Line(0)][Column(4)].set_wide(Wide::Narrow);
    assert_eq!(term.expand_wide(pos(1, 0), Direction::Left), pos(1, 0));
}

#[test]
fn listing_matches_stops_when_one_runs_past_the_limit() {
    let (mut term, mut parser) = terminal(6, 3);
    parser.advance(&mut term, "漢漢".as_bytes());
    let mut regex = RegexSearch::new("漢漢").expect("regex");

    // The limit is the first half of the second character.
    let matches: Vec<_> =
        RegexIter::new(pos(0, 0), pos(0, 2), Direction::Right, &term, &mut regex)
            .take(5)
            .collect();

    assert_eq!(matches, [pos(0, 0)..=pos(0, 3)]);
}
