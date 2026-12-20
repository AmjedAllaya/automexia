//! Cursor appearance: a change is damage, and `CSI 0 SP q` is the default.
//!
//! DECTCEM, DECSCUSR, OSC 50 and the blinking mode (`?12`) change how the
//! cursor looks without moving it or touching a cell. A burst that does nothing
//! else (an editor switching to a beam when it enters insert mode, a program
//! hiding the cursor while it draws) must still wake the renderer of the
//! terminal that sent it, because `CursorBlinkingChange` redraws only the
//! focused route and marks nothing to draw, and OSC 50 and DECTCEM sent no
//! event at all. Repeating the current style is not damage.
//!
//! `CSI 0 SP q` selects the default style, blinking included: the blink the
//! parser derives from the parameter's parity says nothing for it. The defaults
//! come from the configuration, and a new default only shows while the cursor
//! still follows them, so a reload does not undo a program's chosen style.
//!
//! Rio fixed the same defects upstream (a04054b).

use super::*;
use crate::event::{TerminalDamage, VoidListener};
use crate::performer::handler::Processor;

fn terminal() -> (Crosswords<VoidListener>, Processor) {
    let mut term = Crosswords::new(
        CrosswordsSize::new(20, 4),
        CursorShape::Block,
        VoidListener {},
        crate::event::WindowId::from(0),
        0,
        128,
    );
    let mut parser = Processor::default();
    parser.advance(&mut term, b"ab");
    term.reset_damage();
    for row in 0..term.grid.screen_lines() as i32 {
        term.grid[Line(row)].dirty = false;
    }
    (term, parser)
}

/// Feed `bytes`, return what the reader would announce for the burst, and
/// consume it. A style change copies no row: nothing on a row changed.
fn announced(
    term: &mut Crosswords<VoidListener>,
    parser: &mut Processor,
    bytes: &[u8],
) -> Option<TerminalDamage> {
    parser.advance(term, bytes);
    let damage = term.peek_damage_event();
    let rows = term.grid.screen_lines() as i32;
    assert!(
        (0..rows).all(|row| !term.grid[Line(row)].dirty),
        "a cursor style change must not mark a row's cells as changed"
    );
    term.reset_damage();
    damage
}

fn style(term: &Crosswords<VoidListener>) -> (CursorShape, bool) {
    (term.cursor_shape, term.blinking_cursor)
}

#[test]
fn changing_the_cursor_style_is_damage() {
    let (mut term, mut parser) = terminal();

    // A steady beam, then the same again.
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[6 q"),
        Some(TerminalDamage::Partial)
    );
    assert_eq!(style(&term), (CursorShape::Beam, false));
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[6 q"),
        None,
        "already a steady beam"
    );

    // Blinking only, through DECSCUSR and through mode 12.
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[5 q"),
        Some(TerminalDamage::Partial)
    );
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[?12l"),
        Some(TerminalDamage::Partial)
    );
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[?12l"),
        None,
        "already steady"
    );
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[?12h"),
        Some(TerminalDamage::Partial)
    );
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[?12h"),
        None,
        "already blinking"
    );

    // The shape alone, back to a blinking block.
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[1 q"),
        Some(TerminalDamage::Partial)
    );
    assert_eq!(style(&term), (CursorShape::Block, true));
}

#[test]
fn the_damage_is_the_cursor_row() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, b"\x1b[3;1H");
    term.reset_damage();

    parser.advance(&mut term, b"\x1b[4 q");

    let rows: Vec<usize> = match term.damage() {
        TermDamage::Full => panic!("a style change is not full damage"),
        TermDamage::Partial(lines) => lines.map(|line| line.line).collect(),
    };
    assert_eq!(rows, vec![2], "only the row the cursor is on");
}

#[test]
fn hiding_or_showing_the_cursor_is_damage() {
    let (mut term, mut parser) = terminal();

    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[?25l"),
        Some(TerminalDamage::Partial)
    );
    assert!(!term.mode.contains(Mode::SHOW_CURSOR));
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[?25l"),
        None,
        "already hidden"
    );
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[?25h"),
        Some(TerminalDamage::Partial)
    );
    assert!(term.mode.contains(Mode::SHOW_CURSOR));
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[?25h"),
        None,
        "already shown"
    );
}

#[test]
fn osc_50_cursor_shape_is_damage() {
    let (mut term, mut parser) = terminal();

    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b]50;CursorShape=1\x07"),
        Some(TerminalDamage::Partial)
    );
    assert_eq!(term.cursor_shape, CursorShape::Beam);
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b]50;CursorShape=1\x07"),
        None,
        "already a beam"
    );
}

#[test]
fn the_default_cursor_style_includes_its_blink() {
    let (mut term, mut parser) = terminal();
    term.set_default_cursor_style(CursorShape::Underline, true);
    assert_eq!(style(&term), (CursorShape::Underline, true));

    parser.advance(&mut term, b"\x1b[6 q");
    assert_eq!(style(&term), (CursorShape::Beam, false));

    // `0` is even, which used to mean steady whatever the configuration says.
    parser.advance(&mut term, b"\x1b[0 q");
    assert_eq!(style(&term), (CursorShape::Underline, true));

    // So is an omitted parameter.
    parser.advance(&mut term, b"\x1b[2 q\x1b[ q");
    assert_eq!(style(&term), (CursorShape::Underline, true));
}

#[test]
fn a_steady_default_stays_steady_for_program_blink_requests() {
    let (mut term, mut parser) = terminal();
    term.set_default_cursor_style(CursorShape::Block, false);

    // Mode 12 is a program's request and is obeyed.
    parser.advance(&mut term, b"\x1b[?12h");
    assert!(term.blinking_cursor);
    parser.advance(&mut term, b"\x1b[?12l");
    assert!(!term.blinking_cursor);

    // The default has no blink to restore.
    parser.advance(&mut term, b"\x1b[1 q\x1b[0 q");
    assert_eq!(style(&term), (CursorShape::Block, false));
}

#[test]
fn a_reset_goes_back_to_the_default_shape_and_blink() {
    for reset in [&b"\x1bc"[..], &b"\x1b[!p"[..]] {
        let (mut term, mut parser) = terminal();
        term.set_default_cursor_style(CursorShape::Underline, true);
        parser.advance(&mut term, b"\x1b[6 q");
        assert_eq!(style(&term), (CursorShape::Beam, false));

        parser.advance(&mut term, reset);

        assert_eq!(
            style(&term),
            (CursorShape::Underline, true),
            "reset {:?}",
            reset.escape_ascii().to_string()
        );
    }
}

#[test]
fn a_new_default_leaves_a_programs_cursor_alone() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, b"\x1b[6 q");
    term.reset_damage();

    // A configuration reload while the program's beam is on screen.
    term.set_default_cursor_style(CursorShape::Underline, false);
    assert_eq!(
        term.cursor_shape,
        CursorShape::Beam,
        "the program's beam stays"
    );
    assert_eq!(
        term.peek_damage_event(),
        None,
        "nothing on screen changed, nothing to draw"
    );

    // Selecting the default now gives the new one.
    assert_eq!(
        announced(&mut term, &mut parser, b"\x1b[0 q"),
        Some(TerminalDamage::Partial)
    );
    assert_eq!(term.cursor_shape, CursorShape::Underline);

    // Following the defaults again, the next reload shows right away.
    term.set_default_cursor_style(CursorShape::Block, false);
    assert_eq!(term.cursor_shape, CursorShape::Block);
    assert_eq!(term.peek_damage_event(), Some(TerminalDamage::Partial));
}

#[test]
fn osc_50_is_a_programs_choice_too() {
    let (mut term, mut parser) = terminal();
    parser.advance(&mut term, b"\x1b]50;CursorShape=2\x07");
    assert_eq!(term.cursor_shape, CursorShape::Underline);

    term.set_default_cursor_style(CursorShape::Beam, false);

    assert_eq!(
        term.cursor_shape,
        CursorShape::Underline,
        "a reload does not undo it"
    );
}

#[test]
fn a_terminal_that_never_saw_a_program_follows_the_defaults() {
    let (mut term, _parser) = terminal();
    term.set_default_cursor_style(CursorShape::Beam, true);
    assert_eq!(style(&term), (CursorShape::Beam, true));
    assert_eq!(term.default_cursor_shape, CursorShape::Beam);
    assert!(term.default_blinking_cursor);
}
