//! `automexia agent history` and `automexia agent usage`.
//!
//! Both read the session files the agents keep in their own folders, at the
//! moment they are asked, and store nothing.

use std::error::Error;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use clap::Args;

use crate::adapter::adapter_for;
use crate::agent::AgentKind;
use crate::past::{self, report, Found, Session, Spending, Want};
use crate::service::{Clock, SystemClock};

use super::command::{non_empty_env, AgentArg};
use super::facts::HostFacts;

const WEEK_MS: u64 = 7 * 24 * 60 * 60 * 1000;
/// Sessions of one agent that `usage` reads.
const MAX_USAGE_FILES: usize = 5_000;
/// Files looked into for one `history` list or search.
const MAX_LOOKED_AT: usize = 2_000;

#[derive(Args, Debug)]
pub struct HistoryArgs {
    /// Show one session: its id, or the end of it as the list shows it.
    pub session: Option<String>,
    /// Only this agent.
    #[arg(long, value_enum)]
    pub agent: Option<AgentArg>,
    /// Only sessions that worked in this folder or below it.
    #[arg(long, conflicts_with = "session")]
    pub here: bool,
    /// How many sessions to list.
    #[arg(long, default_value_t = 20, value_parser = clap::value_parser!(u16).range(1..=500))]
    pub limit: u16,
}

#[derive(Args, Debug)]
pub struct UsageArgs {
    /// Only this agent.
    #[arg(long, value_enum)]
    pub agent: Option<AgentArg>,
}

/// Write to standard output. A reader that stops early (`| head`) is not a
/// failure.
fn say(text: &str) -> io::Result<()> {
    match io::stdout().lock().write_all(text.as_bytes()) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        other => other,
    }
}

/// The agent's own folder, wherever the person moved it.
fn home_of(agent: AgentKind) -> Option<PathBuf> {
    let location = adapter_for(agent).settings_location();
    non_empty_env(location.directory_env)
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(location.home_directory)))
}

/// The chosen agents whose saved sessions can be read.
fn agents(only: Option<AgentArg>) -> Vec<AgentKind> {
    only.map_or_else(|| AgentKind::ALL.to_vec(), |agent| vec![agent.into()])
        .into_iter()
        .filter(|agent| past::reads(*agent))
        .collect()
}

/// Asking for the history of an agent whose files are not read is an error, so
/// that an empty answer is never taken to mean that there was no session.
fn readable(only: Option<AgentArg>) -> Result<(), Box<dyn Error>> {
    match only.map(AgentKind::from) {
        Some(agent) if !past::reads(agent) => Err(format!(
            "Automexia cannot read {}'s saved sessions yet",
            agent.display_name()
        )
        .into()),
        _ => Ok(()),
    }
}

/// The session files of the chosen agents, newest first.
fn session_files(only: Option<AgentArg>) -> Vec<(AgentKind, Found)> {
    let mut files: Vec<(AgentKind, Found)> = agents(only)
        .into_iter()
        .filter_map(|agent| Some((agent, home_of(agent)?)))
        .flat_map(|(agent, home)| {
            past::find(agent, &home)
                .into_iter()
                .map(move |found| (agent, found))
        })
        .collect();
    files.sort_by_key(|(_, found)| std::cmp::Reverse(found.modified_ms));
    files
}

pub(super) fn run_history(
    host: &HostFacts,
    args: &HistoryArgs,
) -> Result<(), Box<dyn Error>> {
    readable(args.agent)?;
    let files = session_files(args.agent);
    let width = (host.terminal_width)();
    let now = SystemClock.now_ms();
    if let Some(wanted) = &args.session {
        let session = named(&files, wanted)?;
        return Ok(say(&report::page(&session, now, width))?);
    }
    let here = if args.here {
        Some(std::env::current_dir()?)
    } else {
        None
    };
    let mut sessions: Vec<Session> = Vec::new();
    for (agent, found) in files
        .iter()
        .filter(|(_, found)| !found.helper)
        .take(MAX_LOOKED_AT)
    {
        if sessions.len() == usize::from(args.limit) {
            break;
        }
        if let Some(here) = &here {
            let folder = past::folder_of(*agent, found);
            if !folder.is_some_and(|folder| is_within(Path::new(&folder), here)) {
                continue;
            }
        }
        // A file that cannot be read, or that another tool is replacing, is
        // left out rather than failing the list.
        let Ok(session) = past::read(*agent, found, Want::All) else {
            continue;
        };
        if !session.helper && !session.is_empty() {
            sessions.push(session);
        }
    }
    let text = if sessions.is_empty() {
        nothing_saved(args) + "\n"
    } else {
        report::list(&sessions, now, width)
            + "\nSee one with `automexia agent history SESSION`.\n"
    };
    Ok(say(&text)?)
}

fn nothing_saved(args: &HistoryArgs) -> String {
    let place = if args.here { " for this folder" } else { "" };
    let folders: Vec<String> = agents(args.agent)
        .into_iter()
        .filter_map(|agent| {
            let home = home_of(agent)?;
            Some(format!("{} in {}", agent.display_name(), home.display()))
        })
        .collect();
    format!(
        "No saved sessions{place}. Looked for {}.",
        folders.join(" and ")
    )
}

/// Whether `folder` is `root` or inside it, following links where both exist.
fn is_within(folder: &Path, root: &Path) -> bool {
    let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    real(folder).starts_with(real(root))
}

/// The one session whose id is, or ends with, `wanted`.
fn named(files: &[(AgentKind, Found)], wanted: &str) -> Result<Session, Box<dyn Error>> {
    // Both agents put the id in the file's name, so no file has to be opened.
    let stem = |found: &Found| {
        found
            .path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or_default()
            .to_owned()
    };
    let matching: Vec<&(AgentKind, Found)> = files
        .iter()
        .filter(|(_, found)| !wanted.is_empty() && stem(found).ends_with(wanted))
        .collect();
    match matching.as_slice() {
        [(agent, found)] => Ok(past::read(*agent, found, Want::All)?),
        [] => Err(format!(
            "no saved session ends with `{}`; `automexia agent history` lists them",
            crate::board::sanitize(wanted, 60)
        )
        .into()),
        several => Err(format!(
            "{} sessions end with `{}`; type more of the id",
            several.len(),
            crate::board::sanitize(wanted, 60)
        )
        .into()),
    }
}

pub(super) fn run_usage(args: &UsageArgs) -> Result<(), Box<dyn Error>> {
    readable(args.agent)?;
    let now = SystemClock.now_ms();
    let since = now.saturating_sub(WEEK_MS);
    let mut spending = Spending::default();
    let mut counted = Vec::new();
    for agent in agents(args.agent) {
        let mut sessions = 0;
        let Some(home) = home_of(agent) else {
            continue;
        };
        let recent = past::find(agent, &home)
            .into_iter()
            .take_while(|found| found.modified_ms >= since)
            .take(MAX_USAGE_FILES);
        for found in recent {
            let Ok(session) = past::read(agent, &found, Want::Spending) else {
                continue;
            };
            sessions += usize::from(!found.helper && !session.spent.is_empty());
            spending.add(&session);
        }
        counted.push((agent, sessions));
    }
    Ok(say(&report::usage(&spending, &counted, now))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integration::command::Command;
    use clap::Parser;

    fn files(root: &Path, ids: &[&str]) -> Vec<(AgentKind, Found)> {
        ids.iter()
            .map(|id| {
                let path = root.join(format!("rollout-{id}.jsonl"));
                std::fs::write(&path, "{}\n").unwrap();
                let found = Found {
                    path,
                    modified_ms: 0,
                    helper: false,
                };
                (AgentKind::Codex, found)
            })
            .collect()
    }

    #[test]
    fn one_session_is_chosen_by_the_end_of_its_id() {
        let root = tempfile::tempdir().unwrap();
        let files = files(root.path(), &["aaaa-1111", "bbbb-2111"]);
        assert_eq!(named(&files, "1111").unwrap().id, "rollout-aaaa-1111");
        let error = |wanted| named(&files, wanted).unwrap_err().to_string();
        assert!(error("111").starts_with("2 sessions end with `111`"));
        assert!(error("9999").starts_with("no saved session ends with `9999`"));
        assert!(error("").starts_with("no saved session"));
    }

    #[test]
    fn a_folder_counts_as_here_only_at_or_below_it() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("app");
        std::fs::create_dir_all(project.join("src")).unwrap();
        assert!(is_within(&project, &project));
        assert!(is_within(&project.join("src"), &project));
        assert!(!is_within(&root.path().join("apple"), &project));
        assert!(!is_within(root.path(), &project));
    }

    #[test]
    fn the_commands_are_understood() {
        let parse = |words: &[&str]| {
            Command::try_parse_from(std::iter::once("agent").chain(words.iter().copied()))
        };
        assert!(parse(&["history"]).is_ok());
        assert!(parse(&["history", "ab12", "--agent", "codex"]).is_ok());
        assert!(parse(&["history", "--here", "--limit", "5"]).is_ok());
        assert!(parse(&["usage", "--agent", "claude-code"]).is_ok());
        assert!(parse(&["history", "--limit", "0"]).is_err());
        assert!(parse(&["history", "ab12", "--here"]).is_err());
    }
}
