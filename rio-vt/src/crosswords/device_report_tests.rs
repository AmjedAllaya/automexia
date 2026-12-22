//! What the primary device report (`CSI c`, DA1) claims.
//!
//! Programs act on this answer, so a capability listed there and then ignored
//! makes them fail without noticing.

use super::*;
use crate::performer::handler::Processor;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Default)]
struct Recorder {
    events: Rc<RefCell<Vec<RioEvent>>>,
}

impl EventListener for Recorder {
    fn send_event(&self, event: RioEvent, _id: WindowId) {
        self.events.borrow_mut().push(event);
    }
}

fn terminal() -> (Crosswords<Recorder>, Processor, Recorder) {
    let recorder = Recorder::default();
    let term = Crosswords::new(
        CrosswordsSize::new(20, 8),
        CursorShape::Block,
        recorder.clone(),
        WindowId::from(0),
        7,
        16,
    );
    (term, Processor::default(), recorder)
}

fn replies(recorder: &Recorder) -> Vec<String> {
    recorder
        .events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            RioEvent::PtyWrite(_, text) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_device_report_claims_neither_selective_erase_nor_the_clipboard() {
    let (mut term, mut parser, recorder) = terminal();
    parser.advance(&mut term, b"\x1b[c");
    // 62: VT220, 4: sixel, 22: ANSI color. Selective erase (6) is not
    // implemented, and clipboard writes (52) are off until the user allows them.
    assert_eq!(replies(&recorder), vec!["\x1b[?62;4;22c"]);
}
