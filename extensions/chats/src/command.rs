//! The `automexia chat` command, served through the application's extension
//! host.

use std::ffi::OsString;
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};

use automexia_extension_api::integration::{CommandProvider, CommandSurface};
use clap::error::ErrorKind;
use clap::{Parser, Subcommand};

use crate::export::{markdown, safe};
use crate::store::{Files, Saved, Store, Summary};
use crate::{import, screen, time_text};

/// The command word the application routes to this extension.
pub const NAME: &str = "chat";

/// The one-line description, as the application's help lists it.
pub const ABOUT: &str = "Keep, search and mark your AI chats on this computer.";

/// How much of a chat's name the list shows. Longer starts work too.
const SHORT: usize = 8;

/// What the extension needs from the application that hosts it.
#[derive(Clone, Copy, Debug)]
pub struct HostFacts {
    /// Whether the extension's switch in the extension list is on.
    pub enabled: fn() -> bool,
    /// Wrap clap's help text for the destination terminal.
    pub present_help: fn(&str) -> String,
    /// Where saved chats are kept.
    pub folder: fn() -> Option<PathBuf>,
    /// How private files are handled.
    pub files: Files,
}

/// Saved copies of your ChatGPT, Claude and Gemini chats. Without a command,
/// a keyboard screen opens to read, search and mark them; its keys are shown at
/// the bottom. When the output is not a terminal, the chats are listed.
#[derive(Debug, Parser)]
#[command(name = NAME, bin_name = "automexia chat", about = ABOUT)]
pub struct Arguments {
    #[command(subcommand)]
    pub action: Option<Action>,
}

#[derive(Debug, Subcommand)]
pub enum Action {
    /// Save the chats of an export from ChatGPT, Claude or Gemini.
    Import {
        /// The downloaded archive, the folder it was unpacked to, or one of
        /// its JSON files.
        path: PathBuf,
    },
    /// List saved chats, the most recently changed first.
    List {
        /// Only chats that hold all these words.
        #[arg(long)]
        search: Option<String>,
    },
    /// Print one chat as Markdown.
    Show {
        /// The start of the name that `list` shows.
        chat: String,
        /// Only the messages you marked.
        #[arg(long)]
        marked: bool,
    },
    /// Remove a saved chat from this computer.
    Remove {
        /// The start of the name that `list` shows.
        chat: String,
        /// Remove it. Without this, only say which chat would be removed.
        #[arg(long)]
        yes: bool,
    },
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
        match execute(&self.host, arguments.action) {
            Ok(output) => {
                let _ = io::stdout().lock().write_all(output.as_bytes());
                0
            }
            Err(message) => {
                let _ = writeln!(io::stderr(), "Error: {message}");
                1
            }
        }
    }
}

fn store(host: &HostFacts) -> Result<Store, String> {
    let folder = (host.folder)()
        .ok_or("there is no user folder to keep chats in on this computer")?;
    Store::open(folder, host.files)
}

/// Do what was asked and return what to print.
fn execute(host: &HostFacts, action: Option<Action>) -> Result<String, String> {
    if !(host.enabled)() {
        return Err("Chats is turned off. Turn it on under Extensions in the \
                    command palette."
            .to_owned());
    }
    let mut store = store(host)?;
    let output = match action {
        Some(Action::Import { path }) => imported(&mut store, &path)?,
        Some(Action::List { search }) => {
            listed(&store.search(search.as_deref().unwrap_or_default()))
        }
        Some(Action::Show { chat, marked }) => {
            let chat = store.load(&store.find(&chat)?)?;
            markdown(&chat, marked)
        }
        Some(Action::Remove { chat, yes }) => remove(&mut store, &chat, yes)?,
        None if io::stdin().is_terminal() && io::stdout().is_terminal() => {
            screen::run(&mut store)
                .map_err(|error| format!("the screen stopped: {error}"))?;
            String::new()
        }
        None => listed(&store.list()),
    };
    store.flush()?;
    Ok(output)
}

fn imported(store: &mut Store, path: &Path) -> Result<String, String> {
    let now = time_text::now();
    let (mut new, mut updated, mut unchanged) = (0, 0, 0);
    let tally = import::read(path, &mut |chat| {
        match store.save(chat, now)? {
            Saved::New => new += 1,
            Saved::Updated => updated += 1,
            Saved::Unchanged => unchanged += 1,
        }
        Ok(())
    });
    // Chats saved before a problem stay saved and listed.
    store.flush()?;
    let tally = tally?;
    let mut report = format!(
        "Read {}: {new} new, {updated} updated, {unchanged} already up to date.\n",
        counted(tally.chats, "chat"),
    );
    if tally.skipped > 0 {
        report.push_str(&format!(
            "Left out {} that are not chats.\n",
            counted(tally.skipped, "record")
        ));
    }
    Ok(report)
}

fn counted(count: usize, thing: &str) -> String {
    format!("{count} {thing}{}", if count == 1 { "" } else { "s" })
}

fn listed(chats: &[Summary]) -> String {
    if chats.is_empty() {
        return "No saved chats match. Add some with `automexia chat import`.\n"
            .to_owned();
    }
    chats
        .iter()
        .map(|chat| {
            let marked = match chat.marked {
                0 => String::new(),
                count => format!(", {count} marked"),
            };
            format!(
                "{}  {}  {:7}  {}  ({}{marked})\n",
                chat.id.get(..SHORT).unwrap_or(&chat.id),
                time_text::date(chat.updated),
                chat.source.name(),
                safe(&chat.title),
                counted(chat.messages, "message"),
            )
        })
        .collect()
}

fn remove(store: &mut Store, start: &str, yes: bool) -> Result<String, String> {
    let id = store.find(start)?;
    let title = safe(&store.load(&id)?.title);
    if !yes {
        return Ok(format!(
            "This would remove \"{title}\" and its marks. Run it again with \
             --yes to do it.\n"
        ));
    }
    store.remove(&id)?;
    Ok(format!("Removed \"{title}\".\n"))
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
        let command = provider(fixtures::host(|| true, || None));
        command.surface().validate().expect("a valid command");
        assert_eq!(command.run(words(&["--no-such-option"])), 2);
        assert_eq!(command.run(words(&["show"])), 2);
        assert_eq!(command.run(words(&["--help"])), 0);
    }

    #[test]
    fn a_switched_off_extension_and_a_missing_folder_say_why() {
        let off = fixtures::host(|| false, || None);
        assert!(execute(&off, None).unwrap_err().contains("turned off"));
        let nowhere = fixtures::host(|| true, || None);
        assert!(execute(&nowhere, None)
            .unwrap_err()
            .contains("no user folder"));
    }

    #[test]
    fn importing_listing_showing_and_removing() {
        let home = tempfile::tempdir().expect("a folder");
        let export = home.path().join("conversations.json");
        std::fs::write(&export, fixtures::claude()).expect("written");
        let mut store =
            Store::open(home.path().join("chats"), fixtures::files()).expect("a store");
        let report = imported(&mut store, &export).expect("imported");
        assert_eq!(
            report,
            "Read 1 chat: 1 new, 0 updated, 0 already up to date.\n"
        );
        let report = imported(&mut store, &export).expect("imported");
        assert_eq!(
            report,
            "Read 1 chat: 0 new, 0 updated, 1 already up to date.\n"
        );
        let list = listed(&store.list());
        assert!(list.ends_with("  2026-12-02  Claude   Release plan  (2 messages)\n"));
        let name = list.split(' ').next().expect("a name").to_owned();
        assert!(remove(&mut store, &name, false)
            .expect("asked")
            .starts_with("This would remove \"Release plan\""));
        assert_eq!(store.list().len(), 1);
        remove(&mut store, &name, true).expect("removed");
        assert_eq!(
            listed(&store.list()),
            "No saved chats match. Add some with `automexia chat import`.\n"
        );
    }
}
