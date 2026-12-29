//! Drawing the model. Every state has a symbol or a word as well as a colour.

use automexia_git_screen::screen::view::{Frame, Line, Style};
use automexia_git_screen::text::{fit, printable, width};

use crate::model::{Message, Speaker};
use crate::screen::layout::{Layout, Row, GUTTER};
use crate::screen::model::{Model, Open};
use crate::store::Summary;
use crate::time_text;

/// Header, two rules, notice and keys.
const CHROME_ROWS: usize = 5;

fn line(style: Style, text: impl Into<String>) -> Line {
    vec![(style, text.into())]
}

/// Cut a line's parts to the width of the pane.
fn cut(parts: Line, columns: usize) -> Line {
    let mut used = 0;
    let mut kept = Line::new();
    for (style, text) in parts {
        if used >= columns {
            break;
        }
        let text = fit(&text, columns - used);
        used += width(&text);
        kept.push((style, text));
    }
    kept
}

fn rule(columns: usize) -> Line {
    line(Style::Dim, "─".repeat(columns))
}

fn header(model: &Model) -> Line {
    match &model.open {
        Some(open) => vec![
            (
                Style::Title,
                format!("{}  ", printable(open.chat.title.as_bytes())),
            ),
            (
                Style::Dim,
                format!(
                    "{} · message {} of {} · {} marked",
                    open.chat.source.name(),
                    open.current + 1,
                    open.chat.messages.len(),
                    open.chat.marked(),
                ),
            ),
        ],
        None => {
            let mut parts = vec![(Style::Title, "Chats  ".to_owned())];
            let count = model.chats.len();
            parts.push((Style::Plain, format!("{count} shown")));
            if !model.filter.is_empty() {
                let words = printable(model.filter.as_bytes());
                parts.push((Style::Warning, format!("  matching \"{words}\"")));
            }
            parts
        }
    }
}

fn keys(model: &Model) -> &'static str {
    if model.typing.is_some() {
        "Enter search · Esc cancel"
    } else if model.confirming {
        "y remove · any other key keeps it"
    } else if model.open.is_some() {
        "↑↓ message · PgUp/PgDn scroll · space mark · e export · Esc back · q quit"
    } else {
        "↑↓ choose · Enter read · / search · d remove · q quit"
    }
}

fn notice(model: &Model) -> Line {
    if let Some(written) = &model.typing {
        return line(
            Style::Plain,
            format!("Search: {}", printable(written.as_bytes())),
        );
    }
    if model.confirming {
        let title = model
            .chats
            .get(model.selected)
            .map(|chat| printable(chat.title.as_bytes()))
            .unwrap_or_default();
        return line(Style::Warning, format!("Remove \"{title}\" and its marks?"));
    }
    match &model.notice {
        Some(notice) if notice.error => line(Style::Error, notice.text.clone()),
        Some(notice) => line(Style::Plain, notice.text.clone()),
        None => Line::new(),
    }
}

fn entry(chat: &Summary, chosen: bool) -> Line {
    let style = if chosen {
        Style::Selected
    } else {
        Style::Plain
    };
    let marked = match chat.marked {
        0 => String::new(),
        count => format!("  ● {count}"),
    };
    vec![
        (style, if chosen { "▸ " } else { "  " }.to_owned()),
        (
            style,
            format!(
                "{}  {:7}  {}",
                time_text::date(chat.updated),
                chat.source.name(),
                printable(chat.title.as_bytes()),
            ),
        ),
        (Style::Warning, marked),
    ]
}

fn list(model: &mut Model, rows: usize) -> Vec<Line> {
    // Keep the chosen chat in view.
    if model.selected < model.top {
        model.top = model.selected;
    } else if model.selected >= model.top + rows {
        model.top = model.selected + 1 - rows;
    }
    if model.chats.is_empty() {
        let hint = if model.filter.is_empty() {
            "No saved chats yet. Run: automexia chat import <export file>"
        } else {
            "No chat holds all these words. Esc shows every chat."
        };
        return vec![line(Style::Dim, hint)];
    }
    model
        .chats
        .iter()
        .enumerate()
        .skip(model.top)
        .take(rows)
        .map(|(index, chat)| entry(chat, index == model.selected))
        .collect()
}

fn speaker(open: &Open, number: usize, message: &Message) -> Line {
    let current = open.current == number;
    let name = match message.speaker {
        Speaker::You => "You",
        Speaker::Assistant => open.chat.source.name(),
    };
    let mut text = name.to_owned();
    if let Some(at) = time_text::date_time(message.time) {
        text.push_str(&format!(" · {at}"));
    }
    if message.marked {
        text.push_str(" · marked");
    }
    let mark = if message.marked { "● " } else { "  " };
    let style = if current {
        Style::Selected
    } else {
        Style::Title
    };
    vec![(Style::Warning, mark.to_owned()), (style, text)]
}

fn chat(open: &Open, rows: usize) -> Vec<Line> {
    open.layout
        .rows
        .iter()
        .skip(open.scroll)
        .take(rows)
        .map(|row| match row {
            Row::Speaker(number) => open
                .chat
                .messages
                .get(*number)
                .map(|message| speaker(open, *number, message))
                .unwrap_or_default(),
            Row::Text(text) => vec![
                (Style::Plain, " ".repeat(GUTTER)),
                (Style::Plain, text.clone()),
            ],
            Row::Gap => Line::new(),
        })
        .collect()
}

pub fn render(model: &mut Model, columns: usize, rows: usize) -> Frame {
    let body_rows = rows.saturating_sub(CHROME_ROWS).max(1);
    model.page = body_rows;
    if let Some(open) = &mut model.open {
        // A new width moves every line, and a shorter pane can hide the choice.
        let narrowed = open.layout.width != columns;
        if narrowed {
            open.layout = Layout::new(&open.chat, columns);
        }
        if narrowed || !open.visible(body_rows) {
            open.select(open.current, body_rows);
        }
    }
    let mut body = match &model.open {
        Some(open) => chat(open, body_rows),
        None => list(model, body_rows),
    };
    body.resize_with(body_rows, Line::new);
    let mut lines = vec![header(model), rule(columns)];
    lines.append(&mut body);
    lines.push(rule(columns));
    lines.push(notice(model));
    lines.push(line(Style::Dim, keys(model)));
    lines.truncate(rows);
    let cursor = model.typing.as_ref().map(|written| {
        let column = width("Search: ") + width(&printable(written.as_bytes()));
        let row = lines.len().saturating_sub(2);
        (
            u16::try_from(column.min(columns.saturating_sub(1))).unwrap_or(0),
            u16::try_from(row).unwrap_or(0),
        )
    });
    Frame {
        lines: lines.into_iter().map(|parts| cut(parts, columns)).collect(),
        cursor,
    }
}
