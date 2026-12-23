//! The keyboard screen: keys in, questions to the services out.

pub mod actions;
mod compose;
pub mod content;
pub mod drafted;
pub mod model;
pub mod steps;
pub mod view;

#[cfg(test)]
mod tests;

use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use automexia_git_screen::screen::keys::Parser;
use automexia_git_screen::screen::terminal::Terminal;

use crate::decision;
use crate::fix::Change;
use crate::forge::{Error, Forge, Source};
use crate::merge::{Merged, Method};
use crate::suggest::Suggestions;
use crate::{inbox, pull, submit};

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

/// Do what a key asked for. A failure is shown and changes nothing else.
pub fn perform(model: &mut Model, sources: &[Source], effect: &Effect) {
    let done: Result<(), Error> = match effect {
        Effect::Quit => Ok(()),
        Effect::Reload => inbox::load(sources).map(|found| model.show_inbox(found)),
        Effect::Search { query } => match inbox::reference(query) {
            Some(named) => open_named(model, sources, &named),
            None => inbox::search(sources, query)
                .map(|found| model.show_results(query, found)),
        },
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

/// Show the screen until the person leaves. `connect` finds the accounts,
/// which takes a moment, so it is called once the screen is up. Comments that
/// AI apps drafted are read from `drafts`.
pub fn run(
    connect: impl FnOnce() -> Vec<Source>,
    drafts: Option<Suggestions>,
) -> io::Result<()> {
    let mut drafted = Drafted::new(drafts);
    let mut model = Model::default();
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
        // A question is asked after the screen says so.
        if let Some(effect) = waiting.take() {
            model.notice = Some(Notice::Info(ASKING.to_owned()));
            terminal.draw(&view::render(&mut model, size.0, size.1, now()))?;
            model.notice = None;
            perform(&mut model, &sources, &effect);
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
