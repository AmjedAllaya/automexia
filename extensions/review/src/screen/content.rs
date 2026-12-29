//! The text of a pull request as lines: its brief, and one file's change with
//! the remarks made on it.

use std::collections::BTreeMap;

use automexia_git_screen::screen::view::{line, Line, Style};
use automexia_git_screen::text::{fit, printable, width};

use crate::alerts::Alerts;
use crate::pull::{ChangedFile, LineComment, Outcome, PullRequest, Verdict};
use crate::reading;
use crate::submit::{Anchor, Draft};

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

pub fn plural(count: u64, one: &str) -> String {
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
    let open = pull.open_conversations();
    let resolved = pull.conversation_starts().count() - open;
    if open + resolved > 0 {
        let mut text =
            format!("{} on the lines", plural(open as u64, "open conversation"));
        if resolved > 0 {
            text.push_str(&format!(" · {resolved} resolved"));
        }
        lines.push(line(Style::Plain, text));
    }
    lines
}

fn file_lines(model: &Model, pull: &PullRequest, columns: usize) -> Vec<Line> {
    let mut lines = vec![line(Style::Title, "Files, in the order to read them")];
    for (index, file) in pull.files.iter().enumerate() {
        let viewed = if model.is_viewed(index) { "✓" } else { " " };
        let counts = format!("+{} −{}", file.additions, file.deletions);
        let why = match pull.alerts.key_line(&file.path) {
            Some(_) => Some("holds a key or token"),
            None => reading::risk(file),
        };
        let why = why.map(|why| format!("  ! {why}"));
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

/// The keys, tokens and known flaws the change brings, if any.
fn alert_lines(alerts: &Alerts, columns: usize) -> Vec<Line> {
    let keys = alerts
        .keys
        .iter()
        .take(SHOWN_EARLIER)
        .map(|(path, number)| {
            format!("{path}:{number} adds what looks like a key or token")
        });
    let mut said: Vec<String> = keys.collect();
    let more = alerts.keys.len().saturating_sub(SHOWN_EARLIER);
    if more > 0 {
        said.push(format!("and so do {}", plural(more as u64, "more file")));
    }
    said.extend(alerts.found.iter().cloned());
    if said.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![line(Style::Title, "Security")];
    for one in &said {
        let wrapped = wrap(one, columns.saturating_sub(2));
        lines.extend(wrapped.into_iter().enumerate().map(|(at, part)| {
            let lead = if at == 0 { "!" } else { " " };
            line(Style::Warning, format!("{lead} {part}"))
        }));
    }
    lines
}

/// Whether the service's checks for flaws answered, told with its other checks.
fn flaw_lines(alerts: &Alerts, columns: usize) -> Vec<Line> {
    let note = match alerts.unchecked.as_slice() {
        [] if alerts.asked && alerts.found.is_empty() => {
            "GitHub reports no flaws in what it adds.".to_owned()
        }
        [] => return Vec::new(),
        unchecked => format!(
            "Not checked for flaws: GitHub gave no {} here.",
            unchecked.join(" and no ")
        ),
    };
    let wrapped = wrap(&note, columns);
    wrapped
        .into_iter()
        .map(|one| line(Style::Dim, one))
        .collect()
}

/// Decisions already taken about files this change touches.
fn earlier_lines(pull: &PullRequest, columns: usize) -> Vec<Line> {
    let mut lines = vec![line(Style::Title, "Decided before about these files")];
    let most = SHOWN_EARLIER;
    for decision in pull.earlier.iter().take(most) {
        let about = format!("{} ({})", decision.title, decision.shared.join(", "));
        lines.extend(
            wrap(&about, columns.saturating_sub(2))
                .into_iter()
                .map(|one| line(Style::Plain, format!("  {one}"))),
        );
        lines.extend(
            wrap(&decision.why, columns.saturating_sub(4))
                .into_iter()
                .take(2)
                .map(|one| line(Style::Dim, format!("    {one}"))),
        );
    }
    if pull.earlier.len() > most {
        let more = format!("  and {} more in docs/decisions", pull.earlier.len() - most);
        lines.push(line(Style::Dim, more));
    }
    lines
}

/// The requests this one is built on, and those built on it.
fn stack_lines(pull: &PullRequest, columns: usize) -> Vec<Line> {
    let mark = pull.kind.mark();
    let mut lines = vec![line(Style::Title, "Part of a stack, the bottom first")];
    lines.extend(pull.stack.iter().map(|layer| {
        let (lead, style) = if layer.current {
            ("▸", Style::Title)
        } else {
            (" ", Style::Plain)
        };
        let indent = "  ".repeat(layer.level.min(MOST_INDENTS));
        let text = format!("{lead} {indent}{mark}{} {}", layer.number, layer.title);
        line(style, fit(&text, columns))
    }));
    lines
}

/// A taller stack stops moving to the right.
const MOST_INDENTS: usize = 6;

/// Earlier decisions listed on the summary.
const SHOWN_EARLIER: usize = 3;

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
    if pull.mergeable == "dirty" {
        lines.push(line(Style::Warning, "! conflicts with its base branch"));
    }
    if let Some(draft) = model.draft() {
        let comments = plural(draft.remarks.len() as u64, "comment");
        let summary = if draft.summary.is_empty() {
            ""
        } else {
            " and a summary"
        };
        let unsent = format!("Not sent: {comments}{summary}. S sends.");
        lines.push(line(Style::Warning, unsent));
    }
    if let Some(tried) = model.tried_here().and_then(|tried| tried.line()) {
        lines.push(tried);
    }
    if !pull.stack.is_empty() {
        lines.push(Line::new());
        lines.extend(stack_lines(pull, columns));
    }
    let alerts = alert_lines(&pull.alerts, columns);
    if !alerts.is_empty() {
        lines.push(Line::new());
        lines.extend(alerts);
    }
    lines.push(Line::new());
    lines.extend(check_lines(pull));
    lines.extend(flaw_lines(&pull.alerts, columns));
    let people = people_lines(pull);
    if !people.is_empty() {
        lines.push(Line::new());
        lines.extend(people);
    }
    if !pull.earlier.is_empty() {
        lines.push(Line::new());
        lines.extend(earlier_lines(pull, columns));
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
pub(crate) fn starts(header: &str) -> (u64, u64) {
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

/// One line of a patch.
struct PatchLine {
    text: String,
    /// The number shown beside it.
    shown: Option<u64>,
    /// The numbers a comment could name, in the old and the new file.
    old: Option<u64>,
    new: Option<u64>,
    style: Style,
}

fn patch_lines(patch: &str) -> impl Iterator<Item = PatchLine> + '_ {
    let (mut old, mut new) = (0, 0);
    patch.lines().take(MAX_CHANGE_LINES + 1).map(move |text| {
        let text = printable(text.as_bytes());
        let (shown, old_line, new_line, style) = match text.chars().next() {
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
        PatchLine {
            text,
            shown,
            old: old_line,
            new: new_line,
            style,
        }
    })
}

/// Where a comment on `line` of `file` would go.
fn anchor(file: &ChangedFile, line: &PatchLine) -> Option<Anchor> {
    let (number, old_side, old_line) = match (line.old, line.new) {
        (old, Some(new)) => (new, false, old),
        (Some(old), None) => (old, true, None),
        (None, None) => return None,
    };
    Some(Anchor {
        path: file.path.clone(),
        renamed_from: file.previous.clone(),
        line: number,
        old_side,
        old_line,
        text: line.text.clone(),
    })
}

/// Every line of `path` that can be commented on.
pub fn anchors(pull: &PullRequest, path: &str) -> Vec<Anchor> {
    pull.files
        .iter()
        .find(|file| file.path == path)
        .and_then(|file| {
            let patch = file.patch.as_deref()?;
            Some(
                patch_lines(patch)
                    .filter_map(|line| anchor(file, &line))
                    .collect(),
            )
        })
        .unwrap_or_default()
}

/// Whether the line a comment was written on is still where it was.
pub fn has_line(pull: &PullRequest, on: &Anchor) -> bool {
    anchors(pull, &on.path).contains(on)
}

/// Move each comment to where its line is now: the nearest one that reads the
/// same. One whose line is gone stays as it was.
pub fn follow(draft: &mut Draft, pull: &PullRequest) {
    for remark in &mut draft.remarks {
        let lines = anchors(pull, &remark.on.path);
        if lines.contains(&remark.on) {
            continue;
        }
        let same = lines
            .into_iter()
            .filter(|line| {
                line.old_side == remark.on.old_side && line.text == remark.on.text
            })
            .min_by_key(|line| line.line.abs_diff(remark.on.line));
        if let Some(line) = same {
            remark.on = line;
        }
    }
}

/// What the cursor is on, on a line of a change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Under {
    Nothing,
    /// A line a comment can be written on.
    Line(Anchor),
    /// A conversation, by the comment that started it.
    Thread(u64),
}

type Lines = Vec<(Line, Under)>;

fn under(lines: &mut Lines, shown: Vec<Line>, what: &Under) {
    lines.extend(shown.into_iter().map(|one| (one, what.clone())));
}

const YOU_UNSENT: &str = "you, not sent";

/// Words that are not sent, drawn apart from what others wrote.
fn unsent(who: &str, body: &str, lead: &str, columns: usize) -> Vec<Line> {
    let body: Vec<String> = body.lines().map(str::to_owned).collect();
    let mut shown = remark(who, &body, lead, columns);
    if let Some(first) = shown.first_mut() {
        first
            .iter_mut()
            .for_each(|(style, _)| *style = Style::Warning);
    }
    shown
}

/// A conversation: what started it, the replies, and a reply not sent. A
/// resolved one takes one line.
fn conversation(
    pull: &PullRequest,
    started: &LineComment,
    replies: &BTreeMap<u64, String>,
    columns: usize,
) -> Lines {
    let what = Under::Thread(started.id);
    let answers: Vec<&LineComment> = pull
        .line_comments
        .iter()
        .filter(|comment| comment.reply_to == Some(started.id))
        .collect();
    let mut lines = Vec::new();
    if pull.is_resolved(started.id) {
        let words = started.body.first().map_or("", String::as_str);
        let more = match answers.len() {
            0 => String::new(),
            count => format!(" (+{count})"),
        };
        let text = format!("      ✓ resolved · {}: {words}{more}", started.author);
        lines.push((line(Style::Dim, text), what.clone()));
    } else {
        let shown = remark(&started.author, &started.body, "      ", columns);
        under(&mut lines, shown, &what);
        for answer in answers {
            let shown = remark(&answer.author, &answer.body, "        ", columns);
            under(&mut lines, shown, &what);
        }
    }
    if let Some(reply) = replies.get(&started.id) {
        under(
            &mut lines,
            unsent(YOU_UNSENT, reply, "        ", columns),
            &what,
        );
    }
    lines
}

/// One file's change with line numbers and the conversations on those lines,
/// each with what the cursor would be on.
pub fn change(
    pull: &PullRequest,
    file: &ChangedFile,
    draft: Option<&Draft>,
    replies: &BTreeMap<u64, String>,
    columns: usize,
) -> Lines {
    let mut remarks: Vec<&LineComment> = pull
        .conversation_starts()
        .filter(|comment| comment.path == file.path)
        .collect();
    let mut lines: Lines = Vec::new();
    if let Some(previous) = &file.previous {
        let renamed = line(Style::Dim, format!("renamed from {previous}"));
        lines.push((renamed, Under::Nothing));
    }
    let Some(patch) = &file.patch else {
        let note = "This change is binary or too large to show here: o opens it on \
                    the web.";
        lines.push((line(Style::Dim, note), Under::Nothing));
        return lines;
    };
    for (index, patched) in patch_lines(patch).enumerate() {
        if index >= MAX_CHANGE_LINES {
            let note = line(Style::Dim, "The rest is too long to show here.");
            lines.push((note, Under::Nothing));
            break;
        }
        let on = anchor(file, &patched);
        let gutter = patched
            .shown
            .map_or_else(|| " ".repeat(6), |number| format!("{number:>5} "));
        let mut parts = line(Style::Dim, gutter);
        parts.push((patched.style, patched.text));
        let what = on.clone().map_or(Under::Nothing, Under::Line);
        lines.push((parts, what.clone()));
        remarks.retain(|comment| {
            let at = if comment.old_side {
                patched.old
            } else {
                patched.new
            };
            let here = comment.line.is_some() && comment.line == at;
            if here {
                lines.extend(conversation(pull, comment, replies, columns));
            }
            !here
        });
        let written = on.as_ref().and_then(|on| {
            let draft = draft?;
            draft.remarks.get(draft.remark_at(on)?)
        });
        if let Some(written) = written {
            // The cursor on your own words edits them.
            let who = written.drafted_by().map_or_else(
                || YOU_UNSENT.to_owned(),
                |by| format!("{by} drafted this, not sent"),
            );
            under(
                &mut lines,
                unsent(&who, &written.body, "      ", columns),
                &what,
            );
        }
    }
    // Conversations on lines that have since changed are still worth reading.
    for comment in remarks {
        let note = line(Style::Dim, "On an earlier version of this file:");
        lines.push((note, Under::Nothing));
        lines.extend(conversation(pull, comment, replies, columns));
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
