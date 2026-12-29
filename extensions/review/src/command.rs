//! The `automexia review` command, served through the application's extension
//! host.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;

use automexia_extension_api::integration::{CommandProvider, CommandSurface};
use automexia_git_screen::command::hold;
use clap::error::ErrorKind;
use clap::Parser;

use crate::accounts::{Installed, NONE_FOUND};
use crate::forge::Source;
use crate::screen::{self, model::Model, view};
use crate::search::Chats;
use crate::suggest::{Files, Suggestions};
use crate::trial::Trials;

/// The command word the application routes to this extension.
pub const NAME: &str = "review";

/// The one-line description, as the application's help lists it.
pub const ABOUT: &str = "Read the pull requests waiting for you.";

/// What the extension needs from the application that hosts it.
#[derive(Clone, Copy, Debug)]
pub struct HostFacts {
    /// Whether the extension's switch in the extension list is on.
    pub enabled: fn() -> bool,
    /// Wrap clap's help text for the destination terminal.
    pub present_help: fn(&str) -> String,
    /// Open a web address in the person's browser.
    pub open_address: fn(&str) -> io::Result<()>,
    /// Where comments drafted by AI apps wait.
    pub drafts: fn() -> Option<PathBuf>,
    /// Where copies are made to try a change, and its commands remembered.
    pub trials: fn() -> Option<PathBuf>,
    /// How private files are handled.
    pub files: Files,
    /// The saved chats, for the screen's search.
    pub chats: Chats,
}

/// List the pull requests and merge requests waiting for your review, yours
/// and those you take part in, read their checks, discussion and changes, send
/// your review and merge. It works through the GitHub CLI (`gh`), the GitLab
/// CLI (`glab`) and the Azure CLI (`az`), whichever are installed, and changes
/// nothing you did not ask for. Press ? on the screen for its keys. When the
/// output is not a terminal, the list is printed instead.
#[derive(Debug, Parser)]
#[command(name = NAME, bin_name = "automexia review", about = ABOUT)]
pub struct Arguments {
    /// The folder whose commits and recorded decisions join the search, and
    /// where branches are made. Defaults to the current folder.
    pub folder: Option<PathBuf>,
    /// Print the list as plain text instead of opening the screen.
    #[arg(long)]
    pub plain: bool,
    /// If the screen cannot open, show why and wait for Enter.
    #[arg(long)]
    pub wait: bool,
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

/// The list as text, or why there is none.
fn print(sources: &[Source]) -> Result<String, String> {
    let mut model = Model::default();
    model.show_inbox(crate::inbox::load(sources).map_err(|error| error.to_string())?);
    Ok(view::plain(&model, screen::now()))
}

fn open(host: &HostFacts, arguments: &Arguments) -> Result<(), String> {
    if !(host.enabled)() {
        return Err(
            "Reviews are turned off. Turn them on under Extensions in the command \
             palette."
                .to_owned(),
        );
    }
    let installed = Installed::find();
    if !installed.any() {
        return Err(NONE_FOUND.to_owned());
    }
    let open = host.open_address;
    let terminal = io::stdin().is_terminal() && io::stdout().is_terminal();
    if arguments.plain || !terminal {
        let text = print(&installed.accounts(open))?;
        let _ = io::stdout().lock().write_all(text.as_bytes());
        return Ok(());
    }
    let drafts = (host.drafts)().map(|folder| Suggestions::new(folder, host.files));
    let trials = (host.trials)().map(|folder| Trials::new(folder, host.files));
    screen::run(
        arguments.folder.clone(),
        || installed.accounts(open),
        drafts,
        trials,
        Some(host.chats),
    )
    .map_err(|error| format!("The screen stopped: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host(enabled: fn() -> bool) -> HostFacts {
        HostFacts {
            enabled,
            present_help: str::to_owned,
            open_address: |_| Ok(()),
            drafts: || None,
            trials: || None,
            files: crate::fixtures::files(),
            chats: Chats {
                search: |_| Vec::new(),
                read: |_| Ok(Vec::new()),
            },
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
        assert_eq!(command.run(words(&["one", "two"])), 2);
        assert_eq!(command.run(words(&["--help"])), 0);
    }

    #[test]
    fn a_switched_off_extension_says_how_to_turn_it_on() {
        let arguments = Arguments {
            folder: None,
            plain: true,
            wait: false,
        };
        let refused = open(&host(|| false), &arguments).unwrap_err();
        assert!(refused.contains("turned off"), "{refused}");
    }

    #[test]
    fn the_plain_list_is_printed_from_what_github_answers() {
        let text = print(&[crate::fixtures::source()]).expect("a list");
        assert!(
            text.contains("acme/api#9  My own change  by dana"),
            "{text}"
        );
    }
}
