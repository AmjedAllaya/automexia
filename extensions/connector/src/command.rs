//! The `automexia mcp` command: what an AI app starts, and how to set one up.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use automexia_chats::store::Files as ChatFiles;
use automexia_extension_api::integration::{CommandProvider, CommandSurface};
use automexia_git_screen::git::find_program;
use automexia_review::accounts::{Installed, NONE_FOUND};
use automexia_review::suggest::{Files as DraftFiles, Suggestions};
use clap::error::ErrorKind;
use clap::{Parser, Subcommand};
use serde_json::json;

use crate::protocol;
use crate::tools::{Connector, Switches};

/// The command word the application routes to this extension.
pub const NAME: &str = "mcp";

/// The one-line description, as the application's help lists it.
pub const ABOUT: &str = "Connect your AI apps to your reviews and saved chats.";

/// What the extension needs from the application that hosts it.
#[derive(Clone, Copy, Debug)]
pub struct HostFacts {
    /// Whether the connector, Reviews and Chats are turned on.
    pub switches: Switches,
    /// Wrap clap's help text for the destination terminal.
    pub present_help: fn(&str) -> String,
    /// Open a web address in the person's browser.
    pub open_address: fn(&str) -> io::Result<()>,
    /// Where drafted comments wait, and how their files are handled.
    pub drafts: fn() -> Option<PathBuf>,
    pub draft_files: DraftFiles,
    /// Where saved chats are kept, and how their files are handled.
    pub chats: fn() -> Option<PathBuf>,
    pub chat_files: ChatFiles,
}

/// Lets an AI app read the pull requests waiting for you, draft comments that
/// only you send, and save a chat into Automexia, over the Model Context
/// Protocol. The app starts it; run by hand, it shows how to set one up. It
/// cannot approve, merge or post anything.
#[derive(Debug, Parser)]
#[command(name = NAME, bin_name = "automexia mcp", about = ABOUT)]
pub struct Arguments {
    #[command(subcommand)]
    pub action: Option<Action>,
}

#[derive(Debug, Subcommand)]
pub enum Action {
    /// Show how to add Automexia to your AI app.
    Setup,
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
        // A person who types it sees how to use it, not a silent wait.
        if arguments.action.is_some() || io::stdin().is_terminal() {
            let text = setup(&own_path(), (self.host.switches.connector)());
            let _ = io::stdout().lock().write_all(text.as_bytes());
            return 0;
        }
        let mut connector = connector(&self.host);
        let served = protocol::serve(
            &mut io::stdin().lock(),
            &mut io::stdout().lock(),
            &mut connector,
        );
        match served {
            Ok(()) => 0,
            // The app went away.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 0,
            Err(error) => {
                let _ = writeln!(io::stderr(), "Error: {error}");
                1
            }
        }
    }
}

fn connector(host: &HostFacts) -> Connector {
    let open = host.open_address;
    let connect = Box::new(move || {
        let installed = Installed::find();
        if !installed.any() {
            return Err(NONE_FOUND.to_owned());
        }
        Ok(installed.accounts(open))
    });
    let drafts = (host.drafts)().map(|folder| Suggestions::new(folder, host.draft_files));
    let chats = (host.chats)().map(|folder| (folder, host.chat_files));
    Connector::new(host.switches, connect, drafts, chats)
}

/// The path to start this program by. The one on `PATH` is preferred when it
/// is this program, since a package manager keeps it through upgrades.
fn own_path() -> String {
    let own = std::env::current_exe().ok();
    let listed = std::env::var_os("PATH")
        .and_then(|path| find_program("automexia", &path))
        .filter(|found| {
            own.as_deref()
                .is_some_and(|own| same_file(found.as_path(), own))
        });
    listed
        .or(own)
        .and_then(|path| path.into_os_string().into_string().ok())
        .unwrap_or_else(|| "automexia".to_owned())
}

fn same_file(one: &Path, other: &Path) -> bool {
    matches!(
        (one.canonicalize(), other.canonicalize()),
        (Ok(one), Ok(other)) if one == other
    )
}

/// `path` as a word of a command line.
fn quoted(path: &str) -> String {
    let plain = path
        .chars()
        .all(|c| c.is_alphanumeric() || "/\\._-:".contains(c));
    if plain {
        path.to_owned()
    } else {
        format!("\"{path}\"")
    }
}

/// How to add Automexia to the AI apps that can start it.
fn setup(program: &str, on: bool) -> String {
    let word = quoted(program);
    let json = json!({
        "mcpServers": { "automexia": { "command": program, "args": ["mcp"] } }
    });
    let json = serde_json::to_string_pretty(&json).unwrap_or_default();
    let switch = if on {
        ""
    } else {
        "First turn it on: command palette, Extensions, AI app connector.\n\n"
    };
    format!(
        "{switch}Add Automexia to your AI app, then ask it, for example, \"what is \
waiting for my review?\",\n\"review acme/web#41 and draft comments\" or \"save this \
chat to Automexia\".\n\n\
Claude Code:\n  claude mcp add --scope user automexia -- {word} mcp\n\n\
Codex:\n  codex mcp add automexia -- {word} mcp\n\n\
Antigravity:\n  agy mcp add automexia -- {word} mcp\n\n\
Gemini CLI (organization licence or API key):\n  \
gemini mcp add -s user automexia {word} mcp\n\n\
Apps set up with a JSON file, such as Claude Desktop and Cursor:\n{json}\n\n\
The app can list and read your reviews, draft comments that only you send, and \
save\nchats. It cannot approve, merge or post anything.\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    fn words(words: &[&str]) -> Vec<OsString> {
        words.iter().map(OsString::from).collect()
    }

    #[test]
    fn the_surface_is_valid_and_usage_mistakes_exit_with_two() {
        let command = provider(fixtures::host());
        command.surface().validate().expect("a valid command");
        assert_eq!(command.run(words(&["--no-such-option"])), 2);
        assert_eq!(command.run(words(&["extra"])), 2);
        assert_eq!(command.run(words(&["--help"])), 0);
        assert_eq!(command.run(words(&["setup"])), 0);
    }

    #[test]
    fn setup_gives_a_line_for_each_app_and_quotes_an_awkward_path() {
        let text = setup("/opt/my apps/automexia", false);
        for part in [
            "First turn it on",
            "claude mcp add --scope user automexia -- \"/opt/my apps/automexia\" mcp",
            "codex mcp add automexia -- \"/opt/my apps/automexia\" mcp",
            "agy mcp add automexia -- \"/opt/my apps/automexia\" mcp",
            "gemini mcp add -s user automexia \"/opt/my apps/automexia\" mcp",
            "\"command\": \"/opt/my apps/automexia\"",
            "cannot approve, merge or post",
        ] {
            assert!(text.contains(part), "{part}\n{text}");
        }
        let text = setup(r"C:\Apps\automexia.exe", true);
        assert!(!text.contains("First turn it on"));
        assert!(text.contains(r"-- C:\Apps\automexia.exe mcp"), "{text}");
        assert!(text.contains(r#""C:\\Apps\\automexia.exe""#), "{text}");
    }
}
