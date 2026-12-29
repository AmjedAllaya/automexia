//! Drawing the screen.

use automexia_git_screen::screen::view::{line, padded, Frame, Line, Style};
use automexia_git_screen::text::{fit, width};

use crate::fix::Suggested;
use crate::inbox::{self, Group, Item, State};
use crate::pull::PullRequest;
use crate::reading;

use super::actions;
use super::compose;
use super::content::{self, Under};
use super::deploys;
use super::found;
use super::model::{Mode, Model, Notice, Target};
use super::steps;
use super::trying;
use super::work;

/// Lines that are not the body: header, context, rule, rule, notice, keys.
const CHROME_ROWS: usize = 6;

const HELP: [(&str, &str); 18] = [
    ("j k ↑ ↓", "Move"),
    ("c", "Reading: comment on the line"),
    ("r v", "Reading: reply; resolve it or open it again"),
    ("a", "Reading: commit the change a comment suggests"),
    ("D", "Record a decision on the pull request's branch"),
    ("H", "Summary: read it commit by commit (n p)"),
    ("t", "Summary: run it in a fresh copy to try it"),
    ("S", "Write the summary and send your review"),
    ("C", "Summary: the checks, a failed one's log, re-run"),
    ("m", "Summary: merge"),
    ("/", "List: search, or open owner/name#12 or a link"),
    ("enter", "Open a pull request, then read its changes"),
    ("esc", "Go back"),
    ("] [", "Reading: the next or the previous file"),
    ("space", "Reading: mark the file viewed and go on"),
    ("i d", "List: your issues; deployments to approve"),
    ("o R", "Open it in the web browser; ask again"),
    ("q", "Leave"),
];

/// How long ago `then` was, briefly.
pub fn age(now: u64, then: u64) -> String {
    let seconds = now.saturating_sub(then);
    match seconds {
        0..=59 => "now".to_owned(),
        60..=3_599 => format!("{}m", seconds / 60),
        3_600..=86_399 => format!("{}h", seconds / 3_600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// What follows a title: its state, where it is from and how old.
fn item_end(item: &Item, with_author: bool, now: u64) -> String {
    let state = state_word(item.state);
    let draft = if item.draft { "draft · " } else { "" };
    let mut end = format!("  {state}{draft}{}", item.repository);
    let author = with_author.then_some(item.author.as_str());
    let age = age(now, item.updated);
    for part in author.into_iter().chain([age.as_str()]) {
        end.push_str(" · ");
        end.push_str(part);
    }
    if !item.label.is_empty() {
        end.push_str(" · ");
        end.push_str(&item.label);
    }
    end
}

/// One pull request in the list, with what fits of its repository and author.
fn item_line(item: &Item, selected: bool, columns: usize, now: u64) -> Line {
    let pointer = if selected { "▸ " } else { "  " };
    let start = format!("{pointer}{}{} ", item.kind.mark(), item.number);
    let room = columns.saturating_sub(width(&start));
    // The title keeps at least half the line. When the rest does not fit,
    // the author goes first, so that the age and account stay.
    let mut end = item_end(item, true, now);
    if width(&end) > room / 2 {
        end = fit(&item_end(item, false, now), room / 2);
    }
    let title = fit(&item.title, room.saturating_sub(width(&end)));
    let gap = room.saturating_sub(width(&title) + width(&end));
    let style = if selected {
        Style::Selected
    } else {
        Style::Plain
    };
    let dim = if selected {
        Style::Selected
    } else {
        Style::Dim
    };
    vec![
        (style, format!("{start}{title}{}", " ".repeat(gap))),
        (dim, end),
    ]
}

fn state_word(state: State) -> &'static str {
    match state {
        State::Open => "",
        State::Merged => "merged · ",
        State::Closed => "closed · ",
    }
}

/// The groups and their pull requests, scrolled so the selected one shows.
fn inbox(model: &Model, columns: usize, rows: usize, now: u64) -> Vec<Line> {
    let mut lines: Vec<Line> = model
        .inbox
        .problems
        .iter()
        .map(|problem| line(Style::Error, problem.clone()))
        .collect();
    let mut chosen = 0;
    let mut group = None;
    for (index, item) in model.inbox.items.iter().enumerate() {
        if group != Some(item.group) {
            group = Some(item.group);
            lines.push(line(Style::Title, item.group.title()));
        }
        if index == model.selected {
            chosen = lines.len();
        }
        lines.push(item_line(item, index == model.selected, columns, now));
    }
    if model.inbox.more {
        lines.push(line(
            Style::Dim,
            "More are on the web: only 50 of each are listed.",
        ));
    }
    let nothing_here = model.beside.hits.is_empty();
    if model.inbox.items.is_empty() && nothing_here && model.notice.is_none() {
        let nothing = match model.query {
            Some(_) => "Nothing matched.",
            None => "No open pull request concerns you.",
        };
        lines.push(line(Style::Plain, nothing));
    }
    if model
        .query
        .as_deref()
        .is_some_and(|query| !inbox::is_scoped(query))
    {
        for hint in [
            "Only pull requests that involve you were searched.",
            "Add repo:owner/name or org:name to look wider.",
        ] {
            lines.push(line(Style::Dim, hint));
        }
    }
    let (beside, hit) = found::list(model, columns);
    if let Some(hit) = hit {
        chosen = lines.len() + hit;
    }
    lines.extend(beside);
    // One line above keeps the group's title in view at the top, and the
    // first pull request keeps what went wrong above it.
    let skip = if model.selected == 0 {
        0
    } else {
        (chosen + 1)
            .saturating_sub(rows)
            .min(chosen.saturating_sub(1))
    };

    lines.into_iter().skip(skip).collect()
}

fn reading_lines(
    model: &mut Model,
    pull: &PullRequest,
    columns: usize,
    rows: usize,
) -> Vec<Line> {
    let Some(file) = pull.files.get(model.file) else {
        return Vec::new();
    };
    let draft = model.draft_of(pull);
    let replies = &model.replies;
    let lines = content::change(pull, file, draft, replies, columns.saturating_sub(1));
    let under = lines.get(model.line.min(lines.len().saturating_sub(1)));
    let thread = under.and_then(|(_, under)| match under {
        Under::Thread(started) => Some(*started),
        _ => None,
    });
    model.on_thread = thread.is_some();
    model.on_suggestion = thread.is_some_and(|started| {
        let found = actions::suggestion(pull, started);
        matches!(found, Some((_, Suggested::Change(_))))
    });
    model.lines = lines.len();
    model.line = model.line.min(lines.len().saturating_sub(1));
    let lowest = (model.line + 1).saturating_sub(rows);
    model.scroll = model.scroll.min(model.line).max(lowest);
    lines
        .into_iter()
        .enumerate()
        .skip(model.scroll)
        .take(rows)
        .map(|(at, (mut parts, _))| {
            // A symbol as well as a style tells where the cursor is.
            let mark = if at == model.line {
                (Style::Selected, "▸".to_owned())
            } else {
                (Style::Plain, " ".to_owned())
            };
            parts.insert(0, mark);
            parts
        })
        .collect()
}

/// The second line: where in the pull request the screen is.
fn context(model: &Model, pull: Option<&PullRequest>) -> Line {
    let waiting = model
        .inbox
        .items
        .iter()
        .filter(|item| item.group == Group::ReviewRequested)
        .count();
    match (model.mode, pull) {
        (Mode::Issues, _) => {
            let open = model.work.assigned.issues.len();
            line(Style::Plain, format!("{open} open, assigned to you"))
        }
        (Mode::Issue, _) => line(Style::Dim, "Assigned to you"),
        (Mode::Found, _) => {
            let title = model.beside.open.as_ref().map(|(hit, _)| hit.title.clone());
            line(Style::Plain, title.unwrap_or_default())
        }
        (Mode::Deployments, _) => {
            let waiting = model.deploys.waiting.deployments.len();
            line(Style::Plain, format!("{waiting} waiting for your approval"))
        }
        (Mode::Commit, _) => model.steps.as_ref().map_or_else(Line::new, steps::heading),
        (Mode::Reading, Some(pull)) => {
            let Some(file) = pull.files.get(model.file) else {
                return Line::new();
            };
            let mut parts = line(
                Style::Title,
                format!("{}/{}  {}", model.file + 1, pull.files.len(), file.path),
            );
            let why = match pull.alerts.key_line(&file.path) {
                Some(number) => Some(format!("key or token on line {number}")),
                None => reading::risk(file).map(str::to_owned),
            };
            if let Some(why) = why {
                parts.push((Style::Warning, format!("  ! {why}")));
            }
            if model.is_viewed(model.file) {
                parts.push((Style::Added, "  ✓ viewed".to_owned()));
            }
            parts
        }
        (
            Mode::Brief
            | Mode::Submit
            | Mode::Checks
            | Mode::Log
            | Mode::Merge
            | Mode::Commits
            | Mode::Trial,
            Some(pull),
        ) => line(
            Style::Dim,
            format!("read at {}", pull.commit.get(..7).unwrap_or(&pull.commit)),
        ),
        _ => match &model.query {
            Some(query) => line(Style::Plain, format!("Search: {query}")),
            None => line(Style::Plain, format!("{waiting} waiting for your review")),
        },
    }
}

fn hints(model: &Model) -> &'static str {
    if model.typing.is_some() {
        return "enter search   esc cancel";
    }
    if let Some(writing) = &model.writing {
        return match writing.target {
            Target::Line(_) => "esc or ctrl+s keep   clear the words to remove it",
            Target::Summary => "esc or ctrl+s keep",
            Target::Reply { .. } => "esc or ctrl+s, then y sends it",
            Target::Decision => "esc or ctrl+s, then y commits it",
            Target::Trial => "enter go on   esc cancel",
        };
    }
    if model.confirm.is_some() {
        return "y yes   any other key no";
    }
    match model.mode {
        Mode::Submit if model.tried_here().is_some() => {
            "enter send  e summary  t add the trial  x delete comment  esc back"
        }
        Mode::Submit => "enter send   e summary   x delete comment   esc back",
        Mode::Checks => "enter log   r run failed again   o web   esc back",
        Mode::Log => "j k scroll   o web   esc back",
        Mode::Merge => "enter choose   R ask again   o web   esc back",
        Mode::Inbox if model.query.is_some() => {
            "enter open   / search   esc back   o web   ? keys   q quit"
        }
        Mode::Inbox => "enter open  / search  i issues  d deploys  o web  ? keys  q quit",
        Mode::Deployments => "a approve   x reject   R refresh   esc back   ? keys",
        Mode::Found => "j k scroll   esc back   ? keys",
        Mode::Issues => "enter read   b branch   o web   R refresh   esc back   ? keys",
        Mode::Issue => "b branch   j k scroll   o web   R again   esc back   ? keys",
        Mode::Brief => {
            "enter read  S review  C checks  H commits  t try  m merge  D decide  ? keys"
        }
        Mode::Commits => "enter read   o web   esc back   ? keys",
        Mode::Commit => "] [ file   n p commit   esc commits   ? keys",
        Mode::Reading if model.on_suggestion => {
            "a apply   r reply   v resolve   esc back   ? keys"
        }
        Mode::Reading if model.on_thread => "r reply   v resolve   esc back   ? keys",
        Mode::Reading => "space viewed   c comment   S send   ] next   esc back   ? keys",
        Mode::Trial => trying::hints(model.trial.as_ref()),
        Mode::Help => "esc back",
    }
}

/// What the mode on screen shows between the rules.
fn mode_body(model: &mut Model, columns: usize, rows: usize, now: u64) -> Vec<Line> {
    match model.mode {
        Mode::Submit => model
            .pull
            .as_ref()
            .map_or_else(Vec::new, |pull| compose::submit(model, pull, columns, rows)),
        Mode::Checks => model
            .pull
            .as_ref()
            .map_or_else(Vec::new, |pull| actions::checks(model, pull, rows)),
        Mode::Log => actions::log(model, columns, rows),
        Mode::Merge => match (&model.merging, &model.pull) {
            (Some(merging), Some(pull)) => actions::merging(merging, pull, columns, rows),
            _ => Vec::new(),
        },
        Mode::Inbox => inbox(model, columns, rows, now),
        Mode::Issues => work::list(&model.work, columns, rows, now),
        Mode::Issue => work::read(&mut model.work, columns, rows),
        Mode::Deployments => deploys::list(&model.deploys, columns, rows, now),
        Mode::Found => found::read(&mut model.beside, columns, rows),
        Mode::Commits => model
            .steps
            .as_ref()
            .map_or_else(Vec::new, |steps| steps::list(steps, columns, rows, now)),
        Mode::Commit => model
            .steps
            .as_mut()
            .map_or_else(Vec::new, |steps| steps::change(steps, columns, rows)),
        Mode::Trial => model
            .trial
            .as_ref()
            .map_or_else(Vec::new, |trial| trying::view(trial, columns, rows)),
        Mode::Help => HELP
            .iter()
            .map(|(keys, meaning)| {
                let mut parts = line(Style::Title, format!("{keys:<9}"));
                parts.push((Style::Plain, (*meaning).to_owned()));
                parts
            })
            .collect(),
        Mode::Brief => model.pull.as_ref().map_or_else(Vec::new, |pull| {
            let lines = content::brief(model, pull, columns);
            let last = lines.len().saturating_sub(rows);
            lines
                .into_iter()
                .skip(model.brief_scroll.min(last))
                .collect()
        }),
        Mode::Reading => match model.pull.take() {
            Some(pull) => {
                let lines = reading_lines(model, &pull, columns, rows);
                model.pull = Some(pull);
                lines
            }
            None => Vec::new(),
        },
    }
}

/// The screen at `columns` by `rows`, with ages counted from `now`.
pub fn render(model: &mut Model, columns: usize, rows: usize, now: u64) -> Frame {
    let body_rows = rows.saturating_sub(CHROME_ROWS).max(1);
    model.page = body_rows.saturating_sub(1).max(1);
    model.columns = columns;
    let pull = model.pull.take();
    let header = match (model.mode, &pull) {
        (Mode::Issue, _) => {
            let open = model.work.open.as_ref();
            let reference = open.map(|(issue, _)| issue.reference());
            line(Style::Title, reference.unwrap_or_default())
        }
        (Mode::Issues, _) => line(Style::Title, "Reviews · issues"),
        (Mode::Deployments, _) => line(Style::Title, "Reviews · deployments"),
        (Mode::Found, _) => line(Style::Title, "Reviews · search"),
        (mode, Some(pull)) if mode != Mode::Inbox && mode != Mode::Help => line(
            Style::Title,
            format!("{} {}{}", pull.repository, pull.kind.mark(), pull.number),
        ),
        _ => line(Style::Title, "Reviews"),
    };
    // The pull request is put back for the parts that ask the model about it.
    model.pull = pull;
    let context = context(model, model.pull.as_ref());
    // Where the editor's cursor is within the body.
    let (body, editor) = match &model.writing {
        Some(writing) => {
            let (lines, at) = compose::writing(writing, columns, body_rows);
            (lines, Some(at))
        }
        None => (mode_body(model, columns, body_rows, now), None),
    };
    let mut cursor_column = None;
    let asked = model
        .confirm
        .as_ref()
        .map(|confirm| line(Style::Warning, confirm.question.clone()));
    let notice = match (&model.typing, &model.notice) {
        (Some(typed), _) => {
            let (shown, column) = search_line(typed, columns);
            cursor_column = Some(column);
            line(Style::Plain, shown)
        }
        (None, Some(Notice::Info(text))) => line(Style::Plain, text.clone()),
        (None, Some(Notice::Error(text))) => line(Style::Error, text.clone()),
        (None, None) => Line::new(),
    };
    let notice = asked.unwrap_or(notice);
    let rule = line(Style::Dim, "─".repeat(columns));
    let mut lines = vec![header, context, rule.clone()];
    let mut body = body.into_iter();
    lines.extend((0..body_rows).map(|_| body.next().unwrap_or_default()));
    let notice_row = lines.len() + 1;
    lines.extend([rule, notice, line(Style::Dim, hints(model))]);
    lines.truncate(rows);
    // The body starts under the header, the context and a rule.
    let cursor = editor
        .map(|(column, row)| (column, row + 3))
        .or_else(|| cursor_column.map(|column| (column, notice_row)))
        .filter(|(_, row)| *row < rows)
        .and_then(|(column, row)| Some((column.try_into().ok()?, row.try_into().ok()?)));
    Frame {
        lines: lines
            .into_iter()
            .map(|parts| padded(parts, columns))
            .collect(),
        cursor,
    }
}

/// The search being typed, its end kept in view, and the cursor's column.
fn search_line(typed: &str, columns: usize) -> (String, usize) {
    // One column for the slash and one for the cursor after the text.
    let room = columns.saturating_sub(2);
    let mut kept = typed;
    while width(kept) > room {
        let mut characters = kept.chars();
        characters.next();
        kept = characters.as_str();
    }
    let shown = format!("/{kept}");
    let column = width(&shown).min(columns.saturating_sub(1));
    (shown, column)
}

/// The inbox as plain text, for pipes, scripts and screen readers.
pub fn plain(model: &Model, now: u64) -> String {
    let mut out = String::new();
    let mut group = None;
    for item in &model.inbox.items {
        if group != Some(item.group) {
            group = Some(item.group);
            out.push_str(item.group.title());
            out.push_str(":\n");
        }
        let draft = if item.draft { " (draft)" } else { "" };
        let label = match item.label.as_str() {
            "" => String::new(),
            label => format!(", as {label}"),
        };
        out.push_str(&format!(
            "  {}  {}{draft}  by {}, {}{label}\n",
            item.reference(),
            item.title,
            item.author,
            age(now, item.updated)
        ));
    }
    if model.inbox.items.is_empty() {
        out.push_str("No open pull request concerns you.\n");
    }
    for problem in &model.inbox.problems {
        out.push_str(problem);
        out.push('\n');
    }
    out
}
