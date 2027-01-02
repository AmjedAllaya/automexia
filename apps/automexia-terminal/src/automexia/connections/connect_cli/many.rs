//! One command on several servers at once.
//!
//! Each server gets its own system OpenSSH client, started with an exact
//! argument list. They run side by side up to a limit, get no input and cannot
//! ask anything: two questions at one prompt could not be told apart. One thread
//! writes, line by line, so what servers say never runs together.
use super::targets::{self, ListError, Pick};
use super::{typed_destination, ConnectError, Console, Next, Servers};
use crate::automexia::{cli_process::Cancellation, local_tools::ToolSession};
use crate::cli::ConnectHow;
use std::{
    error::Error,
    ffi::OsString,
    io::{self, IsTerminal, Write},
    process::Command,
};

mod output;
mod runner;

/// How many servers are worked on at once unless the person says otherwise.
const DEFAULT_PARALLEL: usize = 16;

/// What every client of a group gets before its own arguments. OpenSSH keeps the
/// first value of an option, so these win over saved and configured ones.
///
/// A client that became the shared master of later connections would outlive its
/// command and hold the output open; an existing master is still used.
const GROUP_OPTIONS: [&str; 7] = [
    "-T",
    "-oBatchMode=yes",
    "-oConnectTimeout=15",
    "-oServerAliveInterval=15",
    "-oServerAliveCountMax=3",
    "-oClearAllForwardings=yes",
    "-oControlMaster=no",
];

/// Batch mode does not reach the second client that OpenSSH starts for a jump
/// host, and that one asks on the terminal. This sends its questions to a program
/// that only says no.
const NO_QUESTIONS: [(&str, &str); 2] =
    [("SSH_ASKPASS_REQUIRE", "force"), ("SSH_ASKPASS", "false")];

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Target {
    name: String,
    arguments: Vec<OsString>,
}

/// A command and the servers it runs on, all checked before the first starts.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Job {
    targets: Vec<Target>,
    parallel: usize,
    group: bool,
    stop_on_failure: bool,
}

impl Job {
    #[cfg(test)]
    pub(super) fn names(&self) -> Vec<&str> {
        self.targets
            .iter()
            .map(|target| target.name.as_str())
            .collect()
    }

    #[cfg(test)]
    pub(super) fn arguments(&self, index: usize) -> &[OsString] {
        &self.targets[index].arguments
    }
}

/// Work out what runs where, and ask before it touches production.
pub(super) fn plan(
    servers: &Servers,
    picks: &[Pick<'_>],
    how: &ConnectHow,
    console: &mut Console<'_>,
) -> Result<Next, Box<dyn Error>> {
    if how.print {
        for pick in picks {
            writeln!(console.out, "{}", command_line(servers, pick)?)?;
        }
        return Ok(Next::Done);
    }
    if how.tty {
        return Err(ListError::TerminalForSeveral.into());
    }
    let targets = picks
        .iter()
        .map(|pick| target(servers, pick, &how.command))
        .collect::<Result<Vec<_>, _>>()?;
    confirm_production(picks, how.yes, console)?;
    Ok(Next::Run(Job {
        targets,
        parallel: how.parallel.map_or(DEFAULT_PARALLEL, usize::from),
        group: how.group,
        stop_on_failure: how.stop_on_failure,
    }))
}

fn command_line(servers: &Servers, pick: &Pick<'_>) -> Result<String, ConnectError> {
    Ok(match pick {
        Pick::Saved(server) => servers.prepare(server)?.user_owned_command(),
        Pick::Typed(typed) => format!("ssh {}", typed_destination(typed)?.join(" ")),
    })
}

fn target(
    servers: &Servers,
    pick: &Pick<'_>,
    command: &[OsString],
) -> Result<Target, ConnectError> {
    let destination = match pick {
        Pick::Saved(server) => servers.prepare(server)?.arguments().to_vec(),
        Pick::Typed(typed) => typed_destination(typed)?,
    };
    Ok(Target {
        name: pick.name().to_owned(),
        arguments: GROUP_OPTIONS
            .iter()
            .map(OsString::from)
            .chain(destination.into_iter().map(OsString::from))
            .chain(command.iter().cloned())
            .collect(),
    })
}

fn confirm_production(
    picks: &[Pick<'_>],
    yes: bool,
    console: &mut Console<'_>,
) -> Result<(), Box<dyn Error>> {
    let production = picks
        .iter()
        .filter(|pick| matches!(pick, Pick::Saved(server) if server.production))
        .map(Pick::name)
        .collect::<Vec<_>>();
    if yes || production.is_empty() {
        return Ok(());
    }
    let marked = format!(
        "{} {} marked production",
        targets::shown(&production),
        if production.len() == 1 { "is" } else { "are" }
    );
    if console.answers.is_none() {
        return Err(ListError::Production(marked).into());
    }
    let question = match picks {
        [only] => format!("Run it on {}?", only.name()),
        _ => format!("Run it on {} servers?", picks.len()),
    };
    if console.agrees(format_args!("{question} {marked}."))? {
        Ok(())
    } else {
        Err(ConnectError::NothingChosen.into())
    }
}

/// Run the job in the person's terminal. It ends as an error when the command did
/// not succeed on every server, so a script sees it.
pub(super) fn execute(job: &Job, session: &ToolSession) -> Result<(), Box<dyn Error>> {
    let start = |arguments: &[OsString]| -> io::Result<Command> {
        session.interactive_command_with_environment("ssh", arguments, &NO_QUESTIONS)
    };
    let cancellation = Cancellation::install()?;
    let mut screen = output::Screen::new(
        job,
        io::BufWriter::new(io::stdout().lock()),
        io::stderr().lock(),
        io::stdout().is_terminal() && shows_colours(),
        io::stderr().is_terminal() && shows_colours(),
    );
    let ended = runner::run(job, &start, &|| cancellation.cancelled(), &mut screen)?;
    drop(screen);
    if cancellation.cancelled() {
        let _ = writeln!(io::stderr(), "{}", output::stopped_summary(&ended));
        crate::automexia::ssh_wrapper::propagate_cancellation(cancellation);
        return Err(ListError::Interrupted.into());
    }
    let summary = output::summary(job, &ended);
    if !ended.iter().all(runner::Ended::succeeded) {
        return Err(ListError::SomeFailed(summary).into());
    }
    writeln!(io::stderr(), "{summary}")?;
    Ok(())
}

/// Old Windows consoles print colour codes as text. Terminals that read them
/// name themselves.
fn shows_colours() -> bool {
    let set = |name: &str| std::env::var_os(name).is_some_and(|value| !value.is_empty());
    !set("NO_COLOR")
        && if cfg!(windows) {
            set("TERM_PROGRAM") || set("WT_SESSION")
        } else {
            std::env::var_os("TERM").is_some_and(|term| term != "dumb")
        }
}

#[cfg(test)]
mod tests;
