//! The keyboard screen: the session that carries out what the keys ask for,
//! and the loop that draws it.

pub mod blame;
pub mod branches;
mod branches_view;
pub mod compare;
pub mod editor;
pub mod history;
mod history_view;
pub mod keys;
pub mod model;
pub mod overview;
pub mod propose;
pub mod split;
pub mod stashes;
mod storage_steps;
mod sync_steps;
pub mod terminal;
pub mod tidy;
pub mod view;

#[cfg(test)]
mod blame_tests;
#[cfg(test)]
mod branch_tests;
#[cfg(test)]
mod compare_tests;
#[cfg(test)]
mod conflict_tests;
#[cfg(test)]
mod history_tests;
#[cfg(test)]
mod journey_tests;
#[cfg(test)]
mod line_tests;
#[cfg(test)]
mod overview_tests;
#[cfg(test)]
mod practice_tests;
#[cfg(test)]
mod propose_tests;
#[cfg(test)]
mod stash_tests;
#[cfg(test)]
mod storage_tests;
#[cfg(test)]
mod submodule_tests;
#[cfg(test)]
mod sync_tests;
#[cfg(test)]
mod tidy_tests;
#[cfg(test)]
mod worktree_tests;

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::actions::{self, Failure};
use crate::blame as annotate;
use crate::branches as branch;
use crate::command::HostFacts;
use crate::compare as versus;
use crate::conflict::{self, Conflicted, Side};
use crate::diff::{self, Diff};
use crate::git::{find_program, Git};
use crate::history as log;
use crate::screen::compare::Shown as Compared;
use crate::stash;
use crate::status::{RepoPath, Status};
use crate::undo::{self, Journal, Step, Way};
use crate::worktree;
use crate::{checks, pick, text};

use blame::{Asked, Shown};
use keys::Parser;
use model::{Effect, Focus, Mode, Model, Section, TextArea, View};
use terminal::{while_shielded, Terminal};

/// How long one wait for input lasts.
const WAIT_MILLISECONDS: u32 = 100;
/// The shortest time between two unasked reads of the repository.
const IDLE_REFRESH: Duration = Duration::from_secs(2);
/// Most bytes of the list of branches and tags that are compared.
const MAX_REFERENCE_BYTES: usize = 1024 * 1024;
/// Most bytes of a kept message that are read back.
const MAX_DRAFT_BYTES: u64 = 64 * 1024;

/// Runs a program that needs the terminal, and says whether it succeeded.
pub trait Handover {
    fn run(&mut self, command: Command) -> io::Result<bool>;
}

/// One repository on the screen.
pub struct Session<'host> {
    git: Git,
    journal: Journal,
    host: &'host HostFacts,
    pub model: Model,
    /// The file and section whose diff is loaded.
    loaded: Option<(Section, RepoPath)>,
    /// What the loaded log answers: the search, the branches, the number of
    /// commits and where the branches pointed.
    logged: Option<(String, bool, usize, Vec<u8>)>,
    /// The commit whose detail is loaded.
    shown_commit: Option<String>,
    /// The view the last load was for.
    seen: View,
    /// Where the branches pointed when their list was read.
    listed: Option<Vec<u8>>,
    /// The branch and commit whose description is loaded.
    shown_branch: Option<(String, String)>,
    /// The set aside entry whose changes are loaded.
    shown_stash: Option<String>,
    /// The GitHub CLI, when one is installed.
    hub: Option<PathBuf>,
}

impl<'host> Session<'host> {
    pub fn new(git: Git, host: &'host HostFacts) -> Self {
        let name = git
            .root()
            .file_name()
            .unwrap_or(git.root().as_os_str())
            .to_string_lossy()
            .into_owned();
        let (journal, notice) = Journal::open(&git);
        let mut session = Self {
            git,
            journal,
            host,
            model: Model::new(name),
            loaded: None,
            logged: None,
            shown_commit: None,
            seen: View::Changes,
            listed: None,
            shown_branch: None,
            shown_stash: None,
            hub: std::env::var_os("PATH").and_then(|path| find_program("gh", &path)),
        };
        session.model.draft = session.read_draft();
        session.refresh();
        if let Some(notice) = notice {
            session.model.fail(notice);
        }
        session
    }

    /// Say that this is the made-up repository, and where its exercises are.
    pub(crate) fn practising(mut self) -> Self {
        self.model.practice = true;
        self.model
            .say("Practice only: your projects are not touched. ? shows what to try.");
        self
    }

    fn draft_file(&self) -> PathBuf {
        actions::private_folder(&self.git).join("commit-draft")
    }

    fn read_draft(&self) -> String {
        let file = self.draft_file();
        let small = file
            .metadata()
            .is_ok_and(|data| data.len() <= MAX_DRAFT_BYTES);
        if small {
            fs::read_to_string(file).unwrap_or_default()
        } else {
            String::new()
        }
    }

    fn keep_draft(&self, draft: &str) -> Result<(), Failure> {
        let file = self.draft_file();
        if draft.trim().is_empty() {
            if file.exists() {
                fs::remove_file(file)?;
            }
        } else {
            fs::create_dir_all(actions::private_folder(&self.git))?;
            fs::write(file, draft)?;
        }
        Ok(())
    }

    /// The message Git prepared for a merge that stopped, without its notes.
    fn prepared_message(&self) -> String {
        if self.model.findings.unfinished != Some("merge") {
            return String::new();
        }
        let file = self.git.git_dir().join("MERGE_MSG");
        let small = file
            .metadata()
            .is_ok_and(|data| data.len() <= MAX_DRAFT_BYTES);
        // Git removes its own notes, whatever marks them in this repository.
        small
            .then(|| fs::read(file).ok())
            .flatten()
            .and_then(|message| {
                let arguments = ["stripspace", "--strip-comments"];
                self.git.change(arguments, &message).ok()
            })
            .map(|message| String::from_utf8_lossy(&message).trim_end().to_owned())
            .unwrap_or_default()
    }

    /// Read the repository again. Says whether anything on screen changed.
    pub fn refresh(&mut self) -> bool {
        let read = Status::read(&self.git).and_then(|status| {
            let findings = checks::read(&self.git, &status)?;
            Ok((status, findings))
        });
        let before = (
            self.model.status.clone(),
            self.model.findings.clone(),
            self.model.diff.clone(),
            self.model.steps.len(),
        );
        match read {
            Ok((status, findings)) => self.model.update(status, findings),
            Err(error) => self.model.fail(error.to_string()),
        }
        self.model.prepared = self.prepared_message();
        self.journal.reload();
        self.model.steps = self.journal.steps().to_vec();
        self.load_diff(true);
        let history = self.model.history.clone();
        self.load_history(true);
        let branches = self.model.branches.clone();
        self.load_branches(true);
        let stashes = self.model.stashes.clone();
        self.load_stashes(true);
        history != self.model.history
            || branches != self.model.branches
            || stashes != self.model.stashes
            || before
                != (
                    self.model.status.clone(),
                    self.model.findings.clone(),
                    self.model.diff.clone(),
                    self.model.steps.len(),
                )
    }

    /// Load the diff of the selected file when the selection moved, or again
    /// when `reload` says the files may have changed.
    pub fn load_diff(&mut self, reload: bool) {
        let shown = self.model.shown();
        let moved = shown != self.loaded;
        if !moved && !reload {
            return;
        }
        let diff = match (self.model.row(), self.model.entry()) {
            (Some(row), Some(entry)) if row.section == Section::Conflicts => {
                conflict::shown(
                    &self.git,
                    &entry.path,
                    self.model.findings.unfinished,
                    self.model.status.branch.as_deref(),
                )
            }
            (Some(row), Some(entry)) => {
                diff::read(&self.git, entry, row.section == Section::Staged)
                    .unwrap_or_else(|error| Diff::note(error.to_string()))
            }
            _ => Diff::default(),
        };
        let changed = diff != self.model.diff;
        self.model.diff = diff;
        let last = self.model.diff.lines.len().saturating_sub(1);
        if moved {
            self.model.diff_scroll = 0;
            self.model.line = self.model.diff.first_change();
        } else {
            self.model.diff_scroll = self.model.diff_scroll.min(last);
            self.model.line = self.model.line.min(last);
        }
        // A range marked on other content would mean other lines.
        if moved || changed {
            self.model.anchor = None;
        }
        self.loaded = shown;
    }

    /// Where every branch and tag points, which tells a stale log.
    fn references(&self) -> Vec<u8> {
        let mut references = self
            .git
            .read(
                [
                    "for-each-ref",
                    "--format=%(objectname) %(refname) %(worktreepath)",
                ],
                MAX_REFERENCE_BYTES,
            )
            .map(|captured| captured.stdout)
            .unwrap_or_default();
        for question in [
            ["rev-parse", "--verify", "--quiet", "HEAD"],
            ["rev-parse", "--symbolic-full-name", "--quiet", "HEAD"],
        ] {
            let answer = self.git.answer(question).ok().flatten();
            references.extend(answer.unwrap_or_default().into_bytes());
        }
        references
    }

    /// Load what the history or branches view shows. Entering a view looks
    /// again, since branches may have moved while another was shown.
    pub fn load_view(&mut self) {
        let entered =
            std::mem::replace(&mut self.seen, self.model.view) != self.model.view;
        self.load_history(entered);
        self.load_branches(entered);
        self.load_stashes(entered);
        self.load_compared();
    }

    /// Load the change a comparison shows, when the file or the look moved.
    fn load_compared(&mut self) {
        let Mode::Compare(shown) = &mut self.model.mode else {
            return;
        };
        let asked = (shown.selected, shown.look);
        if shown.loaded != Some(asked) {
            shown.diff = versus::change(&self.git, &shown.comparison, asked.0, asked.1);
            shown.loaded = Some(asked);
            shown.scroll = 0;
        }
    }

    fn compare(&mut self, first: &str, second: &str) -> Result<(), Failure> {
        let list = &self.model.branches.list;
        let find = |reference: &str| {
            list.iter()
                .find(|branch| branch.reference == reference)
                .ok_or_else(|| Failure("That branch is gone.".to_owned()))
        };
        let comparison = versus::read(&self.git, find(first)?, find(second)?)?;
        self.model.mode = Mode::Compare(Box::new(Compared {
            comparison,
            ..Compared::default()
        }));
        self.load_compared();
        Ok(())
    }

    /// Load what the history view shows. `check` also looks whether branches
    /// moved since the log was read.
    pub fn load_history(&mut self, check: bool) {
        if self.model.view != View::History {
            return;
        }
        let history = &self.model.history;
        let asked = (history.query.clone(), history.every, history.limit);
        let known = self.logged.as_ref().filter(|(query, every, limit, _)| {
            (query, every, limit) == (&asked.0, &asked.1, &asked.2)
        });
        let references = match known {
            Some((_, _, _, references)) if !check => references.clone(),
            _ => self.references(),
        };
        if known.is_none_or(|(_, _, _, seen)| *seen != references) {
            match log::read(&self.git, &asked.0, asked.1, asked.2) {
                Ok(read) => self.model.history.update(read),
                Err(failure) => {
                    self.model.history.update(log::Log::default());
                    self.model.fail(failure.0);
                }
            }
            self.logged = Some((asked.0, asked.1, asked.2, references));
        }
        let commit = self
            .model
            .history
            .commit()
            .map(|commit| commit.hash.clone());
        if commit == self.shown_commit {
            return;
        }
        self.model.history.detail = match self.model.history.commit() {
            Some(commit) => log::show(&self.git, commit)
                .unwrap_or_else(|failure| Diff::note(failure.0)),
            None => Diff::default(),
        };
        self.model.history.scroll = 0;
        self.shown_commit = commit;
    }

    /// Load what the branches view shows. `check` also looks whether branches
    /// moved since the list was read.
    pub fn load_branches(&mut self, check: bool) {
        if self.model.view != View::Branches {
            return;
        }
        if check || self.listed.is_none() {
            let references = self.references();
            if self.listed.as_ref() != Some(&references) {
                match branch::read(&self.git) {
                    Ok(list) => self.model.branches.update(list),
                    Err(failure) => self.model.fail(failure.0),
                }
                self.listed = Some(references);
                self.shown_branch = None;
            }
        }
        let shown = self
            .model
            .branches
            .branch()
            .map(|branch| (branch.reference.clone(), branch.commit.clone()));
        if shown == self.shown_branch {
            return;
        }
        self.model.branches.about = match self.model.branches.branch() {
            Some(found) => {
                branch::about(&self.git, found).unwrap_or_else(|failure| branch::About {
                    lines: Diff::note(failure.0),
                    only_here: 0,
                })
            }
            None => branch::About::default(),
        };
        self.model.branches.scroll = 0;
        self.shown_branch = shown;
    }

    /// Load what the list of set aside changes shows. `check` reads the list
    /// again.
    pub fn load_stashes(&mut self, check: bool) {
        if self.model.view != View::Stashes {
            return;
        }
        if check {
            match stash::list(&self.git) {
                Ok(list) => self.model.stashes.update(list),
                Err(failure) => self.model.fail(failure.0),
            }
        }
        let shown = self.model.stashes.stash().map(|stash| stash.commit.clone());
        if shown == self.shown_stash {
            return;
        }
        self.model.stashes.about = match self.model.stashes.stash() {
            Some(found) => stash::about(&self.git, found)
                .unwrap_or_else(|failure| Diff::note(failure.0)),
            None => Diff::default(),
        };
        self.model.stashes.scroll = 0;
        self.shown_stash = shown;
    }

    /// Carry out `effect`. `false` means the screen should close.
    pub fn perform(&mut self, effect: Effect, terminal: &mut dyn Handover) -> bool {
        let picking = matches!(effect, Effect::Pick { .. });
        let before = self.model.shown();
        let outcome = match effect {
            Effect::Quit => return false,
            Effect::Refresh => Ok(None),
            other => self.act(other, terminal),
        };
        match outcome {
            Ok(Some(message)) => self.model.say(message),
            Ok(None) => {}
            Err(failure) => self.model.fail(failure.0),
        }
        self.refresh();
        if picking {
            self.model.anchor = None;
            // With this file done, the next key must not act on another.
            if self.model.shown() == before {
                self.model.settle_cursor();
            } else {
                self.model.focus = Focus::List;
            }
        }
        true
    }

    fn act(
        &mut self,
        effect: Effect,
        terminal: &mut dyn Handover,
    ) -> Result<Option<String>, Failure> {
        let message = match effect {
            Effect::Quit | Effect::Refresh => return Ok(None),
            Effect::Stage(entries) => {
                let entries: Vec<_> = entries.iter().collect();
                actions::stage(&self.git, &mut self.journal, &entries)?
            }
            Effect::Unstage(entries) => {
                let entries: Vec<_> = entries.iter().collect();
                let unborn = self.model.status.commit.is_none();
                actions::unstage(&self.git, &mut self.journal, &entries, unborn)?
            }
            Effect::Resolve { path, forced } => return self.resolve(path, forced),
            Effect::Discard(entry) => {
                actions::discard(&self.git, &mut self.journal, &entry)?
            }
            Effect::Pick {
                entry,
                patch,
                chosen,
                way,
            } => pick::apply(&self.git, &mut self.journal, &entry, &patch, &chosen, way)?,
            Effect::BeginAmend => return self.begin_amend().map(|()| None),
            Effect::Commit { message, amend } => {
                self.commit(&message, amend, terminal)?
            }
            Effect::Push => return self.push(terminal),
            Effect::Pull => self.pull(terminal)?,
            Effect::Fetch => self.fetch(terminal)?,
            Effect::SetAside { file } => {
                stash::set_aside(&self.git, &mut self.journal, file.as_ref())?
            }
            Effect::Restore { stash, drop } => {
                stash::restore(&self.git, &mut self.journal, &stash, drop)?
            }
            Effect::DropStash(stash) => {
                stash::forget(&self.git, &mut self.journal, &stash)?;
                "Taken off the list. z puts it back.".to_owned()
            }
            Effect::Blame(asked) => return self.blame(asked).map(|()| None),
            Effect::Compare { first, second } => {
                return self.compare(&first, &second).map(|()| None)
            }
            Effect::BeginTidy(oldest) => return self.begin_tidy(&oldest).map(|()| None),
            Effect::Open(folder) => self.open(&folder)?,
            Effect::PreviewUndo(step) => {
                let preview = undo::preview(&self.git, &step)?;
                self.model
                    .ask(preview.question, preview.detail, Effect::Undo(step));
                return Ok(None);
            }
            Effect::Undo(step) => self.undo(&step, terminal)?,
            Effect::ForgetStored => self.forget_stored()?,
            Effect::Take {
                path,
                file,
                block,
                side,
                name,
            } => self.take(&path, &file, block, side, &name)?,
            Effect::Continue(operation) => self.go_on(operation, terminal)?,
            Effect::Abort(operation) => actions::abort(&self.git, operation)?,
            Effect::Edit(path) => return self.edit(&path, terminal).map(|()| None),
            Effect::KeepDraft(draft) => {
                self.keep_draft(&draft)?;
                if draft.trim().is_empty() {
                    return Ok(None);
                }
                "Message kept. Press c to continue it.".to_owned()
            }
            other => return self.act_on_commits(other, terminal),
        };
        Ok(Some(message))
    }

    fn take(
        &mut self,
        path: &RepoPath,
        file: &Conflicted,
        block: usize,
        side: Side,
        name: &str,
    ) -> Result<String, Failure> {
        let said =
            conflict::apply(&self.git, &mut self.journal, path, file, block, side, name)?;
        // The next conflict has the taken one's place.
        self.load_diff(true);
        if let Some(conflict) = &self.model.diff.conflict {
            let next = block.min(conflict.starts.len().saturating_sub(1));
            if let Some(start) = conflict.starts.get(next) {
                self.model.line = *start;
            }
        }
        Ok(said)
    }

    fn blame(&mut self, asked: Asked) -> Result<(), Failure> {
        let found = match asked {
            Asked::File { path, deleted } => {
                annotate::read(&self.git, &path, deleted.then_some("HEAD"))?
            }
            Asked::Commit { hash, merge, index } => {
                let files = annotate::changed_files(&self.git, &hash, merge)?;
                let path = files
                    .get(index)
                    .ok_or_else(|| Failure("That commit changed no file.".to_owned()))?;
                annotate::read(&self.git, path, Some(&hash))?
            }
        };
        // Start where the change that was being read is.
        let at = if self.model.view == View::Changes {
            let shown = if self.model.focus == Focus::Diff {
                self.model.line
            } else {
                self.model.diff.first_change()
            };
            self.model.diff.file_line(shown) as usize
        } else {
            1
        };
        let last = found.lines.len().saturating_sub(1);
        self.model.mode = Mode::Blame(Box::new(Shown {
            selected: at.saturating_sub(1).min(last),
            blame: found,
        }));
        Ok(())
    }

    /// Show another folder of this repository.
    fn open(&mut self, folder: &RepoPath) -> Result<String, Failure> {
        if !folder.to_path().is_dir() {
            return Err(Failure(format!(
                "{} is gone. d on its branch forgets it.",
                worktree::folder_name(folder)
            )));
        }
        let git = self.git.at(&folder.to_path())?;
        *self = Session::new(git, self.host);
        Ok(format!("Now in {}.", worktree::folder_name(folder)))
    }

    fn forget_stored(&mut self) -> Result<String, Failure> {
        self.journal.clear()?;
        self.keep_draft("")?;
        self.model.draft.clear();
        actions::forget_message(&self.git)?;
        Ok("The undo history and kept messages were removed.".to_owned())
    }

    fn resolve(
        &mut self,
        path: RepoPath,
        forced: bool,
    ) -> Result<Option<String>, Failure> {
        if !forced && actions::has_conflict_markers(&self.git, &path) {
            self.model.ask(
                format!("Mark {} as solved?", path.shown()),
                vec!["It still holds conflict markers.".to_owned()],
                Effect::Resolve { path, forced: true },
            );
            return Ok(None);
        }
        Ok(Some(actions::resolve(&self.git, &path)?))
    }

    fn begin_amend(&mut self) -> Result<(), Failure> {
        let Some(head) = actions::head(&self.git)? else {
            return Err(Failure("There is no commit to change yet.".to_owned()));
        };
        if actions::is_published(&self.git, &head)? {
            return Err(Failure(
                "The last commit is already pushed. Make a new commit instead."
                    .to_owned(),
            ));
        }
        let message = self
            .git
            .read(["log", "-1", "--format=%B"], crate::git::MAX_ANSWER_BYTES)?;
        let message = String::from_utf8_lossy(&message.stdout);
        self.model.mode = Mode::Message {
            area: TextArea::new(message.trim_end().to_owned()),
            amend: true,
        };
        Ok(())
    }

    fn commit(
        &mut self,
        message: &str,
        amend: bool,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        if !amend {
            // Kept before anything runs, so a failing hook loses nothing.
            self.keep_draft(message)?;
        }
        let (command, pending) = actions::prepare_commit(&self.git, message, amend)?;
        if !terminal.run(command)? {
            let key = if amend { "A" } else { "c" };
            return Err(Failure(format!(
                "The commit did not happen. Press {key} to try again."
            )));
        }
        if !amend {
            self.model.draft.clear();
            self.keep_draft("")?;
        }
        actions::record_commit(&self.git, &mut self.journal, pending)
    }

    fn revert(
        &mut self,
        commit: &log::Commit,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        let (command, pending) = actions::prepare_revert(
            &self.git,
            &commit.hash,
            &commit.title,
            commit.merge,
        )?;
        if !terminal.run(command)? {
            return Err(Failure(
                "The revert stopped. Solve it in Changes, then commit.".to_owned(),
            ));
        }
        actions::record_commit(&self.git, &mut self.journal, pending)
    }

    fn undo(
        &mut self,
        step: &Step,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        if undo::preview(&self.git, step)?.way != Way::Revert {
            return undo::apply(&self.git, &mut self.journal, step);
        }
        let command = undo::revert_command(&self.git, step)?;
        if !terminal.run(command)? {
            return Err(Failure(
                "The revert stopped. Solve it in the files, then commit.".to_owned(),
            ));
        }
        self.journal.forget(step)?;
        Ok("Reversed with a new commit. Press P to push it.".to_owned())
    }

    fn edit(
        &mut self,
        path: &RepoPath,
        terminal: &mut dyn Handover,
    ) -> Result<(), Failure> {
        let file = actions::inside(&self.git, path)?;
        if !file.is_file() {
            return Err(Failure(format!("{} is not a file to open.", path.shown())));
        }
        let at = if self.model.focus == Focus::Diff {
            self.model.line
        } else {
            self.model.diff.first_change()
        };
        let line = match &self.model.diff.conflict {
            Some(conflict) => conflict.file.line_of(conflict.at(at)),
            None => self.model.diff.file_line(at),
        };
        match editor::configured(&self.git, &file, line) {
            Some(command) => {
                terminal.run(command)?;
            }
            None => open_with_host(self.host, &file, line)?,
        }
        Ok(())
    }
}

fn open_with_host(host: &HostFacts, file: &Path, line: u32) -> Result<(), Failure> {
    (host.open_file)(file, line).map_err(|error| {
        Failure(format!(
            "No editor opened ({error}). Set one: git config --global core.editor vim"
        ))
    })
}

/// The command as a person would type it, without the options the screen adds.
fn typed(command: &Command) -> String {
    let program = Path::new(command.get_program())
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let mut words = vec![program];
    let mut arguments = command.get_args();
    while let Some(argument) = arguments.next() {
        let argument = argument.to_string_lossy();
        if matches!(argument.as_ref(), "-C" | "-c" | "--git-dir" | "--work-tree") {
            arguments.next();
        } else {
            words.push(argument.into_owned());
        }
    }
    text::printable(words.join(" ").as_bytes())
}

struct OnTerminal<'a> {
    terminal: &'a mut Terminal,
    handed_over: bool,
}

impl Handover for OnTerminal<'_> {
    fn run(&mut self, mut command: Command) -> io::Result<bool> {
        self.terminal.suspend()?;
        self.handed_over = true;
        let mut out = io::stdout();
        let _ = writeln!(out, "$ {}", typed(&command));
        let succeeded =
            while_shielded(|| command.status()).map(|status| status.success());
        if !matches!(succeeded, Ok(true)) {
            let _ = writeln!(out, "\nPress Enter to return to the Git screen.");
            let _ = io::stdin().read_line(&mut String::new());
        }
        self.terminal.resume()?;
        succeeded
    }
}

/// Show `git` on the terminal until the person leaves.
pub fn run(mut session: Session<'_>) -> io::Result<()> {
    let mut terminal = Terminal::enter()?;
    let mut parser = Parser::default();
    let mut size = (0, 0);
    let mut draw = true;
    let mut read_at = Instant::now();
    let mut cost = Duration::ZERO;
    loop {
        let current = terminal.size();
        draw |= current != size;
        size = current;
        if draw {
            session.load_diff(false);
            session.load_view();
            let frame = view::render(&mut session.model, size.0, size.1);
            terminal.draw(&frame)?;
            draw = false;
        }
        let bytes = terminal.read(WAIT_MILLISECONDS)?;
        let keys = if bytes.is_empty() {
            parser.flush().into_iter().collect()
        } else {
            parser.feed(&bytes)
        };
        if keys.is_empty() {
            // Notice what other panes did, less often in a slow repository.
            if session.model.mode == Mode::Browse
                && read_at.elapsed() >= IDLE_REFRESH.max(cost * 10)
            {
                let started = Instant::now();
                draw = session.refresh();
                cost = started.elapsed();
                read_at = Instant::now();
            }
            continue;
        }
        draw = true;
        for key in keys {
            // An earlier key in this batch may have moved to another file.
            session.load_diff(false);
            session.load_view();
            let focus = session.model.focus;
            let Some(effect) = session.model.key(key) else {
                continue;
            };
            // A server can take seconds, so say what is happening first.
            if let Some(waiting) = effect.waits_for() {
                session.model.say(waiting);
                let frame = view::render(&mut session.model, size.0, size.1);
                terminal.draw(&frame)?;
            }
            let mut hand = OnTerminal {
                terminal: &mut terminal,
                handed_over: false,
            };
            if !session.perform(effect, &mut hand) {
                return Ok(());
            }
            read_at = Instant::now();
            // Keys typed before a question or another program was seen must
            // not answer it.
            if hand.handed_over
                || session.model.mode != Mode::Browse
                || (focus == Focus::Diff && session.model.focus == Focus::List)
            {
                break;
            }
        }
    }
}
