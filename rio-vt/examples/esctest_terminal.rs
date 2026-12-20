//! A headless terminal for conformance suites.
//!
//! Reads what a program wrote to its terminal from stdin, runs it through
//! `rio-vt`, and writes the terminal's replies (cursor position, device
//! attributes, DECRQCRA checksums, size and colour reports) to stdout. A driver
//! connects the two ends to a pty with the suite on the other side; see
//! `tools/ci/esctest_report.py` and `docs/TESTING.md`.
//!
//! The screen is 80x25 cells of 8x16 pixels, and DECRQCRA is enabled with the
//! checksum convention esctest expects from xterm. DECRQCRA is off by default in
//! `rio-vt` because it lets a program read the screen back; only this harness
//! turns it on.
//!
//! Run: `cargo run -p rio-vt --example esctest_terminal < input > replies`

use rio_vt::ansi::checksum::ChecksumFlags;
use rio_vt::ansi::CursorShape;
use rio_vt::config::colors::ColorRgb;
use rio_vt::crosswords::{Crosswords, CrosswordsSize};
use rio_vt::event::{EventListener, RioEvent, WindowId, WindowSize};
use rio_vt::performer::handler::Processor;
use std::cell::RefCell;
use std::io::{Read, Write};
use std::rc::Rc;
use std::sync::Arc;

const COLUMNS: usize = 80;
const ROWS: usize = 25;
const CELL_WIDTH: u16 = 8;
const CELL_HEIGHT: u16 = 16;

/// Positive, no attributes, no trimming, full code points. This is xterm's
/// `checksumExtension: 23`, which esctest expects with `--xterm-checksum` 334 or
/// later.
const CHECKSUM_FLAGS: ChecksumFlags = ChecksumFlags::from_bits_truncate(23);

/// Foreground, background and cursor entries of the colour table, used when a
/// program has not changed them. A real host reads its theme here.
const FOREGROUND: usize = 256;
const BACKGROUND: usize = 257;

type ColorFormat = Arc<dyn Fn(ColorRgb) -> String + Send + Sync>;
type SizeFormat = Arc<dyn Fn(WindowSize) -> String + Send + Sync>;

enum Pending {
    Write(String),
    Color(usize, ColorFormat),
    Size(SizeFormat),
}

#[derive(Clone, Default)]
struct Listener {
    pending: Rc<RefCell<Vec<Pending>>>,
}

impl EventListener for Listener {
    fn send_event(&self, event: RioEvent, _id: WindowId) {
        let pending = match event {
            RioEvent::PtyWrite(_, text) => Pending::Write(text),
            RioEvent::ColorRequest(_, index, format) => Pending::Color(index, format),
            RioEvent::TextAreaSizeRequest(_, format) => Pending::Size(format),
            _ => return,
        };
        self.pending.borrow_mut().push(pending);
    }
}

fn main() -> std::io::Result<()> {
    let listener = Listener::default();
    let pending = listener.pending.clone();
    let mut term = Crosswords::new(
        CrosswordsSize::new(COLUMNS, ROWS),
        CursorShape::Block,
        listener,
        WindowId::from(0),
        0,
        1_000,
    );
    term.enable_checksum_reports(CHECKSUM_FLAGS);

    let mut parser = Processor::default();
    let mut input = std::io::stdin().lock();
    let mut output = std::io::stdout().lock();
    let mut buffer = [0u8; 4096];

    loop {
        let read = match input.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        parser.advance(&mut term, &buffer[..read]);

        // Answer after the whole chunk, with the terminal in hand: a colour
        // reply needs the colour table the chunk may just have changed.
        let replies: Vec<Pending> = pending.borrow_mut().drain(..).collect();
        for reply in replies {
            let text = match reply {
                Pending::Write(text) => text,
                Pending::Color(index, format) => {
                    let color = match term.colors()[index] {
                        Some(color) => ColorRgb::from_color_arr(color),
                        None if index == FOREGROUND => ColorRgb {
                            r: 0xdd,
                            g: 0xdd,
                            b: 0xdd,
                        },
                        None if index == BACKGROUND => ColorRgb { r: 0, g: 0, b: 0 },
                        None => ColorRgb {
                            r: 0x80,
                            g: 0x80,
                            b: 0x80,
                        },
                    };
                    format(color)
                }
                Pending::Size(format) => format(WindowSize {
                    rows: ROWS as u16,
                    cols: COLUMNS as u16,
                    width: COLUMNS as u16 * CELL_WIDTH,
                    height: ROWS as u16 * CELL_HEIGHT,
                }),
            };
            output.write_all(text.as_bytes())?;
        }
        output.flush()?;
    }
}
