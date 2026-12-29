//! What the screen shows and what each key means.
//!
//! This is plain data: a key changes it and may ask for one [`Effect`], which
//! the session carries out. Nothing here touches Git or the terminal, so every
//! key can be tested without either.

use crate::actions;
use crate::branches::Branch;
use crate::checks::Findings;
use crate::conflict::{Conflicted, Side};
use crate::diff::Diff;
use crate::history::Commit;
use crate::patch::Patch;
use crate::pick::{Chosen, Way};
use crate::propose::Request;
use crate::screen::blame::{Asked, Shown};
use crate::screen::branches::Branches;
use crate::screen::compare::Shown as Compared;
use crate::screen::history::History;
use crate::screen::keys::Key;
use crate::screen::propose::Compose;
use crate::screen::stashes::Stashes;
use crate::screen::tidy::Tidy;
use crate::stash::Stash;
use crate::status::{Change, Entry, RepoPath, Status};
use crate::submodule;
use crate::sync::Replacement;
use crate::tidy::Plan;
use crate::undo::Step;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Conflicts,
    Staged,
    Changes,
}

/// One line of the list: a file in one of the sections. A file with a staged
/// and an unstaged change appears in both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub section: Section,
    pub entry: usize,
}

/// What the screen is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    /// The changed files.
    Changes,
    /// The commits.
    History,
    Branches,
    /// Changes set aside.
    Stashes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Focus {
    List,
    Diff,
}

/// A small editor for a commit message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextArea {
    pub text: String,
    /// A byte position on a character boundary.
    pub cursor: usize,
}

/// Longest commit message typed or pasted here.
const MAX_MESSAGE_BYTES: usize = 64 * 1024;

impl TextArea {
    pub fn new(text: String) -> Self {
        let cursor = text.len();
        Self { text, cursor }
    }

    fn before(&self) -> &str {
        self.text.get(..self.cursor).unwrap_or_default()
    }

    fn after(&self) -> &str {
        self.text.get(self.cursor..).unwrap_or_default()
    }

    pub fn insert(&mut self, added: &str) {
        let clean: String = added
            .chars()
            .map(|character| if character == '\t' { ' ' } else { character })
            .filter(|character| *character == '\n' || !character.is_control())
            .collect();
        if self.text.len() + clean.len() <= MAX_MESSAGE_BYTES {
            self.text.insert_str(self.cursor, &clean);
            self.cursor += clean.len();
        }
    }

    fn previous(&self) -> Option<usize> {
        self.before()
            .chars()
            .next_back()
            .map(|character| self.cursor - character.len_utf8())
    }

    fn next(&self) -> Option<usize> {
        self.after()
            .chars()
            .next()
            .map(|character| self.cursor + character.len_utf8())
    }

    /// The line and character column of the cursor.
    pub fn position(&self) -> (usize, usize) {
        let before = self.before();
        let line = before.matches('\n').count();
        let column = before
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count();
        (line, column)
    }

    fn move_to(&mut self, line: usize, column: usize) {
        let mut start = 0;
        for (index, text) in self.text.split('\n').enumerate() {
            if index == line {
                let inside: usize = text.chars().take(column).map(char::len_utf8).sum();
                self.cursor = start + inside;
                return;
            }
            start += text.len() + 1;
        }
    }

    pub fn key(&mut self, key: &Key) {
        let (line, column) = self.position();
        match key {
            Key::Char(character) => self.insert(character.encode_utf8(&mut [0; 4])),
            Key::Paste(text) => self.insert(text),
            Key::Enter => self.insert("\n"),
            Key::Backspace => {
                if let Some(previous) = self.previous() {
                    self.text.replace_range(previous..self.cursor, "");
                    self.cursor = previous;
                }
            }
            Key::Delete => {
                if let Some(next) = self.next() {
                    self.text.replace_range(self.cursor..next, "");
                }
            }
            Key::Left => self.cursor = self.previous().unwrap_or(self.cursor),
            Key::Right => self.cursor = self.next().unwrap_or(self.cursor),
            Key::Up if line > 0 => self.move_to(line - 1, column),
            Key::Down => self.move_to(line + 1, column),
            Key::Home => self.move_to(line, 0),
            Key::End => self.move_to(line, usize::MAX),
            _ => {}
        }
    }
}

/// Something the session has to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    Quit,
    Refresh,
    Stage(Vec<Entry>),
    Unstage(Vec<Entry>),
    /// Mark a conflicted file as solved; `forced` after the person accepted
    /// that it still holds conflict markers.
    Resolve {
        path: RepoPath,
        forced: bool,
    },
    Discard(Entry),
    /// Work out what getting or resetting the submodules would do.
    BeginSubmodules,
    UpdateSubmodules(submodule::Plan),
    /// Take a new file out of the commit and name it in `.gitignore`.
    Ignore(Entry),
    /// Check that Git LFS can take a file, then ask.
    BeginLfs(Entry),
    Lfs(Entry),
    /// Take only some changed lines of a file.
    Pick {
        entry: Entry,
        patch: Patch,
        chosen: Chosen,
        way: Way,
    },
    Commit {
        message: String,
        amend: bool,
    },
    /// Open the editor on the last commit's message.
    BeginAmend,
    Push,
    Pull,
    /// Take a commit back with a new one.
    Revert(Box<Commit>),
    /// Check out a branch, setting unsaved changes aside first if asked.
    Switch {
        branch: Box<Branch>,
        set_aside: bool,
    },
    /// Make a branch here, or at `start`.
    NewBranch {
        name: String,
        start: Option<String>,
    },
    DeleteBranches(Vec<Branch>),
    Merge(Box<Branch>),
    /// Replay the current branch on this one.
    Rebase(Box<Branch>),
    /// Fetch the main branch `base` and rebase onto it, or merge it.
    Update {
        base: String,
        merge: bool,
    },
    /// Fetch the followed branch and rebase onto it, or merge it.
    Integrate {
        merge: bool,
    },
    /// Replace a remote branch with this one.
    Replace(Box<Replacement>),
    Fetch,
    /// Set every change aside, or those of one file.
    SetAside {
        file: Option<RepoPath>,
    },
    /// Bring a set aside entry back; `drop` takes it off the list.
    Restore {
        stash: Box<Stash>,
        drop: bool,
    },
    DropStash(Box<Stash>),
    /// Copy a commit onto the current branch.
    CherryPick(Box<Commit>),
    /// Show who last changed each line of a file.
    Blame(Asked),
    /// Set two branches, named by their references, beside each other.
    Compare {
        first: String,
        second: String,
    },
    /// Make a folder of its own for a branch.
    AddWorktree(Box<Branch>),
    RemoveWorktree {
        path: RepoPath,
        branch: String,
    },
    /// Show the repository of another folder.
    Open(RepoPath),
    /// List the commits from this one to tidy.
    BeginTidy(String),
    Tidy(Box<Plan>),
    /// Ask what undoing this step of the journal would change.
    PreviewUndo(Box<Step>),
    Undo(Box<Step>),
    /// Delete what the screen keeps about this repository.
    ForgetStored,
    /// Keep one side, or both, of a conflict in a file.
    Take {
        path: RepoPath,
        file: Box<Conflicted>,
        block: usize,
        side: Side,
        name: String,
    },
    /// Go on with a rebase, cherry-pick or revert that stopped.
    Continue(&'static str),
    /// Give up on the operation that stopped.
    Abort(&'static str),
    Edit(RepoPath),
    /// Keep a message that was not committed.
    KeepDraft(String),
    /// Look for the branch's pull request, or start writing one.
    BeginPropose,
    Propose(Box<Request>),
    KeepProposal(Box<Compose>),
    /// Show the branch's pull request in the browser.
    ViewPull,
}

impl Effect {
    /// What to show while the effect waits for a server.
    pub fn waits_for(&self) -> Option<&'static str> {
        matches!(self, Self::BeginPropose | Self::Propose(_) | Self::ViewPull)
            .then_some("Asking GitHub…")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Browse,
    Message {
        area: TextArea,
        amend: bool,
    },
    Confirm {
        question: String,
        detail: Vec<String>,
        effect: Box<Effect>,
        /// Where "no" returns to.
        back: Box<Mode>,
    },
    /// The journal, newest first.
    Timeline {
        selected: usize,
    },
    Help {
        scroll: usize,
    },
    /// A file with who last changed each line.
    Blame(Box<Shown>),
    /// Two branches beside each other.
    Compare(Box<Compared>),
    /// The newest commits being reordered, joined or dropped.
    Tidy(Box<Tidy>),
    /// A pull request being written.
    Propose(Box<Compose>),
    /// The box that searches the history.
    Search {
        area: TextArea,
    },
    /// The box that names a new branch, which starts at `start` or here.
    Name {
        area: TextArea,
        start: Option<String>,
    },
    /// A question with more answers than yes and no.
    Choose {
        question: String,
        detail: Vec<String>,
        choices: Vec<(char, &'static str, Effect)>,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Info,
    Error,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub severity: Severity,
    pub text: String,
}

#[derive(Debug)]
pub struct Model {
    /// The repository folder's name.
    pub name: String,
    pub status: Status,
    pub findings: Findings,
    pub view: View,
    pub history: History,
    pub branches: Branches,
    pub stashes: Stashes,
    pub rows: Vec<Row>,
    pub selected: usize,
    pub diff: Diff,
    pub diff_scroll: usize,
    /// The line of the diff the cursor is on, while reading it.
    pub line: usize,
    /// The other end of a marked range of lines.
    pub anchor: Option<usize>,
    pub focus: Focus,
    pub mode: Mode,
    pub notice: Option<Notice>,
    /// A message written but not committed.
    pub draft: String,
    /// The message Git prepared for a merge that stopped.
    pub prepared: String,
    /// The journal, oldest first.
    pub steps: Vec<Step>,
    /// Lines a page of the diff moves, set when the screen is drawn.
    pub page: usize,
    /// Show a change being read in two columns, old and new.
    pub split: bool,
    /// The repository is the made-up one, so `?` also lists things to try.
    pub practice: bool,
}

fn belongs(entry: &Entry, section: Section) -> bool {
    match section {
        Section::Conflicts => entry.conflicted,
        Section::Staged => entry.index.is_some(),
        Section::Changes => entry.worktree.is_some(),
    }
}

fn rows_of(status: &Status) -> Vec<Row> {
    [Section::Conflicts, Section::Staged, Section::Changes]
        .into_iter()
        .flat_map(|section| {
            status
                .entries
                .iter()
                .enumerate()
                .filter(move |(_, entry)| belongs(entry, section))
                .map(move |(entry, _)| Row { section, entry })
        })
        .collect()
}

impl Model {
    pub fn new(name: String) -> Self {
        Self {
            name,
            status: Status::default(),
            findings: Findings::default(),
            view: View::Changes,
            history: History::default(),
            branches: Branches::default(),
            stashes: Stashes::default(),
            rows: Vec::new(),
            selected: 0,
            diff: Diff::default(),
            diff_scroll: 0,
            line: 0,
            anchor: None,
            focus: Focus::List,
            mode: Mode::Browse,
            notice: None,
            draft: String::new(),
            prepared: String::new(),
            steps: Vec::new(),
            page: 10,
            split: false,
            practice: false,
        }
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            severity: Severity::Info,
            text: text.into(),
        });
    }

    pub fn fail(&mut self, text: impl Into<String>) {
        self.notice = Some(Notice {
            severity: Severity::Error,
            text: text.into(),
        });
    }

    pub fn row(&self) -> Option<Row> {
        self.rows.get(self.selected).copied()
    }

    pub fn entry(&self) -> Option<&Entry> {
        self.row()
            .and_then(|row| self.status.entries.get(row.entry))
    }

    /// The selected file and section, which names one diff.
    pub fn shown(&self) -> Option<(Section, RepoPath)> {
        let row = self.row()?;
        self.entry().map(|entry| (row.section, entry.path.clone()))
    }

    /// Replace the repository state, keeping the cursor on the same file, or
    /// on the file that moved into its place within the same section.
    pub fn update(&mut self, status: Status, findings: Findings) {
        let previous = self.shown();
        let ordinal = previous.as_ref().map(|(section, _)| {
            self.rows
                .iter()
                .take(self.selected)
                .filter(|row| row.section == *section)
                .count()
        });
        self.rows = rows_of(&status);
        self.status = status;
        self.findings = findings;
        let Some((section, path)) = previous else {
            self.selected = 0;
            return;
        };
        let same = self.rows.iter().position(|row| {
            row.section == section
                && self
                    .status
                    .entries
                    .get(row.entry)
                    .is_some_and(|entry| entry.path == path)
        });
        let in_section: Vec<usize> = (0..self.rows.len())
            .filter(|index| {
                self.rows
                    .get(*index)
                    .is_some_and(|row| row.section == section)
            })
            .collect();
        self.selected = same
            .or_else(|| {
                let at = ordinal.unwrap_or(0).min(in_section.len().checked_sub(1)?);
                in_section.get(at).copied()
            })
            .unwrap_or_else(|| self.selected.min(self.rows.len().saturating_sub(1)));
    }

    fn entries_in(&self, section: Section) -> Vec<Entry> {
        self.rows
            .iter()
            .filter(|row| row.section == section)
            .filter_map(|row| self.status.entries.get(row.entry).cloned())
            .collect()
    }

    /// Files that look like they hold a secret and would be committed.
    fn staged_secrets(&self) -> Vec<String> {
        self.findings
            .secrets
            .iter()
            .filter(|path| {
                self.status
                    .entries
                    .iter()
                    .any(|entry| entry.index.is_some() && entry.path == **path)
            })
            .map(RepoPath::shown)
            .collect()
    }

    pub(super) fn confirm(
        &mut self,
        question: String,
        detail: Vec<String>,
        effect: Effect,
    ) {
        let back = std::mem::replace(&mut self.mode, Mode::Browse);
        self.mode = Mode::Confirm {
            question,
            detail,
            effect: Box::new(effect),
            back: Box::new(back),
        };
    }

    /// Ask before doing `effect`.
    pub fn ask(&mut self, question: String, detail: Vec<String>, effect: Effect) {
        self.mode = Mode::Browse;
        self.confirm(question, detail, effect);
    }

    /// After lines were taken, put the cursor on the next change, or else on
    /// the one before.
    pub fn settle_cursor(&mut self) {
        let changes = |line: &usize| self.diff.is_change(*line);
        let next = (self.line..self.diff.lines.len()).find(changes);
        if let Some(line) = next.or_else(|| (0..self.line).rev().find(changes)) {
            self.line = line;
        }
    }

    pub fn key(&mut self, key: Key) -> Option<Effect> {
        match &self.mode {
            Mode::Browse => self.browse(key),
            Mode::Message { .. } => self.message(key),
            Mode::Propose(_) => self.compose_key(key),
            Mode::Confirm { .. } => self.answer(key),
            Mode::Timeline { selected } => self.timeline(key, *selected),
            Mode::Search { .. } => {
                self.notice = None;
                self.search_key(key);
                None
            }
            Mode::Name { .. } => {
                self.notice = None;
                self.name_key(key)
            }
            Mode::Choose { .. } => self.choose(&key),
            Mode::Tidy(_) => {
                self.notice = None;
                self.tidy_key(&key);
                None
            }
            Mode::Blame(_) => {
                self.notice = None;
                self.blame_key(&key);
                None
            }
            Mode::Compare(_) => {
                self.notice = None;
                self.compare_key(&key);
                None
            }
            Mode::Help { scroll } => {
                let scroll = *scroll;
                self.mode = match key {
                    Key::Char('j') | Key::Down => Mode::Help { scroll: scroll + 1 },
                    Key::Char('k') | Key::Up => Mode::Help {
                        scroll: scroll.saturating_sub(1),
                    },
                    Key::Char('q' | '?') | Key::Escape | Key::Enter => Mode::Browse,
                    _ => Mode::Help { scroll },
                };
                None
            }
        }
    }

    fn move_to(&mut self, selected: usize) {
        self.selected = selected.min(self.rows.len().saturating_sub(1));
    }

    fn scroll_to(&mut self, line: usize) {
        self.diff_scroll = line.min(self.diff.lines.len().saturating_sub(1));
    }

    fn cursor_to(&mut self, line: usize) {
        self.line = line.min(self.diff.lines.len().saturating_sub(1));
    }

    /// The first and last line that space and d would take.
    pub fn marked(&self) -> (usize, usize) {
        let other = self.anchor.unwrap_or(self.line);
        (self.line.min(other), self.line.max(other))
    }

    fn chosen(&self) -> Chosen {
        let (first, last) = self.marked();
        self.diff
            .changes()
            .filter(|(line, _)| (first..=last).contains(line))
            .map(|(_, place)| place)
            .collect()
    }

    /// Keys that only mean something while a change is being read. `None` for
    /// every other key.
    fn read_key(&mut self, key: &Key) -> Option<Option<Effect>> {
        let page = self.page.max(1);
        match key {
            Key::Char('j') | Key::Down => self.cursor_to(self.line + 1),
            Key::Char('k') | Key::Up => self.cursor_to(self.line.saturating_sub(1)),
            Key::Char('g') | Key::Home => self.cursor_to(0),
            Key::Char('G') | Key::End => self.cursor_to(usize::MAX),
            Key::PageDown | Key::Control('d') => self.cursor_to(self.line + page),
            Key::PageUp | Key::Control('u') => {
                self.cursor_to(self.line.saturating_sub(page));
            }
            Key::Escape if self.anchor.is_some() => self.anchor = None,
            Key::Char('v') => {
                self.anchor = match self.anchor {
                    Some(_) => None,
                    None => Some(self.line),
                };
            }
            Key::Char('a') => {
                if let Some((first, last)) = self.diff.hunk_around(self.line) {
                    self.anchor = Some(first);
                    self.line = last;
                }
            }
            Key::Char(' ') => {
                let way = match self.row()?.section {
                    // A conflict is solved as a whole.
                    Section::Conflicts => return None,
                    Section::Staged => Way::Unstage,
                    Section::Changes => Way::Stage,
                };
                return Some(self.pick(way));
            }
            Key::Char('d') => self.discard_lines(),
            _ => return self.conflict_key(key),
        }
        Some(None)
    }

    /// Keys that take a side of the conflict the cursor is in, or move to
    /// another conflict.
    fn conflict_key(&mut self, key: &Key) -> Option<Option<Effect>> {
        let conflict = self.diff.conflict.as_ref()?;
        let block = conflict.at(self.line);
        let side = match key {
            Key::Char('o') => Side::First,
            Key::Char('t') => Side::Second,
            Key::Char('b') => Side::Both,
            Key::Char('n') => {
                let next = conflict.starts.iter().find(|start| **start > self.line);
                if let Some(next) = next.copied() {
                    self.cursor_to(next);
                }
                return Some(None);
            }
            Key::Char('N') => {
                let earlier = conflict.starts.iter().rev();
                if let Some(start) = earlier.copied().find(|at| *at < self.line) {
                    self.cursor_to(start);
                }
                return Some(None);
            }
            _ => return None,
        };
        let names = conflict.names.get(block)?;
        let name = match side {
            Side::First => names.first.clone(),
            Side::Second => names.second.clone(),
            Side::Both => "both sides".to_owned(),
        };
        let file = Box::new(conflict.file.clone());
        let path = self.entry()?.path.clone();
        Some(Some(Effect::Take {
            path,
            file,
            block,
            side,
            name,
        }))
    }

    /// `C` goes on with what stopped, once its conflicts are solved.
    fn continue_operation(&mut self) -> Option<Effect> {
        let Some(operation) = self.findings.unfinished else {
            self.say("Nothing is waiting to go on.");
            return None;
        };
        if self.status.has_conflicts() {
            self.say("Solve the conflicts first, then press space on each file.");
            return None;
        }
        match operation {
            "merge" => {
                self.show_view(View::Changes);
                self.begin_commit();
                None
            }
            "bisect" => {
                self.say("A bisect is stepped with git. X ends it.");
                None
            }
            _ => Some(Effect::Continue(operation)),
        }
    }

    /// `X` gives up on what stopped, after asking.
    fn abort_operation(&mut self) {
        let Some(operation) = self.findings.unfinished else {
            self.say("Nothing is waiting to be given up.");
            return;
        };
        let (question, detail) = if operation == "bisect" {
            (
                "End the bisect?".to_owned(),
                vec!["The branch you started on is checked out again.".to_owned()],
            )
        } else {
            (
                format!("Abort the {operation}?"),
                vec![
                    format!("Your branch goes back to before the {operation}."),
                    "Work done solving its conflicts is lost.".to_owned(),
                ],
            )
        };
        self.ask(question, detail, Effect::Abort(operation));
    }

    fn pick(&mut self, way: Way) -> Option<Effect> {
        let entry = self.entry()?.clone();
        let Some(patch) = self.diff.patch.clone() else {
            self.say("No lines to pick here. Press esc, then space for the file.");
            return None;
        };
        let chosen = self.chosen();
        if chosen.is_empty() {
            self.say("That line did not change. Move to a + or - line.");
            return None;
        }
        // The taken lines leave the diff, so the cursor stays where they began.
        self.line = self.marked().0;
        Some(Effect::Pick {
            entry,
            patch,
            chosen,
            way,
        })
    }

    fn discard_lines(&mut self) {
        let Some(entry) = self.entry() else {
            return;
        };
        if self.row().is_some_and(|row| row.section == Section::Staged) {
            self.say("Unstage it first with space, then discard.");
            return;
        }
        if let Some(reason) = actions::discard_refusal(entry) {
            self.say(reason);
            return;
        }
        let name = entry.path.shown();
        let untracked = entry.untracked;
        let Some(effect) = self.pick(Way::Discard) else {
            return;
        };
        let Effect::Pick { chosen, .. } = &effect else {
            return;
        };
        let count = chosen.len();
        let every = self.diff.changes().count();
        let question = match count {
            _ if count == every && untracked => format!("Delete the new file {name}?"),
            1 => format!("Discard 1 line of {name}?"),
            _ => format!("Discard {count} lines of {name}?"),
        };
        self.confirm(
            question,
            vec!["A copy is kept; z brings it back.".to_owned()],
            effect,
        );
    }

    fn show_view(&mut self, view: View) {
        if self.view != view {
            self.view = view;
            self.focus = Focus::List;
            self.anchor = None;
        }
    }

    /// Whether `o` takes a side of the conflict being read.
    fn reading_conflict(&self) -> bool {
        self.view == View::Changes
            && self.focus == Focus::Diff
            && self.diff.conflict.is_some()
    }

    /// The keys that mean the same in every view. `None` for any other key.
    fn common_key(&mut self, key: &Key) -> Option<Option<Effect>> {
        match key {
            Key::Char('q') | Key::Control('c') => return Some(Some(Effect::Quit)),
            Key::Char('1') => self.show_view(View::Changes),
            Key::Char('2') => self.show_view(View::History),
            Key::Char('3') => self.show_view(View::Branches),
            Key::Char('4') => self.show_view(View::Stashes),
            Key::Char('P') => return Some(Some(Effect::Push)),
            Key::Char('o') if !self.reading_conflict() => {
                return Some(Some(Effect::BeginPropose))
            }
            Key::Char('p') => return Some(self.pull()),
            Key::Char('f') => return Some(Some(Effect::Fetch)),
            Key::Char('z') => {
                if self.steps.is_empty() {
                    self.say("Nothing to undo yet. A push cannot be undone.");
                } else {
                    self.mode = Mode::Timeline { selected: 0 };
                }
            }
            Key::Char('R') | Key::Control('l') => return Some(Some(Effect::Refresh)),
            Key::Char('C') => return Some(self.continue_operation()),
            Key::Char('X') => self.abort_operation(),
            Key::Char('?') => self.mode = Mode::Help { scroll: 0 },
            Key::Char('|') => self.toggle_split(),
            _ => return None,
        }
        Some(None)
    }

    /// `|`: a change in two columns, or back in one.
    pub(super) fn toggle_split(&mut self) {
        self.split = !self.split;
        self.say(if self.split {
            "Old and new side by side, while reading a change in a wide pane."
        } else {
            "One column again."
        });
    }

    fn browse(&mut self, key: Key) -> Option<Effect> {
        self.notice = None;
        if let Some(effect) = self.common_key(&key) {
            return effect;
        }
        match self.view {
            View::History => return self.history_key(&key),
            View::Branches => return self.branch_key(&key),
            View::Stashes => return self.stash_key(&key),
            View::Changes => {}
        }
        let reading = self.focus == Focus::Diff;
        if reading {
            if let Some(effect) = self.read_key(&key) {
                return effect;
            }
        }
        match key {
            Key::Escape | Key::Left | Key::BackTab | Key::Char('h') => {
                self.focus = Focus::List;
            }
            Key::Tab if reading => self.focus = Focus::List,
            Key::Enter | Key::Tab | Key::Right | Key::Char('l')
                if !reading && !self.rows.is_empty() =>
            {
                self.focus = Focus::Diff;
                self.anchor = None;
                self.line = self.diff.first_change();
            }
            Key::Char('j') | Key::Down => self.move_to(self.selected + 1),
            Key::Char('k') | Key::Up => self.move_to(self.selected.saturating_sub(1)),
            Key::Char('g') | Key::Home => self.move_to(0),
            Key::Char('G') | Key::End => self.move_to(usize::MAX),
            Key::PageDown | Key::Control('d') => {
                self.scroll_to(self.diff_scroll + self.page.max(1));
            }
            Key::PageUp | Key::Control('u') => {
                self.scroll_to(self.diff_scroll.saturating_sub(self.page.max(1)));
            }
            Key::Char(' ') => return self.toggle(),
            Key::Char('a') => return self.toggle_all(),
            Key::Char('d') => self.discard(),
            Key::Char('c') => self.begin_commit(),
            Key::Char('A') => return Some(Effect::BeginAmend),
            Key::Char('s') => self.ask_set_aside(),
            Key::Char('b') => return self.ask_blame(),
            Key::Char('u') => return Some(Effect::BeginSubmodules),
            Key::Char('i') => return self.entry().cloned().map(Effect::Ignore),
            Key::Char('L') => return self.entry().cloned().map(Effect::BeginLfs),
            Key::Char('e') => {
                return self.entry().map(|entry| Effect::Edit(entry.path.clone()))
            }
            Key::Paste(_) => {
                self.say("Pasted text is ignored here. Press c to write a message.");
            }
            _ => {}
        }
        None
    }

    fn toggle(&mut self) -> Option<Effect> {
        let row = self.row()?;
        let entry = self.entry()?.clone();
        let only_inside = entry.submodule
            && !entry.submodule_moved
            && entry.worktree == Some(Change::Modified);
        if row.section == Section::Changes && only_inside {
            self.say("Only a submodule's commit is recorded: commit inside it first.");
            return None;
        }
        Some(match row.section {
            Section::Conflicts => Effect::Resolve {
                path: entry.path,
                forced: false,
            },
            Section::Staged => Effect::Unstage(vec![entry]),
            Section::Changes => Effect::Stage(vec![entry]),
        })
    }

    /// Stage every change, or, when nothing is left to stage, unstage all.
    /// Conflicts are never swept up.
    fn toggle_all(&mut self) -> Option<Effect> {
        let mut changes = self.entries_in(Section::Changes);
        if !changes.is_empty() {
            // Recording a submodule left behind would take commits back.
            let mut behind = None;
            changes.retain(|entry| {
                let stale = self.findings.is_stale(&entry.path);
                if stale {
                    behind = Some(entry.path.shown());
                }
                !stale
            });
            if let (true, Some(name)) = (changes.is_empty(), behind) {
                self.say(format!(
                    "{name} is behind: u updates it, space records it as it is."
                ));
                return None;
            }
            return Some(Effect::Stage(changes));
        }
        let staged = self.entries_in(Section::Staged);
        (!staged.is_empty()).then_some(Effect::Unstage(staged))
    }

    fn discard(&mut self) {
        let Some(entry) = self.entry().cloned() else {
            return;
        };
        let staged_row = self.row().is_some_and(|row| row.section == Section::Staged);
        if staged_row {
            self.say("Unstage it first with space, then discard.");
            return;
        }
        if let Some(reason) = actions::discard_refusal(&entry) {
            self.say(reason);
            return;
        }
        let name = entry.path.shown();
        let question = if entry.untracked {
            format!("Delete the new file {name}?")
        } else {
            format!("Discard the unstaged changes to {name}?")
        };
        self.confirm(
            question,
            vec!["A copy is kept; z brings it back.".to_owned()],
            Effect::Discard(entry),
        );
    }

    fn begin_commit(&mut self) {
        if self.status.has_conflicts() {
            self.say("Solve the conflicts first, then press space on each file.");
        } else if !self.status.has_staged() && self.findings.unfinished != Some("merge") {
            self.say("Nothing is staged. Press space on a file, or a for all.");
        } else {
            let text = if self.draft.is_empty() {
                &self.prepared
            } else {
                &self.draft
            };
            self.mode = Mode::Message {
                area: TextArea::new(text.clone()),
                amend: false,
            };
        }
    }

    fn message(&mut self, key: Key) -> Option<Effect> {
        let Mode::Message { area, amend } = &mut self.mode else {
            return None;
        };
        let amend = *amend;
        match key {
            Key::Escape | Key::Control('c') => {
                let text = std::mem::take(&mut area.text);
                self.mode = Mode::Browse;
                if amend {
                    return None;
                }
                // Git's own message, left as it was, is not the person's draft.
                let text = if text == self.prepared {
                    String::new()
                } else {
                    text
                };
                self.draft.clone_from(&text);
                return Some(Effect::KeepDraft(text));
            }
            Key::Control('s') | Key::ControlEnter => {
                let message = area.text.clone();
                if message.trim().is_empty() {
                    self.say("Write a message first.");
                    return None;
                }
                if !amend {
                    self.draft.clone_from(&message);
                }
                let effect = Effect::Commit { message, amend };
                let secrets = self.staged_secrets();
                if secrets.is_empty() {
                    self.mode = Mode::Browse;
                    return Some(effect);
                }
                self.confirm(
                    "Commit a possible secret?".to_owned(),
                    secrets
                        .iter()
                        .take(5)
                        .map(|name| format!("{name} looks like it holds one."))
                        .collect(),
                    effect,
                );
            }
            other => {
                self.notice = None;
                area.key(&other);
            }
        }
        None
    }

    fn answer(&mut self, key: Key) -> Option<Effect> {
        let yes = match key {
            Key::Char('y' | 'Y') => true,
            Key::Char('n' | 'N' | 'q') | Key::Escape | Key::Control('c') => false,
            // Enter does not agree, so an impatient press changes nothing.
            _ => return None,
        };
        let Mode::Confirm { effect, back, .. } =
            std::mem::replace(&mut self.mode, Mode::Browse)
        else {
            return None;
        };
        if yes {
            Some(*effect)
        } else {
            self.mode = *back;
            None
        }
    }

    /// Only a listed letter agrees to anything; Enter does nothing.
    fn choose(&mut self, key: &Key) -> Option<Effect> {
        let Mode::Choose { choices, .. } = &self.mode else {
            return None;
        };
        let chosen = match key {
            Key::Char(pressed) => choices
                .iter()
                .find(|(letter, _, _)| letter == pressed)
                .map(|(_, _, effect)| effect.clone()),
            _ => None,
        };
        let stop = matches!(key, Key::Escape | Key::Control('c') | Key::Char('q' | 'n'));
        if chosen.is_some() || stop {
            self.mode = Mode::Browse;
        }
        chosen
    }

    fn timeline(&mut self, key: Key, selected: usize) -> Option<Effect> {
        let last = self.steps.len().saturating_sub(1);
        if key == Key::Char('x') {
            // Saying no returns to the list.
            self.confirm(
                "Forget the undo history and the kept commit message?".to_owned(),
                vec![
                    "What this screen did in this repository can no longer be undone \
                     here."
                        .to_owned(),
                    "Your files, commits and branches are not changed.".to_owned(),
                    "Git removes the saved copies of discarded files later, on its \
                     own."
                        .to_owned(),
                ],
                Effect::ForgetStored,
            );
            return None;
        }
        self.mode = match key {
            Key::Char('j') | Key::Down => Mode::Timeline {
                selected: (selected + 1).min(last),
            },
            Key::Char('k') | Key::Up => Mode::Timeline {
                selected: selected.saturating_sub(1),
            },
            Key::Char('q' | 'z') | Key::Escape | Key::Control('c') => Mode::Browse,
            Key::Enter if !self.steps.is_empty() => {
                return self
                    .steps
                    .get(last - selected.min(last))
                    .map(|step| Effect::PreviewUndo(Box::new(step.clone())));
            }
            _ => Mode::Timeline { selected },
        };
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::parse;
    use crate::undo::Record;

    const HASHES: &str = "100644 100644 100644 1111111 2222222";

    fn status(records: &[&str]) -> Status {
        let text: String = records.iter().map(|record| format!("{record}\0")).collect();
        parse(text.as_bytes())
    }

    fn model(records: &[&str]) -> Model {
        let mut model = Model::new("repo".to_owned());
        model.update(status(records), Findings::default());
        model
    }

    fn names(model: &Model) -> Vec<(Section, String)> {
        model
            .rows
            .iter()
            .filter_map(|row| {
                let entry = model.status.entries.get(row.entry)?;
                Some((row.section, entry.path.shown()))
            })
            .collect()
    }

    fn line(codes: &str, name: &str) -> String {
        format!("1 {codes} N... {HASHES} {name}")
    }

    #[test]
    fn a_file_changed_on_both_sides_is_listed_in_both_sections() {
        let model = model(&[&line("MM", "both"), "? new", &line("A.", "added")]);
        use Section::{Changes, Staged};
        assert_eq!(
            names(&model),
            [
                (Staged, "both".to_owned()),
                (Staged, "added".to_owned()),
                (Changes, "both".to_owned()),
                (Changes, "new".to_owned()),
            ]
        );
    }

    #[test]
    fn after_staging_the_cursor_moves_to_the_next_change() {
        let mut model = model(&[&line(".M", "a"), &line(".M", "b"), &line(".M", "c")]);
        model.key(Key::Char('j'));
        assert_eq!(model.shown(), Some((Section::Changes, RepoPath::new("b"))));
        model.update(
            status(&[&line(".M", "a"), &line("M.", "b"), &line(".M", "c")]),
            Findings::default(),
        );
        assert_eq!(model.shown(), Some((Section::Changes, RepoPath::new("c"))));
        // With the section empty, the cursor stays in range.
        model.update(status(&[&line("M.", "a")]), Findings::default());
        assert_eq!(model.shown(), Some((Section::Staged, RepoPath::new("a"))));
        model.update(status(&[]), Findings::default());
        assert_eq!(model.shown(), None);
    }

    #[test]
    fn space_stages_or_unstages_by_section_and_a_takes_everything() {
        let mut model = model(&[&line("M.", "s"), &line(".M", "w"), "? n"]);
        assert!(
            matches!(model.key(Key::Char(' ')), Some(Effect::Unstage(e)) if e.len() == 1)
        );
        assert!(
            matches!(model.key(Key::Char('a')), Some(Effect::Stage(e)) if e.len() == 2)
        );
        model.key(Key::Char('G'));
        assert!(
            matches!(model.key(Key::Char(' ')), Some(Effect::Stage(e)) if e.len() == 1)
        );
    }

    #[test]
    fn discard_asks_first_and_enter_does_not_agree() {
        let mut model = model(&[&line(".M", "w")]);
        assert_eq!(model.key(Key::Char('d')), None);
        assert!(matches!(model.mode, Mode::Confirm { .. }));
        assert_eq!(model.key(Key::Enter), None);
        assert_eq!(model.key(Key::Paste("y".to_owned())), None);
        assert_eq!(model.key(Key::Char('n')), None);
        assert_eq!(model.mode, Mode::Browse);
        model.key(Key::Char('d'));
        assert!(matches!(
            model.key(Key::Char('y')),
            Some(Effect::Discard(_))
        ));
    }

    #[test]
    fn a_mark_is_dropped_before_the_change_is_left() {
        let mut model = model(&[&line(".M", "w")]);
        model.diff = crate::diff::parse(b"@@ -1 +1 @@\n same\n-old\n+new\n", false);
        model.key(Key::Enter);
        assert_eq!(model.line, 2, "the first change");
        model.key(Key::Char('v'));
        model.key(Key::Char('j'));
        assert_eq!(model.marked(), (2, 3));
        model.key(Key::Escape);
        assert_eq!((model.focus, model.anchor), (Focus::Diff, None));
        model.key(Key::Escape);
        assert_eq!(model.focus, Focus::List);
    }

    #[test]
    fn lines_are_taken_only_where_there_are_lines_to_take() {
        let mut model = model(&[&line("M.", "s")]);
        model.diff = crate::diff::parse(b"@@ -1 +1 @@\n same\n+new\n", false);
        model.key(Key::Enter);
        // Read without its exact bytes, as a change too long to show is.
        assert_eq!(model.key(Key::Char(' ')), None);
        assert!(model.notice.is_some());
        assert_eq!(model.key(Key::Char('d')), None);
        assert_eq!(model.mode, Mode::Browse);
    }

    #[test]
    fn pasted_text_presses_nothing_outside_the_editor() {
        let mut model = model(&[&line(".M", "w")]);
        assert_eq!(model.key(Key::Paste("dyaPq".to_owned())), None);
        assert_eq!(model.mode, Mode::Browse);
        assert!(model.notice.is_some());
    }

    #[test]
    fn a_message_is_written_kept_and_committed() {
        let mut model = model(&[&line("M.", "s")]);
        model.key(Key::Char('c'));
        for key in [
            Key::Char('F'),
            Key::Char('x'),
            Key::Backspace,
            Key::Char('é'),
            Key::Enter,
            Key::Paste("body\tq".to_owned()),
        ] {
            assert_eq!(model.key(key), None);
        }
        assert_eq!(
            model.key(Key::Escape),
            Some(Effect::KeepDraft("Fé\nbody q".to_owned()))
        );
        model.key(Key::Char('c'));
        assert_eq!(
            model.key(Key::Control('s')),
            Some(Effect::Commit {
                message: "Fé\nbody q".to_owned(),
                amend: false
            })
        );
        assert_eq!(model.mode, Mode::Browse);
    }

    #[test]
    fn nothing_staged_or_a_conflict_stops_a_commit() {
        let mut unstaged = model(&[&line(".M", "w")]);
        unstaged.key(Key::Char('c'));
        assert_eq!(unstaged.mode, Mode::Browse);
        let mut conflicted = model(&[
            &line("M.", "s"),
            "u UU N... 100644 100644 100644 100644 1 2 3 clash",
        ]);
        conflicted.key(Key::Char('c'));
        assert_eq!(conflicted.mode, Mode::Browse);
        assert!(matches!(
            conflicted.key(Key::Char(' ')),
            Some(Effect::Resolve { forced: false, .. })
        ));
    }

    #[test]
    fn a_possible_secret_needs_a_yes_and_no_keeps_the_message() {
        let mut model = model(&[&line("A.", ".env")]);
        model.findings.secrets = vec![RepoPath::new(".env")];
        model.key(Key::Char('c'));
        model.key(Key::Char('x'));
        assert_eq!(model.key(Key::Control('s')), None);
        assert!(matches!(model.mode, Mode::Confirm { .. }));
        model.key(Key::Char('n'));
        assert!(matches!(&model.mode, Mode::Message { area, .. } if area.text == "x"));
        model.key(Key::Control('s'));
        assert!(matches!(
            model.key(Key::Char('y')),
            Some(Effect::Commit { .. })
        ));
    }

    #[test]
    fn gits_merge_message_is_offered_and_is_not_kept_as_a_draft() {
        let mut model = model(&[]);
        model.findings.unfinished = Some("merge");
        model.prepared = "Merge branch 'topic'".to_owned();
        model.key(Key::Char('C'));
        assert!(matches!(
            &model.mode,
            Mode::Message { area, .. } if area.text == "Merge branch 'topic'"
        ));
        let kept = model.key(Key::Escape);
        assert_eq!(kept, Some(Effect::KeepDraft(String::new())));
        assert_eq!(model.draft, "");

        // Words the person added are theirs to keep.
        model.key(Key::Char('C'));
        model.key(Key::Char('!'));
        model.key(Key::Escape);
        assert_eq!(model.draft, "Merge branch 'topic'!");
    }

    #[test]
    fn the_journal_is_listed_newest_first() {
        let mut model = model(&[]);
        model.key(Key::Char('z'));
        assert_eq!(model.mode, Mode::Browse);
        let step = |summary: &str| Step {
            at: 0,
            record: Record::Commit {
                previous: None,
                created: summary.to_owned(),
                amend: false,
                summary: summary.to_owned(),
            },
        };
        model.steps = vec![step("old"), step("new")];
        model.key(Key::Char('z'));
        assert_eq!(
            model.key(Key::Enter),
            Some(Effect::PreviewUndo(Box::new(step("new"))))
        );
        model.key(Key::Char('j'));
        model.key(Key::Char('j'));
        assert_eq!(
            model.key(Key::Enter),
            Some(Effect::PreviewUndo(Box::new(step("old"))))
        );
    }

    #[test]
    fn the_cursor_of_the_editor_moves_by_characters_and_lines() {
        let mut area = TextArea::new("ab\nçdé".to_owned());
        assert_eq!(area.position(), (1, 3));
        area.key(&Key::Up);
        assert_eq!(area.position(), (0, 2));
        area.key(&Key::Down);
        area.key(&Key::Home);
        area.key(&Key::Delete);
        assert_eq!(area.text, "ab\ndé");
        area.key(&Key::Left);
        assert_eq!(area.position(), (0, 2));
    }
}
