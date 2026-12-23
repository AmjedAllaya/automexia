//! The screen that tries a change: what would run, what it prints, and how it
//! ended.

use automexia_git_screen::screen::keys::Key;
use automexia_git_screen::screen::model::TextArea;
use automexia_git_screen::screen::view::{line, Line, Style};
use automexia_git_screen::text::printable;

use crate::pull::PullRequest;
use crate::trial::{self, Outcome, Output};

use super::content::wrap;
use super::model::{Effect, Mode, Model, Notice, Target, Writing};

/// Where one trial stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nothing runs before this is answered.
    Asking,
    Running,
    Done(Outcome),
}

/// The trial on screen, or the one running behind another screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trying {
    pub reference: String,
    pub repository: String,
    pub commit: String,
    pub author: String,
    /// The change comes from a copy of the repository, not from itself.
    pub outside: bool,
    pub command: String,
    pub output: Output,
    pub state: State,
    /// The first line shown; `None` follows the end.
    pub scroll: Option<usize>,
}

/// How the last run of a pull request ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tried {
    pub commit: String,
    pub command: String,
    pub outcome: Outcome,
}

impl Tried {
    fn result(&self) -> Option<String> {
        match self.outcome {
            Outcome::Passed(took) => Some(format!("passed in {} s", took.as_secs())),
            Outcome::Failed(Some(code), took) => Some(format!(
                "failed with exit code {code} after {} s",
                took.as_secs()
            )),
            Outcome::Failed(None, took) => {
                Some(format!("was ended after {} s", took.as_secs()))
            }
            Outcome::Stopped => None,
        }
    }

    /// The line the summary of a pull request shows.
    pub fn line(&self) -> Option<Line> {
        let result = self.result()?;
        let style = match self.outcome {
            Outcome::Passed(_) => Style::Added,
            _ => Style::Warning,
        };
        let command = printable(self.command.as_bytes());
        Some(line(style, format!("Tried: {command} {result}")))
    }

    /// A sentence for the summary of a review.
    pub fn sentence(&self) -> Option<String> {
        let short = self.commit.get(..7).unwrap_or(&self.commit);
        Some(format!(
            "I ran `{}` on {short}: it {}.",
            self.command,
            self.result()?
        ))
    }
}

fn short(commit: &str) -> &str {
    commit.get(..7).unwrap_or(commit)
}

impl Model {
    /// The last run of the commit on screen.
    pub fn tried_here(&self) -> Option<&Tried> {
        let pull = self.pull.as_ref()?;
        self.tried
            .get(&pull.reference())
            .filter(|tried| tried.commit == pull.commit)
    }

    /// `t` on the summary: show the running trial, or ask what to run.
    pub(super) fn open_trial(&mut self) {
        let Some(pull) = self.pull.as_ref() else {
            return;
        };
        let reference = pull.reference();
        match &self.trial {
            Some(trial) if trial.state == State::Running => {
                if trial.reference == reference {
                    self.mode = Mode::Trial;
                } else {
                    let other = printable(trial.reference.as_bytes());
                    self.notice = Some(Notice::Info(format!(
                        "{other} is still being tried; stop it there first."
                    )));
                }
                return;
            }
            _ => {}
        }
        if !self.can_try {
            let none = "There is no private folder to make a copy in.";
            self.notice = Some(Notice::Info(none.to_owned()));
            return;
        }
        let last = self.trial_commands.get(&pull.repository);
        self.write_command(last.cloned().unwrap_or_default());
    }

    fn write_command(&mut self, command: String) {
        self.writing = Some(Writing {
            target: Target::Trial,
            area: TextArea::new(command),
        });
    }

    /// The keys of the one-line editor for the command.
    pub(super) fn command_key(&mut self, key: &Key) {
        let Some(writing) = &mut self.writing else {
            return;
        };
        match key {
            Key::Escape | Key::Control('c') => self.writing = None,
            Key::Enter | Key::ControlEnter | Key::Control('s') => {
                let typed = writing.area.text.trim().to_owned();
                self.ask_to_run(typed);
            }
            Key::Paste(text) => {
                // One line: what is pasted with more of them is joined.
                let text = text.split(['\r', '\n']).collect::<Vec<_>>().join(" ");
                writing.area.key(&Key::Paste(text));
            }
            key => {
                writing.area.key(key);
            }
        }
    }

    fn ask_to_run(&mut self, command: String) {
        if let Err(why) = trial::split(&command) {
            self.notice = Some(Notice::Error(why));
            return;
        }
        let Some(pull) = self.pull.as_ref() else {
            return;
        };
        self.trial = Some(Trying::of(pull, command));
        self.writing = None;
        self.notice = None;
        self.mode = Mode::Trial;
    }

    pub(super) fn trial_key(&mut self, key: &Key) -> Option<Effect> {
        let Some(trial) = &mut self.trial else {
            self.mode = Mode::Brief;
            return None;
        };
        if matches!(key, Key::Escape | Key::Left | Key::Char('h')) {
            // A run goes on behind the other screens.
            if trial.state == State::Asking {
                self.trial = None;
            }
            self.mode = Mode::Brief;
            return None;
        }
        let end = trial.output.lines.len().saturating_sub(self.page.max(1));
        let at = trial.scroll.unwrap_or(end);
        match (trial.state, key) {
            (State::Asking, Key::Char('y')) => {
                trial.state = State::Running;
                return Some(Effect::Try {
                    command: trial.command.clone(),
                });
            }
            (State::Asking | State::Done(_), Key::Char('e')) => {
                let command = trial.command.clone();
                self.write_command(command);
            }
            (State::Running, Key::Char('x')) => return Some(Effect::StopTrial),
            (State::Done(_), Key::Char('t')) => trial.state = State::Asking,
            (_, Key::Char('k') | Key::Up) => trial.scroll = Some(at.saturating_sub(1)),
            (_, Key::Char('g') | Key::Home) => trial.scroll = Some(0),
            (_, Key::PageUp) => {
                trial.scroll = Some(at.saturating_sub(self.page.max(1)));
            }
            // Reaching the end again follows what arrives.
            (_, Key::Char('j') | Key::Down) => {
                trial.scroll = Some(at + 1).filter(|next| *next < end);
            }
            (_, Key::PageDown) => {
                trial.scroll = Some(at + self.page).filter(|next| *next < end);
            }
            (_, Key::Char('G') | Key::End) => trial.scroll = None,
            _ => {}
        }
        None
    }

    /// The trial asked for could not start.
    pub fn trial_refused(&mut self, why: String) {
        if let Some(trial) = &mut self.trial {
            trial.state = State::Asking;
        }
        self.notice = Some(Notice::Error(why));
    }

    pub fn trial_ended(&mut self, outcome: Outcome) {
        let Some(trial) = &mut self.trial else {
            return;
        };
        trial.state = State::Done(outcome);
        let tried = Tried {
            commit: trial.commit.clone(),
            command: trial.command.clone(),
            outcome,
        };
        self.tried.insert(trial.reference.clone(), tried);
    }

    /// Put how the trial ended into the summary of the review being written.
    pub(super) fn add_trial_to_summary(&mut self) {
        let Some(sentence) = self.tried_here().and_then(Tried::sentence) else {
            return;
        };
        self.edit_draft(|draft| {
            if draft.summary.contains(&sentence) {
                return;
            }
            if !draft.summary.is_empty() {
                draft.summary.push_str("\n\n");
            }
            draft.summary.push_str(&sentence);
        });
    }
}

impl Trying {
    fn of(pull: &PullRequest, command: String) -> Self {
        Trying {
            reference: pull.reference(),
            repository: pull.repository.clone(),
            commit: pull.commit.clone(),
            author: pull.author.clone(),
            outside: !pull.branch_here,
            command,
            output: Output::default(),
            state: State::Asking,
            scroll: None,
        }
    }
}

/// The rows of the trial's screen.
pub fn view(trial: &Trying, columns: usize, rows: usize) -> Vec<Line> {
    let plain = |style: Style, text: &str| {
        wrap(text, columns)
            .into_iter()
            .map(move |one| line(style, one))
    };
    let command = format!("Command  {}", printable(trial.command.as_bytes()));
    let mut lines: Vec<Line> = plain(Style::Title, &command).collect();
    if trial.state == State::Asking {
        let author = printable(trial.author.as_bytes());
        lines.push(line(Style::Plain, format!("Code by  {author}")));
        let place = format!(
            "Runs in  a fresh copy of commit {}, removed afterwards",
            short(&trial.commit)
        );
        lines.extend(plain(Style::Plain, &place));
        if trial.outside {
            let from = "This comes from a copy of the repository, so anyone may have \
                        written it. Read the change before you run it.";
            lines.push(Line::new());
            lines.extend(plain(Style::Warning, from));
        }
        lines.push(Line::new());
        let risk = "It runs as you, on this computer, with your files and your \
                    network. Variables whose names look like secrets are left out.";
        lines.extend(plain(Style::Plain, risk));
        return lines;
    }
    let (style, state) = match trial.state {
        State::Done(Outcome::Passed(took)) => {
            (Style::Added, format!("Passed in {} s", took.as_secs()))
        }
        State::Done(Outcome::Failed(code, took)) => {
            let code = code.map_or_else(String::new, |code| format!(" {code}"));
            let seconds = took.as_secs();
            (Style::Warning, format!("Failed{code} after {seconds} s"))
        }
        State::Done(Outcome::Stopped) => (Style::Warning, "Stopped".to_owned()),
        State::Running | State::Asking => (Style::Dim, "Running…".to_owned()),
    };
    lines.push(line(style, state));
    lines.push(Line::new());
    let room = rows.saturating_sub(lines.len()).max(1);
    let output = &trial.output;
    let end = output.lines.len().saturating_sub(room);
    let from = trial.scroll.map_or(end, |at| at.min(end));
    if from == 0 && output.dropped > 0 {
        let gone = format!("{} earlier lines are gone", output.dropped);
        lines.push(line(Style::Dim, gone));
    }
    lines.extend(
        output
            .lines
            .iter()
            .skip(from)
            .take(room)
            .map(|text| line(Style::Plain, text.clone())),
    );
    lines
}

/// The keys named under the trial's screen.
pub fn hints(trial: Option<&Trying>) -> &'static str {
    match trial.map(|trial| trial.state) {
        Some(State::Asking) => "y run it   e edit the command   esc back",
        Some(State::Running) => "j k scroll   x stop   esc leave it running",
        _ => "j k scroll   t again   e edit the command   esc back",
    }
}
