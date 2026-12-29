//! The keyboard screen: keys in, questions to the services out.

pub mod actions;
mod compose;
pub mod content;
pub mod deploys;
pub mod drafted;
pub mod found;
pub mod model;
pub mod steps;
pub mod trying;
pub mod view;
pub mod work;

#[cfg(test)]
mod deploy_tests;
#[cfg(test)]
mod search_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod work_tests;

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use automexia_git_screen::screen::keys::Parser;
use automexia_git_screen::screen::terminal::Terminal;

use crate::decision;
use crate::deployments::{self, Deployment};
use crate::fix::Change;
use crate::forge::{Error, Forge, Source};
use crate::issues::Issue;
use crate::merge::{Merged, Method};
use crate::search::{self, Chats};
use crate::suggest::Suggestions;
use crate::trial::{self, Outcome, Trials};
use crate::{inbox, issues, pull, submit};

use drafted::Drafted;

use model::{Effect, Mode, Model, Notice};

/// How long a lone Escape waits before it is taken as one.
const WAIT_MILLISECONDS: u32 = 50;
const ASKING: &str = "Asking…";

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn source(sources: &[Source], account: usize) -> Result<&Source, Error> {
    sources.get(account).ok_or(Error::Unreadable("the account"))
}

/// Send a review, then go on to the next one that waits.
fn send(
    model: &mut Model,
    sources: &[Source],
    account: usize,
    repository: &str,
    number: u64,
    review: &submit::Review,
) -> Result<(), Error> {
    let forge = source(sources, account)?.forge.as_ref();
    let short = forge.review(repository, number, review)?;
    let reference = forge.kind().reference(repository, number);
    model.sent(&reference);
    let mut done = match short {
        None => format!("Sent: you {} {reference}.", review.decision.done()),
        Some(short) => format!("{short} {reference}."),
    };
    // It is sent whatever happens next, so that is said either way.
    if let Some((account, repository, number)) = model.next_review() {
        match open(model, sources, account, &repository, number) {
            Ok(()) => done.push_str(" This is the next one."),
            Err(error) => {
                done.push_str(&format!(" The next one could not be read: {error}"));
            }
        }
    }
    model.notice = Some(Notice::Info(done));
    Ok(())
}

/// The account and pull request on screen.
fn on_screen<'a>(
    model: &'a Model,
    sources: &'a [Source],
) -> Result<(&'a Source, &'a pull::PullRequest), Error> {
    let pull = model
        .pull
        .as_ref()
        .ok_or(Error::Unreadable("the pull request"))?;
    Ok((source(sources, model.account)?, pull))
}

/// Read it again and ask how it can be merged. What is merged has to be what
/// was read, so newer commits stop it here.
fn gate(model: &mut Model, sources: &[Source]) -> Result<(), Error> {
    let (source, read) = on_screen(model, sources)?;
    let forge = source.forge.as_ref();
    let now = forge.load(&read.repository, read.number)?;
    if now.commit != read.commit {
        return Err(Error::Changed);
    }
    let gate = forge.gate(&now)?;
    model.show_pull(now);
    model.show_gate(gate);
    Ok(())
}

fn merge_now(
    model: &mut Model,
    sources: &[Source],
    method: Method,
    delete_branch: bool,
) -> Result<(), Error> {
    let (source, pull) = on_screen(model, sources)?;
    let merged = source.forge.merge(pull, method, delete_branch)?;
    let reference = pull.reference();
    model.merged(&reference);
    let mut done = format!("Merged {reference}.");
    if let Merged::BranchKept(why) = merged {
        done.push_str(&format!(" Its branch was kept: {why}"));
    }
    model.notice = Some(Notice::Info(done));
    Ok(())
}

fn merge_when_ready(
    model: &mut Model,
    sources: &[Source],
    method: Method,
) -> Result<(), Error> {
    let (source, pull) = on_screen(model, sources)?;
    source.forge.merge_when_ready(pull, method)?;
    model.mode = Mode::Brief;
    let done = "It will be merged once its checks and rules allow.";
    model.notice = Some(Notice::Info(done.to_owned()));
    Ok(())
}

fn show_log(
    model: &mut Model,
    sources: &[Source],
    job: u64,
    name: &str,
) -> Result<(), Error> {
    let (source, pull) = on_screen(model, sources)?;
    let lines = source.forge.log(pull, job)?;
    model.show_log(name.to_owned(), lines);
    Ok(())
}

fn rerun(model: &mut Model, sources: &[Source], runs: &[u64]) -> Result<(), Error> {
    let (source, pull) = on_screen(model, sources)?;
    source.forge.rerun(pull, runs)?;
    let done = "Asked to run them again; R shows how they go.";
    model.notice = Some(Notice::Info(done.to_owned()));
    Ok(())
}

/// Read the pull request on screen again, keeping the place.
fn reread(model: &mut Model, sources: &[Source]) -> Result<(), Error> {
    let (source, pull) = on_screen(model, sources)?;
    let found = source.forge.load(&pull.repository, pull.number)?;
    model.show_pull(found);
    Ok(())
}

/// Do `change` to the pull request on screen, say `done`, and read it again.
/// The change is made whether or not reading it again works.
fn change_and_reread(
    model: &mut Model,
    sources: &[Source],
    done: &str,
    change: impl FnOnce(&dyn Forge, &pull::PullRequest) -> Result<(), Error>,
) -> Result<(), Error> {
    let (source, pull) = on_screen(model, sources)?;
    change(source.forge.as_ref(), pull)?;
    let mut said = done.to_owned();
    if let Err(error) = reread(model, sources) {
        said.push_str(&format!(" It could not be read again: {error}"));
    }
    model.notice = Some(Notice::Info(said));
    Ok(())
}

fn reply(
    model: &mut Model,
    sources: &[Source],
    thread: u64,
    body: &str,
) -> Result<(), Error> {
    change_and_reread(model, sources, "Replied.", |forge, pull| {
        forge.reply(pull, thread, body)
    })?;
    model.replies.remove(&thread);
    Ok(())
}

fn resolve(
    model: &mut Model,
    sources: &[Source],
    node: &str,
    resolved: bool,
) -> Result<(), Error> {
    let done = if resolved {
        "Resolved."
    } else {
        "Opened again."
    };
    change_and_reread(model, sources, done, |forge, pull| {
        forge.set_resolved(pull, node, resolved)
    })
}

fn apply(
    model: &mut Model,
    sources: &[Source],
    path: &str,
    change: &Change,
) -> Result<(), Error> {
    let done = "Committed to its branch; R shows it if it is not here yet.";
    change_and_reread(model, sources, done, |forge, pull| {
        forge.apply(pull, path, change)
    })
}

fn record(model: &mut Model, sources: &[Source], written: &str) -> Result<(), Error> {
    let (_, pull) = on_screen(model, sources)?;
    let reference = pull.reference();
    let record = decision::record(pull, written, now()).ok_or_else(|| {
        Error::Refused("Start with a line that says what was decided.".to_owned())
    })?;
    let done = format!("Recorded as {}.", record.path);
    change_and_reread(model, sources, &done, |forge, pull| {
        let message = format!("Record a decision: {}", record.title);
        forge.create(pull, &record.path, &record.content, &message)
    })?;
    model.decisions.remove(&reference);
    Ok(())
}

fn commits(model: &mut Model, sources: &[Source]) -> Result<(), Error> {
    let (source, pull) = on_screen(model, sources)?;
    let found = source.forge.commits(pull)?;
    let more = found.len() >= crate::commits::PAGE;
    model.show_commits(found, more);
    Ok(())
}

fn commit(model: &mut Model, sources: &[Source], sha: &str) -> Result<(), Error> {
    let (source, pull) = on_screen(model, sources)?;
    let files = source.forge.commit_files(pull, sha)?;
    model.show_commit(files);
    Ok(())
}

fn open(
    model: &mut Model,
    sources: &[Source],
    account: usize,
    repository: &str,
    number: u64,
) -> Result<(), Error> {
    let found = source(sources, account)?.forge.load(repository, number)?;
    model.account = account;
    model.show_pull(found);
    Ok(())
}

/// Open a pull request that was named.
fn open_named(
    model: &mut Model,
    sources: &[Source],
    named: &inbox::Named,
) -> Result<(), Error> {
    let (account, found) = inbox::load_named(sources, named)?;
    model.account = account;
    model.show_pull(found);
    Ok(())
}

/// Read one issue with what was written on it.
fn read_issue(model: &mut Model, sources: &[Source], issue: &Issue) -> Result<(), Error> {
    let forge = &source(sources, issue.account)?.forge;
    let discussion = forge.discussion(issue)?;
    model.show_issue(issue.clone(), discussion);
    Ok(())
}

/// The folder a branch is started in.
fn here(model: &Model) -> Result<&Path, Error> {
    let here = model.work.here.as_deref();
    here.ok_or_else(|| Error::Refused("This folder cannot be read.".to_owned()))
}

/// Say where a branch for `issue` would start, and ask before making it.
fn prepare_branch(model: &mut Model, issue: &Issue) -> Result<(), Error> {
    let (_, from) = issues::start_point(here(model)?, issue).map_err(Error::Refused)?;
    model.ask_to_start(issue, &from);
    Ok(())
}

fn start_branch(model: &mut Model, issue: &Issue) -> Result<(), Error> {
    let done = issues::start_branch(here(model)?, issue).map_err(Error::Refused)?;
    model.notice = Some(Notice::Info(done));
    Ok(())
}

/// The deployments that wait, in the repositories of the list and this
/// folder's.
fn waiting(model: &mut Model, sources: &[Source]) -> Result<(), Error> {
    let items = model.inbox.items.iter();
    let listed: Vec<(usize, String)> = items
        .map(|item| (item.account, item.repository.clone()))
        .collect();
    let found = deployments::load(sources, &listed, model.work.here.as_deref())?;
    model.show_deployments(found);
    Ok(())
}

/// Approve or reject one, then read the list again.
fn decide(
    model: &mut Model,
    sources: &[Source],
    deployment: &Deployment,
    approve: bool,
) -> Result<(), Error> {
    let forge = &source(sources, deployment.account)?.forge;
    forge.decide_deployment(deployment, approve)?;
    let done = if approve { "Approved" } else { "Rejected" };
    let mut said = format!("{done}: {}.", deployment.name());
    if let Err(error) = waiting(model, sources) {
        said.push_str(&format!(" The list could not be read again: {error}"));
    }
    model.notice = Some(Notice::Info(said));
    Ok(())
}

/// Search the services, and this folder and the saved chats. What is found
/// here is shown even when no service answers.
fn look(model: &mut Model, sources: &[Source], query: &str) -> Result<(), Error> {
    let hits = search::everywhere(model.work.here.as_deref(), model.beside.chats, query);
    let found = match inbox::search(sources, query) {
        Ok(found) => found,
        Err(error) if !hits.is_empty() => inbox::Inbox {
            problems: vec![error.to_string()],
            ..inbox::Inbox::default()
        },
        Err(error) => return Err(error),
    };
    model.beside.hits = hits;
    model.show_results(query, found);
    Ok(())
}

/// Do what a key asked for. A failure is shown and changes nothing else.
pub fn perform(model: &mut Model, sources: &[Source], effect: &Effect) {
    let done: Result<(), Error> = match effect {
        // The run loop holds the program that a trial runs.
        Effect::Quit | Effect::Try { .. } | Effect::StopTrial => Ok(()),
        Effect::Reload => inbox::load(sources).map(|found| model.show_inbox(found)),
        Effect::Search { query } => match inbox::reference(query) {
            Some(named) => open_named(model, sources, &named),
            None => look(model, sources, query),
        },
        Effect::ReadHit { hit } => {
            let here = model.work.here.as_deref();
            search::read(here, model.beside.chats, hit)
                .map_err(Error::Refused)
                .map(|lines| model.show_hit(hit.clone(), lines))
        }
        Effect::Open {
            account,
            repository,
            number,
        } => open(model, sources, *account, repository, *number),
        Effect::Send {
            account,
            repository,
            number,
            review,
        } => send(model, sources, *account, repository, *number, review),
        Effect::Gate => gate(model, sources),
        Effect::Merge {
            method,
            delete_branch,
        } => merge_now(model, sources, *method, *delete_branch),
        Effect::MergeWhenReady { method } => merge_when_ready(model, sources, *method),
        Effect::Log { job, name } => show_log(model, sources, *job, name),
        Effect::Rerun { runs } => rerun(model, sources, runs),
        Effect::Reply { thread, body } => reply(model, sources, *thread, body),
        Effect::Resolve { node, resolved } => resolve(model, sources, node, *resolved),
        Effect::Apply { path, change } => apply(model, sources, path, change),
        Effect::Record { written } => record(model, sources, written),
        Effect::Issues => issues::load(sources).map(|found| model.show_issues(found)),
        Effect::Deployments => waiting(model, sources),
        Effect::Decide {
            deployment,
            approve,
        } => decide(model, sources, deployment, *approve),
        Effect::ReadIssue { issue } => read_issue(model, sources, issue),
        Effect::PrepareBranch { issue } => prepare_branch(model, issue),
        Effect::StartBranch { issue } => start_branch(model, issue),
        Effect::BrowseIssue { issue } => source(sources, issue.account)
            .and_then(|source| source.forge.browse_issue(issue))
            .map(|()| model.notice = Some(Notice::Info("Opened on the web.".to_owned()))),
        Effect::Commits => commits(model, sources),
        Effect::Commit { sha } => commit(model, sources, sha),
        Effect::Browse {
            account,
            repository,
            number,
        } => source(sources, *account)
            .and_then(|source| source.forge.browse(repository, *number))
            .map(|()| model.notice = Some(Notice::Info("Opened on the web.".to_owned()))),
    };
    if let Err(error) = done {
        model.notice = Some(Notice::Error(error.to_string()));
    }
}

/// Show the screen until the person leaves. `folder` is the one the person is
/// working in, the current one if none is given. `connect` finds the accounts,
/// which takes a moment, so it is called once the screen is up. Comments that
/// AI apps drafted are read from `drafts`.
pub fn run(
    folder: Option<PathBuf>,
    connect: impl FnOnce() -> Vec<Source>,
    drafts: Option<Suggestions>,
    trials: Option<Trials>,
    chats: Option<Chats>,
) -> io::Result<()> {
    let mut drafted = Drafted::new(drafts);
    let mut model = Model::default();
    model.beside.chats = chats;
    let here = folder.or_else(|| std::env::current_dir().ok());
    model.work.here.clone_from(&here);
    let mut trials = Trier::new(trials, here, &mut model);
    let mut terminal = Terminal::enter()?;
    let (columns, rows) = terminal.size();
    model.notice = Some(Notice::Info(ASKING.to_owned()));
    terminal.draw(&view::render(&mut model, columns, rows, now()))?;
    let sources = connect();
    let mut parser = Parser::default();
    let mut size = (0, 0);
    let mut draw = true;
    let mut waiting = Some(Effect::Reload);
    loop {
        let current = terminal.size();
        draw |= current != size;
        size = current;
        draw |= trials.poll(&mut model);
        // A question is asked after the screen says so.
        if let Some(effect) = waiting.take() {
            let says = match effect {
                Effect::Try { .. } => "Making a fresh copy…",
                _ => ASKING,
            };
            model.notice = Some(Notice::Info(says.to_owned()));
            terminal.draw(&view::render(&mut model, size.0, size.1, now()))?;
            model.notice = None;
            if !trials.perform(&mut model, &effect) {
                perform(&mut model, &sources, &effect);
            }
            drafted.forget(&mut model);
            drafted.offer(&mut model, &sources);
            // Keys typed while waiting were meant for the screen before.
            while !terminal.read(0)?.is_empty() {}
            parser = Parser::default();
            draw = true;
        }
        if draw {
            terminal.draw(&view::render(&mut model, size.0, size.1, now()))?;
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
            let effect = model.key(&key);
            drafted.forget(&mut model);
            match effect {
                Some(Effect::Quit) => return Ok(()),
                Some(effect) => {
                    waiting = Some(effect);
                    break;
                }
                None => {}
            }
        }
    }
}

/// The run behind the screen. Dropping it, as leaving does, ends the program
/// and removes the copy.
struct Trier {
    trials: Option<Trials>,
    /// The folder the screen was started in, whose clone is copied from.
    here: Option<PathBuf>,
    running: Option<trial::Running>,
}

impl Trier {
    fn new(trials: Option<Trials>, here: Option<PathBuf>, model: &mut Model) -> Self {
        model.can_try = trials.is_some();
        if let Some(trials) = &trials {
            model.trial_commands = trials.commands();
        }
        Trier {
            trials,
            here,
            running: None,
        }
    }

    /// Carry out `effect` when it is about a trial, and say whether it was.
    fn perform(&mut self, model: &mut Model, effect: &Effect) -> bool {
        match effect {
            Effect::Try { command } => {
                if let Err(why) = self.start(model, command) {
                    model.trial_refused(why);
                }
            }
            Effect::StopTrial => {
                if self.running.take().is_some() {
                    model.trial_ended(Outcome::Stopped);
                }
            }
            _ => return false,
        }
        true
    }

    fn start(&mut self, model: &mut Model, command: &str) -> Result<(), String> {
        let trials = self
            .trials
            .as_ref()
            .ok_or("There is no folder for a copy.")?;
        let pull = model.pull.as_ref().ok_or("No pull request is open.")?;
        let words = trial::split(command)?;
        let here = self.here.as_deref().ok_or("This folder cannot be read.")?;
        self.running = Some(trial::start(trials, here, pull, &words)?);
        // Forgetting the command costs typing it again, nothing more.
        let _ = trials.remember(&pull.repository, command);
        let repository = pull.repository.clone();
        model.trial_commands.insert(repository, command.to_owned());
        if let Some(trying) = &mut model.trial {
            trying.output = Default::default();
            trying.scroll = None;
        }
        Ok(())
    }

    /// Take in what the run printed, and say whether the screen changed.
    fn poll(&mut self, model: &mut Model) -> bool {
        let (Some(running), Some(trying)) = (&mut self.running, &mut model.trial) else {
            return false;
        };
        let (outcome, arrived) = running.poll(&mut trying.output);
        let Some(outcome) = outcome else {
            return arrived;
        };
        self.running = None;
        model.trial_ended(outcome);
        true
    }
}
