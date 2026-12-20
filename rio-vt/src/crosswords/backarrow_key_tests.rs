//! DECBKM (private mode 67): whether Backspace sends DEL or BS. The key
//! bindings read the mode from `Mode::BACKARROW_KEY`.

use super::*;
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
        CrosswordsSize::new(20, 8),
        CursorShape::Block,
        recorder.clone(),
        WindowId::from(0),
        0,
        16,
    );
    (term, Processor::default(), recorder)
}

#[test]
fn backspace_starts_as_del() {
    let (term, _parser, _recorder) = terminal();
    assert!(!term.mode.contains(Mode::BACKARROW_KEY));
}

#[test]
fn the_mode_is_set_and_reset_by_decset_and_decrst() {
    let (mut term, mut parser, _recorder) = terminal();
    parser.advance(&mut term, b"\x1b[?67h");
    assert!(term.mode.contains(Mode::BACKARROW_KEY));
    parser.advance(&mut term, b"\x1b[?67l");
    assert!(!term.mode.contains(Mode::BACKARROW_KEY));
}

#[test]
fn setting_it_twice_is_the_same_as_once() {
    let (mut term, mut parser, _recorder) = terminal();
    parser.advance(&mut term, b"\x1b[?67h\x1b[?67h");
    assert!(term.mode.contains(Mode::BACKARROW_KEY));
    parser.advance(&mut term, b"\x1b[?67l\x1b[?67l");
    assert!(!term.mode.contains(Mode::BACKARROW_KEY));
}

#[test]
fn decrqm_reports_the_mode() {
    let (mut term, mut parser, recorder) = terminal();
    parser.advance(&mut term, b"\x1b[?67$p");
    parser.advance(&mut term, b"\x1b[?67h\x1b[?67$p");
    parser.advance(&mut term, b"\x1b[?67l\x1b[?67$p");
    assert_eq!(
        *recorder.writes.borrow(),
        vec!["\x1b[?67;2$y", "\x1b[?67;1$y", "\x1b[?67;2$y"]
    );
}

#[test]
fn the_mode_is_independent_of_the_other_modes() {
    let (mut term, mut parser, _recorder) = terminal();
    parser.advance(&mut term, b"\x1b[?1h\x1b[?2004h");
    let others = term.mode;
    parser.advance(&mut term, b"\x1b[?67h");
    assert_eq!(
        term.mode.bits() & !Mode::BACKARROW_KEY.bits(),
        others.bits()
    );
    parser.advance(&mut term, b"\x1b[?67l");
    assert_eq!(term.mode.bits(), others.bits());
}

#[test]
fn a_full_reset_goes_back_to_del() {
    let (mut term, mut parser, _recorder) = terminal();
    parser.advance(&mut term, b"\x1b[?67h");
    parser.advance(&mut term, b"\x1bc");
    assert!(!term.mode.contains(Mode::BACKARROW_KEY));
}

#[test]
fn switching_screens_keeps_the_mode() {
    // It describes the keyboard, not what is on the screen.
    let (mut term, mut parser, _recorder) = terminal();
    parser.advance(&mut term, b"\x1b[?67h\x1b[?1049h");
    assert!(term.mode.contains(Mode::BACKARROW_KEY));
    parser.advance(&mut term, b"\x1b[?1049l");
    assert!(term.mode.contains(Mode::BACKARROW_KEY));
}

#[test]
fn the_mode_bit_does_not_collide_with_any_other_mode() {
    let bit = Mode::BACKARROW_KEY.bits();
    assert_eq!(bit.count_ones(), 1);
    for (name, other) in Mode::all().iter_names() {
        if name == "BACKARROW_KEY" || name == "ANY" || name == "NONE" {
            continue;
        }
        if other.bits().count_ones() == 1 {
            assert_ne!(other.bits(), bit, "{name} shares the DECBKM bit");
        }
    }
}
