//! The keyboard screen: keys in, questions to GitHub out.

pub mod content;
pub mod model;
pub mod view;

#[cfg(test)]
mod tests;

use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use automexia_git_screen::screen::keys::Parser;
use automexia_git_screen::screen::terminal::Terminal;

use crate::gh::{Error, Host};
use crate::{inbox, pull};

use model::{Effect, Model, Notice};

/// How long a lone Escape waits before it is taken as one.
const WAIT_MILLISECONDS: u32 = 50;
const ASKING: &str = "Asking GitHub…";

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

/// Do what a key asked for. A failure is shown and changes nothing else.
pub fn perform(model: &mut Model, host: &dyn Host, effect: &Effect) {
    let done: Result<(), Error> = match effect {
        Effect::Quit => Ok(()),
        Effect::Reload => inbox::load(host).map(|found| model.show_inbox(found)),
        Effect::Open { repository, number } => {
            pull::load(host, repository, *number).map(|found| model.show_pull(found))
        }
        Effect::Browse { repository, number } => host
            .browse(repository, *number)
            .map(|()| model.notice = Some(Notice::Info("Opened on the web.".to_owned()))),
    };
    if let Err(error) = done {
        model.notice = Some(Notice::Error(error.to_string()));
    }
}

/// Show the screen until the person leaves.
pub fn run(host: &dyn Host) -> io::Result<()> {
    let mut model = Model::default();
    let mut terminal = Terminal::enter()?;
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
            perform(&mut model, host, &effect);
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
            match model.key(&key) {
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
