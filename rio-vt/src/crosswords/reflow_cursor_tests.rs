//! Cursor and viewport through column reflow.
//!
//! A resize that changes the width wraps or rejoins the cursor's line. The
//! cursor follows the cells it sits on: down with its text when a shrink wraps
//! it, and back onto the joined row when a grow rejoins it, also when that row
//! begins above the screen. Blank rows under the cursor take the rows a wrap
//! adds, so nothing is pushed into history for them and cleared output stays
//! cleared across a shrink and a grow back.
//!
//! The expectations follow Rio's reflow tests (015649392).

use super::*;
use crate::crosswords::pos::{Column, Line, Pos, Side};
use crate::event::VoidListener;

// Shrinking the columns wraps the cursor's line. The blank rows
// under the cursor take the wrap, so nothing goes to history, and
// the cursor follows its text down, still after the last character
// it was after. The saved cursor is only clamped to the new width,
// not reflowed. Growing back joins the line and the cursor follows.
#[test]
fn cursor_and_saved_cursor_after_a_reflow() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    cw.input_str("abcdefghij");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(0), Column(9)));
    assert!(cw.grid.cursor.should_wrap);
    cw.save_cursor_position();

    cw.resize(CrosswordsSize::new(5, 4));

    let text = |cw: &Crosswords<VoidListener>, line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len()).map(|c| row[Column(c)].c()).collect()
    };
    assert_eq!(cw.history_size(), 0, "the blank rows took the wrap");
    assert_eq!(text(&cw, 0), "abcde");
    assert!(cw.grid[Line(0)][Column(4)].wrapline());
    assert_eq!(text(&cw, 1), "fghij");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(1), Column(4)));
    assert!(
        cw.grid.cursor.should_wrap,
        "still pending a wrap after the j"
    );
    assert_eq!(cw.grid.saved_cursor.pos, Pos::new(Line(0), Column(4)));

    cw.resize(CrosswordsSize::new(10, 4));
    assert_eq!(cw.history_size(), 0);
    let joined = (0..4)
        .find(|&line| cw.grid[Line(line)][Column(0)].c() == 'a')
        .expect("the line came back on screen");
    assert_eq!(text(&cw, joined), "abcdefghij");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(joined), Column(9)));
    assert!(cw.grid.cursor.should_wrap);
}

// The same join when the cursor is not pending a wrap: a 13 cell
// line at 5 columns has its tail "klm" on the third row with the
// cursor after the m. Growing to 10 joins the first two rows; the
// tail follows with the cursor after it.
#[test]
fn a_rejoined_line_keeps_the_cursor_after_its_text() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    cw.input_str("abcdefghij");
    cw.resize(CrosswordsSize::new(5, 4));
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(1), Column(4)));
    // Three more cells wrap onto the next row: "klm" below "fghij".
    cw.input_str("klm");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(2), Column(3)));
    assert!(!cw.grid.cursor.should_wrap);

    cw.resize(CrosswordsSize::new(10, 4));
    let text = |line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len())
            .map(|c| row[Column(c)].c())
            .collect::<String>()
    };
    let first = (-(cw.history_size() as i32)..4)
        .find(|&line| cw.grid[Line(line)][Column(0)].c() == 'a')
        .expect("the line is somewhere");
    assert_eq!(text(first), "abcdefghij");
    assert!(cw.grid[Line(first)][Column(9)].wrapline());
    assert_eq!(text(first + 1).trim_end_matches('\0'), "klm");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(first + 1), Column(3)));
    assert!(!cw.grid.cursor.should_wrap);
    assert!(first >= 0, "the joined line is on screen, not in history");
}

// The cursor inside a line that wrapped, with cells still after it
// on its row: the shrink carries the cursor with its cells to the
// next row, and the grow moves it back onto the joined row while
// the row below keeps the rest.
#[test]
fn a_cursor_inside_a_rejoined_line_lands_on_it() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    cw.input_str("abcdefghijklm");
    cw.goto(Line(0), Column(9));
    cw.resize(CrosswordsSize::new(6, 4));
    let text = |cw: &Crosswords<VoidListener>, line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len())
            .map(|c| row[Column(c)].c())
            .collect::<String>()
            .trim_end_matches('\0')
            .to_string()
    };
    assert_eq!(cw.history_size(), 0, "the blank row took the wrap");
    assert_eq!(text(&cw, 0), "abcdef");
    assert_eq!(text(&cw, 1), "ghijkl");
    assert_eq!(text(&cw, 2), "m");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(1), Column(3)), "on the j");

    cw.resize(CrosswordsSize::new(10, 4));
    assert_eq!(cw.history_size(), 0);
    assert_eq!(text(&cw, 0), "abcdefghij");
    assert_eq!(text(&cw, 1), "klm");
    assert_eq!(
        cw.grid.cursor.pos,
        Pos::new(Line(0), Column(9)),
        "still on the j"
    );
    assert!(!cw.grid.cursor.should_wrap);
}

// When the joined rows overflow the screen and the rows under the
// cursor hold content, nothing is dropped: a grow must not destroy
// output. The joined line goes above the screen and the cursor,
// already on the top row, stays there; a program repositions its
// cursor on the resize.
#[test]
fn a_rejoin_that_overflows_the_screen_keeps_the_bottom_row() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(6, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    cw.input_str("abcdefghijkl");
    for word in ["ooo", "ppp", "qqq"] {
        cw.carriage_return();
        cw.linefeed();
        cw.input_str(word);
    }
    // History: abcdef. Screen: ghijkl, ooo, ppp, qqq.
    assert_eq!(cw.history_size(), 1);
    cw.goto(Line(0), Column(3));

    cw.resize(CrosswordsSize::new(10, 4));
    let text = |line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len())
            .map(|c| row[Column(c)].c())
            .collect::<String>()
            .trim_end_matches('\0')
            .to_string()
    };
    assert_eq!(cw.history_size(), 1);
    assert_eq!(text(-1), "abcdefghij");
    assert_eq!(text(0), "kl");
    assert_eq!(text(1), "ooo");
    assert_eq!(text(2), "ppp");
    assert_eq!(text(3), "qqq", "the bottom row survived the grow");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(0), Column(9)));
}

// Reported on #2058: a cursor in the middle of the top line, with
// blank rows under it, when the width shrinks. The cursor cannot
// move above the screen, so the blank rows at the bottom take the
// wrap instead and the cursor stays on its character. Growing back
// joins the line again under the cursor.
#[test]
fn a_shrink_keeps_a_top_row_cursor_on_its_character() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 3),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    cw.input_str("abcdefghij");
    cw.goto(Line(0), Column(3));
    let text = |cw: &Crosswords<VoidListener>, line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len())
            .map(|c| row[Column(c)].c())
            .collect::<String>()
            .trim_end_matches('\0')
            .to_string()
    };

    cw.resize(CrosswordsSize::new(4, 3));
    assert_eq!(cw.history_size(), 0, "the blank rows took the wrap");
    assert_eq!(text(&cw, 0), "abcd");
    assert_eq!(text(&cw, 1), "efgh");
    assert_eq!(text(&cw, 2), "ij");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(0), Column(3)));
    assert_eq!(cw.grid[cw.grid.cursor.pos].c(), 'd');

    cw.resize(CrosswordsSize::new(10, 3));
    assert_eq!(cw.history_size(), 0);
    assert_eq!(text(&cw, 0), "abcdefghij");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(0), Column(3)));
    assert_eq!(cw.grid[cw.grid.cursor.pos].c(), 'd');
}

// Reported on #2058: a wide character before the cursor. The spacer
// pushes the wide character down, so the row keeps one cell fewer
// than the width, and the cursor has to move back by that many.
#[test]
fn a_shrink_moves_the_cursor_by_the_cells_the_row_kept() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 3),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    cw.input_str("abc\u{4e2d}def");
    cw.goto(Line(0), Column(7));
    assert_eq!(cw.grid[cw.grid.cursor.pos].c(), 'f');

    cw.resize(CrosswordsSize::new(4, 3));
    let cursor = cw.grid.cursor.pos;
    assert_eq!(cw.grid[cursor].c(), 'f', "the cursor is still on the f");
    // The rows: "abc" and a leading spacer, then the wide char with
    // "de", then "f".
    let row_of = |cw: &Crosswords<VoidListener>, c: char| -> i32 {
        (-(cw.history_size() as i32)..3)
            .find(|&line| {
                let row = &cw.grid[Line(line)];
                (0..row.len()).any(|col| row[Column(col)].c() == c)
            })
            .expect("the character is somewhere")
    };
    assert_eq!(row_of(&cw, 'f'), cursor.row.0);
    assert_eq!(row_of(&cw, '\u{4e2d}'), row_of(&cw, 'e'));
    assert_eq!(row_of(&cw, 'c'), row_of(&cw, '\u{4e2d}') - 1);
    assert!(matches!(
        cw.grid[Line(row_of(&cw, 'c'))][Column(3)].wide(),
        crate::crosswords::square::Wide::LeadingSpacer
    ));
}

// Reported on #2058: after `clear` the old output is in history
// and the prompt is on the top row. The shrink wraps the prompt
// line into the blank rows under it, and the grow back gives those
// rows back blank instead of sliding the cleared output onto the
// screen. The cursor ends after its text with no pending wrap, so
// the next character lands on the same row.
#[test]
fn a_round_trip_after_clear_keeps_the_history() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    let mut parser = crate::performer::handler::Processor::default();
    // `old` scrolls into history and the prompt starts on the top
    // row, as after `clear`.
    parser.advance(&mut cw, b"old\r\n\n\n\n\x1b[H$ abcdefg");
    assert_eq!(cw.history_size(), 1);
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(0), Column(9)));

    cw.resize(CrosswordsSize::new(4, 4));
    cw.resize(CrosswordsSize::new(10, 4));

    let text = |cw: &Crosswords<VoidListener>, line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len())
            .map(|c| row[Column(c)].c())
            .collect::<String>()
            .trim_end_matches('\0')
            .to_string()
    };
    assert_eq!(cw.history_size(), 1, "old stays cleared");
    assert_eq!(text(&cw, -1), "old");
    assert_eq!(text(&cw, 0), "$ abcdefg");
    for line in 1..4 {
        assert_eq!(text(&cw, line), "", "row {line} is blank again");
    }
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(0), Column(9)));
    assert!(!cw.grid.cursor.should_wrap, "the row has a column left");
    parser.advance(&mut cw, b"h");
    assert_eq!(text(&cw, 0), "$ abcdefgh");
}

// A long line in history wraps too when the width shrinks, but its
// new rows are history: they take no room from the screen and move
// no cursor. Otherwise a fragment of the cleared output surfaced
// right after `clear`.
#[test]
fn a_wrap_in_history_takes_no_room_from_the_screen() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    let mut parser = crate::performer::handler::Processor::default();
    parser.advance(&mut cw, b"oldoldold1\r\n\n\n\n\x1b[H$ abcdefg");
    assert_eq!(cw.history_size(), 1);

    cw.resize(CrosswordsSize::new(4, 4));

    let text = |cw: &Crosswords<VoidListener>, line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len())
            .map(|c| row[Column(c)].c())
            .collect::<String>()
            .trim_end_matches('\0')
            .to_string()
    };
    assert_eq!(cw.history_size(), 3, "the old line is three history rows");
    assert_eq!(text(&cw, -3), "oldo");
    assert_eq!(text(&cw, -1), "d1");
    assert_eq!(text(&cw, 0), "$ ab");
    assert_eq!(text(&cw, 1), "cdef");
    assert_eq!(text(&cw, 2), "g");
    assert_eq!(text(&cw, 3), "");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(2), Column(1)));

    cw.resize(CrosswordsSize::new(10, 4));
    assert_eq!(cw.history_size(), 1);
    assert_eq!(text(&cw, -1), "oldoldold1");
    assert_eq!(text(&cw, 0), "$ abcdefg");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(0), Column(9)));
}

// With history above and blank room below, the shrink pays with
// the room and pushes nothing up. The grow back must then give back
// every history row the rejoin slid onto the screen, even when the
// rows it slid in outnumber the blank rows still left.
#[test]
fn a_grow_gives_back_every_row_it_slid_in_while_there_is_room() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    let mut parser = crate::performer::handler::Processor::default();
    parser.advance(&mut cw, b"old1\r\nold2\r\n\n\n\n\x1b[H$ abcdefg");
    assert_eq!(cw.history_size(), 2);

    cw.resize(CrosswordsSize::new(4, 4));
    assert_eq!(cw.history_size(), 2, "the blank rows took the wrap");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(2), Column(1)));
    cw.resize(CrosswordsSize::new(10, 4));

    let text = |line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len())
            .map(|c| row[Column(c)].c())
            .collect::<String>()
            .trim_end_matches('\0')
            .to_string()
    };
    assert_eq!(cw.history_size(), 2);
    assert_eq!(text(-2), "old1");
    assert_eq!(text(-1), "old2");
    assert_eq!(text(0), "$ abcdefg");
    assert_eq!(text(1), "");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(0), Column(9)));
}

// The other side of the rule: a screen full to the bottom has no
// room, so the shrink pushed rows into history and the grow back
// pulls them onto the screen again. The round trip is the identity
// either way.
#[test]
fn a_round_trip_on_a_full_screen_brings_its_rows_back() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    let rows = ["aaaaaaaaaa", "bbbbbbbbbb", "cccccccccc", "$ abcdefg"];
    for (i, word) in rows.iter().enumerate() {
        if i > 0 {
            cw.carriage_return();
            cw.linefeed();
        }
        cw.input_str(word);
    }
    assert_eq!(cw.history_size(), 0);
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(3), Column(9)));

    cw.resize(CrosswordsSize::new(5, 4));
    assert_eq!(
        cw.history_size(),
        4,
        "every row wrapped and nothing was blank"
    );
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(3), Column(4)));
    cw.resize(CrosswordsSize::new(10, 4));

    let text = |line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len())
            .map(|c| row[Column(c)].c())
            .collect::<String>()
            .trim_end_matches('\0')
            .to_string()
    };
    assert_eq!(cw.history_size(), 0, "the pushed rows came back");
    for (i, word) in rows.iter().enumerate() {
        assert_eq!(text(i as i32), *word);
    }
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(3), Column(9)));
    assert!(!cw.grid.cursor.should_wrap);
}

// A resize that keeps the columns rotates the selection with the
// rows it covers, through a grow that pulls history back and a
// shrink that pushes rows into it.
#[test]
fn a_selection_follows_its_text_through_a_lines_only_resize() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(10, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    for (i, word) in ["aaa", "bbb", "ccc", "ddd", "eee"].iter().enumerate() {
        if i > 0 {
            cw.carriage_return();
            cw.linefeed();
        }
        cw.input_str(word);
    }
    assert_eq!(cw.history_size(), 1, "aaa scrolled into history");

    let mut selection = Selection::new(
        SelectionType::Simple,
        Pos::new(Line(1), Column(0)),
        Side::Left,
    );
    selection.update(Pos::new(Line(1), Column(2)), Side::Right);
    cw.selection = Some(selection);
    assert_eq!(cw.selection_to_string().as_deref(), Some("ccc"));

    cw.resize(CrosswordsSize::new(10, 6));
    assert_eq!(cw.history_size(), 0, "the grow pulled aaa back on screen");
    assert_eq!(cw.selection_to_string().as_deref(), Some("ccc"));

    cw.resize(CrosswordsSize::new(10, 3));
    assert_eq!(cw.selection_to_string().as_deref(), Some("ccc"));

    // A column change is followed through the reflow as well.
    cw.resize(CrosswordsSize::new(8, 3));
    assert_eq!(cw.selection_to_string().as_deref(), Some("ccc"));
}

// A shorter window keeps the rest of the cursor's own wrapped line. Rows under
// the cursor are not kept in general, but a line that wraps is one piece of
// text: with the cursor on its first row, cutting the window to fewer rows used
// to drop its tail. The head goes into history instead.
#[test]
fn a_shorter_window_keeps_the_wrapped_tail_under_the_cursor() {
    let mut cw = Crosswords::new(
        CrosswordsSize::new(5, 6),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        10,
    );
    let mut parser = crate::performer::handler::Processor::default();
    parser.advance(&mut cw, b"abcdefghijklmno\x1b[H");
    assert_eq!(cw.grid.cursor.pos, Pos::new(Line(0), Column(0)));

    cw.resize(CrosswordsSize::new(5, 2));

    let text = |cw: &Crosswords<VoidListener>, line: i32| -> String {
        let row = &cw.grid[Line(line)];
        (0..row.len())
            .map(|c| row[Column(c)].c())
            .collect::<String>()
            .trim_end_matches('\0')
            .to_string()
    };
    assert_eq!(text(&cw, -1), "abcde", "the head went into history");
    assert_eq!(text(&cw, 0), "fghij");
    assert_eq!(text(&cw, 1), "klmno", "the tail stays on screen");
    assert!(
        cw.grid.cursor.pos.row.0 >= 0,
        "the cursor stays on the screen"
    );
}
