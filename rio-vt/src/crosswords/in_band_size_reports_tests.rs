//! In-band size reports (private mode 2048): `CSI 48 ; rows ; columns ; height ;
//! width t`, written when the mode is set and whenever the size changes while it
//! stays set.

use super::*;
use crate::performer::handler::Processor;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Default)]
struct Recorder {
    writes: Rc<RefCell<Vec<(usize, String)>>>,
}

impl Recorder {
    fn texts(&self) -> Vec<String> {
        self.writes
            .borrow()
            .iter()
            .map(|(_, t)| t.clone())
            .collect()
    }
}

impl EventListener for Recorder {
    fn send_event(&self, event: RioEvent, _id: WindowId) {
        if let RioEvent::PtyWrite(route, text) = event {
            self.writes.borrow_mut().push((route, text));
        }
    }
}

/// A terminal of `columns` by `rows` cells of `cell_width` by `cell_height`
/// pixels, as the application lays it out.
fn size(
    columns: usize,
    rows: usize,
    cell_width: u32,
    cell_height: u32,
) -> CrosswordsSize {
    CrosswordsSize::new_with_dimensions(
        columns,
        rows,
        columns as u32 * cell_width,
        rows as u32 * cell_height,
        cell_width,
        cell_height,
    )
}

fn terminal(
    columns: usize,
    rows: usize,
    cell_width: u32,
    cell_height: u32,
) -> (Crosswords<Recorder>, Processor, Recorder) {
    let recorder = Recorder::default();
    let term = Crosswords::new(
        size(columns, rows, cell_width, cell_height),
        CursorShape::Block,
        recorder.clone(),
        WindowId::from(0),
        5,
        16,
    );
    (term, Processor::default(), recorder)
}

#[test]
fn setting_the_mode_reports_the_size_at_once() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?2048h");
    assert_eq!(recorder.texts(), vec!["\x1b[48;8;20;144;180t"]);
}

#[test]
fn the_report_goes_to_the_route_that_asked() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?2048h");
    assert_eq!(recorder.writes.borrow()[0].0, 5);
}

#[test]
fn nothing_is_sent_until_a_program_asks() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    term.resize(size(30, 10, 9, 18));
    parser.advance(&mut term, b"hello");
    assert!(recorder.texts().is_empty());
}

#[test]
fn a_resize_while_the_mode_is_set_reports_the_new_size() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?2048h");
    term.resize(size(30, 10, 9, 18));
    assert_eq!(
        recorder.texts(),
        vec!["\x1b[48;8;20;144;180t", "\x1b[48;10;30;180;270t"]
    );
}

#[test]
fn a_font_change_that_keeps_the_grid_reports_the_new_pixel_size() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?2048h");
    term.resize(size(20, 8, 10, 20));
    assert_eq!(
        recorder.texts(),
        vec!["\x1b[48;8;20;144;180t", "\x1b[48;8;20;160;200t"]
    );
}

#[test]
fn a_resize_that_changes_nothing_reports_nothing() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?2048h");
    term.resize(size(20, 8, 9, 18));
    term.resize(size(20, 8, 9, 18));
    assert_eq!(recorder.texts().len(), 1);
}

#[test]
fn resetting_the_mode_stops_the_reports() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?2048h\x1b[?2048l");
    term.resize(size(30, 10, 9, 18));
    term.resize(size(20, 8, 10, 20));
    assert_eq!(recorder.texts().len(), 1);
}

#[test]
fn setting_it_again_asks_again() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?2048h\x1b[?2048h");
    assert_eq!(recorder.texts().len(), 2);
}

#[test]
fn the_pixel_size_is_zero_while_the_cell_size_is_unknown() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 0, 0);
    parser.advance(&mut term, b"\x1b[?2048h");
    assert_eq!(recorder.texts(), vec!["\x1b[48;8;20;0;0t"]);
}

#[test]
fn the_report_follows_the_grid_after_a_shrink() {
    let (mut term, mut parser, recorder) = terminal(80, 24, 8, 16);
    parser.advance(&mut term, b"\x1b[?2048h");
    term.resize(size(10, 3, 8, 16));
    assert_eq!(
        recorder.texts().last().map(String::as_str),
        Some("\x1b[48;3;10;48;80t")
    );
}

#[test]
fn decrqm_reports_the_mode() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?2048$p");
    parser.advance(&mut term, b"\x1b[?2048h\x1b[?2048$p");
    parser.advance(&mut term, b"\x1b[?2048l\x1b[?2048$p");
    let texts = recorder.texts();
    assert_eq!(texts[0], "\x1b[?2048;2$y");
    assert_eq!(texts[2], "\x1b[?2048;1$y");
    assert_eq!(texts[3], "\x1b[?2048;2$y");
}

#[test]
fn a_full_reset_turns_the_reports_off() {
    let (mut term, mut parser, recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?2048h\x1bc");
    assert!(!term.mode.contains(Mode::IN_BAND_SIZE_REPORTS));
    let before = recorder.texts().len();
    term.resize(size(30, 10, 9, 18));
    assert_eq!(recorder.texts().len(), before);
}

#[test]
fn the_mode_is_independent_of_the_other_modes() {
    let (mut term, mut parser, _recorder) = terminal(20, 8, 9, 18);
    parser.advance(&mut term, b"\x1b[?1h\x1b[?2004h");
    let others = term.mode;
    parser.advance(&mut term, b"\x1b[?2048h");
    assert_eq!(
        term.mode.bits() & !Mode::IN_BAND_SIZE_REPORTS.bits(),
        others.bits()
    );
    parser.advance(&mut term, b"\x1b[?2048l");
    assert_eq!(term.mode.bits(), others.bits());
}

#[test]
fn the_mode_bit_does_not_collide_with_any_other_mode() {
    let bit = Mode::IN_BAND_SIZE_REPORTS.bits();
    assert_eq!(bit.count_ones(), 1);
    for (name, other) in Mode::all().iter_names() {
        if name == "IN_BAND_SIZE_REPORTS" || name == "ANY" || name == "NONE" {
            continue;
        }
        if other.bits().count_ones() == 1 {
            assert_ne!(other.bits(), bit, "{name} shares the 2048 bit");
        }
    }
}
