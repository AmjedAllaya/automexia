//! Reading a pull request one commit at a time, as it was built. Nothing is
//! written from here: comments belong to the whole change.

use std::collections::BTreeMap;

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::{line, Line, Style};
use automexia_git_screen::text::{fit_end, width};

use crate::commits::Commit;
use crate::pull::{ChangedFile, PullRequest};
use crate::reading;

use super::content;
use super::model::{Effect, Mode, Model};
use super::view::age;

/// The commits of the pull request on screen, and the one being read.
#[derive(Clone, Debug, Default)]
pub struct Steps {
    pub commits: Vec<Commit>,
    /// There are more than are listed.
    pub more: bool,
    /// The commit under the cursor.
    pub row: usize,
    pub open: Option<Opened>,
}

/// One commit's changes, drawn like a pull request's.
#[derive(Clone, Debug)]
pub struct Opened {
    /// The pull request with only this commit's files and no comments.
    view: PullRequest,
    file: usize,
    line: usize,
    scroll: usize,
    lines: usize,
}

impl Model {
    /// Show the commits of the pull request on screen.
    pub fn show_commits(&mut self, commits: Vec<Commit>, more: bool) {
        self.steps = Some(Steps {
            commits,
            more,
            ..Steps::default()
        });
        self.mode = Mode::Commits;
    }

    /// Show what the commit under the cursor changed.
    pub fn show_commit(&mut self, mut files: Vec<ChangedFile>) {
        let (Some(steps), Some(pull)) = (&mut self.steps, &self.pull) else {
            return;
        };
        reading::order(&mut files);
        let view = PullRequest {
            files,
            line_comments: Vec::new(),
            ..pull.clone()
        };
        steps.open = Some(Opened {
            view,
            file: 0,
            line: 0,
            scroll: 0,
            lines: 0,
        });
        self.mode = Mode::Commit;
    }

    /// Ask for the changes of commit `row`, if there is one.
    fn read_commit(&mut self, row: usize) -> Option<Effect> {
        let steps = self.steps.as_mut()?;
        let commit = steps.commits.get(row)?;
        steps.row = row;
        let sha = commit.sha.clone();
        Some(Effect::Commit { sha })
    }

    pub(super) fn commits_key(&mut self, key: &Key) -> Option<Effect> {
        let steps = self.steps.as_mut()?;
        let last = steps.commits.len().saturating_sub(1);
        match key {
            Key::Char('j') | Key::Down => steps.row = (steps.row + 1).min(last),
            Key::Char('k') | Key::Up => steps.row = steps.row.saturating_sub(1),
            Key::Char('g') | Key::Home => steps.row = 0,
            Key::Char('G') | Key::End => steps.row = last,
            Key::Enter | Key::Right | Key::Char('l') => {
                let row = steps.row;
                return self.read_commit(row);
            }
            Key::Escape | Key::Left | Key::Char('h') => self.mode = Mode::Brief,
            _ => {}
        }
        None
    }

    pub(super) fn commit_key(&mut self, key: &Key) -> Option<Effect> {
        let page = self.page;
        let steps = self.steps.as_mut()?;
        let (row, commits) = (steps.row, steps.commits.len());
        let open = steps.open.as_mut()?;
        let last = open.lines.saturating_sub(1);
        let files = open.view.files.len();
        let mut file = open.file;
        match key {
            Key::Char('j') | Key::Down => open.line = (open.line + 1).min(last),
            Key::Char('k') | Key::Up => open.line = open.line.saturating_sub(1),
            Key::Char('g') | Key::Home => open.line = 0,
            Key::Char('G') | Key::End => open.line = last,
            Key::PageDown | Key::Control('d') => {
                open.line = (open.line + page).min(last);
            }
            Key::PageUp | Key::Control('u') => {
                open.line = open.line.saturating_sub(page);
            }
            Key::Char(']') if file + 1 < files => file += 1,
            Key::Char('[') => file = file.saturating_sub(1),
            Key::Char('n') if row + 1 < commits => return self.read_commit(row + 1),
            Key::Char('p') if row > 0 => return self.read_commit(row - 1),
            Key::Escape | Key::Left | Key::Char('h') => self.mode = Mode::Commits,
            _ => {}
        }
        if file != open.file {
            (open.file, open.line, open.scroll) = (file, 0, 0);
        }
        None
    }
}

/// The list of commits.
pub fn list(steps: &Steps, columns: usize, rows: usize, now: u64) -> Vec<Line> {
    let count = steps.commits.len();
    let many = if steps.more {
        format!("The first {count} commits")
    } else {
        content::plural(count as u64, "commit")
    };
    let mut lines = vec![line(Style::Dim, format!("{many}, oldest first"))];
    let shown = rows.saturating_sub(1).max(1);
    let first = (steps.row + 1).saturating_sub(shown);
    for (at, commit) in steps.commits.iter().enumerate().skip(first).take(shown) {
        let selected = at == steps.row;
        let pointer = if selected { "▸" } else { " " };
        let short = commit.sha.get(..7).unwrap_or(&commit.sha);
        let start = format!("{pointer} {short}  ");
        let who = match commit.when {
            0 => format!("  {}", commit.author),
            when => format!("  {} · {}", commit.author, age(now, when)),
        };
        let room = columns.saturating_sub(width(&start) + width(&who));
        let title = fit_end(&commit.title, room);
        let gap = " ".repeat(room.saturating_sub(width(&title)));
        let style = if selected {
            Style::Selected
        } else {
            Style::Plain
        };
        lines.push(vec![
            (style, format!("{start}{title}{gap}")),
            (Style::Dim, who),
        ]);
    }
    lines
}

/// What is read, for the line under the header.
pub fn heading(steps: &Steps) -> Line {
    let Some(open) = &steps.open else {
        return Line::new();
    };
    let commit = steps.commits.get(steps.row);
    let title = commit.map_or("", |commit| commit.title.as_str());
    let text = format!("commit {}/{}  {title}", steps.row + 1, steps.commits.len());
    let mut parts = line(Style::Title, text);
    if let Some(file) = open.view.files.get(open.file) {
        let place = format!(
            "  ·  {}/{}  {}",
            open.file + 1,
            open.view.files.len(),
            file.path
        );
        parts.push((Style::Plain, place));
    }
    parts
}

/// The changes of the commit being read.
pub fn change(steps: &mut Steps, columns: usize, rows: usize) -> Vec<Line> {
    let Some(open) = &mut steps.open else {
        return Vec::new();
    };
    let Some(file) = open.view.files.get(open.file) else {
        return vec![line(Style::Dim, "This commit changed no file.")];
    };
    let no_replies = BTreeMap::new();
    let room = columns.saturating_sub(1);
    let lines = content::change(&open.view, file, None, &no_replies, room);
    open.lines = lines.len();
    open.line = open.line.min(lines.len().saturating_sub(1));
    let lowest = (open.line + 1).saturating_sub(rows);
    open.scroll = open.scroll.min(open.line).max(lowest);
    lines
        .into_iter()
        .enumerate()
        .skip(open.scroll)
        .take(rows)
        .map(|(at, (mut parts, _))| {
            // A symbol as well as a style tells where the cursor is.
            let mark = if at == open.line {
                (Style::Selected, "▸".to_owned())
            } else {
                (Style::Plain, " ".to_owned())
            };
            parts.insert(0, mark);
            parts
        })
        .collect()
}
