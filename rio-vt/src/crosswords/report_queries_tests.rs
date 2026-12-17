//! Two small queries: the screen size in characters (`CSI 19 t`) and the
//! `modifyOtherKeys` level (`CSI ? 4 m`, XTQMODKEYS).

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

fn terminal(columns: usize, lines: usize) -> (Crosswords<Recorder>, Processor, Recorder) {
    let recorder = Recorder::default();
    let term = Crosswords::new(
        CrosswordsSize::new(columns, lines),
        CursorShape::Block,
        recorder.clone(),
        WindowId::from(0),
        7,
        16,
    );
    (term, Processor::default(), recorder)
}

fn reply(input: &[u8]) -> Vec<String> {
    let (mut term, mut parser, recorder) = terminal(20, 8);
    parser.advance(&mut term, input);
    recorder.texts()
}

#[test]
fn the_screen_size_is_reported_in_characters_with_the_nine_form() {
    assert_eq!(reply(b"\x1b[19t"), vec!["\x1b[9;8;20t"]);
}

#[test]
fn the_screen_size_follows_a_resize() {
    let (mut term, mut parser, recorder) = terminal(20, 8);
    term.resize(CrosswordsSize::new(33, 11));
    parser.advance(&mut term, b"\x1b[19t");
    assert_eq!(recorder.texts(), vec!["\x1b[9;11;33t"]);
}

#[test]
fn the_text_area_report_is_unchanged_and_tells_itself_apart() {
    assert_eq!(reply(b"\x1b[18t"), vec!["\x1b[8;8;20t"]);
    assert_eq!(
        reply(b"\x1b[18t\x1b[19t"),
        vec!["\x1b[8;8;20t", "\x1b[9;8;20t"]
    );
}

#[test]
fn the_reply_goes_to_the_route_that_asked() {
    let (mut term, mut parser, recorder) = terminal(20, 8);
    parser.advance(&mut term, b"\x1b[19t");
    assert_eq!(recorder.writes.borrow()[0].0, 7);
}

#[test]
fn modify_other_keys_is_reported_as_the_command_that_sets_it() {
    assert_eq!(reply(b"\x1b[?4m"), vec!["\x1b[>4;0m"]);
    assert_eq!(reply(b"\x1b[>4;1m\x1b[?4m"), vec!["\x1b[>4;1m"]);
    assert_eq!(reply(b"\x1b[>4;2m\x1b[?4m"), vec!["\x1b[>4;2m"]);
}

#[test]
fn the_reported_level_tracks_changes_and_resets() {
    let (mut term, mut parser, recorder) = terminal(20, 8);
    parser.advance(&mut term, b"\x1b[>4;2m\x1b[?4m");
    parser.advance(&mut term, b"\x1b[>4;0m\x1b[?4m");
    parser.advance(&mut term, b"\x1b[>4;2m\x1bc\x1b[?4m");
    parser.advance(&mut term, b"\x1b[>4;2m\x1b[!p\x1b[?4m");
    assert_eq!(
        recorder.texts(),
        vec!["\x1b[>4;2m", "\x1b[>4;0m", "\x1b[>4;0m", "\x1b[>4;0m"]
    );
}

#[test]
fn the_reported_level_is_the_level_the_keyboard_uses() {
    let (mut term, mut parser, recorder) = terminal(20, 8);
    parser.advance(&mut term, b"\x1b[>4;2m\x1b[?4m");
    assert_eq!(term.modify_other_keys(), Some(2));
    assert_eq!(recorder.texts(), vec!["\x1b[>4;2m"]);
}

#[test]
fn other_modifier_resources_are_not_answered() {
    // Resources 0 to 3 (keyboard, cursor, function and special keys) are not
    // modelled, and neither is a missing or unknown resource.
    for query in [
        &b"\x1b[?0m"[..],
        b"\x1b[?1m",
        b"\x1b[?2m",
        b"\x1b[?3m",
        b"\x1b[?m",
        b"\x1b[?9m",
    ] {
        assert_eq!(reply(query), Vec::<String>::new(), "{query:?}");
    }
}

#[test]
fn a_query_does_not_change_what_it_asks_about() {
    let (mut term, mut parser, recorder) = terminal(20, 8);
    parser.advance(&mut term, b"\x1b[>4;1m");
    for _ in 0..5 {
        parser.advance(&mut term, b"\x1b[?4m\x1b[19t");
    }
    assert_eq!(term.modify_other_keys(), Some(1));
    assert_eq!(recorder.texts().len(), 10);
}

#[test]
fn select_graphic_rendition_is_not_confused_with_the_query() {
    // `CSI 4 m` is underline, `CSI ? 4 m` is the query. Neither answers the other.
    let (mut term, mut parser, recorder) = terminal(20, 8);
    parser.advance(&mut term, b"\x1b[4mx");
    assert!(recorder.texts().is_empty());
    assert!(term.grid[Line(0)][Column(0)].c() == 'x');
}
