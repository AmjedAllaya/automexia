//! A saved chat.

use serde::{Deserialize, Serialize};

/// Most bytes kept of one message.
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024;
/// Most messages kept of one chat.
pub const MAX_MESSAGES: usize = 10_000;
/// Most characters kept of a title.
const MAX_TITLE_CHARS: usize = 200;
/// Appended where a message was longer than what is kept.
const CUT: &str = "\n[… cut]";

/// The service a chat was exported from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    ChatGpt,
    Claude,
    Gemini,
    /// An AI app that saved the chat itself, not one of the three.
    Other,
}

impl Source {
    pub const fn name(self) -> &'static str {
        match self {
            Self::ChatGpt => "ChatGPT",
            Self::Claude => "Claude",
            Self::Gemini => "Gemini",
            Self::Other => "AI app",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Speaker {
    You,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub speaker: Speaker,
    pub text: String,
    /// Seconds since 1970, when the export says.
    pub time: Option<i64>,
    #[serde(default)]
    pub marked: bool,
}

impl Message {
    /// A message with its text trimmed and bounded, or `None` when nothing is
    /// left of it.
    pub fn new(speaker: Speaker, text: &str, time: Option<i64>) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        Some(Self {
            speaker,
            text: bounded(text, MAX_MESSAGE_BYTES),
            time,
            marked: false,
        })
    }
}

/// `text` within `limit` bytes, cut between characters.
fn bounded(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut kept = text.get(..end).unwrap_or_default().to_owned();
    kept.push_str(CUT);
    kept
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    pub source: Source,
    /// The service's own identity for the chat.
    pub external_id: String,
    pub title: String,
    pub created: Option<i64>,
    pub updated: Option<i64>,
    /// When this copy was saved.
    pub saved: i64,
    pub messages: Vec<Message>,
}

impl Chat {
    /// A chat with a usable title and a bounded number of messages.
    pub fn new(
        source: Source,
        external_id: &str,
        title: &str,
        mut messages: Vec<Message>,
    ) -> Self {
        messages.truncate(MAX_MESSAGES);
        let chosen = if title.trim().is_empty() {
            messages.first().map_or("", |message| message.text.as_str())
        } else {
            title
        };
        let created = messages.iter().filter_map(|message| message.time).min();
        let updated = messages.iter().filter_map(|message| message.time).max();
        Self {
            source,
            external_id: bounded(external_id, 200),
            title: one_line(chosen),
            created,
            updated,
            saved: 0,
            messages,
        }
    }

    /// The name of this chat in the store and on the command line. It depends
    /// only on the service and its identity for the chat, so importing again
    /// finds the same copy.
    pub fn id(&self) -> String {
        // FNV-1a, which is stable across releases, unlike the standard hasher.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in self
            .source
            .name()
            .bytes()
            .chain([0])
            .chain(self.external_id.bytes())
        {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{hash:016x}")
    }

    pub fn marked(&self) -> usize {
        self.messages
            .iter()
            .filter(|message| message.marked)
            .count()
    }

    /// Whether every word is somewhere in the title or the messages. `words`
    /// are already in lower case.
    pub fn matches(&self, words: &[String]) -> bool {
        let title = self.title.to_lowercase();
        let mut missing: Vec<&String> = words
            .iter()
            .filter(|word| !title.contains(word.as_str()))
            .collect();
        for message in &self.messages {
            if missing.is_empty() {
                break;
            }
            let text = message.text.to_lowercase();
            missing.retain(|word| !text.contains(word.as_str()));
        }
        missing.is_empty()
    }
}

/// The first line of `text`, short enough for a list.
fn one_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("Untitled chat");
    let mut kept: String = line.chars().take(MAX_TITLE_CHARS).collect();
    if line.chars().count() > MAX_TITLE_CHARS {
        kept.push('…');
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str, time: i64) -> Message {
        Message::new(Speaker::You, text, Some(time)).expect("a message")
    }

    #[test]
    fn a_long_message_is_cut_between_characters_and_an_empty_one_dropped() {
        assert!(Message::new(Speaker::You, " \n ", None).is_none());
        let long = "é".repeat(MAX_MESSAGE_BYTES);
        let kept = Message::new(Speaker::You, &long, None).expect("a message");
        assert!(kept.text.ends_with(CUT));
        assert!(kept.text.len() <= MAX_MESSAGE_BYTES + CUT.len());
    }

    #[test]
    fn the_title_falls_back_to_the_first_line_and_times_come_from_messages() {
        let chat = Chat::new(
            Source::Claude,
            "a",
            "  ",
            vec![
                message("\n\nfix the build\nplease", 20),
                message("done", 10),
            ],
        );
        assert_eq!(chat.title, "fix the build");
        assert_eq!((chat.created, chat.updated), (Some(10), Some(20)));
    }

    #[test]
    fn the_id_is_stable_and_tells_services_apart() {
        let claude = Chat::new(Source::Claude, "abc", "t", Vec::new());
        let gemini = Chat::new(Source::Gemini, "abc", "other", Vec::new());
        assert_eq!(
            claude.id(),
            Chat::new(Source::Claude, "abc", "x", Vec::new()).id()
        );
        assert_ne!(claude.id(), gemini.id());
        assert_eq!(claude.id().len(), 16);
    }

    #[test]
    fn every_word_must_be_found_in_the_title_or_some_message() {
        let chat = Chat::new(
            Source::ChatGpt,
            "a",
            "Release plan",
            vec![message("Ship on Friday", 1)],
        );
        let words =
            |text: &str| -> Vec<String> { text.split(' ').map(str::to_owned).collect() };
        assert!(chat.matches(&words("release friday")));
        assert!(!chat.matches(&words("release monday")));
    }
}
