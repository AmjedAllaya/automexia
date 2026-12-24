//! The `automexia git` command, served through the application's extension
//! host.

use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};

use automexia_extension_api::integration::{CommandProvider, CommandSurface};
use clap::error::ErrorKind;
use clap::Parser;

use crate::git::{find_program, Git, GitError};
use crate::overview;
use crate::practice::Practice;
use crate::screen::overview::List;
use crate::screen::{self, view, Session};

/// The command word the application routes to this extension.
pub const NAME: &str = "git";

/// The one-line description, as the application's help lists it.
pub const ABOUT: &str = "Review, stage, commit, push and undo from the keyboard.";

/// What the extension needs from the application that hosts it.
#[derive(Clone, Copy, Debug)]
pub struct HostFacts {
    /// Whether the extension's switch in the extension list is on.
    pub enabled: fn() -> bool,
    /// Wrap clap's help text for the destination terminal.
    pub present_help: fn(&str) -> String,
    /// Open a file at a line with the application's editor preference.
    pub open_file: fn(&Path, u32) -> Result<(), String>,
    /// The folder that practice repositories are made in, which only this
    /// person can write to.
    pub practice_home: fn() -> Option<PathBuf>,
}

/// Open a keyboard screen for daily Git work in this terminal. Press ? on the
/// screen for its keys. When the output is not a terminal, the changes are
/// printed instead.
#[derive(Debug, Parser)]
#[command(name = NAME, bin_name = "automexia git", about = ABOUT)]
pub struct Arguments {
    /// A folder inside the repository. Defaults to the current folder.
    pub folder: Option<PathBuf>,
    /// Print the changed files as plain text instead of opening the screen.
    #[arg(long)]
    pub plain: bool,
    /// If the screen cannot open, show why and wait for Enter. A tab made for
    /// the screen would otherwise close before the reason could be read.
    #[arg(long)]
    pub wait: bool,
    /// Learn the keys on a made-up repository. Your projects are not touched,
    /// and it is deleted when you leave.
    #[arg(long, conflicts_with = "folder")]
    pub practice: bool,
    /// List every repository under the folder, with what is not committed, not
    /// pushed or set aside. Nothing is changed or fetched.
    #[arg(long, conflicts_with = "practice")]
    pub all: bool,
}

struct Provider {
    host: HostFacts,
}

/// The command the extension offers the host.
pub fn provider(host: HostFacts) -> Box<dyn CommandProvider> {
    Box::new(Provider { host })
}

impl CommandProvider for Provider {
    fn surface(&self) -> CommandSurface {
        CommandSurface {
            name: NAME,
            about: ABOUT,
        }
    }

    fn run(&self, arguments: Vec<OsString>) -> i32 {
        let arguments = match Arguments::try_parse_from(
            std::iter::once(OsString::from(NAME)).chain(arguments),
        ) {
            Ok(arguments) => arguments,
            Err(error) => {
                if error.kind() == ErrorKind::DisplayHelp {
                    let help = (self.host.present_help)(&error.to_string());
                    // A closed pipe is the reader's choice, not a failure.
                    let _ = io::stdout().lock().write_all(help.as_bytes());
                } else {
                    let _ = error.print();
                }
                return error.exit_code();
            }
        };
        match open(&self.host, &arguments) {
            Ok(()) => 0,
            Err(message) => {
                let _ = writeln!(io::stderr(), "Error: {message}");
                if arguments.wait {
                    hold(&mut io::stdin().lock(), &mut io::stderr().lock());
                }
                1
            }
        }
    }
}

/// The repositories under the folder, as a list to open them from.
fn overview_of(host: &HostFacts, arguments: &Arguments) -> Result<(), String> {
    let folder = arguments.folder.clone().unwrap_or_else(|| ".".into());
    let root = std::path::absolute(&folder)
        .map_err(|error| format!("The folder cannot be used: {error}"))?;
    if !root.is_dir() {
        return Err(format!("{} is not a folder.", folder.display()));
    }
    let program = std::env::var_os("PATH")
        .and_then(|path| find_program("git", &path))
        .ok_or_else(|| GitError::Missing.to_string())?;
    let found = overview::find(&root);
    let repositories = overview::read_all(&program, &found.folders);
    let list = List::new(root, repositories, found.more);
    if arguments.plain || !(io::stdin().is_terminal() && io::stdout().is_terminal()) {
        let _ = io::stdout().lock().write_all(list.plain().as_bytes());
        return Ok(());
    }
    screen::overview::run(list, &program, host)
        .map_err(|error| format!("The screen stopped: {error}"))
}

/// Keep the reason in view until the person presses Enter. Input that has
/// ended is not waited for.
pub fn hold(input: &mut impl BufRead, output: &mut impl Write) {
    let _ = write!(output, "Press Enter to close. ");
    let _ = output.flush();
    let mut line = Vec::new();
    let _ = input.read_until(b'\n', &mut line);
}

fn open(host: &HostFacts, arguments: &Arguments) -> Result<(), String> {
    if !(host.enabled)() {
        return Err(
            "The Git screen is turned off. Turn it on under Extensions in the \
             command palette."
                .to_owned(),
        );
    }
    if arguments.all {
        return overview_of(host, arguments);
    }
    // Held until the screen closes, which removes the practice folder.
    let practice = arguments
        .practice
        .then(|| {
            let program = std::env::var_os("PATH")
                .and_then(|path| find_program("git", &path))
                .ok_or(GitError::Missing)?;
            Practice::create(program, (host.practice_home)().as_deref())
        })
        .transpose()
        .map_err(|error| format!("Practice could not be prepared: {error}"))?;
    let git = match &practice {
        Some(practice) => practice.git(),
        None => {
            let folder = arguments.folder.clone().unwrap_or_else(|| ".".into());
            Git::open(&folder).map_err(|error| error.to_string())?
        }
    };
    let mut session = Session::new(git, host);
    if practice.is_some() {
        session = session.practising();
    }
    let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
    if arguments.plain || !terminal {
        if let Some(notice) = &session.model.notice {
            let _ = writeln!(io::stderr(), "{}", notice.text);
        }
        let text = view::plain(&session.model);
        let _ = io::stdout().lock().write_all(text.as_bytes());
        return Ok(());
    }
    screen::run(session).map_err(|error| format!("The screen stopped: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(enabled: fn() -> bool) -> HostFacts {
        HostFacts {
            enabled,
            present_help: str::to_owned,
            open_file: |_, _| Ok(()),
            practice_home: || None,
        }
    }

    fn words(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_surface_is_valid_and_usage_mistakes_exit_with_two() {
        let command = provider(host(|| true));
        command.surface().validate().expect("a valid command");
        assert_eq!(command.run(words(&["--no-such-option"])), 2);
        assert_eq!(command.run(words(&["a", "b"])), 2);
        assert_eq!(command.run(words(&["--help"])), 0);
    }

    #[test]
    fn a_switched_off_extension_and_a_plain_folder_say_why() {
        let off = host(|| false);
        let arguments = Arguments {
            folder: None,
            plain: true,
            wait: false,
            practice: false,
            all: false,
        };
        assert!(open(&off, &arguments).unwrap_err().contains("turned off"));
        let folder = tempfile::tempdir().expect("a folder");
        let missing = Arguments {
            folder: Some(folder.path().join("nothing")),
            plain: true,
            wait: false,
            practice: false,
            all: false,
        };
        assert!(open(&host(|| true), &missing).is_err());
    }

    #[test]
    fn a_tab_made_for_the_screen_keeps_its_reason_until_enter() {
        let mut shown = Vec::new();
        let mut input: &[u8] = b"\nleft for later";
        hold(&mut input, &mut shown);
        assert_eq!(shown, b"Press Enter to close. ");
        assert_eq!(input, b"left for later");
        let mut ended: &[u8] = b"";
        hold(&mut ended, &mut Vec::new());
    }
}
