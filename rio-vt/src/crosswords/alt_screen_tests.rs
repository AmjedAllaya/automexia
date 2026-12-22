//! The alternate screen modes: 1049 (as before), and the legacy 47 and 1047
//! with the cursor save mode 1048 that older terminfo entries and programs use.

use super::*;
use crate::crosswords::pos::{Column, Line, Pos};
use crate::performer::handler::Processor;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Default)]
struct Recorder {
    writes: Rc<RefCell<Vec<String>>>,
}

impl EventListener for Recorder {
    fn send_event(&self, event: RioEvent, _id: WindowId) {
        if let RioEvent::PtyWrite(_, text) = event {
            self.writes.borrow_mut().push(text);
        }
    }
}

fn terminal() -> (Crosswords<Recorder>, Processor, Recorder) {
    let recorder = Recorder::default();
    let term = Crosswords::new(
        CrosswordsSize::new(20, 6),
        CursorShape::Block,
        recorder.clone(),
        WindowId::from(0),
        0,
        16,
    );
    (term, Processor::default(), recorder)
}

fn row(term: &Crosswords<Recorder>, line: i32) -> String {
    (0..term.grid.columns())
        .map(|col| match term.grid[Line(line)][Column(col)].c() {
            // A blank cell holds NUL.
            '\0' => ' ',
            c => c,
        })
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn on_alt(term: &Crosswords<Recorder>) -> bool {
    term.mode.contains(Mode::ALT_SCREEN)
}

fn cursor(term: &Crosswords<Recorder>) -> Pos {
    term.grid.cursor.pos
}

#[test]
fn mode_1049_still_starts_blank_every_time() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"primary");
    parser.advance(&mut term, b"\x1b[?1049h");
    assert!(on_alt(&term));
    assert_eq!(row(&term, 0), "");
    parser.advance(&mut term, b"\x1b[1;1Hfull screen app");
    parser.advance(&mut term, b"\x1b[?1049l");
    assert!(!on_alt(&term));
    assert_eq!(row(&term, 0), "primary");

    // A second session does not see the first one.
    parser.advance(&mut term, b"\x1b[?1049h");
    assert_eq!(row(&term, 0), "");
}

#[test]
fn mode_1049_returns_to_the_cursor_it_left() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"\x1b[3;5H\x1b[?1049h\x1b[6;10Hx\x1b[?1049l");
    assert_eq!(cursor(&term), Pos::new(Line(2), Column(4)));
}

#[test]
fn mode_47_swaps_screens_and_keeps_the_alternate_contents() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"primary");
    parser.advance(&mut term, b"\x1b[?47h");
    assert!(on_alt(&term));
    // The primary text is not visible on the alternate screen.
    assert_eq!(row(&term, 0), "");
    parser.advance(&mut term, b"\x1b[1;1Hviewer");
    parser.advance(&mut term, b"\x1b[?47l");
    assert!(!on_alt(&term));
    assert_eq!(row(&term, 0), "primary");

    // Unlike 1049, entering again shows what was there.
    parser.advance(&mut term, b"\x1b[?47h");
    assert_eq!(row(&term, 0), "viewer");
}

#[test]
fn mode_47_carries_the_cursor_in_both_directions() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"\x1b[3;5H\x1b[?47h");
    assert_eq!(cursor(&term), Pos::new(Line(2), Column(4)));
    parser.advance(&mut term, b"\x1b[6;10H\x1b[?47l");
    assert_eq!(cursor(&term), Pos::new(Line(5), Column(9)));
}

#[test]
fn mode_47_does_not_touch_the_saved_cursor() {
    let (mut term, mut parser, _) = terminal();
    // DECSC at (2,3), move away, switch, switch back, DECRC.
    parser.advance(&mut term, b"\x1b[3;4H\x1b7\x1b[5;1H\x1b[?47h\x1b[?47l\x1b8");
    assert_eq!(cursor(&term), Pos::new(Line(2), Column(3)));
}

#[test]
fn mode_1047_keeps_contents_on_entry_and_clears_them_on_exit() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"primary");
    parser.advance(&mut term, b"\x1b[?1047h\x1b[1;1Hviewer");
    // Entering is the legacy behaviour: re-entering after a plain switch back
    // would show it. Leave with 1047 and it is gone.
    parser.advance(&mut term, b"\x1b[?1047l");
    assert!(!on_alt(&term));
    assert_eq!(row(&term, 0), "primary");
    parser.advance(&mut term, b"\x1b[?47h");
    assert_eq!(row(&term, 0), "");
}

#[test]
fn mode_1047_does_not_clear_on_entry() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"\x1b[?47h\x1b[1;1Hkept\x1b[?47l");
    parser.advance(&mut term, b"\x1b[?1047h");
    assert_eq!(row(&term, 0), "kept");
}

#[test]
fn mode_1047_carries_the_cursor_in_both_directions() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"\x1b[2;2H\x1b[?1047h");
    assert_eq!(cursor(&term), Pos::new(Line(1), Column(1)));
    parser.advance(&mut term, b"\x1b[4;8H\x1b[?1047l");
    assert_eq!(cursor(&term), Pos::new(Line(3), Column(7)));
}

#[test]
fn resetting_47_or_1047_on_the_primary_screen_changes_nothing() {
    for reset in [&b"\x1b[?47l"[..], b"\x1b[?1047l"] {
        let (mut term, mut parser, _) = terminal();
        parser.advance(&mut term, b"\x1b[2;3Hprimary");
        let before = cursor(&term);
        parser.advance(&mut term, reset);
        assert!(!on_alt(&term));
        assert_eq!(row(&term, 1), "  primary", "{reset:?}");
        assert_eq!(cursor(&term), before, "{reset:?}");
    }
}

#[test]
fn setting_a_screen_mode_twice_is_one_switch() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"primary\x1b[?47h\x1b[1;1Hviewer");
    parser.advance(&mut term, b"\x1b[?47h\x1b[?1047h");
    assert!(on_alt(&term));
    assert_eq!(row(&term, 0), "viewer");
    parser.advance(&mut term, b"\x1b[?47l\x1b[?47l");
    assert!(!on_alt(&term));
    assert_eq!(row(&term, 0), "primary");
}

#[test]
fn the_screen_modes_share_one_alternate_screen_flag() {
    let (mut term, mut parser, _) = terminal();
    // Whichever mode entered, any of them leaves.
    for (enter, leave) in [
        (&b"\x1b[?47h"[..], &b"\x1b[?1049l"[..]),
        (b"\x1b[?1049h", b"\x1b[?47l"),
        (b"\x1b[?1047h", b"\x1b[?47l"),
        (b"\x1b[?47h", b"\x1b[?1047l"),
        (b"\x1b[?1049h", b"\x1b[?1047l"),
    ] {
        parser.advance(&mut term, enter);
        assert!(on_alt(&term), "{enter:?}");
        parser.advance(&mut term, leave);
        assert!(!on_alt(&term), "{enter:?} then {leave:?}");
    }
}

#[test]
fn mode_1048_saves_and_restores_the_cursor_without_switching_screens() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"\x1b[3;5H\x1b[?1048h\x1b[6;1Hmoved");
    assert_eq!(cursor(&term), Pos::new(Line(5), Column(5)));
    parser.advance(&mut term, b"\x1b[?1048l");
    assert_eq!(cursor(&term), Pos::new(Line(2), Column(4)));
    assert!(!on_alt(&term));
    // Nothing was erased on the way.
    assert_eq!(row(&term, 5), "moved");
}

#[test]
fn mode_1048_shares_the_save_slot_with_decsc() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"\x1b[2;2H\x1b[?1048h\x1b[5;5H\x1b8");
    assert_eq!(cursor(&term), Pos::new(Line(1), Column(1)));
    parser.advance(&mut term, b"\x1b[4;4H\x1b7\x1b[1;1H\x1b[?1048l");
    assert_eq!(cursor(&term), Pos::new(Line(3), Column(3)));
}

#[test]
fn mode_1048_pairs_with_1047_the_way_1049_does() {
    // 1049 is "save the cursor, switch, clear"; the legacy modes compose the
    // same behaviour from parts.
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"\x1b[3;5Hprimary\x1b[3;5H");
    parser.advance(&mut term, b"\x1b[?1048h\x1b[?1047h\x1b[6;10Hviewer");
    assert!(on_alt(&term));
    parser.advance(&mut term, b"\x1b[?1047l\x1b[?1048l");
    assert!(!on_alt(&term));
    assert_eq!(cursor(&term), Pos::new(Line(2), Column(4)));
    assert_eq!(row(&term, 2), "    primary");
}

#[test]
fn text_written_on_one_screen_never_lands_on_the_other() {
    let (mut term, mut parser, _) = terminal();
    parser.advance(&mut term, b"one\x1b[?47h\x1b[2;1Htwo\x1b[?47l");
    assert_eq!(row(&term, 0), "one");
    assert_eq!(row(&term, 1), "");
}

#[test]
fn decrqm_reports_the_screen_modes() {
    let (mut term, mut parser, recorder) = terminal();
    parser.advance(&mut term, b"\x1b[?47$p\x1b[?1047$p\x1b[?1049$p");
    parser.advance(&mut term, b"\x1b[?47h\x1b[?47$p\x1b[?1047$p\x1b[?1049$p");
    parser.advance(&mut term, b"\x1b[?47l\x1b[?47$p");
    assert_eq!(
        *recorder.writes.borrow(),
        vec![
            "\x1b[?47;2$y",
            "\x1b[?1047;2$y",
            "\x1b[?1049;2$y",
            "\x1b[?47;1$y",
            "\x1b[?1047;1$y",
            "\x1b[?1049;1$y",
            "\x1b[?47;2$y",
        ]
    );
}

#[test]
fn decrqm_reports_1048_as_recognised_but_never_set() {
    let (mut term, mut parser, recorder) = terminal();
    parser.advance(&mut term, b"\x1b[?1048$p\x1b[?1048h\x1b[?1048$p");
    // 2 = reset: it is an action, so it never reads back as set, but a program
    // asking can tell the terminal knows the mode (0 would mean it does not).
    assert_eq!(
        *recorder.writes.borrow(),
        vec!["\x1b[?1048;2$y", "\x1b[?1048;2$y"]
    );
}

#[test]
fn a_full_reset_returns_to_the_primary_screen() {
    for enter in [&b"\x1b[?47h"[..], b"\x1b[?1047h", b"\x1b[?1049h"] {
        let (mut term, mut parser, _) = terminal();
        parser.advance(&mut term, enter);
        assert!(on_alt(&term));
        parser.advance(&mut term, b"\x1bc");
        assert!(!on_alt(&term), "{enter:?}");
    }
}

#[test]
fn neighbouring_modes_stay_unknown() {
    let (mut term, mut parser, recorder) = terminal();
    parser.advance(&mut term, b"\x1b[?46$p\x1b[?1046$p\x1b[?1050$p");
    assert_eq!(
        *recorder.writes.borrow(),
        vec!["\x1b[?46;0$y", "\x1b[?1046;0$y", "\x1b[?1050;0$y"]
    );
}

// Each screen has its own kitty keyboard flags stack. `mode` mirrors the active
// screen's top entry, and key encoding reads it, so a switch has to follow the
// swapped stack: otherwise keys keep the other screen's encoding until the next
// push or pop.

fn kitty_bits(term: &Crosswords<Recorder>) -> u32 {
    (term.mode & Mode::KITTY_KEYBOARD_PROTOCOL).bits()
}

#[test]
fn every_screen_mode_follows_the_kitty_keyboard_flags_of_the_active_screen() {
    for (enter, leave) in [
        (&b"\x1b[?1049h"[..], &b"\x1b[?1049l"[..]),
        (b"\x1b[?47h", b"\x1b[?47l"),
        (b"\x1b[?1047h", b"\x1b[?1047l"),
    ] {
        let (mut term, mut parser, _) = terminal();
        // The primary screen asks for disambiguated escape codes.
        parser.advance(&mut term, b"\x1b[>1u");
        assert_eq!(kitty_bits(&term), Mode::DISAMBIGUATE_ESC_CODES.bits());

        // The alternate screen starts with no flags of its own.
        parser.advance(&mut term, enter);
        assert!(on_alt(&term), "{enter:?}");
        assert_eq!(kitty_bits(&term), 0, "{enter:?}");
        assert_eq!(term.keyboard_mode().bits(), 0, "{enter:?}");

        // What it pushes stays on its stack.
        parser.advance(&mut term, b"\x1b[>3u");
        assert_eq!(
            kitty_bits(&term),
            (Mode::DISAMBIGUATE_ESC_CODES | Mode::REPORT_EVENT_TYPES).bits(),
            "{enter:?}"
        );

        // Leaving gives the primary screen its flags back, not the program's.
        parser.advance(&mut term, leave);
        assert!(!on_alt(&term), "{enter:?}");
        assert_eq!(
            kitty_bits(&term),
            Mode::DISAMBIGUATE_ESC_CODES.bits(),
            "{enter:?}"
        );
        assert_eq!(
            term.keyboard_mode().bits(),
            KeyboardModes::DISAMBIGUATE_ESC_CODES.bits(),
            "{enter:?}"
        );
    }
}

#[test]
fn a_screen_with_no_kitty_flags_clears_the_mode_bits_on_entry() {
    let (mut term, mut parser, _) = terminal();
    // Only the alternate screen asks for flags; the primary screen has none.
    parser.advance(&mut term, b"\x1b[?1049h\x1b[>1u");
    assert_eq!(kitty_bits(&term), Mode::DISAMBIGUATE_ESC_CODES.bits());
    parser.advance(&mut term, b"\x1b[?1049l");
    assert_eq!(kitty_bits(&term), 0);
    // Entering again finds the stack the program left behind.
    parser.advance(&mut term, b"\x1b[?1049h");
    assert_eq!(kitty_bits(&term), Mode::DISAMBIGUATE_ESC_CODES.bits());
}
