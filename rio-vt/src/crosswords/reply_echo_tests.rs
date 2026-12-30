//! No reply repeats text that a program chose.
//!
//! A reply arrives on the program's input, where a shell reads it as typed
//! text. A reply that carries a title, a field name or a capability name from
//! the output can therefore run commands (kitty's CVE-2026-95832 echoed an
//! unknown field name). These tests put a marker in every place that carries
//! text and require every reply to be free of it. Numbers that the protocols
//! require, such as mode numbers and image ids, are parsed as integers and may
//! come back.

use super::*;
use crate::ansi::color_scheme::ColorScheme;
use crate::ansi::glyph_protocol::{format_query_response, QueryStatus};
use crate::event::WindowSize;
use crate::performer::handler::Processor;
use std::cell::RefCell;
use std::fmt::Write as _;
use std::rc::Rc;

/// Printable, and in no fixed reply.
const MARKER: &str = "zq7marker";
/// `MARKER` in the other two encodings that replies use.
const MARKER_HEX: &str = "7a71376d61726b6572";
const MARKER_BASE64: &str = "enE3bWFya2Vy";

#[derive(Clone, Default)]
struct Recorder {
    replies: Rc<RefCell<Vec<String>>>,
}

impl EventListener for Recorder {
    fn send_event(&self, event: RioEvent, _id: WindowId) {
        // Everything a host writes back for the terminal, formatted the way the
        // application formats it.
        let reply = match event {
            RioEvent::PtyWrite(_, text) => text,
            RioEvent::ColorRequest(_, _, render) => render(ColorRgb { r: 1, g: 2, b: 3 }),
            RioEvent::TextAreaSizeRequest(_, render) => render(WindowSize {
                rows: 8,
                cols: 20,
                width: 200,
                height: 160,
            }),
            RioEvent::ColorSchemeRequest(_) => ColorScheme::Dark.report().to_owned(),
            RioEvent::GlyphProtocolQuery { cp, .. } => {
                format_query_response(cp, QueryStatus::Free)
            }
            // Its formatter puts clipboard text on the program's input, so the
            // request alone is a leak.
            RioEvent::ClipboardLoad(_, _, render) => render(MARKER),
            _ => return,
        };
        self.replies.borrow_mut().push(reply);
    }
}

struct Terminal {
    term: Crosswords<Recorder>,
    parser: Processor,
    recorder: Recorder,
}

impl Terminal {
    /// Every optional permission is on, so that every reply path is open.
    fn new() -> Self {
        let recorder = Recorder::default();
        let mut term = Crosswords::new(
            CrosswordsSize::new(20, 8),
            CursorShape::Block,
            recorder.clone(),
            WindowId::from(0),
            7,
            16,
        );
        term.set_program_clipboard_write(true);
        term.enable_checksum_reports(crate::ansi::checksum::ChecksumFlags::default());
        Self {
            term,
            parser: Processor::default(),
            recorder,
        }
    }

    fn feed(&mut self, input: &str) {
        self.parser.advance(&mut self.term, input.as_bytes());
    }

    fn take_replies(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.recorder.replies.borrow_mut())
    }

    /// Feeds `input` and returns the replies, none of which may hold the marker.
    fn replies_to(&mut self, input: &str) -> Vec<String> {
        self.feed(input);
        let replies = self.take_replies();
        for reply in &replies {
            let folded = reply.to_ascii_lowercase();
            assert!(
                !folded.contains(MARKER)
                    && !folded.contains(MARKER_HEX)
                    && !reply.contains(MARKER_BASE64),
                "reply {reply:?} repeats the program's text from {input:?}"
            );
        }
        replies
    }
}

/// Stores the marker everywhere a program can leave text behind.
fn store_marker(terminal: &mut Terminal) {
    for input in [
        format!("\x1b]0;{MARKER}\x07"),
        format!("\x1b]1;{MARKER}\x07"),
        format!("\x1b]2;{MARKER}\x1b\\"),
        "\x1b[22;0t".to_owned(),
        format!("\x1b]7;file://localhost/{MARKER}\x1b\\"),
        format!("\x1b]8;id={MARKER};https://{MARKER}.test\x1b\\link\x1b]8;;\x1b\\"),
        format!("\x1b]9;{MARKER}\x07"),
        format!("\x1b]777;notify;{MARKER};{MARKER}\x07"),
        format!("\x1b]1337;SetUserVar={MARKER}={MARKER_BASE64}\x07"),
        format!("\x1b]52;c;{MARKER_BASE64}\x07"),
        format!("\x1b]133;A\x1b\\{MARKER}\x1b]133;C\x1b\\\r\n{MARKER}\r\n"),
    ] {
        terminal.replies_to(&input);
    }
}

#[test]
fn stored_text_is_never_read_back() {
    let mut terminal = Terminal::new();
    store_marker(&mut terminal);

    // Every control sequence shape with numeric parameters, which covers each
    // report the terminal has. `h` and `l` only set modes.
    let parameters = (0..=30)
        .chain([47, 52, 53, 55, 62, 63, 75, 85, 996, 1004, 1047, 1049])
        .chain([2004, 2026, 2027, 2031, 2048])
        .map(|number| number.to_string())
        .chain([String::new(), "1;1;1;1;8;20".to_owned()])
        .collect::<Vec<_>>();
    let mut answered = 0;
    for marker in ["", "?", ">", "=", "<"] {
        for intermediate in ["", "$", "*", "!", " ", "'", "\""] {
            let mut input = String::new();
            for parameter in &parameters {
                for last in ('@'..='~').filter(|last| !matches!(last, 'h' | 'l')) {
                    let _ = write!(input, "\x1b[{marker}{parameter}{intermediate}{last}");
                }
            }
            answered += terminal.replies_to(&input).len();
        }
    }
    assert!(answered > 0, "no report was answered");

    // Queries that are not control sequences. The marker is stored again
    // because the sweep above erases and resets.
    store_marker(&mut terminal);
    let queries = [
        "\x05",
        "\x1b]4;1;?\x07",
        "\x1b]10;?\x07",
        "\x1b]11;?\x07",
        "\x1b]12;?\x07",
        "\x1b]52;c;?\x07",
        "\x1bP$qm\x1b\\",
        "\x1bP$qr\x1b\\",
        "\x1bP+q544E\x1b\\",
    ];
    for query in queries {
        terminal.replies_to(query);
    }
}

#[test]
fn text_inside_a_string_command_is_never_repeated() {
    let mut terminal = Terminal::new();

    for code in 0..=9999 {
        for payload in [
            MARKER.to_owned(),
            format!("?;{MARKER}"),
            format!("{MARKER};?"),
            format!("?{MARKER}"),
            format!("{MARKER}=?"),
            format!("i={MARKER}:p=?;"),
            format!("1;?;{MARKER}"),
        ] {
            terminal.replies_to(&format!("\x1b]{code};{payload}\x07"));
        }
    }

    let capability_payloads = [
        MARKER.to_owned(),
        MARKER_HEX.to_owned(),
        format!("544E;{MARKER_HEX}"),
    ];
    let mut answered = 0;
    for intermediate in ["", "+", "$", "=", ">", "?", "!", "'", "\""] {
        for last in '@'..='~' {
            for payload in &capability_payloads {
                answered += terminal
                    .replies_to(&format!("\x1bP{intermediate}{last}{payload}\x1b\\"))
                    .len();
            }
        }
    }
    assert!(answered > 0, "no device control string was answered");

    for first in '0'..='z' {
        for introducer in ['_', '^', 'X'] {
            terminal.replies_to(&format!("\x1b{introducer}{first}{MARKER}\x1b\\"));
        }
    }
}

#[test]
fn image_and_glyph_protocol_replies_carry_only_numbers_and_fixed_words() {
    let mut terminal = Terminal::new();
    let mut answered = 0;
    for command in [
        format!("Ga=q,i=31,s=1,v=1;{MARKER}"),
        format!("Ga=q,i=31,f={MARKER};{MARKER_BASE64}"),
        format!("Ga=q,i=31,t={MARKER};{MARKER_BASE64}"),
        format!("Ga={MARKER},i=31;{MARKER}"),
        format!("Gi=31,{MARKER}={MARKER};{MARKER}"),
        format!("Ga=t,t=f,i=31,f=32,s=1,v=1;{MARKER_BASE64}"),
        format!("Ga=p,i=31,p=1,c={MARKER};{MARKER}"),
        format!("25a1;s;{MARKER}"),
        format!("25a1;q;cp={MARKER}"),
        format!("25a1;q;cp=E0A0;{MARKER}={MARKER}"),
        format!("25a1;r;cp=E0A0;fmt={MARKER};upm=1000;{MARKER_BASE64}"),
        format!("25a1;r;cp={MARKER};{MARKER_BASE64}"),
        format!("25a1;c;cp={MARKER}"),
        format!("25a1;{MARKER}"),
    ] {
        answered += terminal.replies_to(&format!("\x1b_{command}\x1b\\")).len();
    }
    assert!(answered > 0, "no image or glyph command was answered");
}

#[test]
fn title_queries_get_no_reply() {
    let mut terminal = Terminal::new();
    store_marker(&mut terminal);

    for query in [
        "\x1b[20t",
        "\x1b[21t",
        "\x05",
        // kitty's colour query with a field name that it does not know.
        "\x1b]21;zq7marker=?\x1b\\",
    ] {
        assert_eq!(
            terminal.replies_to(query),
            Vec::<String>::new(),
            "{query:?}"
        );
    }
}

#[test]
fn a_clipboard_query_gets_an_empty_reply_for_a_known_target() {
    let mut terminal = Terminal::new();
    store_marker(&mut terminal);

    for (selector, target) in [
        ("c", "c"),
        ("p", "p"),
        ("0", "0"),
        ("", "c"),
        ("pc", "p"),
        (MARKER, "c"),
        ("\u{e9}", "c"),
    ] {
        for terminator in ["\x07", "\x1b\\"] {
            let query = format!("\x1b]52;{selector};?{terminator}");
            assert_eq!(
                terminal.replies_to(&query),
                [format!("\x1b]52;{target};{terminator}")],
                "{query:?}"
            );
        }
    }
}

#[test]
fn an_unknown_capability_is_refused_without_its_name() {
    let mut terminal = Terminal::new();
    assert_eq!(
        terminal.replies_to(&format!("\x1bP+q{MARKER_HEX}\x1b\\")),
        ["\x1bP0+r\x1b\\"]
    );
}
