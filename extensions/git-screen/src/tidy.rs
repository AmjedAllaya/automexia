//! Tidying the newest commits before sharing them: reorder, join, reword or
//! drop, written as the to-do list of `git rebase --interactive`.

use std::fs;
use std::path::Path;
use std::process::Command;

use crate::actions::{self, Failure};
use crate::git::{Git, MAX_ANSWER_BYTES};
use crate::text::printable;

/// Most commits tidied at once.
pub const MAX_TIDIED: usize = 100;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    #[default]
    Pick,
    /// Join into the commit above, keeping both messages.
    Squash,
    /// Join into the commit above, dropping this message.
    Fixup,
    Reword,
    Drop,
}

impl Action {
    pub fn word(self) -> &'static str {
        match self {
            Self::Pick => "pick",
            Self::Squash => "squash",
            Self::Fixup => "fixup",
            Self::Reword => "reword",
            Self::Drop => "drop",
        }
    }

    /// Joins the commit kept above it.
    fn joins(self) -> bool {
        matches!(self, Self::Squash | Self::Fixup)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub action: Action,
    pub hash: String,
    pub short: String,
    pub title: String,
    /// The position it had before anything moved.
    pub from: usize,
}

/// The commits to tidy, the oldest first, as Git applies them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// The commit they sit on; `None` when they reach the first one.
    pub base: Option<String>,
    pub items: Vec<Item>,
    /// Some of them are already on a remote.
    pub published: bool,
}

impl Plan {
    pub fn changed(&self) -> bool {
        self.items
            .iter()
            .enumerate()
            .any(|(at, item)| item.action != Action::Pick || item.from != at)
    }

    /// Why Git could not carry this out.
    pub fn problem(&self) -> Option<&'static str> {
        let kept = self.items.iter().find(|item| item.action != Action::Drop);
        match kept {
            None => Some("Every commit is dropped. Use a branch at the base instead."),
            Some(first) if first.action.joins() => {
                Some("The oldest kept commit has nothing above it to join.")
            }
            Some(_) if !self.changed() => Some("Nothing is changed yet."),
            Some(_) => None,
        }
    }

    /// The history afterwards, newest first, in words.
    pub fn preview(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        for item in &self.items {
            let title = &item.title;
            match item.action {
                Action::Pick => lines.push(title.clone()),
                Action::Reword => lines.push(format!("{title}  (new message)")),
                Action::Squash | Action::Fixup => {
                    if let Some(above) = lines.last_mut() {
                        above.push_str(" + ");
                        above.push_str(title);
                    }
                }
                Action::Drop => {}
            }
        }
        lines.reverse();
        let dropped = self
            .items
            .iter()
            .filter(|item| item.action == Action::Drop)
            .map(|item| format!("dropped: {}", item.title));
        lines.extend(dropped);
        lines
    }

    fn todo(&self) -> String {
        self.items
            .iter()
            .map(|item| format!("{} {}\n", item.action.word(), item.hash))
            .collect()
    }
}

/// The commits from `oldest` to the one checked out.
pub fn read(git: &Git, oldest: &str) -> Result<Plan, Failure> {
    let on_branch = git.read(["merge-base", "--is-ancestor", oldest, "HEAD"], 1);
    if on_branch.is_err() {
        return Err(Failure("That commit is not on this branch.".to_owned()));
    }
    let parent = format!("{oldest}^");
    let base = git.answer([
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &parent,
    ])?;
    let range = match &base {
        Some(base) => format!("{base}..HEAD"),
        None => "HEAD".to_owned(),
    };
    let listed = git.read(
        [
            "log",
            "--reverse",
            "--topo-order",
            "--no-color",
            "--no-show-signature",
            &format!("--max-count={}", MAX_TIDIED + 1),
            "--pretty=format:%H%x00%h%x00%P%x00%s",
            &range,
            "--",
        ],
        MAX_ANSWER_BYTES * 16,
    )?;
    let mut items = Vec::new();
    for line in listed.stdout.split(|byte| *byte == b'\n') {
        let mut fields = line.split(|byte| *byte == 0).map(printable);
        let (Some(hash), Some(short), Some(parents), Some(title)) =
            (fields.next(), fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if parents.contains(' ') {
            return Err(Failure(
                "There is a merge among these commits. Pick a newer one.".to_owned(),
            ));
        }
        items.push(Item {
            action: Action::Pick,
            hash,
            short,
            title,
            from: items.len(),
        });
    }
    if items.len() > MAX_TIDIED || listed.truncated {
        return Err(Failure(format!(
            "That is more than {MAX_TIDIED} commits. Pick a newer one."
        )));
    }
    let published = actions::is_published(git, oldest)?;
    Ok(Plan {
        base,
        items,
        published,
    })
}

/// `text` as one word of a POSIX shell, which Git runs its editors with.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

/// The rebase that carries out `plan`. Git asks its usual editor for the
/// messages of joined and reworded commits.
pub fn command(git: &Git, plan: &Plan) -> Result<Command, Failure> {
    let folder = actions::private_folder(git);
    fs::create_dir_all(&folder)?;
    let todo = folder.join("rebase-todo");
    fs::write(&todo, plan.todo())?;
    // Git's shell takes forward slashes on Windows too.
    let path = shell_path(&todo).ok_or_else(|| {
        Failure("The repository's path cannot be passed to Git.".to_owned())
    })?;
    let mut command = git.command(["rebase", "--interactive", "--autostash"]);
    match &plan.base {
        Some(base) => command.arg(base),
        None => command.arg("--root"),
    };
    // Git copies the list over its own instead of opening an editor for it.
    command.env("GIT_SEQUENCE_EDITOR", format!("cp {}", quoted(&path)));
    Ok(command)
}

fn shell_path(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    Some(if cfg!(windows) {
        text.replace('\\', "/")
    } else {
        text.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(actions: &[Action]) -> Plan {
        let items = actions
            .iter()
            .enumerate()
            .map(|(at, action)| Item {
                action: *action,
                hash: format!("h{at}"),
                short: format!("h{at}"),
                title: format!("c{at}"),
                from: at,
            })
            .collect();
        Plan {
            items,
            ..Plan::default()
        }
    }

    #[test]
    fn a_plan_says_what_history_it_makes_and_what_stops_it() {
        use Action::{Drop, Fixup, Pick, Reword, Squash};
        let changed = plan(&[Pick, Squash, Reword, Drop, Fixup]);
        assert_eq!(changed.problem(), None);
        assert_eq!(
            changed.preview(),
            ["c2  (new message) + c4", "c0 + c1", "dropped: c3"]
        );
        assert_eq!(
            changed.todo(),
            "pick h0\nsquash h1\nreword h2\ndrop h3\nfixup h4\n"
        );
        assert_eq!(
            plan(&[Pick, Pick]).problem(),
            Some("Nothing is changed yet.")
        );
        assert!(plan(&[Drop, Fixup]).problem().is_some());
        assert!(plan(&[Drop, Drop]).problem().is_some());
        let mut moved = plan(&[Pick, Pick]);
        moved.items.swap(0, 1);
        assert_eq!(moved.problem(), None);
    }

    #[test]
    fn a_path_is_one_shell_word() {
        assert_eq!(quoted("/a b/it's"), r"'/a b/it'\''s'");
    }
}
