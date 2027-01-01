//! What several servers said, kept apart and safe to show together.
use super::runner::{Ended, Stream};
use super::{targets, Job};
use std::{
    borrow::Cow,
    collections::BTreeMap,
    io::{self, Write},
};
use unicode_width::UnicodeWidthStr;

/// Names up to this width line up; a longer one only moves its own lines.
const MAX_NAME_WIDTH: usize = 24;
/// Output kept for one server until it can be compared with the others.
const MAX_KEPT_BYTES: usize = 256 * 1024;
/// Colours that read on light and dark backgrounds: cyan, green, yellow,
/// magenta, blue, red.
const NAME_COLOURS: [u8; 6] = [36, 32, 33, 35, 34, 31];

#[derive(Default)]
struct Kept {
    text: String,
    full: bool,
}

/// Where the lines go.
pub(super) struct Screen<'a, O, E> {
    job: &'a Job,
    out: O,
    errors: E,
    colour_out: bool,
    colour_errors: bool,
    name_width: usize,
    /// One entry for each server with `--group`, otherwise none.
    kept: Vec<Kept>,
}

impl<'a, O: Write, E: Write> Screen<'a, O, E> {
    pub(super) fn new(
        job: &'a Job,
        out: O,
        errors: E,
        colour_out: bool,
        colour_errors: bool,
    ) -> Self {
        let name_width = job
            .targets
            .iter()
            .map(|target| target.name.width())
            .filter(|width| *width <= MAX_NAME_WIDTH)
            .max()
            .unwrap_or_default();
        let kept = if job.group { job.targets.len() } else { 0 };
        Self {
            job,
            out,
            errors,
            colour_out,
            colour_errors,
            name_width,
            kept: std::iter::repeat_with(Kept::default).take(kept).collect(),
        }
    }

    pub(super) fn line(
        &mut self,
        server: usize,
        stream: Stream,
        bytes: &[u8],
    ) -> io::Result<()> {
        let line = visible_line(bytes);
        if let Some(kept) = self.kept.get_mut(server) {
            if kept.text.len() + line.len() < MAX_KEPT_BYTES {
                kept.text.push_str(&line);
                kept.text.push('\n');
            } else {
                kept.full = true;
            }
            return Ok(());
        }
        let name = &self.job.targets[server].name;
        let space = " ".repeat(self.name_width.saturating_sub(name.width()));
        let colour = NAME_COLOURS[server % NAME_COLOURS.len()];
        let label = |colours: bool| {
            if colours {
                format!("\u{1b}[{colour}m{name}{space} |\u{1b}[0m")
            } else {
                format!("{name}{space} |")
            }
        };
        match stream {
            Stream::Output => {
                write_labelled(&mut self.out, &label(self.colour_out), &line)
            }
            Stream::Error => {
                // What the server said first also shows first.
                self.out.flush()?;
                write_labelled(&mut self.errors, &label(self.colour_errors), &line)
            }
        }
    }

    pub(super) fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }

    /// Write what was kept: each different output once, under the names of the
    /// servers that gave it, in the order the servers were named.
    pub(super) fn finish(&mut self, ended: &[Ended]) -> io::Result<()> {
        let mut groups = BTreeMap::<(&str, bool, String), Vec<usize>>::new();
        for (server, kept) in self.kept.iter().enumerate() {
            let how = describe(&ended[server]).unwrap_or_default();
            groups
                .entry((&kept.text, kept.full, how))
                .or_default()
                .push(server);
        }
        let mut groups = groups.into_iter().collect::<Vec<_>>();
        groups.sort_by_key(|(_, servers)| servers.first().copied());
        for (index, ((text, full, how), servers)) in groups.into_iter().enumerate() {
            if index > 0 {
                writeln!(self.out)?;
            }
            let names = servers
                .iter()
                .map(|server| self.job.targets[*server].name.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let (bold, plain) = if self.colour_out {
                ("\u{1b}[1m", "\u{1b}[0m")
            } else {
                ("", "")
            };
            let how = if how.is_empty() {
                how
            } else {
                format!(" ({how})")
            };
            writeln!(
                self.out,
                "{bold}{names}{how}{}{plain}",
                if text.is_empty() { ": no output" } else { ":" }
            )?;
            self.out.write_all(text.as_bytes())?;
            if full {
                writeln!(self.out, "(the rest of the output was too long to keep)")?;
            }
        }
        self.out.flush()
    }
}

fn write_labelled(writer: &mut impl Write, label: &str, line: &str) -> io::Result<()> {
    if line.is_empty() {
        writeln!(writer, "{label}")
    } else {
        writeln!(writer, "{label} {line}")
    }
}

/// How a server ended, unless its command succeeded.
fn describe(ended: &Ended) -> Option<String> {
    match ended {
        Ended::Status(status) if status.success() => None,
        Ended::Status(status) => Some(match status.code() {
            // OpenSSH's own failures, such as no route or no accepted key.
            Some(255) => "no connection".to_owned(),
            Some(code) => format!("exit status {code}"),
            None => "ended by a signal".to_owned(),
        }),
        Ended::NotStarted => Some("ssh could not be started".to_owned()),
        Ended::Skipped => Some("not started".to_owned()),
        Ended::Stopped => Some("stopped".to_owned()),
    }
}

/// One sentence on the whole run, and what to do about servers that could not be
/// reached.
pub(super) fn summary(job: &Job, ended: &[Ended]) -> String {
    let count = |number: usize| match number {
        1 => "1 server".to_owned(),
        _ => format!("{number} servers"),
    };
    let problems = job
        .targets
        .iter()
        .zip(ended)
        .filter_map(|(target, ended)| {
            describe(ended).map(|how| format!("{} ({how})", target.name))
        })
        .collect::<Vec<_>>();
    if problems.is_empty() {
        return format!("Done on {}.", count(ended.len()));
    }
    let mut text = format!(
        "failed on {} of {}: {}",
        problems.len(),
        count(ended.len()),
        targets::shown(&problems.iter().map(String::as_str).collect::<Vec<_>>())
    );
    let refused = |ended: &Ended| matches!(ended, Ended::Status(status) if status.code() == Some(255));
    if ended.iter().any(refused) {
        text.push_str(
            "\nA command for a list or a tag cannot ask for a password, a passphrase or a new host key. Open such a server once by its name, or load its key with ssh-add.",
        );
    }
    text
}

/// The same for a run the person stopped. The keys that stop it reach every
/// client, so how each one ended says nothing about its server.
pub(super) fn stopped_summary(ended: &[Ended]) -> String {
    let finished = ended.iter().filter(|ended| ended.succeeded()).count();
    format!(
        "Stopped. {finished} of {} servers had finished.",
        ended.len()
    )
}

/// The text of one line without anything that could move the cursor, rename the
/// window or write over what another server said. Of a line that redraws itself,
/// such as a progress bar, the last state is kept.
pub(super) fn visible_line(bytes: &[u8]) -> Cow<'_, str> {
    let end = bytes
        .iter()
        .rposition(|byte| !matches!(byte, b'\n' | b'\r'))
        .map_or(0, |last| last + 1);
    let bytes = &bytes[..end];
    let start = bytes
        .iter()
        .rposition(|byte| *byte == b'\r')
        .map_or(0, |last| last + 1);
    let text = String::from_utf8_lossy(&bytes[start..]);
    if !text.chars().any(hides) {
        return text;
    }
    let mut shown = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\u{1b}' => skip_escape(&mut characters),
            '\u{9b}' => skip_control_sequence(&mut characters),
            _ if hides(character) => {}
            _ => shown.push(character),
        }
    }
    Cow::Owned(shown)
}

/// Control characters, and the marks that reorder the text around them.
fn hides(character: char) -> bool {
    (character.is_control() && character != '\t')
        || matches!(
            character,
            '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        )
}

type Characters<'a> = std::iter::Peekable<std::str::Chars<'a>>;

fn skip_escape(characters: &mut Characters<'_>) {
    match characters.next() {
        Some('[') => skip_control_sequence(characters),
        // A string, such as a window title, runs to its end mark.
        Some(']' | 'P' | 'X' | '^' | '_') => {
            while let Some(character) = characters.next() {
                if matches!(character, '\u{7}' | '\u{9c}') {
                    return;
                }
                if character == '\u{1b}' {
                    characters.next_if_eq(&'\\');
                    return;
                }
            }
        }
        // `ESC ( B` and the like have one more character.
        Some(' '..='/') => {
            characters.next();
        }
        _ => {}
    }
}

fn skip_control_sequence(characters: &mut Characters<'_>) {
    while characters
        .next_if(|character| matches!(character, ' '..='?'))
        .is_some()
    {}
    characters.next_if(|character| matches!(character, '@'..='~'));
}
