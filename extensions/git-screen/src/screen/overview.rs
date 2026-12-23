//! The list of repositories under a folder, and the keys that move through it.

use std::io;
use std::path::{Path, PathBuf};

use super::keys::{Key, Parser};
use super::terminal::Terminal;
use super::view::{line, padded, Frame, Line, Style};
use super::{Session, WAIT_MILLISECONDS};
use crate::command::HostFacts;
use crate::git::Git;
use crate::overview::{self, Repository, State, Summary, MAX_DEPTH, MAX_REPOSITORIES};
use crate::text::{fit, printable, width};

/// Most columns a name and a branch take, so that the notes stay in sight.
const NAME_COLUMNS: usize = 40;
const BRANCH_COLUMNS: usize = 24;
/// Lines that are not repositories: title, rule, rule, notice and keys.
const CHROME_ROWS: usize = 5;

/// What a key asks of the loop.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    Stay,
    Open(PathBuf),
    ReadAgain,
    Leave,
}

#[derive(Debug)]
pub struct List {
    root: PathBuf,
    repositories: Vec<Repository>,
    /// Not everything below the folder was looked at.
    more: bool,
    selected: usize,
    /// The first repository on screen.
    top: usize,
    notice: Option<String>,
}

/// Those with something to see come first, then those not read.
fn rank(state: &State) -> u8 {
    match state {
        State::Read(summary) if summary.needs_a_look() => 0,
        State::Failed(_) | State::NotRead => 1,
        State::Read(_) => 2,
    }
}

fn notes(summary: &Summary) -> String {
    let mut notes = Vec::new();
    if let Some(operation) = summary.unfinished {
        notes.push(format!("{operation} not finished"));
    }
    if summary.changed > 0 {
        notes.push(format!("{} changed", summary.changed));
    }
    if summary.unpushed > 0 {
        notes.push(format!("↑{} to push", summary.unpushed));
    }
    if summary.stashes > 0 {
        notes.push(format!("{} set aside", summary.stashes));
    }
    if summary.behind > 0 {
        notes.push(format!("↓{} to pull", summary.behind));
    }
    if !summary.remote {
        notes.push("no remote".to_owned());
    } else if notes.is_empty() {
        notes.push("clean".to_owned());
    }
    notes.join(", ")
}

impl List {
    pub fn new(root: PathBuf, mut repositories: Vec<Repository>, more: bool) -> Self {
        repositories.sort_by_key(|repository| rank(&repository.state));
        Self {
            root,
            repositories,
            more,
            selected: 0,
            top: 0,
            notice: None,
        }
    }

    /// The folder's place under the one looked in.
    fn name(&self, repository: &Repository) -> String {
        let below = repository.folder.strip_prefix(&self.root).ok();
        let shown = below
            .filter(|path| !path.as_os_str().is_empty())
            .or_else(|| repository.folder.file_name().map(Path::new))
            .unwrap_or(&repository.folder);
        printable(shown.as_os_str().as_encoded_bytes())
    }

    fn title(&self) -> String {
        let waiting = self
            .repositories
            .iter()
            .filter(|repository| rank(&repository.state) == 0)
            .count();
        let root = printable(self.root.as_os_str().as_encoded_bytes());
        format!(
            "Repositories in {root}   {waiting} of {} need a look",
            self.repositories.len()
        )
    }

    /// The columns of one repository: name, branch and notes.
    fn row(&self, repository: &Repository) -> (String, String, Style, String) {
        let name = self.name(repository);
        match &repository.state {
            State::Read(summary) => {
                let branch = summary.branch.as_deref().unwrap_or("no branch");
                let style = if summary.needs_a_look() {
                    Style::Warning
                } else {
                    Style::Dim
                };
                (name, printable(branch.as_bytes()), style, notes(summary))
            }
            State::NotRead => (
                name,
                String::new(),
                Style::Dim,
                "has programs of its own: enter to read it".to_owned(),
            ),
            State::Failed(why) => (name, String::new(), Style::Error, why.clone()),
        }
    }

    /// The rows as columns that line up.
    fn rows(&self) -> Vec<(String, String, Style, String)> {
        let rows: Vec<_> = self
            .repositories
            .iter()
            .map(|repository| self.row(repository))
            .collect();
        let widest = |column: fn(&(String, String, Style, String)) -> &str, most| {
            rows.iter()
                .map(|row| width(column(row)))
                .max()
                .unwrap_or(0)
                .min(most)
        };
        let name = widest(|row| &row.0, NAME_COLUMNS);
        let branch = widest(|row| &row.1, BRANCH_COLUMNS);
        let pad = |text: &str, columns: usize| {
            let text = fit(text, columns);
            let spaces = " ".repeat(columns - width(&text));
            format!("{text}{spaces}")
        };
        rows.iter()
            .map(|(first, second, style, notes)| {
                (pad(first, name), pad(second, branch), *style, notes.clone())
            })
            .collect()
    }

    fn empty() -> String {
        format!("No Git repository here or in the {MAX_DEPTH} levels of folders below.")
    }

    fn limit() -> String {
        format!(
            "Looked {MAX_DEPTH} folders deep, at up to {MAX_REPOSITORIES} repositories."
        )
    }

    pub fn frame(&mut self, columns: usize, rows: usize) -> Frame {
        let columns = columns.max(1);
        let room = rows.saturating_sub(CHROME_ROWS).max(1);
        self.top = self
            .top
            .clamp(self.selected.saturating_sub(room - 1), self.selected);
        let rule = line(Style::Dim, "─".repeat(columns));
        let mut lines = vec![line(Style::Title, self.title()), rule.clone()];
        if self.repositories.is_empty() {
            lines.push(line(Style::Plain, Self::empty()));
        }
        for (index, (name, branch, style, notes)) in self
            .rows()
            .into_iter()
            .enumerate()
            .skip(self.top)
            .take(room)
        {
            let (mark, shown) = if index == self.selected {
                ("▸ ", Style::Selected)
            } else {
                ("  ", Style::Plain)
            };
            let row: Line = vec![
                (shown, format!("{mark}{name}")),
                (Style::Plain, format!("  {branch}  ")),
                (style, notes),
            ];
            lines.push(row);
        }
        lines.resize(rows.saturating_sub(3).max(lines.len()), Line::new());
        lines.push(rule);
        let notice = self
            .notice
            .clone()
            .or_else(|| self.more.then(Self::limit))
            .unwrap_or_default();
        lines.push(line(Style::Plain, notice));
        lines.push(line(Style::Dim, "enter open   r read again   q quit"));
        Frame {
            lines: lines
                .into_iter()
                .take(rows)
                .map(|parts| padded(parts, columns))
                .collect(),
            cursor: None,
        }
    }

    /// The list as text, for a pipe.
    pub fn plain(&self) -> String {
        let mut out = format!("{}\n", self.title());
        if self.repositories.is_empty() {
            out.push_str(&Self::empty());
            out.push('\n');
        }
        for (name, branch, _, notes) in self.rows() {
            out.push_str(format!("{name}  {branch}  {notes}").trim_end());
            out.push('\n');
        }
        if self.more {
            out.push_str(&Self::limit());
            out.push('\n');
        }
        out
    }

    pub fn key(&mut self, key: &Key) -> Step {
        self.notice = None;
        let last = self.repositories.len().saturating_sub(1);
        match key {
            Key::Char('j') | Key::Down => self.selected = (self.selected + 1).min(last),
            Key::Char('k') | Key::Up => self.selected = self.selected.saturating_sub(1),
            Key::Char('g') | Key::Home => self.selected = 0,
            Key::Char('G') | Key::End => self.selected = last,
            Key::Enter => {
                if let Some(repository) = self.repositories.get(self.selected) {
                    return Step::Open(repository.folder.clone());
                }
            }
            Key::Char('r') => return Step::ReadAgain,
            Key::Char('q') | Key::Escape | Key::Control('c') => return Step::Leave,
            _ => {}
        }
        Step::Stay
    }

    /// Put a newer reading of a repository where the old one was, so the list
    /// does not jump while it is being worked through.
    fn replace(&mut self, newer: Repository) {
        if let Some(old) = self
            .repositories
            .iter_mut()
            .find(|repository| repository.folder == newer.folder)
        {
            *old = newer;
        }
    }

    /// Look below the folder again.
    fn read_again(&mut self, program: &Path) {
        let found = overview::find(&self.root);
        let repositories = overview::read_all(program, &found.folders);
        let selected = self.selected;
        *self = Self::new(self.root.clone(), repositories, found.more);
        self.selected = selected.min(self.repositories.len().saturating_sub(1));
        self.notice = Some("Read again.".to_owned());
    }
}

/// Show the screen of one repository. The shell's choice of repository and
/// author belongs to the folder it is in, not to the one chosen here.
fn open(program: &Path, folder: &Path, host: &HostFacts) -> Result<(), String> {
    let git = Git::open_apart(program.to_owned(), folder, Vec::new())
        .map_err(|error| error.to_string())?;
    super::run(Session::new(git, host))
        .map_err(|error| format!("The screen stopped: {error}"))
}

/// Show the list on the terminal until the person leaves.
pub fn run(mut list: List, program: &Path, host: &HostFacts) -> io::Result<()> {
    let mut terminal = Terminal::enter()?;
    let mut parser = Parser::default();
    let mut size = (0, 0);
    let mut draw = true;
    loop {
        let current = terminal.size();
        draw |= current != size;
        size = current;
        if draw {
            terminal.draw(&list.frame(size.0, size.1))?;
            draw = false;
        }
        let bytes = terminal.read(WAIT_MILLISECONDS)?;
        let keys = if bytes.is_empty() {
            parser.flush().into_iter().collect()
        } else {
            parser.feed(&bytes)
        };
        for key in keys {
            draw = true;
            match list.key(&key) {
                Step::Stay => {}
                Step::Leave => return Ok(()),
                Step::ReadAgain => list.read_again(program),
                Step::Open(folder) => {
                    // The repository's screen takes the terminal over.
                    drop(terminal);
                    let opened = open(program, &folder, host);
                    terminal = Terminal::enter()?;
                    parser = Parser::default();
                    list.replace(overview::read(program, &folder));
                    list.notice = opened.err();
                    size = (0, 0);
                    // Keys typed for that screen do not move the list.
                    break;
                }
            }
        }
    }
}
