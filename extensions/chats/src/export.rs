//! A saved chat as Markdown, to keep with a project, turn into a ticket or
//! hand to an agent.

use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use crate::model::{Chat, Speaker};
use crate::time_text;

/// Characters that change the order or visibility of the text around them.
fn is_direction_control(character: char) -> bool {
    matches!(
        character,
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
    )
}

/// `text` without anything a terminal would act on. Line breaks and tabs stay.
pub fn safe(text: &str) -> String {
    text.chars()
        .filter(|&c| {
            c == '\n' || c == '\t' || !(c.is_control() || is_direction_control(c))
        })
        .collect()
}

/// The chat, or only its marked messages, as Markdown.
pub fn markdown(chat: &Chat, marked_only: bool) -> String {
    let source = chat.source.name();
    let mut text = format!("# {}\n\n{source} chat", safe(&chat.title));
    if let Some(updated) = time_text::date_time(chat.updated) {
        text.push_str(&format!(", last message {updated}"));
    }
    text.push_str(&format!(", saved {}.", time_text::date(Some(chat.saved))));
    if marked_only {
        text.push_str(" Marked messages only.");
    }
    text.push('\n');
    let messages = chat
        .messages
        .iter()
        .filter(|message| !marked_only || message.marked);
    for message in messages {
        let speaker = match message.speaker {
            Speaker::You => "You",
            Speaker::Assistant => source,
        };
        text.push_str(&format!("\n## {speaker}"));
        if let Some(at) = time_text::date_time(message.time) {
            text.push_str(&format!(" · {at}"));
        }
        text.push_str(&format!("\n\n{}\n", safe(&message.text)));
    }
    text
}

/// A file name made from a title: letters and digits of any language, with
/// dashes between words.
pub fn file_stem(title: &str) -> String {
    let mut stem = String::new();
    for character in title.chars() {
        if stem.len() >= 60 {
            break;
        }
        if character.is_alphanumeric() {
            stem.extend(character.to_lowercase());
        } else if !stem.is_empty() && !stem.ends_with('-') {
            stem.push('-');
        }
    }
    let stem = stem.trim_end_matches('-');
    if stem.is_empty() {
        "chat".to_owned()
    } else {
        format!("chat-{stem}")
    }
}

/// Write `content` to a new file in `folder`. A file already there is never
/// replaced; a number is added instead.
pub fn write_new(folder: &Path, stem: &str, content: &str) -> Result<PathBuf, String> {
    for number in 1..100 {
        let name = if number == 1 {
            format!("{stem}.md")
        } else {
            format!("{stem}-{number}.md")
        };
        let path = folder.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                return file
                    .write_all(content.as_bytes())
                    .map(|()| path)
                    .map_err(|error| format!("the file could not be written: {error}"));
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(format!("{} cannot be made: {error}", path.display()));
            }
        }
    }
    Err(format!(
        "{} already holds too many of these",
        folder.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Message, Source};

    fn chat() -> Chat {
        let mut chat = Chat::new(
            Source::Claude,
            "a",
            "Ship it?\u{1b}[2J",
            vec![
                Message::new(Speaker::You, "Should we ship?", Some(0)).expect("text"),
                Message::new(Speaker::Assistant, "Yes.\u{7}", None).expect("text"),
            ],
        );
        chat.saved = 86_400;
        chat.messages[1].marked = true;
        chat
    }

    #[test]
    fn marked_messages_alone_and_no_control_characters() {
        let all = markdown(&chat(), false);
        assert!(all.starts_with("# Ship it?[2J\n\nClaude chat, last message "));
        assert!(all.contains("## You · 1970-01-01 00:00 UTC\n\nShould we ship?"));
        let marked = markdown(&chat(), true);
        assert!(!marked.contains("Should we ship?"));
        assert!(marked.ends_with("Marked messages only.\n\n## Claude\n\nYes.\n"));
    }

    #[test]
    fn a_file_name_comes_from_the_title_and_nothing_is_replaced() {
        assert_eq!(file_stem("Ship it? / v2.0"), "chat-ship-it-v2-0");
        assert_eq!(file_stem("../.."), "chat");
        assert_eq!(file_stem("Été à Paris"), "chat-été-à-paris");
        let folder = tempfile::tempdir().expect("a folder");
        let first = write_new(folder.path(), "chat-a", "one").expect("written");
        let second = write_new(folder.path(), "chat-a", "two").expect("written");
        assert_eq!(
            second.file_name().and_then(|n| n.to_str()),
            Some("chat-a-2.md")
        );
        assert_eq!(std::fs::read_to_string(first).expect("read"), "one");
    }
}
