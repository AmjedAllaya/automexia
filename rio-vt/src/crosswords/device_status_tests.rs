//! Device status reports: the cursor position reports (CPR and DECXCPR) and the
//! private status requests that have a fixed reply.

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

fn terminal(route_id: usize) -> (Crosswords<Recorder>, Processor, Recorder) {
    let recorder = Recorder::default();
    let term = Crosswords::new(
        CrosswordsSize::new(20, 8),
        CursorShape::Block,
        recorder.clone(),
        WindowId::from(0),
        route_id,
        16,
    );
    (term, Processor::default(), recorder)
}

fn reply(input: &[u8]) -> Vec<String> {
    let (mut term, mut parser, recorder) = terminal(0);
    parser.advance(&mut term, input);
    recorder.texts()
}

#[test]
fn the_plain_cursor_position_report_is_unchanged() {
    assert_eq!(reply(b"\x1b[6n"), vec!["\x1b[1;1R"]);
    assert_eq!(reply(b"\x1b[3;5H\x1b[6n"), vec!["\x1b[3;5R"]);
    assert_eq!(reply(b"\x1b[5n"), vec!["\x1b[0n"]);
}

#[test]
fn the_extended_report_adds_the_single_page() {
    assert_eq!(reply(b"\x1b[?6n"), vec!["\x1b[?1;1;1R"]);
    assert_eq!(reply(b"\x1b[3;5H\x1b[?6n"), vec!["\x1b[?3;5;1R"]);
}

#[test]
fn the_extended_report_names_the_asking_route() {
    let (mut term, mut parser, recorder) = terminal(9);
    parser.advance(&mut term, b"\x1b[2;2H\x1b[?6n\x1b[6n");
    assert_eq!(
        *recorder.writes.borrow(),
        vec![
            (9, "\x1b[?2;2;1R".to_string()),
            (9, "\x1b[2;2R".to_string())
        ]
    );
}

#[test]
fn positions_are_relative_to_the_top_margin_in_origin_mode() {
    // Margins on rows 3..=6, then origin mode and home: the cursor sits on the
    // first row of the region.
    let (mut term, mut parser, recorder) = terminal(0);
    parser.advance(&mut term, b"\x1b[3;6r\x1b[?6h\x1b[H");
    parser.advance(&mut term, b"\x1b[6n\x1b[?6n");
    // Absolute row 3, reported as row 1 of the region.
    assert_eq!(term.grid.cursor.pos.row, Line(2));
    assert_eq!(recorder.texts(), vec!["\x1b[1;1R", "\x1b[?1;1;1R"]);

    parser.advance(&mut term, b"\x1b[2;4H\x1b[6n\x1b[?6n");
    assert_eq!(term.grid.cursor.pos.row, Line(3));
    assert_eq!(
        recorder.texts()[2..].to_vec(),
        vec!["\x1b[2;4R", "\x1b[?2;4;1R"]
    );
}

#[test]
fn a_reported_position_can_be_sent_back_as_cup() {
    // The point of reporting relative to the margin: replaying the report moves
    // the cursor to where it already is.
    let (mut term, mut parser, _recorder) = terminal(0);
    parser.advance(&mut term, b"\x1b[3;6r\x1b[?6h\x1b[3;7H");
    let before = term.grid.cursor.pos;
    parser.advance(&mut term, b"\x1b[3;7H");
    assert_eq!(term.grid.cursor.pos, before);
}

#[test]
fn positions_are_absolute_when_origin_mode_is_off() {
    let (mut term, mut parser, recorder) = terminal(0);
    // A margin alone does not change what CPR reports.
    parser.advance(&mut term, b"\x1b[3;6r\x1b[4;2H\x1b[6n\x1b[?6n");
    assert_eq!(recorder.texts(), vec!["\x1b[4;2R", "\x1b[?4;2;1R"]);

    // Turning origin mode off again returns to absolute reports.
    parser.advance(&mut term, b"\x1b[?6h\x1b[?6l\x1b[5;1H\x1b[6n");
    assert_eq!(recorder.texts()[2], "\x1b[5;1R");
}

#[test]
fn a_cursor_above_the_margin_never_reports_row_zero() {
    let (mut term, mut parser, recorder) = terminal(0);
    // Place the cursor on row 1, then move the margin below it while origin
    // mode is on. The cursor is left where it was, above the new margin.
    parser.advance(&mut term, b"\x1b[1;1H\x1b[?6h");
    term.scroll_region = Line(4)..Line(7);
    parser.advance(&mut term, b"\x1b[6n\x1b[?6n");
    assert_eq!(recorder.texts(), vec!["\x1b[1;1R", "\x1b[?1;1;1R"]);
}

#[test]
fn every_fixed_status_has_its_reply() {
    let cases: [(&[u8], &str); 8] = [
        (b"\x1b[?15n", "\x1b[?13n"),
        (b"\x1b[?25n", "\x1b[?21n"),
        (b"\x1b[?26n", "\x1b[?27;0n"),
        (b"\x1b[?55n", "\x1b[?50n"),
        (b"\x1b[?56n", "\x1b[?57;0n"),
        (b"\x1b[?62n", "\x1b[0*{"),
        (b"\x1b[?75n", "\x1b[?70n"),
        (b"\x1b[?85n", "\x1b[?83n"),
    ];
    for (query, expected) in cases {
        assert_eq!(reply(query), vec![expected.to_string()], "{query:?}");
    }
}

#[test]
fn the_checksum_request_echoes_its_id() {
    assert_eq!(reply(b"\x1b[?63;12n"), vec!["\x1bP12!~0000\x1b\\"]);
    assert_eq!(reply(b"\x1b[?63;1n"), vec!["\x1bP1!~0000\x1b\\"]);
    // A request without an id is request 0.
    assert_eq!(reply(b"\x1b[?63n"), vec!["\x1bP0!~0000\x1b\\"]);
}

#[test]
fn a_hostile_checksum_id_still_gets_one_well_formed_reply_at_most() {
    for input in [
        &b"\x1b[?63;99999999999n"[..],
        b"\x1b[?63;65535n",
        b"\x1b[?63;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;;n",
        b"\x1b[?63;-1n",
    ] {
        let texts = reply(input);
        assert!(texts.len() <= 1, "{input:?} -> {texts:?}");
        for text in texts {
            assert!(text.starts_with("\x1bP") && text.ends_with("!~0000\x1b\\"));
            let id = &text[2..text.len() - "!~0000\x1b\\".len()];
            assert!(id.parse::<u16>().is_ok(), "{input:?} -> {text:?}");
        }
    }
}

#[test]
fn unsupported_private_requests_stay_silent() {
    // Neighbours of the supported values, the colour scheme's sibling, and a
    // request with no parameter at all.
    for input in [
        &b"\x1b[?1n"[..],
        b"\x1b[?7n",
        b"\x1b[?14n",
        b"\x1b[?16n",
        b"\x1b[?27n",
        b"\x1b[?64n",
        b"\x1b[?74n",
        b"\x1b[?86n",
        b"\x1b[?995n",
        b"\x1b[?n",
        b"\x1b[?0n",
    ] {
        assert!(reply(input).is_empty(), "{input:?}");
    }
}

#[test]
fn the_plain_form_of_a_private_request_is_not_answered() {
    // Only `CSI ? Ps n` is a private status request; `CSI Ps n` for the same
    // numbers asks something else and must not be mistaken for it.
    for input in [
        &b"\x1b[15n"[..],
        b"\x1b[25n",
        b"\x1b[26n",
        b"\x1b[62n",
        b"\x1b[63n",
        b"\x1b[75n",
        b"\x1b[85n",
    ] {
        assert!(reply(input).is_empty(), "{input:?}");
    }
}

#[test]
fn queries_do_not_touch_terminal_state() {
    let (mut term, mut parser, _recorder) = terminal(0);
    parser.advance(&mut term, b"\x1b[2;3Hab\x1b[?25;62;63;75;85;6n");
    let before = (term.grid.cursor.pos, term.mode.bits());
    let queries: &[u8] = b"\x1b[?6n\x1b[?15n\x1b[?25n\x1b[?26n\x1b[?55n\x1b[?56n\
        \x1b[?62n\x1b[?63;4n\x1b[?75n\x1b[?85n\x1b[6n";
    parser.advance(&mut term, queries);
    assert_eq!((term.grid.cursor.pos, term.mode.bits()), before);
}

#[test]
fn a_query_split_across_reads_is_answered_once() {
    let (mut term, mut parser, recorder) = terminal(0);
    parser.advance(&mut term, b"\x1b[?");
    parser.advance(&mut term, b"6");
    assert!(recorder.texts().is_empty());
    parser.advance(&mut term, b"n");
    assert_eq!(recorder.texts(), vec!["\x1b[?1;1;1R"]);
}

#[test]
fn every_query_is_answered_in_order() {
    assert_eq!(
        reply(b"\x1b[?15n\x1b[5n\x1b[?75n"),
        vec!["\x1b[?13n", "\x1b[0n", "\x1b[?70n"]
    );
}

#[test]
fn the_colour_scheme_query_is_left_to_the_host() {
    // The `CSI ? Ps n` dispatcher serves several requests; the colour scheme
    // query must keep its own path rather than be answered here.
    assert!(reply(b"\x1b[?996n").is_empty());
}
