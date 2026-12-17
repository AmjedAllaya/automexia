//! DECSTR (`CSI ! p`), the soft terminal reset.
//!
//! The reset must undo what a program leaves behind (modes, margins, pen,
//! character sets, saved cursor) while leaving everything else alone: the
//! screen, the cursor position, tab stops, the title, the palette and the
//! keyboard protocol, so a shell prompt that sends it never loses output or
//! its place.

use super::*;
use crate::crosswords::style::{Style, StyleFlags};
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

const DECSTR: &[u8] = b"\x1b[!p";

#[test]
fn decstr_restores_the_modes_it_owns() {
    let (mut term, mut parser) = terminal(10, 4);
    // IRM, DECOM, no DECAWM, no DECTCEM, DECCKM, DECKPAM.
    parser.advance(&mut term, b"\x1b[4h\x1b[?6h\x1b[?7l\x1b[?25l\x1b[?1h\x1b=");
    assert!(term.mode.contains(Mode::INSERT));
    assert!(term.mode.contains(Mode::ORIGIN));
    assert!(!term.mode.contains(Mode::LINE_WRAP));
    assert!(!term.mode.contains(Mode::SHOW_CURSOR));
    assert!(term.mode.contains(Mode::APP_CURSOR));
    assert!(term.mode.contains(Mode::APP_KEYPAD));

    parser.advance(&mut term, DECSTR);

    assert!(!term.mode.contains(Mode::INSERT));
    assert!(!term.mode.contains(Mode::ORIGIN));
    assert!(term.mode.contains(Mode::LINE_WRAP));
    assert!(term.mode.contains(Mode::SHOW_CURSOR));
    assert!(!term.mode.contains(Mode::APP_CURSOR));
    assert!(!term.mode.contains(Mode::APP_KEYPAD));
}

#[test]
fn decstr_leaves_modes_it_does_not_cover() {
    let (mut term, mut parser) = terminal(10, 4);
    // LNM, bracketed paste, focus reporting, SGR mouse reporting, win32 input.
    parser.advance(
        &mut term,
        b"\x1b[20h\x1b[?2004h\x1b[?1004h\x1b[?1000h\x1b[?1006h\x1b[?9001h",
    );
    let before = term.mode;

    parser.advance(&mut term, DECSTR);

    assert_eq!(term.mode.bits(), before.bits());
    assert!(term.mode.contains(Mode::LINE_FEED_NEW_LINE));
    assert!(term.mode.contains(Mode::BRACKETED_PASTE));
    assert!(term.mode.contains(Mode::FOCUS_IN_OUT));
    assert!(term.mode.contains(Mode::MOUSE_REPORT_CLICK));
    assert!(term.mode.contains(Mode::SGR_MOUSE));
    assert!(term.mode.contains(Mode::WIN32_INPUT));
}

#[test]
fn decstr_resets_the_scrolling_region_but_not_the_cursor_or_the_screen() {
    let (mut term, mut parser) = terminal(10, 6);
    parser.advance(&mut term, b"abc\r\ndef");
    parser.advance(&mut term, b"\x1b[2;4r");
    assert_eq!(term.scroll_region, Line(1)..Line(4));
    parser.advance(&mut term, b"\x1b[3;6H");
    let cursor = term.grid.cursor.pos;
    assert_eq!(cursor, Pos::new(Line(2), Column(5)));

    parser.advance(&mut term, DECSTR);

    assert_eq!(term.scroll_region, Line(0)..Line(6));
    assert_eq!(
        term.grid.cursor.pos, cursor,
        "DECSTR must not move the cursor"
    );
    assert_eq!(term.grid[Line(0)][Column(0)].c(), 'a');
    assert_eq!(term.grid[Line(1)][Column(2)].c(), 'f');
}

#[test]
fn decstr_resets_the_pen_and_the_character_sets() {
    let (mut term, mut parser) = terminal(10, 3);
    // Bold red, G0 as line drawing, then shift out to G1 (also line drawing).
    parser.advance(&mut term, b"\x1b[1;31m\x1b(0\x1b)0\x0e");
    assert!(term.grid.template_style().flags.contains(StyleFlags::BOLD));
    assert_ne!(term.active_charset, CharsetIndex::G0);

    parser.advance(&mut term, DECSTR);

    assert_eq!(term.grid.template_style(), Style::default());
    assert_eq!(term.active_charset, CharsetIndex::G0);
    assert_eq!(
        term.grid.cursor.charsets[CharsetIndex::G0],
        pos::StandardCharset::Ascii
    );
    assert_eq!(
        term.grid.cursor.charsets[CharsetIndex::G1],
        pos::StandardCharset::Ascii
    );

    // `q` is a horizontal line only under the line drawing set.
    parser.advance(&mut term, b"q");
    assert_eq!(term.grid[Line(0)][Column(0)].c(), 'q');
}

#[test]
fn decstr_keeps_hyperlink_state_that_belongs_to_osc_8() {
    let (mut term, mut parser) = terminal(20, 2);
    parser.advance(&mut term, b"\x1b]8;;https://example.invalid/\x1b\\");
    parser.advance(&mut term, DECSTR);
    parser.advance(&mut term, b"x");
    assert!(
        term.cell_hyperlink(Line(0), Column(0)).is_some(),
        "an open OSC 8 link is not pen state"
    );
}

#[test]
fn decstr_resets_what_a_restore_cursor_would_bring_back() {
    let (mut term, mut parser) = terminal(10, 5);
    // Save a bold cursor at row 4, column 6, then move away.
    parser.advance(&mut term, b"\x1b[4;6H\x1b[1m\x1b7\x1b[1;1H");

    parser.advance(&mut term, DECSTR);
    parser.advance(&mut term, b"\x1b[3;3H\x1b8");

    assert_eq!(term.grid.cursor.pos, Pos::new(Line(0), Column(0)));
    assert_eq!(term.grid.template_style(), Style::default());
}

#[test]
fn decstr_resets_modify_other_keys_and_the_cursor_shape() {
    let (mut term, mut parser) = terminal(10, 3);
    parser.advance(&mut term, b"\x1b[>4;2m\x1b[6 q");
    assert_eq!(term.modify_other_keys(), Some(2));
    assert_eq!(term.cursor_shape, CursorShape::Beam);

    parser.advance(&mut term, DECSTR);

    assert_eq!(term.modify_other_keys(), None);
    assert_eq!(term.cursor_shape, term.default_cursor_shape);
}

#[test]
fn decstr_keeps_state_it_does_not_own() {
    let (mut term, mut parser) = terminal(20, 4);
    // Title, a palette override, a tab stop at column 3 and kitty keyboard
    // flags, then something on the screen.
    parser.advance(&mut term, b"\x1b]2;kept title\x07");
    parser.advance(&mut term, b"\x1b]4;1;rgb:ff/00/00\x07");
    parser.advance(&mut term, b"\x1b[3g\x1b[1;4H\x1bH\r");
    parser.advance(&mut term, b"\x1b[>1u");
    parser.advance(&mut term, b"\x1b[2;1Hscreen");
    let flags = term.keyboard_mode();
    assert!(!flags.is_empty());
    assert!(term.colors[1].is_some());

    parser.advance(&mut term, DECSTR);

    assert_eq!(term.title, "kept title");
    assert!(term.colors[1].is_some(), "the palette is not reset");
    assert_eq!(term.keyboard_mode(), flags);
    assert_eq!(term.grid[Line(1)][Column(0)].c(), 's');

    // The tab stop survives: from column 0, one tab lands on column 3.
    parser.advance(&mut term, b"\x1b[1;1H\t");
    assert_eq!(term.grid.cursor.pos.col, Column(3));
}

#[test]
fn decstr_does_not_leave_the_alternate_screen() {
    let (mut term, mut parser) = terminal(10, 4);
    parser.advance(&mut term, b"\x1b[?1049h\x1b[2;2Hhi");
    let cursor = term.grid.cursor.pos;

    parser.advance(&mut term, DECSTR);

    assert!(term.mode.contains(Mode::ALT_SCREEN));
    assert_eq!(term.grid.cursor.pos, cursor);
    assert_eq!(term.grid[Line(1)][Column(1)].c(), 'h');
}

#[test]
fn decstr_does_not_end_a_pending_semantic_prompt() {
    let (mut term, mut parser) = terminal(40, 4);
    parser.advance(&mut term, b"\x1b]133;A\x07prompt> \x1b]133;B\x07");
    let prompt = term.semantic_prompt_id;
    let active = term.active_semantic_prompt.is_some();

    parser.advance(&mut term, DECSTR);

    assert_eq!(term.semantic_prompt_id, prompt);
    assert_eq!(term.active_semantic_prompt.is_some(), active);
}

#[test]
fn a_decstr_that_carries_parameters_is_not_decstr() {
    let (mut term, mut parser) = terminal(10, 3);
    parser.advance(&mut term, b"\x1b[4h\x1b[1!p");
    // DECSTR takes no parameters: the insert mode set above is still in force.
    assert!(term.mode.contains(Mode::INSERT));
    parser.advance(&mut term, b"\x1b[2;3!p");
    assert!(term.mode.contains(Mode::INSERT));
}

#[test]
fn decstr_does_not_disturb_neighbouring_sequences_or_request_mode() {
    let (mut term, mut parser) = terminal(10, 3);
    // DECRQM (CSI $ p, CSI ? $ p) shares the final byte with DECSTR; it must
    // still be dispatched as a mode request and leave state untouched.
    parser.advance(&mut term, b"\x1b[4h\x1b[4$p\x1b[?25$p");
    assert!(term.mode.contains(Mode::INSERT));

    // DECSTR split across reads is still one sequence.
    parser.advance(&mut term, b"\x1b[");
    parser.advance(&mut term, b"!");
    parser.advance(&mut term, b"p");
    assert!(!term.mode.contains(Mode::INSERT));
}

#[test]
fn decstr_is_idempotent_and_ris_is_stronger() {
    let (mut term, mut parser) = terminal(10, 3);
    parser.advance(&mut term, b"hello\x1b[4h\x1b[1m");

    parser.advance(&mut term, DECSTR);
    let once = (
        term.mode.bits(),
        term.grid.cursor.pos,
        term.scroll_region.clone(),
    );
    parser.advance(&mut term, DECSTR);
    let twice = (
        term.mode.bits(),
        term.grid.cursor.pos,
        term.scroll_region.clone(),
    );
    assert_eq!(once, twice);
    assert_eq!(term.grid[Line(0)][Column(0)].c(), 'h');

    // RIS still clears the screen: DECSTR is the gentler of the two.
    parser.advance(&mut term, b"\x1bc");
    assert!(term.grid[Line(0)][Column(0)].is_default());
}
