//! Borrowing the terminal and giving it back.
//!
//! The screen uses the alternate screen, so the shell's text is as it was
//! afterwards. Whenever Git or an editor needs the terminal, every mode is
//! restored first, and [`Drop`] restores it if anything goes wrong.

use std::io::{self, Write};

use crate::screen::view::{Frame, Style};

#[cfg(unix)]
#[path = "terminal/unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "terminal/windows.rs"]
mod platform;

/// Alternate screen, hidden cursor, no wrapping, bracketed paste, and keys
/// reported without ambiguity where the terminal can.
const ENTER: &str = "\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[?2004h\x1b[>1u";
const LEAVE: &str = "\x1b[<u\x1b[?2004l\x1b[?7h\x1b[?25h\x1b[?1049l";

/// The terminal while the screen owns it.
pub struct Terminal {
    saved: platform::Saved,
    active: bool,
    color: bool,
}

impl Terminal {
    pub fn enter() -> io::Result<Self> {
        let saved = platform::enter_raw()?;
        let mut terminal = Self {
            saved,
            active: true,
            // https://no-color.org: any non-empty value turns colour off.
            color: std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty()),
        };
        terminal.write(ENTER)?;
        Ok(terminal)
    }

    fn write(&mut self, text: &str) -> io::Result<()> {
        let mut out = io::stdout().lock();
        out.write_all(text.as_bytes())?;
        out.flush()
    }

    /// Give the terminal back for another program.
    pub fn suspend(&mut self) -> io::Result<()> {
        if self.active {
            self.active = false;
            self.write(LEAVE)?;
            platform::restore(&self.saved)?;
        }
        Ok(())
    }

    /// Take the terminal again, dropping anything typed in the meantime.
    pub fn resume(&mut self) -> io::Result<()> {
        if !self.active {
            self.saved = platform::enter_raw()?;
            self.active = true;
            self.write(ENTER)?;
        }
        Ok(())
    }

    /// Columns and rows, with a usual size when the terminal does not say.
    pub fn size(&self) -> (usize, usize) {
        platform::size().unwrap_or((80, 24))
    }

    /// What was typed, waiting at most `milliseconds`. Empty when nothing was.
    pub fn read(&mut self, milliseconds: u32) -> io::Result<Vec<u8>> {
        platform::read(milliseconds)
    }

    pub fn draw(&mut self, frame: &Frame) -> io::Result<()> {
        let output = paint(frame, self.color);
        self.write(&output)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.suspend();
    }
}

/// Let a program run in the foreground without Ctrl+C also ending the screen.
pub fn while_shielded<T>(run: impl FnOnce() -> T) -> T {
    let _shield = platform::Shield::new();
    run()
}

fn code(style: Style, color: bool) -> &'static str {
    match (style, color) {
        (Style::Title, _) => "\x1b[1m",
        (Style::Dim, _) => "\x1b[2m",
        (Style::Selected, _) => "\x1b[7m",
        (Style::Added, true) => "\x1b[32m",
        (Style::Removed, true) => "\x1b[31m",
        (Style::Hunk, true) => "\x1b[36m",
        (Style::Warning, true) => "\x1b[33m",
        (Style::Error, true) => "\x1b[1;31m",
        (Style::Warning | Style::Error, false) => "\x1b[1m",
        _ => "",
    }
}

/// The frame as one write, so it appears at once.
fn paint(frame: &Frame, color: bool) -> String {
    // Synchronized output where supported; ignored elsewhere.
    let mut output = String::from("\x1b[?2026h\x1b[?25l\x1b[H");
    for (index, line) in frame.lines.iter().enumerate() {
        if index > 0 {
            output.push_str("\r\n");
        }
        for (style, text) in line {
            output.push_str(code(*style, color));
            output.push_str(text);
            output.push_str("\x1b[0m");
        }
        output.push_str("\x1b[K");
    }
    output.push_str("\x1b[J");
    if let Some((column, row)) = frame.cursor {
        output.push_str(&format!(
            "\x1b[{};{}H\x1b[?25h",
            u32::from(row) + 1,
            u32::from(column) + 1
        ));
    }
    output.push_str("\x1b[?2026l");
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colour_is_left_out_when_asked() {
        let frame = Frame {
            lines: vec![vec![(Style::Added, "+x".to_owned())]],
            cursor: Some((2, 0)),
        };
        assert!(paint(&frame, true).contains("\x1b[32m+x"));
        let plain = paint(&frame, false);
        assert!(!plain.contains("\x1b[32m") && plain.contains("+x"));
        assert!(plain.contains("\x1b[1;3H\x1b[?25h"));
    }
}
