//! Reading one record of an export.
//!
//! Each service is told apart by the shape of its records, not by the name of
//! the file:
//!
//! * ChatGPT: a `mapping` of message nodes, a tree with a current leaf.
//! * Claude: `chat_messages`, in order.
//! * Gemini: one Google activity entry per prompt, with no conversation of its
//!   own, so [`conversations`] groups them.
//!
//! Only what a person and the assistant said to each other is kept. Tool calls,
//! their results and hidden instructions are left out.

use std::collections::{BTreeMap, HashSet};

use serde_json::Value;

use crate::model::{Chat, Message, Source, Speaker};
use crate::{html, time_text};

/// Most nodes followed from the current leaf of a ChatGPT tree.
const MAX_DEPTH: usize = 100_000;

#[derive(Debug)]
pub enum Record {
    Chat(Chat),
    Exchange(Exchange),
    /// Not a chat: feedback notes, settings and the like.
    Other,
}

/// One Gemini prompt and its reply.
#[derive(Debug)]
pub struct Exchange {
    pub conversation: Option<String>,
    pub time: Option<i64>,
    pub prompt: String,
    pub reply: String,
}

fn string<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn list<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub fn read(value: &Value) -> Record {
    if value.get("mapping").is_some_and(Value::is_object) {
        chatgpt(value)
    } else if value.get("chat_messages").is_some_and(Value::is_array) {
        claude(value)
    } else if is_gemini(value) {
        gemini(value)
    } else {
        Record::Other
    }
}

fn chat(source: Source, id: Option<&str>, title: &str, messages: Vec<Message>) -> Record {
    match id {
        Some(id) if !id.is_empty() && !messages.is_empty() => {
            Record::Chat(Chat::new(source, id, title, messages))
        }
        _ => Record::Other,
    }
}

fn seconds(value: &Value, key: &str) -> Option<i64> {
    let at = value.get(key).and_then(Value::as_f64)?;
    // A time outside this range is not a date, and the cast stays exact.
    (0.0..=4e10).contains(&at).then_some(at as i64)
}

fn chatgpt(value: &Value) -> Record {
    let Some(mapping) = value.get("mapping").and_then(Value::as_object) else {
        return Record::Other;
    };
    let mut node = string(value, "current_node")
        .filter(|id| mapping.contains_key(*id))
        .or_else(|| latest_leaf(mapping));
    let mut seen = HashSet::new();
    let mut messages = Vec::new();
    // From the leaf to the root, which is the branch the person last saw.
    while let Some(id) = node {
        if !seen.insert(id) || seen.len() > MAX_DEPTH {
            break;
        }
        let Some(entry) = mapping.get(id) else {
            break;
        };
        messages.extend(entry.get("message").and_then(chatgpt_message));
        node = string(entry, "parent");
    }
    messages.reverse();
    let id = string(value, "conversation_id").or_else(|| string(value, "id"));
    let title = string(value, "title").unwrap_or_default();
    chat(Source::ChatGpt, id, title, messages)
}

fn latest_leaf(mapping: &serde_json::Map<String, Value>) -> Option<&str> {
    mapping
        .iter()
        .filter(|(_, node)| list(node, "children").is_empty())
        .max_by_key(|(_, node)| {
            node.get("message")
                .and_then(|message| seconds(message, "create_time"))
        })
        .map(|(id, _)| id.as_str())
}

fn chatgpt_message(message: &Value) -> Option<Message> {
    let speaker = match string(message.get("author")?, "role")? {
        "user" => Speaker::You,
        "assistant" => Speaker::Assistant,
        _ => return None,
    };
    let hidden = message.get("weight").and_then(Value::as_f64) == Some(0.0)
        || message
            .pointer("/metadata/is_visually_hidden_from_conversation")
            .and_then(Value::as_bool)
            == Some(true);
    // A message to a tool is a call, not something said to the person.
    let to_tool = string(message, "recipient").is_some_and(|to| to != "all");
    let content = message.get("content")?;
    let internal = matches!(
        string(content, "content_type"),
        Some(
            "thoughts"
                | "reasoning_recap"
                | "user_editable_context"
                | "model_editable_context"
        )
    );
    if hidden || to_tool || internal {
        return None;
    }
    let parts: Vec<&str> = list(content, "parts")
        .iter()
        .map(|part| part.as_str().unwrap_or("[attachment]"))
        .collect();
    let text = if parts.is_empty() {
        string(content, "text").unwrap_or_default().to_owned()
    } else {
        parts.join("\n\n")
    };
    Message::new(speaker, &text, seconds(message, "create_time"))
}

fn claude(value: &Value) -> Record {
    let messages = list(value, "chat_messages")
        .iter()
        .filter_map(claude_message)
        .collect();
    let title = string(value, "name").unwrap_or_default();
    chat(Source::Claude, string(value, "uuid"), title, messages)
}

fn claude_message(message: &Value) -> Option<Message> {
    let speaker = if string(message, "sender") == Some("human") {
        Speaker::You
    } else {
        Speaker::Assistant
    };
    let mut parts: Vec<String> = list(message, "content")
        .iter()
        .filter(|block| string(block, "type") == Some("text"))
        .filter_map(|block| string(block, "text"))
        .map(str::to_owned)
        .collect();
    if parts.is_empty() {
        parts.extend(string(message, "text").map(str::to_owned));
    }
    // Exports name attached files but do not hold them.
    let attached = list(message, "attachments")
        .iter()
        .chain(list(message, "files"))
        .filter_map(|file| string(file, "file_name"))
        .filter(|name| !name.is_empty());
    for name in attached {
        parts.push(format!("[file: {name}]"));
    }
    let time = string(message, "created_at").and_then(time_text::parse);
    Message::new(speaker, &parts.join("\n\n"), time)
}

fn is_gemini(value: &Value) -> bool {
    string(value, "header").is_some_and(|header| header.contains("Gemini"))
        || list(value, "products")
            .iter()
            .filter_map(Value::as_str)
            .any(|product| product.contains("Gemini"))
}

fn gemini(value: &Value) -> Record {
    let title = string(value, "title").unwrap_or_default();
    let asked = title.strip_prefix("Prompted ");
    let mut reply = list(value, "safeHtmlItem")
        .iter()
        .filter_map(|item| string(item, "html"))
        .map(html::text)
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut prompt = asked.unwrap_or(title).to_owned();
    for detail in list(value, "details") {
        match (string(detail, "name"), string(detail, "value")) {
            (Some("Request"), Some(text)) => prompt = text.to_owned(),
            (Some("Response"), Some(text)) => reply = text.to_owned(),
            _ => {}
        }
    }
    // Without a reply only the English wording tells a prompt from the other
    // notes Google keeps.
    if asked.is_none() && reply.is_empty() {
        return Record::Other;
    }
    Record::Exchange(Exchange {
        conversation: string(value, "titleUrl").and_then(conversation_of),
        time: string(value, "time").and_then(time_text::parse),
        prompt,
        reply,
    })
}

/// The conversation named at the end of a `…/app/<id>` link.
fn conversation_of(url: &str) -> Option<String> {
    let tail = url.split_once("/app/")?.1;
    let tail = tail.strip_prefix("c/").unwrap_or(tail);
    let id: String = tail
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    (!id.is_empty()).then_some(id)
}

/// Group Gemini exchanges into chats: by conversation where the export names
/// one, and otherwise by day.
pub fn conversations(mut exchanges: Vec<Exchange>) -> Vec<Chat> {
    exchanges.sort_by_key(|exchange| exchange.time);
    let mut grouped: BTreeMap<(String, bool), Vec<Exchange>> = BTreeMap::new();
    for exchange in exchanges {
        let key = match &exchange.conversation {
            Some(id) => (id.clone(), true),
            None => (time_text::date(exchange.time), false),
        };
        grouped.entry(key).or_default().push(exchange);
    }
    grouped
        .into_iter()
        .filter_map(|((key, named), exchanges)| {
            let mut messages = Vec::new();
            for exchange in exchanges {
                messages.extend(Message::new(
                    Speaker::You,
                    &exchange.prompt,
                    exchange.time,
                ));
                messages.extend(Message::new(
                    Speaker::Assistant,
                    &exchange.reply,
                    exchange.time,
                ));
            }
            let (id, title) = if named {
                (key, String::new())
            } else {
                (format!("day {key}"), format!("Gemini prompts of {key}"))
            };
            match chat(Source::Gemini, Some(&id), &title, messages) {
                Record::Chat(chat) => Some(chat),
                _ => None,
            }
        })
        .collect()
}
