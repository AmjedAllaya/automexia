//! Small invented exports and a host for tests.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::command::HostFacts;
use crate::store::Files;

pub fn files() -> Files {
    Files {
        ensure_folder: |folder| {
            std::fs::create_dir_all(folder).map_err(|error| error.to_string())
        },
        read: |path: &Path, limit| {
            let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
            match u64::try_from(bytes.len()) {
                Ok(size) if size <= limit => Ok(bytes),
                _ => Err("too large".to_owned()),
            }
        },
        write: |path, bytes| {
            std::fs::write(path, bytes).map_err(|error| error.to_string())
        },
    }
}

pub fn host(enabled: fn() -> bool, folder: fn() -> Option<PathBuf>) -> HostFacts {
    HostFacts {
        enabled,
        present_help: str::to_owned,
        folder,
        files: files(),
    }
}

pub fn claude() -> String {
    json!([{
        "uuid": "0f6e1f0a-claude",
        "name": "Release plan",
        "created_at": "2026-12-02T09:00:00Z",
        "chat_messages": [
            {
                "sender": "human",
                "created_at": "2026-12-02T09:00:00Z",
                "content": [{"type": "text", "text": "When do we ship?"}],
                "attachments": [{"file_name": "plan.md"}],
            },
            {
                "sender": "assistant",
                "created_at": "2026-12-02T09:01:00Z",
                "text": "ignored when there are blocks",
                "content": [
                    {"type": "thinking", "thinking": "hidden"},
                    {"type": "text", "text": "On Friday."},
                    {"type": "tool_use", "name": "search", "input": {}},
                ],
            },
        ],
    }])
    .to_string()
}

pub fn chatgpt() -> String {
    // The person edited their question: only the second branch is current.
    json!([{
        "conversation_id": "c-1",
        "title": "Cache bug",
        "current_node": "answer",
        "mapping": {
            "root": {"parent": null, "children": ["system"], "message": null},
            "system": {"parent": "root", "children": ["old", "asked"], "message": {
                "author": {"role": "system"},
                "content": {"content_type": "text", "parts": ["rules"]},
            }},
            "old": {"parent": "system", "children": [], "message": {
                "author": {"role": "user"},
                "content": {"content_type": "text", "parts": ["first wording"]},
            }},
            "asked": {"parent": "system", "children": ["call"], "message": {
                "author": {"role": "user"},
                "create_time": 1_796_000_000.5,
                "content": {"content_type": "multimodal_text",
                            "parts": [{"asset_pointer": "x"}, "Why is it stale?"]},
            }},
            "call": {"parent": "asked", "children": ["tool"], "message": {
                "author": {"role": "assistant"},
                "recipient": "python",
                "content": {"content_type": "code", "text": "print(1)"},
            }},
            "tool": {"parent": "call", "children": ["thought"], "message": {
                "author": {"role": "tool"},
                "content": {"content_type": "execution_output", "text": "1"},
            }},
            "thought": {"parent": "tool", "children": ["answer"], "message": {
                "author": {"role": "assistant"},
                "content": {"content_type": "thoughts", "thoughts": []},
            }},
            "answer": {"parent": "thought", "children": [], "message": {
                "author": {"role": "assistant"},
                "recipient": "all",
                "create_time": 1_796_000_060.0,
                "content": {"content_type": "text", "parts": ["The key lacks the tenant."]},
            }},
        },
    }])
    .to_string()
}

pub fn gemini() -> String {
    json!([
        {
            "header": "Gemini Apps",
            "title": "Gave feedback: Good response",
            "time": "2026-12-01T08:00:00Z",
            "products": ["Gemini Apps"],
        },
        {
            "header": "Gemini Apps",
            "title": "Prompted and then?",
            "titleUrl": "https://gemini.google.com/app/abc123?hl=en",
            "time": "2026-12-01T09:05:00Z",
            "safeHtmlItem": [{"html": "<p>Then <b>test</b> it.</p>"}],
        },
        {
            "header": "Gemini Apps",
            "title": "Prompted How do I roll back?",
            "titleUrl": "https://gemini.google.com/app/abc123",
            "time": "2026-12-01T09:00:00Z",
            "safeHtmlItem": [{"html": "<p>Revert the merge.</p>"}],
        },
        {
            "header": "Gemini Apps",
            "title": "Prompted A question of its own",
            "time": "2026-11-30T10:00:00Z",
        },
    ])
    .to_string()
}
