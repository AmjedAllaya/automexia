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

#[test]
fn the_clipboard_is_claimed_only_while_writes_are_allowed() {
    let (mut term, mut parser, recorder) = terminal();
    term.set_program_clipboard_write(true);
    parser.advance(&mut term, b"\x1b[c");
    term.set_program_clipboard_write(false);
    parser.advance(&mut term, b"\x1b[c");
    assert_eq!(
        replies(&recorder),
        vec!["\x1b[?62;4;22;52c", "\x1b[?62;4;22c"]
    );
}

fn writes(recorder: &Recorder) -> Vec<(usize, ClipboardType, String)> {
    recorder
        .events
        .borrow()
        .iter()
        .filter_map(|event| match event {
            RioEvent::ClipboardStore(route, kind, text) => {
                Some((*route, *kind, text.clone()))
            }
            _ => None,
        })
        .collect()
}

/// What one input does to a terminal whose user allowed writes.
fn allowed(input: &[u8]) -> Recorder {
    let (mut term, mut parser, recorder) = terminal();
    term.set_program_clipboard_write(true);
    parser.advance(&mut term, input);
    recorder
}

#[test]
fn an_allowed_write_names_its_pane_and_target() {
    // "aGVsbG8=" is "hello". tmux sends an empty selector, meaning the
    // clipboard, and some programs leave out the padding.
    for (input, kind) in [
        (&b"\x1b]52;c;aGVsbG8=\x07"[..], ClipboardType::Clipboard),
        (&b"\x1b]52;;aGVsbG8=\x1b\\"[..], ClipboardType::Clipboard),
        (&b"\x1b]52;c;aGVsbG8\x07"[..], ClipboardType::Clipboard),
        (&b"\x1b]52;p;aGVsbG8=\x07"[..], ClipboardType::Selection),
        (&b"\x1b]52;s;aGVsbG8=\x1b\\"[..], ClipboardType::Selection),
    ] {
        assert_eq!(
            writes(&allowed(input)),
            vec![(7, kind, "hello".to_owned())],
            "{:?}",
            String::from_utf8_lossy(input)
        );
    }
}

#[test]
fn an_allowed_terminal_still_never_reads_the_clipboard() {
    for (selector, target) in [("c", "c"), ("p", "p"), ("s", "s"), ("", "c")] {
        let recorder = allowed(format!("\x1b]52;{selector};?\x07").as_bytes());
        let events = recorder.events.borrow();
        assert!(events.iter().all(|event| !matches!(
            event,
            RioEvent::ClipboardLoad(..) | RioEvent::ClipboardStore(..)
        )));
        let replies: Vec<&str> = events
            .iter()
            .filter_map(|event| match event {
                RioEvent::PtyWrite(_, text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(replies, [format!("\x1b]52;{target};\x07")]);
    }
}

#[test]
fn an_unusable_request_leaves_the_clipboard_alone() {
    for input in [
        // Nothing to copy, which would otherwise clear the clipboard.
        "\x1b]52;c;\x07",
        // Not base64.
        "\x1b]52;c;***\x07",
        // One byte, 0xFF, which is not text.
        "\x1b]52;c;/w==\x07",
        // Targets Automexia does not have.
        "\x1b]52;q;aGVsbG8=\x07",
        "\x1b]52;0;aGVsbG8=\x07",
        // No payload parameter at all.
        "\x1b]52;c\x07",
    ] {
        assert_eq!(writes(&allowed(input.as_bytes())), vec![], "{input:?}");
    }
}

#[test]
fn no_output_can_change_the_permission() {
    let (mut term, mut parser, recorder) = terminal();
    parser.advance(&mut term, b"\x1bc\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(writes(&recorder), vec![]);

    // A reset leaves the user's choice in place in both directions.
    term.set_program_clipboard_write(true);
    parser.advance(&mut term, b"\x1bc\x1b]52;c;aGVsbG8=\x07");
    assert_eq!(writes(&recorder).len(), 1);
}

#[test]
fn a_logged_write_does_not_print_the_clipboard_text() {
    let event =
        RioEvent::ClipboardStore(7, ClipboardType::Clipboard, "synthetic".to_owned());
    assert_eq!(
        format!("{event:?}"),
        "ClipboardStore(route=7, Clipboard, 9 bytes)"
    );
}
