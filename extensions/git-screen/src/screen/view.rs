//! Drawing the model as lines of styled text.
//!
//! Every state is told by a symbol or a word as well as a colour, so the screen
//! reads the same without colour. Narrow panes show one panel at a time.

use std::borrow::Cow;

use crate::diff::{DiffLine, LineKind};
use crate::screen::model::{Focus, Mode, Model, Row, Section, Severity, TextArea, View};
use crate::screen::propose;
use crate::screen::split;
use crate::screen::{blame, branches_view, compare, history_view, stashes, tidy};
use crate::status::{Change, Entry, RepoPath};
use crate::storage;
use crate::submodule::State;
use crate::text::{fit, fit_end, printable, width};
use crate::undo::now;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    Plain,
    Title,
    Dim,
    Added,
    Removed,
    Hunk,
    Warning,
    Error,
    Selected,
}

pub type Line = Vec<(Style, String)>;

#[derive(Debug, Default)]
pub struct Frame {
    pub lines: Vec<Line>,
    /// Column and row where the text cursor shows, while a message is written.
    pub cursor: Option<(u16, u16)>,
}

/// Panes at least this wide show the list and the diff side by side.
pub const WIDE_COLUMNS: usize = 90;
/// Lines that are neither the body nor warnings: header, rule, rule, notice,
/// keys.
const CHROME_ROWS: usize = 5;
/// Most lines of warnings, and the pane rows that allow each one.
const MAX_WARNING_LINES: usize = 3;
const ROWS_PER_WARNING_LINE: usize = 8;
pub(super) const TITLE_GUIDE: usize = 72;

pub fn line(style: Style, text: impl Into<String>) -> Line {
    vec![(style, text.into())]
}

/// Cut `parts` to `columns` and pad to exactly that width.
pub fn padded(parts: Line, columns: usize) -> Line {
    let mut used = 0;
    let mut kept = Line::new();
    for (style, text) in parts {
        let text = fit(&text, columns - used);
        used += width(&text);
        kept.push((style, text));
        if used >= columns {
            break;
        }
    }
    if used < columns {
        kept.push((Style::Plain, " ".repeat(columns - used)));
    }
    kept
}

fn header(model: &Model) -> Line {
    let status = &model.status;
    let place = match (&status.branch, &status.commit) {
        (Some(branch), _) => branch.clone(),
        (None, Some(commit)) => {
            format!("no branch, at {}", commit.get(..7).unwrap_or(commit))
        }
        (None, None) => "no commit yet".to_owned(),
    };
    let mut parts = vec![
        (
            Style::Title,
            format!("{}  ", printable(model.name.as_bytes())),
        ),
        (Style::Plain, place),
    ];
    if status.ahead > 0 {
        parts.push((Style::Plain, format!("  ↑{} to push", status.ahead)));
    }
    if status.behind > 0 {
        parts.push((Style::Plain, format!("  ↓{} to pull", status.behind)));
    }
    if status.upstream.is_none() && status.branch.is_some() && status.commit.is_some() {
        parts.push((Style::Dim, "  not pushed yet".to_owned()));
    }
    parts
}

/// The views and the key of each, the shown one standing out.
fn tabs(model: &Model) -> Line {
    [
        (View::Changes, "1 changes"),
        (View::History, "2 history"),
        (View::Branches, "3 branches"),
        (View::Stashes, "4 stashes"),
    ]
    .into_iter()
    .flat_map(|(view, name)| {
        let style = if model.view == view {
            Style::Title
        } else {
            Style::Dim
        };
        [(Style::Plain, "   ".to_owned()), (style, name.to_owned())]
    })
    .collect()
}

/// A one-line box, and the column its cursor is in.
fn input_box(label: &str, area: &TextArea, columns: usize) -> (Line, usize) {
    let typed = area.text.get(..area.cursor).unwrap_or_default();
    let room = columns.saturating_sub(label.len() + 1);
    let before = fit_end(typed, room);
    let column = label.len() + width(&before);
    let after = area.text.get(area.cursor..).unwrap_or_default();
    (
        vec![
            (Style::Title, label.to_owned()),
            (Style::Plain, format!("{before}{after}")),
        ],
        column,
    )
}

fn size(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1024 * 1024))
}

/// How many more there are than the one named.
fn others(count: usize) -> String {
    if count > 1 {
        format!(" +{}", count - 1)
    } else {
        String::new()
    }
}

/// The first submodule that is not as the branch records it. New commits in
/// one are ordinary work, so they are not warned about.
fn submodule_warning(model: &Model) -> Option<String> {
    let mut wrong = model
        .findings
        .submodules
        .iter()
        .filter(|found| found.state != State::Ahead);
    let first = wrong.next()?;
    let more = others(1 + wrong.count());
    let what = match first.state {
        State::Missing => "is not downloaded: u gets it",
        State::Behind => "is behind: u updates it",
        State::Diverged | State::Ahead => "is at other commits: u resets it",
    };
    Some(format!("submodule {}{more} {what}", first.path.shown()))
}

/// The warnings, side by side where they fit and on more lines where not, so
/// that a later one is not cut off.
fn warning_lines(model: &Model, columns: usize, rows: usize) -> Vec<Line> {
    let most = (rows / ROWS_PER_WARNING_LINE).clamp(1, MAX_WARNING_LINES);
    let mut lines: Vec<String> = Vec::new();
    for warning in warnings(model) {
        let fits = lines.last().is_some_and(|last| {
            width(last) + width(BETWEEN_WARNINGS) + width(&warning) <= columns
        });
        match lines.last_mut() {
            Some(last) if fits => {
                last.push_str(BETWEEN_WARNINGS);
                last.push_str(&warning);
            }
            _ => lines.push(warning),
        }
    }
    if lines.len() > most {
        let rest = lines.split_off(most - 1);
        lines.push(rest.join(BETWEEN_WARNINGS));
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
        .into_iter()
        .map(|text| line(Style::Warning, text))
        .collect()
}

const BETWEEN_WARNINGS: &str = "   ";

fn warnings(model: &Model) -> Vec<String> {
    let mut found = Vec::new();
    let conflicts = model
        .status
        .entries
        .iter()
        .filter(|entry| entry.conflicted)
        .count();
    if conflicts > 0 {
        found.push(format!("{conflicts} in conflict"));
    }
    match model.findings.unfinished {
        Some("bisect") => found.push("bisect not finished: X ends it".to_owned()),
        Some(operation) => {
            found.push(format!("{operation} not finished: C goes on, X aborts"));
        }
        None => {}
    }
    // Only a file Git does not track yet can simply be left out.
    let new =
        |path: &RepoPath| {
            model.status.entries.iter().any(|entry| {
                entry.path == *path && storage::ignore_refusal(entry).is_none()
            })
        };
    if let Some(first) = model.findings.secrets.first() {
        let more = others(model.findings.secrets.len());
        let fix = if new(first) { " (i ignores it)" } else { "" };
        found.push(format!("possible secret: {}{more}{fix}", first.shown()));
    }
    if let Some((path, bytes)) = model.findings.large.first() {
        let fix = if new(path) {
            "i ignores, L LFS"
        } else {
            "L LFS"
        };
        let size = size(*bytes);
        found.push(format!("large file: {} ({size}: {fix})", path.shown()));
    }
    found.extend(submodule_warning(model));
    if model.status.branch.is_none() && model.status.commit.is_some() {
        found.push("commits without a branch are easy to lose".to_owned());
    }
    if model.status.behind > 0 {
        found.push(if model.status.ahead > 0 {
            "both sides have new commits: p brings them in".to_owned()
        } else {
            "remote has new commits: p pulls".to_owned()
        });
    }
    if model.status.truncated {
        found.push("too many changes to list them all".to_owned());
    }
    found
        .into_iter()
        .map(|warning| format!("! {warning}"))
        .collect()
}

fn mark(row: Row, entry: &Entry) -> (&'static str, &'static str) {
    if row.section == Section::Conflicts {
        return ("!", "conflict");
    }
    if entry.untracked {
        return ("+", "new");
    }
    let change = if row.section == Section::Staged {
        entry.index
    } else {
        entry.worktree
    };
    match change {
        Some(Change::Added) => ("+", "new"),
        Some(Change::Deleted) => ("x", "deleted"),
        Some(Change::Renamed) => (">", "renamed"),
        Some(Change::Copied) => (">", "copied"),
        Some(Change::TypeChanged) => ("~", "retyped"),
        Some(Change::Modified) | None => ("~", "changed"),
    }
}

fn file_row(model: &Model, row: Row, selected: bool, columns: usize) -> Line {
    let Some(entry) = model.status.entries.get(row.entry) else {
        return Line::new();
    };
    let (symbol, mut word) = mark(row, entry);
    if model
        .findings
        .large
        .iter()
        .any(|(path, _)| *path == entry.path)
    {
        word = "! large";
    }
    if model.findings.secrets.contains(&entry.path) {
        word = "! secret?";
    }
    if entry.submodule && row.section != Section::Conflicts {
        word = "submodule";
        if row.section == Section::Changes && model.findings.is_stale(&entry.path) {
            word = "! behind";
        }
    }
    let mut name = entry.path.shown();
    if let (Some(original), Section::Staged) = (&entry.original, row.section) {
        name = format!("{} → {name}", original.shown());
    }
    let pointer = if selected { "▸ " } else { "  " };
    let start = format!("{pointer}{symbol} ");
    let word_columns = if columns >= 30 { width(word) + 1 } else { 0 };
    let name = fit_end(&name, columns.saturating_sub(width(&start) + word_columns));
    let gap = columns.saturating_sub(width(&start) + width(&name) + word_columns);
    // While the change is read the cursor is there, so the row is only bold.
    let style = if selected && model.focus == Focus::List {
        Style::Selected
    } else if selected {
        Style::Title
    } else if row.section == Section::Conflicts || word.starts_with('!') {
        Style::Warning
    } else {
        Style::Plain
    };
    let mut text = format!("{start}{name}{}", " ".repeat(gap));
    if word_columns > 0 {
        text.push(' ');
        text.push_str(word);
    }
    line(style, text)
}

fn list(model: &Model, columns: usize, rows: usize) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut selected_line = 0;
    let mut section = None;
    for (index, row) in model.rows.iter().enumerate() {
        if section != Some(row.section) {
            section = Some(row.section);
            let count = model
                .rows
                .iter()
                .filter(|other| other.section == row.section)
                .count();
            let title = match row.section {
                Section::Conflicts => "Conflicts",
                Section::Staged => "Staged",
                Section::Changes => "Changes",
            };
            lines.push(line(Style::Title, format!("{title} ({count})")));
        }
        if index == model.selected {
            selected_line = lines.len();
        }
        lines.push(file_row(model, *row, index == model.selected, columns));
    }
    if lines.is_empty() {
        lines.push(line(Style::Plain, "Nothing to commit."));
        lines.push(line(Style::Dim, "The working files are clean."));
        if model.status.ahead > 0 {
            lines.push(line(Style::Dim, "P pushes your commits."));
        }
    }
    let first = (selected_line + 1).saturating_sub(rows);
    lines.into_iter().skip(first).take(rows).collect()
}

/// One line of a diff in the colour of its kind.
pub(super) fn diff_line(entry: &DiffLine) -> Line {
    let style = match entry.kind {
        LineKind::Added => Style::Added,
        LineKind::Removed => Style::Removed,
        LineKind::Hunk => Style::Hunk,
        LineKind::Note => Style::Dim,
        LineKind::File => Style::Title,
        LineKind::Context => Style::Plain,
        LineKind::Ours => Style::Added,
        LineKind::Theirs => Style::Hunk,
    };
    line(style, entry.text.clone())
}

fn diff(model: &Model, rows: usize) -> Vec<Line> {
    let reading = model.focus == Focus::Diff;
    let (first, last) = model.marked();
    model
        .diff
        .lines
        .iter()
        .enumerate()
        .skip(model.diff_scroll)
        .take(rows)
        .map(|(at, entry)| {
            let plain = diff_line(entry);
            if !reading {
                return plain;
            }
            let style = plain.first().map_or(Style::Plain, |(style, _)| *style);
            // A symbol as well as a colour tells where the cursor is.
            let (mark, style) = if at == model.line {
                ("▸", Style::Selected)
            } else if (first..=last).contains(&at) {
                ("┃", Style::Selected)
            } else {
                (" ", style)
            };
            line(style, format!("{mark}{}", entry.text))
        })
        .collect()
}

/// Scroll the diff so that the cursor line, and one before it, are in view.
fn follow(model: &mut Model, rows: usize) {
    if model.focus != Focus::Diff {
        return;
    }
    let highest = model.line.saturating_sub(1);
    let lowest = (model.line + 1).saturating_sub(rows);
    model.diff_scroll = model.diff_scroll.min(highest).max(lowest);
}

fn browse(model: &Model, columns: usize, rows: usize) -> Vec<Line> {
    if model.split && model.focus == Focus::Diff && columns >= split::COLUMNS {
        let cursor = split::Cursor {
            line: model.line,
            marked: model.marked(),
        };
        let lines = &model.diff.lines;
        return split::draw(lines, model.diff_scroll, Some(cursor), columns, rows);
    }
    if columns < WIDE_COLUMNS {
        let lines = match model.focus {
            Focus::List => list(model, columns, rows),
            Focus::Diff => diff(model, rows),
        };
        return lines;
    }
    let left = (columns * 35 / 100).clamp(30, 48);
    two_panels(
        list(model, left, rows),
        diff(model, rows),
        (left, columns - left - 2),
        rows,
        model.focus,
    )
}

/// The list and what it shows, side by side.
pub(super) fn two_panels(
    list: Vec<Line>,
    shown: Vec<Line>,
    (left, right): (usize, usize),
    rows: usize,
    focus: Focus,
) -> Vec<Line> {
    let rule = if focus == Focus::Diff {
        Style::Plain
    } else {
        Style::Dim
    };
    let mut list = list.into_iter();
    let mut shown = shown.into_iter();
    (0..rows)
        .map(|_| {
            let mut joined = padded(list.next().unwrap_or_default(), left);
            joined.push((rule, "│ ".to_owned()));
            joined.extend(padded(shown.next().unwrap_or_default(), right));
            joined
        })
        .collect()
}

/// The editor, and where its cursor is within the returned lines.
fn message(
    model: &Model,
    area: &TextArea,
    amend: bool,
    columns: usize,
    rows: usize,
) -> (Vec<Line>, (usize, usize)) {
    let staged = model
        .rows
        .iter()
        .filter(|row| row.section == Section::Staged)
        .count();
    let branch = model.status.branch.as_deref().unwrap_or("no branch");
    let heading = if amend {
        "Change the last commit".to_owned()
    } else {
        format!("Commit {staged} file(s) to {branch}")
    };
    let title_length = area.text.lines().next().unwrap_or_default().chars().count();
    let counter_style = if title_length > TITLE_GUIDE {
        Style::Warning
    } else {
        Style::Dim
    };
    let mut lines = vec![line(Style::Title, heading), line(Style::Dim, "")];
    let top = lines.len();
    let height = rows.saturating_sub(top + 2).max(1);
    let (column, row) = text_box(area, columns, height, &mut lines);
    lines.push(line(Style::Dim, ""));
    lines.push(line(
        counter_style,
        format!("title {title_length}/{TITLE_GUIDE}"),
    ));
    (lines, (column, top + row))
}

/// Draw the part of `area` around its cursor, at most `height` lines. Gives the
/// cursor's column and the line it is on among those drawn.
pub(super) fn text_box(
    area: &TextArea,
    columns: usize,
    height: usize,
    lines: &mut Vec<Line>,
) -> (usize, usize) {
    let (row, column) = area.position();
    let first = (row + 1).saturating_sub(height);
    let mut cursor_column = 0;
    let text = area.text.split('\n').enumerate();
    for (index, content) in text.skip(first).take(height) {
        // The line with the cursor scrolls sideways to keep it in view.
        if index == row {
            let before: String = content.chars().take(column).collect();
            let room = columns.saturating_sub(1);
            let shown = if width(&before) > room {
                let start = fit_end(&before, room);
                cursor_column = width(&start);
                start
            } else {
                cursor_column = width(&before);
                content.to_owned()
            };
            lines.push(line(Style::Plain, shown));
        } else {
            lines.push(line(Style::Plain, content));
        }
    }
    (cursor_column, row - first)
}

fn age(at: u64, now: u64) -> String {
    match now.saturating_sub(at) {
        0..60 => "just now".to_owned(),
        seconds @ 60..3600 => format!("{} min ago", seconds / 60),
        seconds @ 3600..86400 => format!("{} h ago", seconds / 3600),
        seconds => format!("{} d ago", seconds / 86400),
    }
}

fn timeline(model: &Model, selected: usize, rows: usize) -> Vec<Line> {
    let current = now();
    let mut lines = vec![line(Style::Title, "What can be undone")];
    let height = rows.saturating_sub(1).max(1);
    let first = (selected + 1).saturating_sub(height);
    for (index, step) in model
        .steps
        .iter()
        .rev()
        .enumerate()
        .skip(first)
        .take(height)
    {
        let pointer = if index == selected { "▸" } else { " " };
        let style = if index == selected {
            Style::Selected
        } else {
            Style::Plain
        };
        lines.push(line(
            style,
            format!(
                "{pointer} {:<11} {}",
                age(step.at, current),
                step.record.title()
            ),
        ));
    }
    lines
}

/// Each key, what it does and the Git command behind it.
pub const HELP: [(&str, &str, &str); 42] = [
    ("j k ↑ ↓", "Move", ""),
    ("1 2 3 4", "Changes, history, branches, stashes", ""),
    ("enter tab", "Read the change; esc goes back", "git diff"),
    (
        "space",
        "Stage or unstage the file or lines",
        "git add / git reset",
    ),
    ("v a", "In a change: mark lines, or a block", "git add -p"),
    (
        "a",
        "Stage everything, or unstage all",
        "git add / git reset",
    ),
    ("c", "Commit what is staged", "git commit"),
    ("o t b", "In a conflict: take one side or both", ""),
    ("n N", "In a conflict: next or previous one", ""),
    ("C", "Go on with a merge or rebase", "git rebase --continue"),
    ("X", "Abort a merge or rebase", "git merge --abort"),
    (
        "A",
        "Change the last commit, before pushing",
        "git commit --amend",
    ),
    ("P", "Send your commits to the remote", "git push"),
    (
        "p",
        "Get new commits, if no merge is needed",
        "git pull --ff-only",
    ),
    (
        "d",
        "Throw away unstaged changes; kept for undo",
        "git checkout -- <file>",
    ),
    ("z", "Undo a stage, discard, commit or pull", ""),
    ("e", "Open the file in your editor", ""),
    ("|", "A change as two columns, old and new", ""),
    ("/", "History: words, author:, file:, line:", "git log"),
    ("a", "History: show every branch", "git log --all"),
    ("t", "History: take back a commit", "git revert"),
    ("n", "New branch, here or at a commit", "git checkout -b"),
    ("space", "Branches: switch to it", "git checkout"),
    ("M", "Branches: merge it into yours", "git merge"),
    ("r", "Branches: rebase yours onto it", "git rebase"),
    ("u", "Branches: update yours from main", "git fetch, rebase"),
    ("f", "Fetch what the remotes have", "git fetch --all"),
    ("s", "Set changes aside", "git stash push -u"),
    (
        "space a",
        "Stashes: restore, or keep a copy",
        "git stash pop",
    ),
    ("y", "History: copy the commit here", "git cherry-pick"),
    ("o", "Open or see the pull request", "gh pr create"),
    ("b", "Who last changed each line of a file", "git blame"),
    ("i", "History: tidy the commits from here", "git rebase -i"),
    ("w", "Branches: a folder of its own", "git worktree add"),
    (
        "=",
        "Branches: compare two of them",
        "git merge-base, git diff",
    ),
    (
        "u",
        "Changes: get or reset submodules",
        "git submodule update",
    ),
    (
        "i",
        "Changes: leave a new file out of Git",
        "git rm --cached",
    ),
    ("L", "Changes: keep a file in Git LFS", "git lfs track"),
    (
        "d D",
        "Branches: delete one, or all merged",
        "git branch -D",
    ),
    ("R", "Read the repository again", "git status"),
    ("?", "These keys", ""),
    ("q", "Leave", ""),
];

const HELP_MEANING_COLUMNS: usize = 44;

/// Exercises for the practice repository, each of which works there.
const PRACTICE: [&str; 8] = [
    "1  choose cart.py, enter, v marks lines, space stages them",
    "2  c commits what is staged",
    "3  d throws a file's change away, z brings it back",
    "4  p gets your teammate's commit (r to rebase), P sends yours",
    "5  4 shows what is set aside; space brings it back",
    "6  3, M on feature/discount; 1, o or t, space, C, ctrl+s",
    "7  2 shows the history; / searches it",
    "8  q leaves, and the practice folder is deleted",
];

fn help(scroll: usize, columns: usize, rows: usize, practice: bool) -> Vec<Line> {
    let mut lines = Vec::new();
    if practice {
        lines.push(line(Style::Title, "Things to try"));
        lines.extend(PRACTICE.iter().map(|text| line(Style::Plain, *text)));
        lines.push(line(Style::Plain, ""));
    }
    lines.push(line(Style::Title, "Keys"));
    for (keys, meaning, command) in HELP {
        let mut parts = vec![
            (Style::Title, format!("{keys:<11}")),
            (Style::Plain, meaning.to_owned()),
        ];
        // One column for the commands where the pane is wide enough.
        if !command.is_empty() && 11 + HELP_MEANING_COLUMNS + width(command) <= columns {
            let gap = HELP_MEANING_COLUMNS.saturating_sub(width(meaning));
            parts.push((Style::Dim, format!("{}{command}", " ".repeat(gap))));
        }
        lines.push(parts);
    }
    let last = lines.len().saturating_sub(rows);
    lines
        .into_iter()
        .skip(scroll.min(last))
        .take(rows)
        .collect()
}

fn key_hints(model: &Model) -> Cow<'static, str> {
    if model.mode == Mode::Browse
        && model.view == View::Changes
        && model.focus == Focus::Diff
    {
        if let Some(conflict) = &model.diff.conflict {
            let block = conflict.at(model.line);
            if let Some(names) = conflict.names.get(block) {
                return Cow::Owned(format!(
                    "o {}   t {}   b both   n next   e edit   esc back",
                    names.first, names.second
                ));
            }
        }
    }
    Cow::Borrowed(fixed_hints(model))
}

fn fixed_hints(model: &Model) -> &'static str {
    match &model.mode {
        Mode::Message { .. } => "ctrl+s commit   enter new line   esc back",
        Mode::Propose(_) => "ctrl+s open   ctrl+d draft   tab reviewers   esc back",
        Mode::Confirm { .. } => "y yes   n no",
        Mode::Timeline { .. } => "enter preview   x forget all   esc back",
        Mode::Help { .. } => "j k scroll   esc close",
        Mode::Blame(_) => "j k move   enter go to its commit   esc back",
        Mode::Compare(shown) => compare::hints(shown),
        Mode::Tidy(_) => {
            "p pick s squash f fixup r reword d drop  J K move  enter preview  esc"
        }
        Mode::Search { .. } => "enter find   esc back",
        Mode::Name { .. } => "enter create   esc back",
        Mode::Choose { .. } => "press a letter   esc stay",
        Mode::Browse if model.view == View::Branches => {
            if model.focus == Focus::Diff {
                "j k scroll   esc back   ? keys"
            } else {
                "space switch  n new  w folder  r rebase  M merge  d delete  = compare  ? keys"
            }
        }
        Mode::Browse if model.view == View::Stashes => {
            if model.focus == Focus::Diff {
                "j k scroll   esc back   ? keys"
            } else {
                "space restore   a keep a copy   d drop   enter read   ? keys"
            }
        }
        Mode::Browse if model.view == View::History => {
            if model.focus == Focus::Diff {
                "j k scroll   esc back   ? keys"
            } else {
                "enter read  / find  a all  t revert  y copy  i tidy  b blame  ? keys"
            }
        }
        Mode::Browse if model.focus == Focus::Diff => {
            let section = model.row().map(|row| row.section);
            match section {
                Some(Section::Staged) => {
                    "space unstage   v mark   a block   esc back   ? keys"
                }
                Some(Section::Changes) => {
                    "space stage   v mark   a block   d discard   esc back   ? keys"
                }
                _ => "e edit   space solved   esc back   ? keys",
            }
        }
        Mode::Browse => match model.row().map(|row| row.section) {
            Some(Section::Conflicts) => "e edit   space solved   ? keys   q quit",
            Some(Section::Staged) => {
                "space unstage   c commit   P push   z undo   ? keys   q quit"
            }
            Some(Section::Changes) => {
                "space stage   c commit   d discard   z undo   ? keys   q quit"
            }
            None => "P push   p pull   z undo   ? keys   q quit",
        },
    }
}

/// A place on the screen.
fn cell(column: usize, row: usize) -> (u16, u16) {
    (
        u16::try_from(column).unwrap_or(u16::MAX),
        u16::try_from(row).unwrap_or(u16::MAX),
    )
}

/// What fills the middle of the screen, and the cursor when it is being typed
/// in. `above` is the number of lines over it.
fn body_of(
    model: &Model,
    columns: usize,
    body_rows: usize,
    above: usize,
) -> (Vec<Line>, Option<(u16, u16)>) {
    let mut cursor = None;
    let body = match &model.mode {
        Mode::Browse if model.view == View::History => {
            history_view::browse(model, columns, body_rows)
        }
        Mode::Search { .. } => history_view::browse(model, columns, body_rows),
        Mode::Browse if model.view == View::Branches => {
            branches_view::browse(model, columns, body_rows)
        }
        Mode::Browse if model.view == View::Stashes => {
            stashes::browse(model, columns, body_rows)
        }
        Mode::Name { .. } if model.view == View::History => {
            history_view::browse(model, columns, body_rows)
        }
        Mode::Name { .. } => branches_view::browse(model, columns, body_rows),
        Mode::Choose {
            question, detail, ..
        } => {
            let mut lines = vec![line(Style::Title, question.clone())];
            lines.extend(detail.iter().map(|text| line(Style::Plain, text.clone())));
            lines
        }
        Mode::Browse => browse(model, columns, body_rows),
        Mode::Propose(compose) => {
            let (lines, (column, row)) = propose::view(compose, columns, body_rows);
            cursor = Some(cell(column, above + row));
            lines
        }
        Mode::Message { area, amend } => {
            let (lines, (column, row)) = message(model, area, *amend, columns, body_rows);
            cursor = Some(cell(column, above + row));
            lines
        }
        Mode::Confirm {
            question, detail, ..
        } => {
            let mut lines = vec![line(Style::Title, question.clone())];
            lines.extend(detail.iter().map(|text| line(Style::Plain, text.clone())));
            lines
        }
        Mode::Timeline { selected } => timeline(model, *selected, body_rows),
        Mode::Help { scroll } => help(*scroll, columns, body_rows, model.practice),
        Mode::Blame(shown) => blame::browse(shown, columns, body_rows),
        Mode::Compare(shown) => compare::browse(shown, columns, body_rows, model.split),
        Mode::Tidy(shown) => tidy::browse(shown, columns, body_rows),
    };
    (body, cursor)
}

/// Draw `model` in a pane of `columns` by `rows`.
pub fn render(model: &mut Model, columns: usize, rows: usize) -> Frame {
    let columns = columns.max(1);
    let warned = warning_lines(model, columns, rows);
    let above = 2 + warned.len();
    let body_rows = rows.saturating_sub(CHROME_ROWS + warned.len()).max(1);
    model.page = body_rows.saturating_sub(1).max(1);
    follow(model, body_rows);
    let (body, mut cursor) = body_of(model, columns, body_rows, above);
    let rule = line(Style::Dim, "─".repeat(columns));
    let notice = match (&model.mode, &model.notice) {
        (Mode::Search { area }, _) | (Mode::Name { area, .. }, _) => {
            let label = if matches!(model.mode, Mode::Search { .. }) {
                "find: "
            } else {
                "new branch: "
            };
            let (shown, column) = input_box(label, area, columns);
            cursor = Some(cell(column, above + body_rows + 1));
            shown
        }
        (_, Some(notice)) => {
            let style = match notice.severity {
                Severity::Info => Style::Plain,
                Severity::Error => Style::Error,
            };
            line(style, printable(notice.text.as_bytes()))
        }
        (Mode::Blame(shown), None) => line(Style::Dim, blame::about(shown)),
        (_, None) => Line::new(),
    };
    let mut top = header(model);
    top.extend(tabs(model));
    let mut lines = vec![top];
    lines.extend(warned);
    lines.push(rule.clone());
    let mut body = body.into_iter();
    lines.extend((0..body_rows).map(|_| body.next().unwrap_or_default()));
    lines.extend([
        rule,
        notice,
        line(Style::Dim, key_hints(model).into_owned()),
    ]);
    lines.truncate(rows);
    Frame {
        lines: lines
            .into_iter()
            .map(|parts| padded(parts, columns))
            .collect(),
        cursor,
    }
}

/// The branch, warnings and changed files as plain text, for pipes, scripts
/// and screen readers.
pub fn plain(model: &Model) -> String {
    let mut out = format!("{}\n", text(&header(model)).trim_end());
    let warnings = warnings(model).join(BETWEEN_WARNINGS);
    if !warnings.is_empty() {
        out.push_str(&warnings);
        out.push('\n');
    }
    let mut section = None;
    for row in &model.rows {
        let Some(entry) = model.status.entries.get(row.entry) else {
            continue;
        };
        if section != Some(row.section) {
            section = Some(row.section);
            out.push_str(match row.section {
                Section::Conflicts => "Conflicts:\n",
                Section::Staged => "Staged:\n",
                Section::Changes => "Changes:\n",
            });
        }
        let (_, word) = mark(*row, entry);
        out.push_str(&format!("  {word:<8} {}\n", entry.path.shown()));
    }
    if model.rows.is_empty() {
        out.push_str("Nothing to commit. The working files are clean.\n");
    }
    out
}

/// The text of a line without its styles.
pub fn text(line: &Line) -> String {
    line.iter().map(|(_, text)| text.as_str()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Findings;
    use crate::diff::Diff;
    use crate::screen::keys::Key;
    use crate::status::{parse, RepoPath};

    fn model() -> Model {
        let records =
            "# branch.oid abc\0# branch.head fix-login\0# branch.upstream o/f\0\
             # branch.ab +3 -2\0\
             1 A. N... 0 0 0 0 0 login.rs\0\
             1 .M N... 0 0 0 0 0 a/very/long/folder/name/that/does/not/fit/session.rs\0\
             ? .env.local\0";
        let mut model = Model::new("my-app".to_owned());
        model.update(
            parse(records.as_bytes()),
            Findings {
                secrets: vec![RepoPath::new(".env.local")],
                ..Findings::default()
            },
        );
        model.diff = Diff::note("the change");
        model
    }

    fn drawn(model: &mut Model, columns: usize, rows: usize) -> Vec<String> {
        let frame = render(model, columns, rows);
        assert_eq!(frame.lines.len(), rows);
        let lines: Vec<String> = frame.lines.iter().map(text).collect();
        for line in &lines {
            assert_eq!(width(line), columns, "{line:?}");
        }
        lines
    }

    #[test]
    fn every_line_fills_the_pane_exactly_at_any_size_and_mode() {
        let mut model = model();
        for key in [
            None,
            Some(Key::Char('?')),
            Some(Key::Escape),
            Some(Key::Char('c')),
        ] {
            if let Some(key) = key {
                model.key(key);
            }
            for (columns, rows) in
                [(1, 7), (20, 8), (60, 10), (89, 24), (90, 24), (200, 50)]
            {
                drawn(&mut model, columns, rows);
            }
        }
    }

    #[test]
    fn states_are_told_by_symbols_and_words_as_well_as_colour() {
        let screen = drawn(&mut model(), 120, 16).join("\n");
        for expected in [
            "my-app  fix-login  ↑3 to push  ↓2 to pull",
            "! possible secret: .env.local",
            "Staged (1)",
            "▸ + login.rs",
            "Changes (2)",
            "~ …",
            "session.rs",
            "! secret?",
            "│ the change",
            "space unstage",
        ] {
            assert!(screen.contains(expected), "{expected}\n{screen}");
        }
    }

    #[test]
    fn a_narrow_pane_shows_one_panel_at_a_time() {
        let mut model = model();
        let list = drawn(&mut model, 60, 16).join("\n");
        assert!(list.contains("login.rs") && !list.contains("the change"));
        model.key(Key::Enter);
        let diff = drawn(&mut model, 60, 16).join("\n");
        assert!(diff.contains("the change") && !diff.contains("Staged"));
    }

    #[test]
    fn the_editor_places_its_cursor_after_the_text() {
        let mut model = model();
        model.key(Key::Char('c'));
        for key in [Key::Char('a'), Key::Char('b'), Key::Enter, Key::Char('c')] {
            model.key(key);
        }
        // With one line of warnings, and with two.
        for (rows, row) in [(12, 6), (16, 7)] {
            let frame = render(&mut model, 40, rows);
            assert_eq!(frame.cursor, Some((1, row)));
            let row = usize::from(row);
            assert_eq!(text(&frame.lines[row]).trim_end(), "c");
            assert_eq!(text(&frame.lines[row - 1]).trim_end(), "ab");
        }
    }

    #[test]
    fn plain_text_names_every_file_and_warning() {
        let screen = plain(&model());
        for expected in [
            "my-app  fix-login",
            "! possible secret: .env.local",
            "Staged:\n  new      login.rs\n",
            "  changed  a/very/long/folder/name/that/does/not/fit/session.rs\n",
            "  new      .env.local\n",
        ] {
            assert!(screen.contains(expected), "{expected}\n{screen}");
        }
        assert!(!screen.contains('\u{1b}'));
    }

    #[test]
    fn ages_read_naturally() {
        assert_eq!(age(100, 130), "just now");
        assert_eq!(age(0, 300), "5 min ago");
        assert_eq!(age(0, 7_200), "2 h ago");
        assert_eq!(age(0, 200_000), "2 d ago");
    }
}
