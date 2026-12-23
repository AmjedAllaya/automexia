//! The text of a pull request as lines: its brief, and one file's change with
//! the remarks made on it.

use automexia_git_screen::screen::view::{line, Line, Style};
use automexia_git_screen::text::{printable, width};

use crate::pull::{ChangedFile, LineComment, Outcome, PullRequest, Verdict};
use crate::reading;

use super::model::Model;

/// Most lines of one change shown.
const MAX_CHANGE_LINES: usize = 5_000;

/// `text` broken into lines of at most `columns`, between words where it can.
pub fn wrap(text: &str, columns: usize) -> Vec<String> {
    let columns = columns.max(8);
    let mut lines = Vec::new();
    let mut current = String::new();
    for word in text.split(' ') {
        let space = usize::from(!current.is_empty());
        if width(&current) + space + width(word) <= columns {
            if space > 0 {
                current.push(' ');
            }
            current.push_str(word);
            continue;
        }
        if !current.is_empty() {
            lines.push(std::mem::take(&mut current));
        }
        // A word longer than a line is cut where the line ends.
        for character in word.chars() {
            let mut bytes = [0; 4];
            if width(&current) + width(character.encode_utf8(&mut bytes)) > columns {
                lines.push(std::mem::take(&mut current));
            }
            current.push(character);
        }
    }
    lines.push(current);
    lines
}

pub fn outcome_mark(outcome: Outcome) -> (&'static str, Style) {
    match outcome {
        Outcome::Passed => ("✓", Style::Added),
        Outcome::Failed => ("✗", Style::Removed),
        Outcome::Running => ("…", Style::Warning),
        Outcome::Skipped => ("-", Style::Dim),
    }
}

fn plural(count: u64, one: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {one}s")
    }
}

fn check_lines(pull: &PullRequest) -> Vec<Line> {
    if pull.checks.is_empty() {
        return vec![line(Style::Dim, "No checks ran on this commit.")];
    }
    let passed = pull
        .checks
        .iter()
        .filter(|check| check.outcome == Outcome::Passed)
        .count();
    let skipped = pull
        .checks
        .iter()
        .filter(|check| check.outcome == Outcome::Skipped)
        .count();
    // A skipped check neither passed nor failed, so it is counted apart.
    let ran = pull.checks.len() - skipped;
    let summary = match (ran, skipped) {
        (0, _) => format!("Checks: {skipped} skipped"),
        (_, 0) => format!("Checks: {passed} of {ran} passed"),
        _ => format!("Checks: {passed} of {ran} passed, {skipped} skipped"),
    };
    let mut lines = vec![line(Style::Title, summary)];
    // What did not pass is named; the rest is in the count.
    lines.extend(
        pull.checks
            .iter()
            .filter(|check| matches!(check.outcome, Outcome::Failed | Outcome::Running))
            .map(|check| {
                let (mark, style) = outcome_mark(check.outcome);
                let state = if check.outcome == Outcome::Failed {
                    "failed"
                } else {
                    "running"
                };
                line(style, format!("  {mark} {} {state}", check.name))
            }),
    );
    lines
}

fn people_lines(pull: &PullRequest) -> Vec<Line> {
    let mut lines: Vec<Line> = pull
        .verdicts
        .iter()
        .map(|(who, verdict)| match verdict {
            Verdict::Approved => line(Style::Added, format!("✓ {who} approved")),
            Verdict::ChangesRequested => {
                line(Style::Removed, format!("✗ {who} asked for changes"))
            }
            Verdict::Commented => line(Style::Plain, format!("· {who} commented")),
        })
        .collect();
    let remarks = pull.line_comments.len() as u64;
    if remarks > 0 {
        lines.push(line(
            Style::Plain,
            format!("{} on the lines", plural(remarks, "comment")),
        ));
    }
    lines
}

fn file_lines(model: &Model, pull: &PullRequest, columns: usize) -> Vec<Line> {
    let mut lines = vec![line(Style::Title, "Files, in the order to read them")];
    for (index, file) in pull.files.iter().enumerate() {
        let viewed = if model.is_viewed(index) { "✓" } else { " " };
        let counts = format!("+{} −{}", file.additions, file.deletions);
        let why = reading::risk(file).map(|why| format!("  ! {why}"));
        let mut parts = line(Style::Plain, format!("{viewed} {}  ", file.path));
        parts.push((Style::Dim, counts));
        if let Some(why) = why {
            parts.push((Style::Warning, why));
        }
        lines.push(parts);
    }
    let unlisted = pull.changed.saturating_sub(pull.files.len() as u64);
    if unlisted > 0 {
        let more = format!("and {} more, on the web (o)", plural(unlisted, "file"));
        lines.extend(
            wrap(&more, columns)
                .into_iter()
                .map(|one| line(Style::Dim, one)),
        );
    }
    lines
}

/// Everything known about the pull request before reading its code.
pub fn brief(model: &Model, pull: &PullRequest, columns: usize) -> Vec<Line> {
    let draft = if pull.draft { "draft, " } else { "" };
    let mut lines: Vec<Line> = wrap(&pull.title, columns)
        .into_iter()
        .map(|one| line(Style::Title, one))
        .collect();
    let about = format!("{draft}by {} · {} → {}", pull.author, pull.head, pull.base);
    lines.extend(
        wrap(&about, columns)
            .into_iter()
            .map(|one| line(Style::Plain, one)),
    );
    lines.push(line(
        Style::Plain,
        format!(
            "+{} −{} in {} · about {} min",
            pull.additions,
            pull.deletions,
            plural(pull.changed, "file"),
            reading::minutes(pull.additions, pull.deletions)
        ),
    ));
    if pull.conflicts {
        lines.push(line(Style::Warning, "! conflicts with its base branch"));
    }
    lines.push(Line::new());
    lines.extend(check_lines(pull));
    let people = people_lines(pull);
    if !people.is_empty() {
        lines.push(Line::new());
        lines.extend(people);
    }
    lines.push(Line::new());
    lines.extend(file_lines(model, pull, columns));
    if !pull.description.is_empty() {
        lines.push(Line::new());
        lines.push(line(Style::Title, "Description"));
        for paragraph in &pull.description {
            lines.extend(
                wrap(paragraph, columns)
                    .into_iter()
                    .map(|one| line(Style::Plain, one)),
            );
        }
    }
    for (who, body) in &pull.conversation {
        lines.push(Line::new());
        lines.extend(remark(who, body, "", columns));
    }
    lines
}

/// A remark, its author first and the rest indented under `lead`.
fn remark(who: &str, body: &[String], lead: &str, columns: usize) -> Vec<Line> {
    let mut lines = vec![line(Style::Hunk, format!("{lead}{who}:"))];
    let room = columns.saturating_sub(width(lead) + 2);
    for paragraph in body {
        lines.extend(
            wrap(paragraph, room)
                .into_iter()
                .map(|one| line(Style::Plain, format!("{lead}  {one}"))),
        );
    }
    lines
}

/// The first line number of each side in a hunk header `@@ -a,b +c,d @@`.
fn starts(header: &str) -> (u64, u64) {
    let number = |sign: char| {
        header
            .split(' ')
            .find_map(|word| word.strip_prefix(sign))
            .and_then(|range| range.split(',').next())
            .and_then(|first| first.parse().ok())
            .unwrap_or(0)
    };
    (number('-'), number('+'))
}

/// One file's change with line numbers and the remarks made on those lines.
pub fn change(pull: &PullRequest, file: &ChangedFile, columns: usize) -> Vec<Line> {
    let mut remarks: Vec<&LineComment> = pull
        .line_comments
        .iter()
        .filter(|comment| comment.path == file.path)
        .collect();
    let mut lines = Vec::new();
    if let Some(previous) = &file.previous {
        lines.push(line(Style::Dim, format!("renamed from {previous}")));
    }
    let Some(patch) = &file.patch else {
        lines.push(line(
            Style::Dim,
            "This change is binary or too large to show here: o opens it on the web.",
        ));
        return lines;
    };
    let (mut old, mut new) = (0, 0);
    for text in patch.lines() {
        if lines.len() >= MAX_CHANGE_LINES {
            lines.push(line(Style::Dim, "The rest is too long to show here."));
            break;
        }
        let text = printable(text.as_bytes());
        // The number shown, and the numbers a remark could name.
        let (number, old_line, new_line, style) = match text.chars().next() {
            Some('@') => {
                (old, new) = starts(&text);
                (None, None, None, Style::Hunk)
            }
            Some('+') => {
                new += 1;
                (Some(new - 1), None, Some(new - 1), Style::Added)
            }
            Some('-') => {
                old += 1;
                (Some(old - 1), Some(old - 1), None, Style::Removed)
            }
            Some('\\') => (None, None, None, Style::Dim),
            _ => {
                old += 1;
                new += 1;
                (Some(new - 1), None, Some(new - 1), Style::Plain)
            }
        };
        let gutter =
            number.map_or_else(|| " ".repeat(6), |number| format!("{number:>5} "));
        let mut parts = line(Style::Dim, gutter);
        parts.push((style, text));
        lines.push(parts);
        remarks.retain(|comment| {
            let at = if comment.old_side { old_line } else { new_line };
            let here = comment.line.is_some() && comment.line == at;
            if here {
                lines.extend(remark(&comment.author, &comment.body, "      ", columns));
            }
            !here
        });
    }
    // Remarks on lines that have since changed are still worth reading.
    for comment in remarks {
        lines.push(line(Style::Dim, "On an earlier version of this file:"));
        lines.extend(remark(&comment.author, &comment.body, "      ", columns));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_wraps_between_words_and_cuts_only_long_ones() {
        assert_eq!(wrap("one two three", 8), ["one two", "three"]);
        assert_eq!(wrap("abcdefghijklmnop", 8), ["abcdefgh", "ijklmnop"]);
        assert_eq!(wrap("", 8), [""]);
    }

    #[test]
    fn a_hunk_header_gives_both_first_lines() {
        assert_eq!(starts("@@ -30,3 +41,4 @@ fn x"), (30, 41));
        assert_eq!(starts("@@ -0,0 +1 @@"), (0, 1));
    }
}
