//! Questions an extension asks the person, which the application shows inside
//! its window with an Allow and a Deny button.
//!
//! An extension implements [`DecisionProvider`] to *offer* questions. The
//! application decides when to watch, runs the watching on its own worker
//! thread, draws the cards and takes the answers. An extension never draws,
//! reads input or touches a window.
//!
//! The text of a card usually comes from another program, so it is untrusted:
//! [`DecisionCard`] bounds it when it is built and writes every character that
//! could hide or reorder words as its code point, so the person reads exactly
//! what they are asked to approve.

use std::time::Duration;

use automexia_text::is_forbidden_in_shown_text;

/// Most cards a provider may have waiting at once. More are not shown until
/// earlier ones are answered.
pub const MAX_DECISION_CARDS: usize = 32;
/// Longest title, in characters.
pub const MAX_DECISION_TITLE_CHARS: usize = 120;
/// Longest body (the command, plan or file list), in bytes.
pub const MAX_DECISION_BODY_BYTES: usize = 16 * 1024;
/// Longest context line or warning, in characters.
pub const MAX_DECISION_NOTE_CHARS: usize = 320;

/// The person's answer to a card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecisionAnswer {
    Allow,
    Deny,
}

/// One question waiting for an answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecisionCard {
    id: u64,
    route_id: Option<usize>,
    title: String,
    body: String,
    body_cut: bool,
    context: Option<String>,
    warning: Option<String>,
}

impl DecisionCard {
    /// A card known to its provider as `id`. The title is one line; the body
    /// keeps its line breaks. Text beyond the limits is cut, and
    /// [`body_is_cut`](Self::body_is_cut) says so.
    pub fn new(id: u64, title: &str, body: &str) -> Self {
        let (body, body_cut) = shown_body(body);
        Self {
            id,
            route_id: None,
            title: shown_line(title, MAX_DECISION_TITLE_CHARS),
            body,
            body_cut,
            context: None,
            warning: None,
        }
    }

    /// The pane of this application that asks, if it is one of its panes.
    #[must_use]
    pub fn in_pane(mut self, route_id: usize) -> Self {
        self.route_id = Some(route_id);
        self
    }

    /// Where the question comes from, such as the folder.
    #[must_use]
    pub fn with_context(mut self, context: &str) -> Self {
        self.context = note(context);
        self
    }

    /// Why the person should look twice.
    #[must_use]
    pub fn with_warning(mut self, warning: &str) -> Self {
        self.warning = note(warning);
        self
    }

    /// Say that the provider itself already left part of the body out.
    #[must_use]
    pub fn with_cut_body(mut self) -> Self {
        self.body_cut = true;
        self
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn route_id(&self) -> Option<usize> {
        self.route_id
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn body(&self) -> &str {
        &self.body
    }

    pub fn body_is_cut(&self) -> bool {
        self.body_cut
    }

    pub fn context(&self) -> Option<&str> {
        self.context.as_deref()
    }

    pub fn warning(&self) -> Option<&str> {
        self.warning.as_deref()
    }
}

/// What the application watches for one extension while it runs.
///
/// One session lives on one worker thread of the application, which calls
/// [`poll`](Self::poll) again after [`poll_after`](Self::poll_after) or when an
/// answer arrives. The calls may read and write files; they never run on the
/// event loop.
pub trait DecisionSession {
    /// Advance, and return every waiting card when the set changed.
    fn poll(&mut self) -> Option<Vec<DecisionCard>>;

    /// The longest the application may wait before the next poll.
    fn poll_after(&self) -> Duration;

    /// The person answered the card with this `id`. A card that is gone, or
    /// that belongs to an earlier session, is ignored.
    fn answer(&mut self, id: u64, answer: DecisionAnswer);

    /// Stop watching and hand every waiting question back to whoever asked.
    fn close(&mut self);
}

/// An extension that asks the person questions.
pub trait DecisionProvider: Send + Sync {
    /// Whether the person turned on what this provider asks about. Read from
    /// memory; it may be called from the event loop.
    fn wanted(&self) -> bool;

    /// Start watching. Called on the application's worker thread.
    fn open(&self) -> Box<dyn DecisionSession>;
}

/// `text` as one visible line of at most `limit` characters.
fn shown_line(text: &str, limit: usize) -> String {
    let mut line = String::new();
    let mut count = 0;
    for character in text.chars() {
        if count >= limit {
            line.push('…');
            break;
        }
        let before = line.len();
        match character {
            '\n' | '\r' | '\t' => line.push(' '),
            other => push_visible(&mut line, other),
        }
        count += line[before..].chars().count();
    }
    line
}

fn note(text: &str) -> Option<String> {
    let line = shown_line(text, MAX_DECISION_NOTE_CHARS);
    (!line.trim().is_empty()).then_some(line)
}

/// The body with line breaks kept, tabs widened and hidden characters shown,
/// and whether anything was cut.
fn shown_body(text: &str) -> (String, bool) {
    let mut body = String::new();
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        if body.len() >= MAX_DECISION_BODY_BYTES {
            return (body, true);
        }
        match character {
            '\n' => body.push('\n'),
            // A Windows line ending is one break; a lone carriage return would
            // hide the start of the line on a terminal, so it is shown.
            '\r' if characters.peek() == Some(&'\n') => {}
            '\t' => body.push_str("    "),
            other => push_visible(&mut body, other),
        }
    }
    (body, false)
}

fn push_visible(out: &mut String, character: char) {
    if character.is_control() || is_forbidden_in_shown_text(character) {
        out.push_str("<U+");
        let code = u32::from(character);
        out.push_str(&format!("{code:04X}>"));
    } else {
        out.push(character);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_card_keeps_lines_and_shows_what_could_hide_words() {
        let card = DecisionCard::new(
            7,
            "Agent wants to\nrun \u{202E}this",
            "echo one\r\n\trm -rf build\u{200B}\rtrue\u{1b}[2K",
        );
        assert_eq!(card.title(), "Agent wants to run <U+202E>this");
        assert_eq!(
            card.body(),
            "echo one\n    rm -rf build<U+200B><U+000D>true<U+001B>[2K"
        );
        assert!(!card.body_is_cut());
        assert_eq!(card.id(), 7);
        assert_eq!(card.route_id(), None);
    }

    #[test]
    fn text_is_bounded_and_a_cut_body_says_so() {
        let card = DecisionCard::new(
            1,
            &"t".repeat(MAX_DECISION_TITLE_CHARS + 10),
            &"é".repeat(MAX_DECISION_BODY_BYTES),
        )
        .with_context(&"c".repeat(MAX_DECISION_NOTE_CHARS * 2))
        .with_warning("   ");
        assert_eq!(card.title().chars().count(), MAX_DECISION_TITLE_CHARS + 1);
        assert!(card.body().len() <= MAX_DECISION_BODY_BYTES + 1);
        assert!(card.body_is_cut());
        assert_eq!(
            card.context().unwrap().chars().count(),
            MAX_DECISION_NOTE_CHARS + 1
        );
        assert_eq!(card.warning(), None, "an empty note is no note");
        assert_eq!(card.clone().in_pane(3).route_id(), Some(3));
        assert!(DecisionCard::new(2, "t", "b").with_cut_body().body_is_cut());
    }
}
