//! The work assigned to you: the list, one issue and what was written on it,
//! and the branch started for it.

use std::path::PathBuf;

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::{line, Line, Style};
use automexia_git_screen::text::{fit, printable, width};

use crate::issues::{self, Assigned, Discussion, Issue};

use super::actions::Confirm;
use super::content::{plural, wrap};
use super::model::{Effect, Mode, Model};
use super::view::age;

#[derive(Debug, Default)]
pub struct Work {
    pub assigned: Assigned,
    pub selected: usize,
    /// The one being read.
    pub open: Option<(Issue, Discussion)>,
    /// The first line of it shown.
    pub scroll: usize,
    /// The folder the screen was started in, where a branch is started.
    pub here: Option<PathBuf>,
}

impl Work {
    fn selected_issue(&self) -> Option<&Issue> {
        self.assigned.issues.get(self.selected)
    }
}

impl Model {
    /// Show the list just read, keeping the cursor on the same issue.
    pub fn show_issues(&mut self, assigned: Assigned) {
        let work = &mut self.work;
        let kept = work.selected_issue().map(Issue::reference);
        let last = assigned.issues.len().saturating_sub(1);
        work.selected = kept
            .and_then(|kept| {
                let mut all = assigned.issues.iter();
                all.position(|issue| issue.reference() == kept)
            })
            .unwrap_or_else(|| work.selected.min(last));
        work.assigned = assigned;
        self.mode = Mode::Issues;
    }

    /// Show an issue just read. Reading it again keeps the place.
    pub fn show_issue(&mut self, issue: Issue, discussion: Discussion) {
        let work = &mut self.work;
        let again = work
            .open
            .as_ref()
            .is_some_and(|(old, _)| old.reference() == issue.reference());
        if !again || self.mode != Mode::Issue {
            work.scroll = 0;
        }
        work.open = Some((issue, discussion));
        self.mode = Mode::Issue;
    }

    /// Ask for the `y` that makes a branch for `issue`, starting at `from`.
    pub(super) fn ask_to_start(&mut self, issue: &Issue, from: &str) {
        let name = issues::branch_name(issue.number, &issue.title);
        let from = match from {
            "HEAD" => "what is checked out".to_owned(),
            from => printable(from.as_bytes()),
        };
        let question = |name: &str| format!("Switch to new {name} from {from}? y / n");
        // The name is shortened before the question is cut off.
        let room = self.columns.saturating_sub(width(&question("")));
        self.confirm = Some(Confirm {
            question: question(&fit(&name, room.max(8))),
            effect: Effect::StartBranch {
                issue: issue.clone(),
            },
        });
    }

    /// The keys of both screens.
    pub(super) fn work_key(&mut self, key: &Key) -> Option<Effect> {
        let reading = self.mode == Mode::Issue;
        let issue = match &self.work.open {
            Some((issue, _)) if reading => Some(issue.clone()),
            _ => self.work.selected_issue().cloned(),
        };
        let work = &mut self.work;
        let last = work.assigned.issues.len().saturating_sub(1);
        match key {
            // Drawing brings it back to the last line.
            Key::Char('j') | Key::Down if reading => {
                work.scroll = work.scroll.saturating_add(1);
            }
            Key::Char('k') | Key::Up if reading => {
                work.scroll = work.scroll.saturating_sub(1);
            }
            Key::PageDown | Key::Control('d') if reading => {
                work.scroll = work.scroll.saturating_add(self.page);
            }
            Key::PageUp | Key::Control('u') if reading => {
                work.scroll = work.scroll.saturating_sub(self.page);
            }
            Key::Char('j') | Key::Down => {
                work.selected = (work.selected + 1).min(last);
            }
            Key::Char('k') | Key::Up => {
                work.selected = work.selected.saturating_sub(1);
            }
            Key::Char('g') | Key::Home if reading => work.scroll = 0,
            Key::Char('g') | Key::Home => work.selected = 0,
            Key::Char('G') | Key::End if reading => work.scroll = usize::MAX,
            Key::Char('G') | Key::End => work.selected = last,
            Key::Enter | Key::Right | Key::Char('l') if !reading => {
                return issue.map(|issue| Effect::ReadIssue { issue });
            }
            Key::Char('b') => {
                return issue.map(|issue| Effect::PrepareBranch { issue });
            }
            Key::Char('o') => {
                return issue.map(|issue| Effect::BrowseIssue { issue });
            }
            Key::Char('R') if reading => {
                return issue.map(|issue| Effect::ReadIssue { issue });
            }
            Key::Char('R') => return Some(Effect::Issues),
            Key::Escape | Key::Left | Key::Char('h') => {
                self.mode = if reading { Mode::Issues } else { Mode::Inbox };
            }
            _ => {}
        }
        None
    }
}

/// One issue in the list, with what fits of its labels and repository.
fn issue_line(issue: &Issue, selected: bool, columns: usize, now: u64) -> Line {
    let pointer = if selected { "▸ " } else { "  " };
    let start = format!("{pointer}#{} ", issue.number);
    let room = columns.saturating_sub(width(&start));
    let mut end = String::from("  ");
    for label in &issue.labels {
        end.push_str(&format!("[{label}] "));
    }
    let mut place = format!("{} · {}", issue.repository, age(now, issue.updated));
    if !issue.label.is_empty() {
        place.push_str(&format!(" · {}", issue.label));
    }
    // The title keeps at least half the line, and the labels go first.
    if width(&end) + width(&place) > room / 2 {
        end = String::from("  ");
    }
    end.push_str(&place);
    let end = fit(&end, room / 2);
    let title = fit(&issue.title, room.saturating_sub(width(&end)));
    let gap = room.saturating_sub(width(&title) + width(&end));
    let (style, dim) = if selected {
        (Style::Selected, Style::Selected)
    } else {
        (Style::Plain, Style::Dim)
    };
    vec![
        (style, format!("{start}{title}{}", " ".repeat(gap))),
        (dim, end),
    ]
}

/// The list, scrolled so the selected one shows.
pub fn list(work: &Work, columns: usize, rows: usize, now: u64) -> Vec<Line> {
    let assigned = &work.assigned;
    let mut lines: Vec<Line> = assigned
        .problems
        .iter()
        .map(|problem| line(Style::Error, problem.clone()))
        .collect();
    let mut chosen = 0;
    for (at, issue) in assigned.issues.iter().enumerate() {
        let selected = at == work.selected;
        if selected {
            chosen = lines.len();
        }
        lines.push(issue_line(issue, selected, columns, now));
    }
    if assigned.more {
        let many = issues::MAX_ISSUES;
        let more = format!("More are on the web: {many} of each are listed.");
        lines.push(line(Style::Dim, more));
    }
    if assigned.issues.is_empty() {
        lines.push(line(Style::Plain, "No open issue is assigned to you."));
    }
    let skip = match work.selected {
        0 => 0,
        _ => (chosen + 1).saturating_sub(rows),
    };
    lines.into_iter().skip(skip).collect()
}

/// Everything about the issue being read.
fn whole(issue: &Issue, discussion: &Discussion, columns: usize) -> Vec<Line> {
    let styled = |style: Style, text: &str| {
        wrap(text, columns)
            .into_iter()
            .map(move |one| line(style, one))
    };
    let mut lines: Vec<Line> = styled(Style::Title, &issue.title).collect();
    if !issue.labels.is_empty() {
        lines.extend(styled(Style::Dim, &issue.labels.join(" · ")));
    }
    lines.push(Line::new());
    if discussion.description.is_empty() {
        lines.push(line(Style::Dim, "No description."));
    }
    for text in &discussion.description {
        lines.extend(styled(Style::Plain, text));
    }
    for (who, said) in &discussion.comments {
        lines.push(Line::new());
        lines.push(line(Style::Title, format!("{who}:")));
        for text in said {
            lines.extend(styled(Style::Plain, text));
        }
    }
    if discussion.comments.len() >= issues::MAX_COMMENTS {
        let many = plural(issues::MAX_COMMENTS as u64, "comment");
        let more = format!("Only the first {many} are shown.");
        lines.push(line(Style::Dim, more));
    }
    lines
}

/// The issue being read, from where it is scrolled to.
pub fn read(work: &mut Work, columns: usize, rows: usize) -> Vec<Line> {
    let Some((issue, discussion)) = &work.open else {
        return Vec::new();
    };
    let lines = whole(issue, discussion, columns);
    work.scroll = work.scroll.min(lines.len().saturating_sub(rows));
    lines.into_iter().skip(work.scroll).collect()
}
