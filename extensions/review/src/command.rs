//! The `automexia review` command, served through the application's extension
//! host.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::thread;

use automexia_extension_api::integration::{CommandProvider, CommandSurface};
use automexia_git_screen::command::hold;
use clap::error::ErrorKind;
use clap::Parser;

use crate::azure::cli as az;
use crate::forge::Source;
use crate::gh::Cli;
use crate::gitlab::cli as glab;
use crate::screen::{self, model::Model, view};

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

const NONE_FOUND: &str = "Reviews work through the GitHub CLI (gh), the GitLab CLI \
(glab) or the Azure CLI (az), and none was found on PATH. Install gh from \
https://cli.github.com, glab from https://gitlab.com/gitlab-org/cli or az from \
https://aka.ms/installazurecli, sign in, then try again.";

/// The programs of the services that are installed.
struct Installed {
    github: Option<Cli>,
    gitlab: Option<PathBuf>,
    azure: Option<az::Launch>,
}

impl Installed {
    fn find() -> Self {
        Self {
            github: Cli::find().ok(),
            gitlab: glab::find().ok(),
            azure: az::find().ok(),
        }
    }

    fn any(&self) -> bool {
        self.github.is_some() || self.gitlab.is_some() || self.azure.is_some()
    }

    /// Every signed-in account of each of them, asked at once.
    fn accounts(self, open: fn(&str) -> io::Result<()>) -> Vec<Source> {
        let Self {
            github,
            gitlab,
            azure,
        } = self;
        thread::scope(|scope| {
            let gitlab = scope.spawn(|| {
                gitlab.map_or_else(Vec::new, |program| glab::sources(&program))
            });
            let azure = scope.spawn(|| {
                azure.map_or_else(Vec::new, |launch| az::sources(&launch, open))
            });
            let mut sources = github.map_or_else(Vec::new, |github| github.sources());
            sources.extend(gitlab.join().unwrap_or_default());
            sources.extend(azure.join().unwrap_or_default());
            sources
        })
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
    screen::run(|| installed.accounts(open))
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
        assert_eq!(command.run(words(&["extra"])), 2);
        assert_eq!(command.run(words(&["--help"])), 0);
    }

    #[test]
    fn a_switched_off_extension_says_how_to_turn_it_on() {
        let arguments = Arguments {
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
