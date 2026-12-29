//! Exports are written by strangers, so any text must be read and drawn
//! without failing and without reaching the terminal as a control sequence.

use proptest::prelude::*;
use serde_json::json;

use crate::formats::{self, Record};
use crate::model::{Chat, Message, Source, Speaker};
use crate::screen::layout::{Layout, Row};
use crate::{export, html};

fn harmless(text: &str) -> bool {
    !text
        .chars()
        .any(|c| c.is_control() && c != '\n' && c != '\t')
}

proptest! {
    #[test]
    fn any_markup_becomes_text(markup in ".{0,400}") {
        let _ = html::text(&markup);
    }

    #[test]
    fn any_record_is_read_without_failing(
        id in "[a-z0-9-]{0,12}",
        role in "(user|assistant|tool|.{0,8})",
        text in ".{0,200}",
        parent in "(root|a|b|.{0,4})",
    ) {
        let chatgpt = json!({
            "id": id,
            "current_node": "a",
            "mapping": {"a": {"parent": parent, "message": {
                "author": {"role": role},
                "content": {"content_type": "text", "parts": [text]},
            }}},
        });
        let claude = json!({"uuid": id, "chat_messages": [{"sender": role, "text": text}]});
        let gemini = json!({"header": "Gemini", "title": text, "titleUrl": parent});
        for value in [chatgpt, claude, gemini] {
            if let Record::Chat(chat) = formats::read(&value) {
                prop_assert!(!chat.messages.is_empty());
                prop_assert_eq!(chat.id().len(), 16);
            }
        }
    }

    #[test]
    fn what_is_shown_or_written_holds_no_control_characters(
        title in ".{0,80}",
        text in "(.|\\PC|[\u{0}-\u{1f}\u{7f}-\u{9f}]){0,300}",
        columns in 0_usize..100,
    ) {
        let messages = Message::new(Speaker::You, &text, None).into_iter().collect();
        let chat = Chat::new(Source::Claude, "a", &title, messages);
        for row in Layout::new(&chat, columns).rows {
            if let Row::Text(line) = row {
                prop_assert!(harmless(&line) && !line.contains(['\n', '\t']));
            }
        }
        prop_assert!(harmless(&export::markdown(&chat, false)));
        prop_assert!(!export::file_stem(&chat.title).contains(['/', '\\', '.']));
    }
}
