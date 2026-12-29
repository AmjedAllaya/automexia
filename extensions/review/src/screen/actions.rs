//! The screens that act on a pull request: its checks, a failed check's log,
//! and merging it. Each change is asked for twice: a choice, then `y`.

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::view::{line, Line, Style};
use automexia_git_screen::text::printable;

use crate::fix::Suggested;
use crate::forge::Kind;
use crate::inbox::State;
use crate::merge::{Gate, Method};
use crate::pull::{LineComment, Outcome, PullRequest};
use crate::reading;

use super::compose::rows_of;
use super::content::{outcome_mark, wrap};
use super::model::{Effect, Mode, Model, Notice};

/// A question that only `y` answers with yes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Confirm {
    pub question: String,
    pub effect: Effect,
}

/// The merge screen: what the service allows, and what was chosen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Merging {
    pub gate: Gate,
    pub row: usize,
    /// Merge once checks and rules allow, instead of now.
    pub wait: bool,
    pub delete_branch: bool,
}

/// A row of the merge screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    By(Method),
    Wait,
    DeleteBranch,
}

impl Merging {
    fn choices(&self) -> Vec<Choice> {
        let mut choices: Vec<Choice> =
            self.gate.methods.iter().copied().map(Choice::By).collect();
        if self.gate.can_wait {
            choices.push(Choice::Wait);
        }
        // GitHub deletes it after a waiting merge only if the repository does.
        if self.gate.can_delete && !self.gate.deletes_branch && !self.wait {
            choices.push(Choice::DeleteBranch);
        }
        choices
    }
}

/// The workflow runs that have a failed job.
/// The last change suggested in the conversation that comment `started`
/// began, with who suggested it and for which file.
pub(super) fn suggestion(
    pull: &PullRequest,
    started: u64,
) -> Option<(&LineComment, &Suggested)> {
    pull.line_comments
        .iter()
        .rev()
        .filter(|one| one.id == started || one.reply_to == Some(started))
        .find_map(|one| Some((one, one.suggested.as_ref()?)))
}

/// Why nothing can be committed to the pull request's branch, if it cannot.
pub(super) fn cannot_commit(pull: &PullRequest) -> Option<&'static str> {
    if pull.kind == Kind::AzureDevOps {
        Some("Committing from here is not offered for Azure DevOps.")
    } else if pull.state != State::Open {
        Some("It is no longer open.")
    } else if pull.home.is_none() {
        Some("Its branch is gone, so nothing can be committed.")
    } else {
        None
    }
}

/// The question that applies a conversation's suggestion, or why it cannot be.
fn applying(pull: &PullRequest, started: u64) -> Result<Confirm, &'static str> {
    if pull.kind == Kind::AzureDevOps {
        return Err("Azure DevOps has no suggested changes.");
    }
    if pull.state != State::Open {
        return Err("It is no longer open.");
    }
    let (comment, suggested) = suggestion(pull, started)
        .ok_or("No change is suggested in this conversation.")?;
    let change = match suggested {
        Suggested::Change(change) => change.clone(),
        Suggested::Unfit(why) => return Err(why),
    };
    let home = pull
        .home
        .as_ref()
        .ok_or("Its branch is gone, so nothing can be committed.")?;
    let mut question = format!(
        "Commit {}'s change to {} of {}?",
        comment.author,
        change.range(),
        printable(home.branch.as_bytes()),
    );
    // Such as a file that changes what CI runs, which is worth a second look.
    let file = pull.files.iter().find(|file| file.path == comment.path);
    if let Some(why) = file.and_then(reading::risk) {
        question.push_str(&format!(" The file {why}."));
    }
    question.push_str(" y / n");
    let effect = Effect::Apply {
        path: comment.path.clone(),
        change,
    };
    Ok(Confirm { question, effect })
}

fn failed_runs(pull: &PullRequest) -> Vec<u64> {
    let mut runs: Vec<u64> = pull
        .checks
        .iter()
        .filter(|check| check.outcome == Outcome::Failed)
        .filter_map(|check| check.job.map(|(run, _)| run))
        .collect();
    runs.sort_unstable();
    runs.dedup();
    runs
}

fn moved(key: &Key, row: usize, last: usize) -> Option<usize> {
    match key {
        Key::Char('j') | Key::Down => Some((row + 1).min(last)),
        Key::Char('k') | Key::Up => Some(row.saturating_sub(1)),
        Key::Char('g') | Key::Home => Some(0),
        Key::Char('G') | Key::End => Some(last),
        _ => None,
    }
}

impl Model {
    pub(super) fn ask_to_apply(&mut self, started: u64) {
        let asked = self.pull.as_ref().map(|pull| applying(pull, started));
        match asked {
            Some(Ok(confirm)) => self.confirm = Some(confirm),
            Some(Err(why)) => self.notice = Some(Notice::Info(why.to_owned())),
            None => {}
        }
    }

    pub(super) fn open_checks(&mut self) {
        if self
            .pull
            .as_ref()
            .is_some_and(|pull| !pull.checks.is_empty())
        {
            self.mode = Mode::Checks;
            self.check_row = 0;
        } else {
            self.notice = Some(Notice::Info("No checks ran.".to_owned()));
        }
    }

    /// Ask whether it can be merged, unless it is no longer open.
    pub(super) fn ask_to_merge(&mut self) -> Option<Effect> {
        match self.pull.as_ref().map(|pull| pull.state) {
            Some(State::Open) => Some(Effect::Gate),
            Some(_) => {
                self.notice = Some(Notice::Info("It is not open.".to_owned()));
                None
            }
            None => None,
        }
    }

    /// Show the merge screen with what the service allows.
    pub fn show_gate(&mut self, gate: Gate) {
        let kept = self.merging.take().filter(|_| self.mode == Mode::Merge);
        self.merging = Some(Merging {
            delete_branch: kept.as_ref().is_some_and(|old| old.delete_branch),
            wait: gate.can_wait && kept.as_ref().is_some_and(|old| old.wait),
            row: kept.map_or(0, |old| old.row),
            gate,
        });
        self.mode = Mode::Merge;
    }

    pub fn show_log(&mut self, name: String, lines: Vec<String>) {
        self.log = Some((name, lines));
        self.log_scroll = None;
        self.mode = Mode::Log;
    }

    pub(super) fn checks_key(&mut self, key: &Key) -> Option<Effect> {
        let pull = self.pull.as_ref()?;
        let last = pull.checks.len().saturating_sub(1);
        if let Some(row) = moved(key, self.check_row, last) {
            self.check_row = row;
            return None;
        }
        match key {
            Key::Enter | Key::Right | Key::Char('l') => {
                let check = pull.checks.get(self.check_row)?;
                if let Some((_, job)) = check.job {
                    let name = check.name.clone();
                    return Some(Effect::Log { job, name });
                }
                let none = match pull.kind {
                    Kind::GitHub => "Only GitHub Actions jobs have a log here",
                    Kind::GitLab | Kind::AzureDevOps => {
                        "Only pipeline jobs have a log here"
                    }
                };
                self.notice = Some(Notice::Info(format!("{none}; o opens the web.")));
            }
            Key::Char('r') => {
                let runs = failed_runs(pull);
                if runs.is_empty() {
                    let none = match pull.kind {
                        Kind::GitHub => "No failed GitHub Actions job to run again.",
                        Kind::GitLab | Kind::AzureDevOps => {
                            "No failed pipeline job to run again."
                        }
                    };
                    self.notice = Some(Notice::Info(none.to_owned()));
                } else {
                    let count = runs.len();
                    self.confirm = Some(Confirm {
                        question: format!(
                            "Run the failed jobs of {count} run(s) again? y / n"
                        ),
                        effect: Effect::Rerun { runs },
                    });
                }
            }
            Key::Escape | Key::Left | Key::Char('h') => self.mode = Mode::Brief,
            _ => {}
        }
        None
    }

    pub(super) fn log_key(&mut self, key: &Key) {
        let at = self.log_scroll.unwrap_or_default();
        let to = match key {
            Key::Char('j') | Key::Down => at.saturating_add(1),
            Key::Char('k') | Key::Up => at.saturating_sub(1),
            Key::PageDown | Key::Control('d') => at.saturating_add(self.page),
            Key::PageUp | Key::Control('u') => at.saturating_sub(self.page),
            Key::Char('g') | Key::Home => 0,
            Key::Char('G') | Key::End => usize::MAX,
            Key::Escape | Key::Left | Key::Char('h') => {
                self.mode = Mode::Checks;
                return;
            }
            _ => return,
        };
        // Drawing keeps it within the log.
        self.log_scroll = Some(to);
    }

    pub(super) fn merge_key(&mut self, key: &Key) {
        if matches!(key, Key::Escape | Key::Left | Key::Char('h')) {
            self.mode = Mode::Brief;
            return;
        }
        let Some(merging) = &mut self.merging else {
            return;
        };
        let choices = merging.choices();
        let last = choices.len().saturating_sub(1);
        if let Some(row) = moved(key, merging.row, last) {
            merging.row = row;
            return;
        }
        let choice = choices.get(merging.row.min(last)).copied();
        match (key, choice) {
            (Key::Enter | Key::Char(' '), Some(Choice::Wait)) => {
                merging.wait = !merging.wait;
            }
            (Key::Enter | Key::Char(' '), Some(Choice::DeleteBranch)) => {
                merging.delete_branch = !merging.delete_branch;
            }
            (Key::Enter, Some(Choice::By(method))) => self.choose(method),
            _ => {}
        }
    }

    /// Ask for the `y` that merges by `method`, or say why it cannot be.
    fn choose(&mut self, method: Method) {
        let (Some(merging), Some(pull)) = (&self.merging, &self.pull) else {
            return;
        };
        let blocked = merging.gate.blockers.first();
        if let (false, Some(blocker)) = (merging.wait, blocked) {
            self.notice = Some(Notice::Error(format!("Not yet: {blocker}")));
            return;
        }
        let what = format!("{} {}{}", method.label(), pull.kind.mark(), pull.number);
        let (question, effect) = if merging.wait {
            let question = format!("{what} once its checks and rules allow? y / n");
            (question, Effect::MergeWhenReady { method })
        } else {
            let question = format!("{what} into {}? y / n", pull.base);
            let delete_branch = merging.delete_branch;
            let effect = Effect::Merge {
                method,
                delete_branch,
            };
            (question, effect)
        };
        self.confirm = Some(Confirm { question, effect });
    }
}

fn row(lines: &mut Vec<Line>, selected: bool, style: Style, text: String) {
    let (pointer, style) = if selected {
        ("▸ ", Style::Selected)
    } else {
        ("  ", style)
    };
    lines.push(line(style, format!("{pointer}{text}")));
}

/// How long a check ran, briefly.
fn lasted(seconds: u64) -> String {
    match seconds {
        0..=59 => format!("{seconds}s"),
        _ => format!("{}m {}s", seconds / 60, seconds % 60),
    }
}

/// The checks, scrolled so that the one under the cursor shows.
pub fn checks(model: &Model, pull: &PullRequest, rows: usize) -> Vec<Line> {
    let mut lines = vec![line(Style::Title, "Checks, failures first")];
    for (index, check) in pull.checks.iter().enumerate() {
        let (mark, style) = outcome_mark(check.outcome);
        let time = check
            .seconds
            .map_or_else(String::new, |seconds| format!("  {}", lasted(seconds)));
        let text = format!("{mark} {}{time}", check.name);
        row(&mut lines, index == model.check_row, style, text);
    }
    let skip = (model.check_row + 2).saturating_sub(rows);
    lines.into_iter().skip(skip).collect()
}

/// A failed job's log, long lines wrapped, from where it was scrolled to.
pub fn log(model: &mut Model, columns: usize, rows: usize) -> Vec<Line> {
    let Some((name, text)) = &model.log else {
        return Vec::new();
    };
    let mut lines = vec![line(Style::Title, name.clone())];
    let mut error = None;
    for one in text {
        let style = if one.starts_with("error: ") {
            error.get_or_insert(lines.len());
            Style::Error
        } else {
            Style::Plain
        };
        let cut = rows_of(one, columns.max(1));
        lines.extend(cut.into_iter().map(|row| line(style, row)));
    }
    let last = lines.len().saturating_sub(rows);
    // It opens with what led to the error above it, or else at the end.
    let at = model
        .log_scroll
        .unwrap_or_else(|| {
            error.map_or(last, |error: usize| error.saturating_sub(rows * 2 / 3))
        })
        .min(last);
    model.log_scroll = Some(at);
    lines.into_iter().skip(at).collect()
}

/// What stands in the way of a merge and the ways to do it.
pub fn merging(
    merging: &Merging,
    pull: &PullRequest,
    columns: usize,
    rows: usize,
) -> Vec<Line> {
    let mark = pull.kind.mark();
    let title = format!("Merge {mark}{} into {}", pull.number, pull.base);
    let mut lines = vec![line(Style::Title, title)];
    let mut say = |style: Style, mark: &str, text: &str| {
        let wrapped = wrap(text, columns.saturating_sub(2));
        for (at, one) in wrapped.into_iter().enumerate() {
            let lead = if at == 0 { mark } else { " " };
            lines.push(line(style, format!("{lead} {one}")));
        }
    };
    for blocker in &merging.gate.blockers {
        say(Style::Error, "✗", blocker);
    }
    for warning in &merging.gate.warnings {
        say(Style::Warning, "!", warning);
    }
    if let Some(below) = pull.below() {
        let stacked = format!(
            "{} is the branch of {mark}{}, still open: this merges into it.",
            pull.base, below.number
        );
        say(Style::Warning, "!", &stacked);
    }
    if pull.alerts.count() > 0 {
        let alerts = "It has security alerts; the summary lists them.";
        say(Style::Warning, "!", alerts);
    }
    if merging.gate.blockers.is_empty() {
        let clear = format!("Nothing {} reports stands in the way.", pull.kind.name());
        say(Style::Added, "✓", &clear);
    }
    if merging.gate.deletes_branch {
        say(
            Style::Dim,
            " ",
            "The repository deletes the branch afterwards.",
        );
    }
    lines.push(Line::new());
    let choices = merging.choices();
    let chosen = merging.row.min(choices.len().saturating_sub(1));
    if merging.gate.methods.is_empty() {
        lines.push(line(Style::Dim, "No way of merging is allowed here."));
    }
    let mut cursor = 0;
    for (index, choice) in choices.iter().enumerate() {
        let tick = |on: bool| if on { "[x]" } else { "[ ]" };
        let text = match choice {
            Choice::By(method) => method.label().to_owned(),
            Choice::Wait => format!("{} once checks and rules allow", tick(merging.wait)),
            Choice::DeleteBranch => {
                format!("{} delete {}", tick(merging.delete_branch), pull.head)
            }
        };
        if index == chosen {
            cursor = lines.len();
        }
        row(&mut lines, index == chosen, Style::Plain, text);
    }
    let skip = (cursor + 1).saturating_sub(rows);
    lines.into_iter().skip(skip).collect()
}
