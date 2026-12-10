//! Colour scheme reports: `CSI ? 996 n` and DEC private mode 2031.
//!
//! The terminal owns the query and the mode; the host owns the scheme itself,
//! so the query surfaces as a `ColorSchemeRequest` event for the host to answer.

use super::*;
use crate::ansi::color_scheme::ColorScheme;
use crate::performer::handler::Processor;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Default)]
struct Recorder {
    scheme_requests: Rc<RefCell<Vec<usize>>>,
    writes: Rc<RefCell<Vec<String>>>,
}

impl EventListener for Recorder {
    fn send_event(&self, event: RioEvent, _id: WindowId) {
        match event {
            RioEvent::ColorSchemeRequest(route) => {
                self.scheme_requests.borrow_mut().push(route)
            }
            RioEvent::PtyWrite(_, text) => self.writes.borrow_mut().push(text),
            _ => {}
        }
    }
}

fn terminal(route_id: usize) -> (Crosswords<Recorder>, Processor, Recorder) {
    let recorder = Recorder::default();
    let term = Crosswords::new(
        CrosswordsSize::new(20, 4),
        CursorShape::Block,
        recorder.clone(),
        WindowId::from(0),
        route_id,
        16,
    );
    (term, Processor::default(), recorder)
}

#[test]
fn a_996_query_asks_the_host_on_behalf_of_its_own_route() {
    let (mut term, mut parser, recorder) = terminal(7);
    parser.advance(&mut term, b"\x1b[?996n");
    assert_eq!(*recorder.scheme_requests.borrow(), vec![7]);
    // The terminal itself writes nothing: the host owns the scheme.
    assert!(recorder.writes.borrow().is_empty());
}

#[test]
fn only_the_private_996_form_is_a_scheme_query() {
    let (mut term, mut parser, recorder) = terminal(1);
    // Plain DSR 996, other private DSR values and a missing parameter.
    parser.advance(&mut term, b"\x1b[996n\x1b[?995n\x1b[?997n\x1b[?n\x1b[?0n");
    assert!(recorder.scheme_requests.borrow().is_empty());
    // A DSR the terminal already answers keeps working next to it.
    parser.advance(&mut term, b"\x1b[5n");
    assert_eq!(*recorder.writes.borrow(), vec!["\x1b[0n".to_string()]);
}

#[test]
fn a_query_split_across_reads_is_still_one_query() {
    let (mut term, mut parser, recorder) = terminal(3);
    parser.advance(&mut term, b"\x1b[?9");
    parser.advance(&mut term, b"96");
    assert!(recorder.scheme_requests.borrow().is_empty());
    parser.advance(&mut term, b"n");
    assert_eq!(*recorder.scheme_requests.borrow(), vec![3]);
}

#[test]
fn every_query_is_forwarded_without_coalescing() {
    // A program that asks twice gets two answers; the terminal does not guess
    // that the second is redundant.
    let (mut term, mut parser, recorder) = terminal(2);
    parser.advance(&mut term, b"\x1b[?996n\x1b[?996n");
    assert_eq!(recorder.scheme_requests.borrow().len(), 2);
}

#[test]
fn mode_2031_sets_resets_and_is_reported_by_decrqm() {
    let (mut term, mut parser, recorder) = terminal(0);
    assert!(!term.mode.contains(Mode::REPORT_COLOR_SCHEME));

    parser.advance(&mut term, b"\x1b[?2031$p");
    parser.advance(&mut term, b"\x1b[?2031h");
    assert!(term.mode.contains(Mode::REPORT_COLOR_SCHEME));
    parser.advance(&mut term, b"\x1b[?2031$p");
    parser.advance(&mut term, b"\x1b[?2031l");
    assert!(!term.mode.contains(Mode::REPORT_COLOR_SCHEME));
    parser.advance(&mut term, b"\x1b[?2031$p");

    // 2 = reset, 1 = set; 0 would mean the mode is not recognised.
    assert_eq!(
        *recorder.writes.borrow(),
        vec![
            "\x1b[?2031;2$y".to_string(),
            "\x1b[?2031;1$y".to_string(),
            "\x1b[?2031;2$y".to_string(),
        ]
    );
}

#[test]
fn mode_2031_is_independent_of_other_modes() {
    let (mut term, mut parser, _recorder) = terminal(0);
    parser.advance(&mut term, b"\x1b[?2004h\x1b[?1004h");
    let others = term.mode;
    parser.advance(&mut term, b"\x1b[?2031h");
    assert_eq!(
        term.mode.bits() & !Mode::REPORT_COLOR_SCHEME.bits(),
        others.bits()
    );
    parser.advance(&mut term, b"\x1b[?2031l");
    assert_eq!(term.mode.bits(), others.bits());
}

#[test]
fn a_full_reset_turns_notifications_off() {
    let (mut term, mut parser, _recorder) = terminal(0);
    parser.advance(&mut term, b"\x1b[?2031h");
    assert!(term.mode.contains(Mode::REPORT_COLOR_SCHEME));
    parser.advance(&mut term, b"\x1bc");
    assert!(!term.mode.contains(Mode::REPORT_COLOR_SCHEME));
}

#[test]
fn the_mode_bit_does_not_collide_with_any_other_mode() {
    let bit = Mode::REPORT_COLOR_SCHEME.bits();
    assert_eq!(bit.count_ones(), 1);
    for (name, other) in Mode::all().iter_names() {
        if name == "REPORT_COLOR_SCHEME" || name == "ANY" || name == "NONE" {
            continue;
        }
        if other.bits().count_ones() == 1 {
            assert_ne!(other.bits(), bit, "{name} shares the 2031 bit");
        }
    }
}

#[test]
fn the_report_text_is_what_the_terminal_writes_back() {
    // The host writes exactly this on the PTY, for a query and for a change.
    assert_eq!(ColorScheme::Dark.report(), "\x1b[?997;1n");
    assert_eq!(ColorScheme::Light.report(), "\x1b[?997;2n");
}
