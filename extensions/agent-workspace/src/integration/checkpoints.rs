//! `automexia agent checkpoint`: see and restore the copies saved before each
//! prompt.

use std::error::Error;
use std::fmt::Write as _;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::{Args, Subcommand, ValueHint};

use crate::board::sanitize;
use crate::checkpoint::{ChangeKind, Checkpoint, Place, Repository, Restore};
use crate::worktree::SystemGit;

/// How long a person's command may keep Git busy.
const BUDGET: Duration = Duration::from_secs(120);
const MAX_PATH_CHARS: usize = 200;

#[derive(Args, Debug)]
pub struct CheckpointCommand {
    #[command(subcommand)]
    pub action: CheckpointAction,
}

#[derive(Args, Debug)]
pub struct Folder {
    /// Project to work in; defaults to the current folder.
    #[arg(long, value_hint = ValueHint::DirPath)]
    pub repo: Option<PathBuf>,
}

#[derive(Subcommand, Debug)]
pub enum CheckpointAction {
    /// List the checkpoints of this worktree, newest first.
    List {
        #[command(flatten)]
        folder: Folder,
    },
    /// Show what restoring a checkpoint would change.
    Show {
        /// The number `list` shows.
        number: usize,
        #[command(flatten)]
        folder: Folder,
    },
    /// Put the files back as a checkpoint has them.
    Restore {
        /// The number `list` shows.
        number: usize,
        /// Do it. Without this only the changes are shown.
        #[arg(long)]
        yes: bool,
        #[command(flatten)]
        folder: Folder,
    },
}

pub(super) fn run_checkpoint(command: &CheckpointCommand) -> Result<(), Box<dyn Error>> {
    let cwd = std::env::current_dir()?;
    let text = answer(&SystemGit::new(), command, &cwd)?;
    io::stdout().lock().write_all(text.as_bytes())?;
    Ok(())
}

/// Do what was asked and return what to print.
fn answer(
    git: &SystemGit,
    command: &CheckpointCommand,
    cwd: &Path,
) -> Result<String, Box<dyn Error>> {
    let open = |folder: &Folder| {
        let place = Place::for_command(folder.repo.as_deref(), cwd, cfg!(windows));
        Repository::open(git.clone(), place, BUDGET)
    };
    Ok(match &command.action {
        CheckpointAction::List { folder } => {
            let repository = open(folder)?;
            let checkpoints = repository.list()?;
            let changed = repository.changed_after(&checkpoints)?;
            describe_list(&checkpoints, &changed)
        }
        CheckpointAction::Show { number, folder } => {
            describe_preview(&open(folder)?.preview(*number)?)
        }
        CheckpointAction::Restore {
            number,
            yes,
            folder,
        } => {
            let repository = open(folder)?;
            if *yes {
                describe_done(&repository.restore(*number)?)
            } else {
                let mut text = describe_preview(&repository.preview(*number)?);
                text.push_str("Nothing was changed. Add --yes to restore.\n");
                text
            }
        }
    })
}

fn describe_list(checkpoints: &[Checkpoint], changed: &[usize]) -> String {
    if checkpoints.is_empty() {
        return "No checkpoints here yet. One is saved before each prompt of an agent \
                started in an Automexia pane.\n"
            .to_owned();
    }
    let mut text = String::from("  #  Saved             Files  Before the prompt\n");
    for (checkpoint, files) in checkpoints.iter().zip(changed) {
        let _ = writeln!(
            text,
            "{:>3}  {:<16}  {files:>5}  {}",
            checkpoint.number, checkpoint.saved, checkpoint.title
        );
    }
    text.push_str(
        "Files: how many differ from the next checkpoint up (the first line: from \
         now).\n",
    );
    text
}

fn heading(restore: &Restore) -> String {
    let checkpoint = &restore.checkpoint;
    format!(
        "Checkpoint {}, saved {} ({})\n",
        checkpoint.number, checkpoint.saved, checkpoint.title
    )
}

fn left_alone(text: &mut String, restore: &Restore) {
    if restore.left_alone.is_empty() {
        return;
    }
    text.push_str("Left as they are, because there is no copy of what they hold now:\n");
    for path in &restore.left_alone {
        let _ = writeln!(text, "  {}", sanitize(path, MAX_PATH_CHARS));
    }
}

fn describe_preview(restore: &Restore) -> String {
    let mut text = heading(restore);
    if restore.changes.is_empty() {
        text.push_str("The files are already as this checkpoint has them.\n");
    } else {
        text.push_str("Restoring it would:\n");
    }
    for change in &restore.changes {
        let what = match change.kind {
            ChangeKind::Changed => "change back",
            ChangeKind::Added => "delete",
            ChangeKind::Deleted => "bring back",
        };
        let _ = writeln!(
            text,
            "  {what:<11}  {}",
            sanitize(&change.path, MAX_PATH_CHARS)
        );
    }
    left_alone(&mut text, restore);
    text
}

fn describe_done(restore: &Restore) -> String {
    let mut text = heading(restore);
    let deleted = restore
        .changes
        .iter()
        .filter(|change| change.kind == ChangeKind::Added)
        .count();
    let _ = writeln!(
        text,
        "Restored: {} put back, {deleted} deleted. Commits and staged changes were not \
         touched.",
        restore.changes.len() - deleted
    );
    left_alone(&mut text, restore);
    text.push_str("To undo this: automexia agent checkpoint restore 1 --yes\n");
    text
}

#[cfg(test)]
#[path = "checkpoints_tests.rs"]
mod tests;
