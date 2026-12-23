//! The screens where a review is written and sent.

use automexia_git_screen::screen::view::{line, Line, Style};
use automexia_git_screen::text::width;

use crate::pull::PullRequest;
use crate::submit::Decision;

use super::content::{self, plural, wrap};
use super::model::{Model, Target, Writing};

/// `text` cut into rows of at most `room` columns that keep every character,
/// after a space where there is one.
pub fn rows_of(text: &str, room: usize) -> Vec<&str> {
    let mut rows = Vec::new();
    let mut rest = text;
    while width(rest) > room {
        let (mut end, mut space) = (0, None);
        for (at, character) in rest.char_indices() {
            let next = at + character.len_utf8();
            if width(rest.get(..next).unwrap_or(rest)) > room {
                break;
            }
            end = next;
            if character == ' ' {
                space = Some(end);
            }
        }
        // A character wider than the row still takes one row.
        let first = rest.chars().next().map_or(0, char::len_utf8);
        let (row, after) = rest.split_at(space.unwrap_or(end).max(first));
        rows.push(row);
        rest = after;
    }
    rows.push(rest);
    rows
}

/// The editor, and where its cursor is within the returned lines.
pub fn writing(
    writing: &Writing,
    columns: usize,
    rows: usize,
) -> (Vec<Line>, (usize, usize)) {
    let mut lines = match &writing.target {
        Target::Line(on) => vec![
            line(Style::Title, format!("Comment on {}:{}", on.path, on.line)),
            line(Style::Dim, on.text.clone()),
        ],
        Target::Summary => vec![line(Style::Title, "Summary of your review")],
        Target::Decision => vec![
            line(Style::Title, "A decision to keep with the code"),
            line(Style::Dim, "First line: what was decided. Then why."),
        ],
        Target::Reply { to, .. } => {
            vec![line(Style::Title, format!("Reply to {to}"))]
        }
        Target::Trial => vec![
            line(Style::Title, "The command that tries this change"),
            line(Style::Dim, "One program, such as: cargo test"),
        ],
    };
    lines.push(Line::new());
    // The cursor needs a column after the last character.
    let room = columns.saturating_sub(1).max(1);
    let (paragraph, mut column) = writing.area.position();
    let mut text = Vec::new();
    let mut cursor = (0, 0);
    for (index, words) in writing.area.text.split('\n').enumerate() {
        let cut = rows_of(words, room);
        let last = cut.len() - 1;
        let mut here = index == paragraph;
        for (at, row) in cut.into_iter().enumerate() {
            let length = row.chars().count();
            if here && (column < length || at == last) {
                let before: String = row.chars().take(column).collect();
                cursor = (width(&before), text.len());
                here = false;
            } else if here {
                column -= length;
            }
            text.push(line(Style::Plain, row));
        }
    }
    let height = rows.saturating_sub(lines.len()).max(1);
    let first = (cursor.1 + 1).saturating_sub(height);
    let top = lines.len();
    lines.extend(text.into_iter().skip(first).take(height));
    (lines, (cursor.0, top + cursor.1 - first))
}

/// What is about to be sent, scrolled so the cursor shows.
pub fn submit(
    model: &Model,
    pull: &PullRequest,
    columns: usize,
    rows: usize,
) -> Vec<Line> {
    let draft = model.draft().cloned().unwrap_or_default();
    let unviewed: Vec<&str> = pull
        .files
        .iter()
        .enumerate()
        .filter(|(index, _)| !model.is_viewed(*index))
        .map(|(_, file)| file.path.as_str())
        .collect();
    let mut lines = vec![
        line(Style::Title, "Your review"),
        line(
            Style::Plain,
            format!(
                "{} on lines · {} of {} viewed",
                plural(draft.remarks.len() as u64, "comment"),
                pull.files.len() - unviewed.len(),
                plural(pull.files.len() as u64, "file"),
            ),
        ),
    ];
    // They go out under your name, so they are pointed out before that.
    let drafted = draft
        .remarks
        .iter()
        .filter(|one| one.drafted_by().is_some());
    let drafted = drafted.count();
    if drafted > 0 {
        let many = plural(drafted as u64, "comment");
        let said = format!("{many} drafted by an app: read before sending.");
        lines.push(line(Style::Warning, said));
    }
    if let Some(tried) = model.tried_here().and_then(|tried| tried.line()) {
        lines.push(tried);
    }
    lines.push(Line::new());
    let mut chosen = 0;
    let row_of = |lines: &mut Vec<Line>, row: usize, text: String| {
        let selected = row == model.submit_row;
        let (pointer, style) = if selected {
            ("▸ ", Style::Selected)
        } else {
            ("  ", Style::Plain)
        };
        lines.push(line(style, format!("{pointer}{text}")));
        selected.then_some(lines.len() - 1)
    };
    for (row, decision) in Decision::ALL.iter().enumerate() {
        chosen = row_of(&mut lines, row, decision.label().to_owned()).unwrap_or(chosen);
    }
    lines.push(Line::new());
    lines.push(line(Style::Title, "Summary (e writes it)"));
    if draft.summary.is_empty() {
        lines.push(line(Style::Dim, "  none"));
    }
    for paragraph in draft.summary.lines() {
        let shown = wrap(paragraph, columns.saturating_sub(2));
        lines.extend(
            shown
                .into_iter()
                .map(|one| line(Style::Plain, format!("  {one}"))),
        );
    }
    if !draft.remarks.is_empty() {
        lines.push(Line::new());
        lines.push(line(Style::Title, "Comments"));
    }
    for (at, remark) in draft.remarks.iter().enumerate() {
        let gone = if content::has_line(pull, &remark.on) {
            ""
        } else {
            "(line gone) "
        };
        let by = remark
            .drafted_by()
            .map_or_else(String::new, |by| format!("({by}) "));
        let words = remark.body.lines().next().unwrap_or_default();
        let text = format!("{}:{}  {gone}{by}{words}", remark.on.path, remark.on.line);
        let row = Decision::ALL.len() + at;
        chosen = row_of(&mut lines, row, text).unwrap_or(chosen);
    }
    if !unviewed.is_empty() {
        lines.push(Line::new());
        lines.push(line(Style::Warning, "Not viewed yet"));
        lines.extend(
            unviewed
                .into_iter()
                .map(|path| line(Style::Dim, format!("  {path}"))),
        );
    }
    // From the top while the cursor fits, so that the heading stays.
    let skip = (chosen + 2).saturating_sub(rows);
    lines.into_iter().skip(skip).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_keep_every_character_and_break_after_spaces() {
        assert_eq!(rows_of("one two three", 8), ["one two ", "three"]);
        assert_eq!(rows_of("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(rows_of("", 4), [""]);
        assert_eq!(rows_of("界界", 1), ["界", "界", ""]);
    }
}
