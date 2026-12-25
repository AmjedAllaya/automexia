//! What the session does when a branch and its remote move: push, pull, fetch,
//! merge, rebase, update and replace.

use crate::actions::{self, Failure};
use crate::branches::{self as branch, Branch};
use crate::history::Commit;
use crate::status::Status;
use crate::sync::{self, Replacement};
use crate::text::printable;
use crate::tidy::{self, Plan};
use crate::undo::Record;
use crate::worktree;

use super::model::{Effect, Mode};
use super::tidy::Tidy;
use super::{Handover, Session};

impl Session<'_> {
    /// The effects that move commits, branches or worktrees. The session
    /// handles every other one itself.
    pub(super) fn act_on_commits(
        &mut self,
        effect: Effect,
        terminal: &mut dyn Handover,
    ) -> Result<Option<String>, Failure> {
        let message = match effect {
            Effect::CherryPick(commit) => self.copy(&commit, terminal)?,
            Effect::Tidy(plan) => self.tidy(&plan, terminal)?,
            Effect::AddWorktree(found) => {
                worktree::add(&self.git, &mut self.journal, &found)?
            }
            Effect::RemoveWorktree { path, branch } => {
                worktree::remove(&self.git, &path)?;
                self.journal.push(Record::Unworktree { path, branch })?;
                "Removed the folder. z makes it again.".to_owned()
            }
            Effect::Rebase(onto) => self.rebase(&onto, terminal)?,
            Effect::Update { base, merge } => self.update(&base, merge, terminal)?,
            Effect::Integrate { merge } => self.integrate(merge, terminal)?,
            Effect::Replace(to) => self.replace(&to, terminal)?,
            Effect::Revert(commit) => self.revert(&commit, terminal)?,
            Effect::Switch {
                branch: to,
                set_aside,
            } => branch::switch(&self.git, &mut self.journal, &to, set_aside)?,
            Effect::NewBranch { name, start } => {
                branch::create(&self.git, &mut self.journal, &name, start.as_deref())?
            }
            Effect::DeleteBranches(gone) => {
                branch::delete(&self.git, &mut self.journal, &gone)?
            }
            Effect::Merge(other) => {
                self.merge(&other.name, &other.reference, terminal)?
            }
            other => return self.act_on_storage(other, terminal),
        };
        Ok(Some(message))
    }

    /// Push, or ask first when only replacing the remote branch would work.
    pub(super) fn push(
        &mut self,
        terminal: &mut dyn Handover,
    ) -> Result<Option<String>, Failure> {
        let status = &self.model.status;
        if status.upstream.is_some() && status.ahead > 0 && status.behind > 0 {
            self.ask_replace()?;
            return Ok(None);
        }
        let command = actions::push_command(&self.git, status)?;
        if !terminal.run(command)? {
            return Err(Failure(
                "Push failed. If the remote has new commits, press f, then p.".to_owned(),
            ));
        }
        Ok(Some(self.pushed()?))
    }

    /// What to say after a push, with the next step when there is one.
    fn pushed(&self) -> Result<String, Failure> {
        let offered = self.hub.is_some() && {
            let branch = sync::current(&self.git)?;
            let remote = actions::push_remote(&self.git, &branch)?;
            !sync::is_main(&self.git, &remote, &branch)?
        };
        Ok(if offered {
            "Pushed. Press o to open a pull request.".to_owned()
        } else {
            "Pushed.".to_owned()
        })
    }

    fn ask_replace(&mut self) -> Result<(), Failure> {
        let to = sync::replacement(&self.git)?;
        let there = to.shown();
        let behind = self.model.status.behind;
        let mut detail =
            vec![format!("{behind} commit(s) there are not in your branch:")];
        detail.extend(sync::missing(&self.git)?);
        if behind as usize > sync::NAMED_COMMITS {
            detail.push("…".to_owned());
        }
        detail.push("After a rebase or an amend these are your old ones.".to_owned());
        detail.push("If they are someone else's, press n, then p.".to_owned());
        self.model.ask(
            format!("Replace {there} with your branch?"),
            detail,
            Effect::Replace(Box::new(to)),
        );
        Ok(())
    }

    pub(super) fn replace(
        &mut self,
        to: &Replacement,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        let old = self
            .git
            .answer(["rev-parse", "--short", "--verify", "--quiet", "@{upstream}"])?
            .unwrap_or_default();
        if !terminal.run(sync::replace_command(&self.git, to))? {
            return Err(Failure(format!(
                "Not replaced. If {} has work your branch never had, press p first.",
                to.shown()
            )));
        }
        Ok(format!("Replaced {}. Its old tip was {old}.", to.shown()))
    }

    pub(super) fn pull(
        &mut self,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        let command = actions::pull_command(&self.git, &self.model.status)?;
        let previous = actions::head(&self.git)?;
        if !terminal.run(command)? {
            return Err(Failure(
                "Pull stopped. Git's message said why; p again shows the choices."
                    .to_owned(),
            ));
        }
        actions::record_pull(&self.git, &mut self.journal, previous)
    }

    pub(super) fn fetch(
        &mut self,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        if !terminal.run(sync::fetch_command(&self.git)?)? {
            return Err(Failure("The remote could not be read.".to_owned()));
        }
        Ok("Fetched what the remotes have.".to_owned())
    }

    pub(super) fn merge(
        &mut self,
        name: &str,
        reference: &str,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        let command = branch::merge_command(&self.git, name, reference)?;
        let previous = actions::head(&self.git)?;
        if !terminal.run(command)? {
            return Err(Failure(
                "The merge stopped. Solve it in Changes, then C commits it; X aborts."
                    .to_owned(),
            ));
        }
        branch::record_merge(&self.git, &mut self.journal, previous, name)
    }

    pub(super) fn rebase(
        &mut self,
        onto: &Branch,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        self.replay(&onto.name, &onto.reference, terminal)
    }

    /// Replay the current branch on the branch `name`.
    fn replay(
        &mut self,
        name: &str,
        reference: &str,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        branch::finish_first(&self.git)?;
        let current = sync::current(&self.git)?;
        let previous = actions::head(&self.git)?
            .ok_or_else(|| Failure("Commit something first.".to_owned()))?;
        let onto = branch::named(&self.git, name, reference)?;
        let shown = printable(name.as_bytes());
        if !terminal.run(sync::rebase_command(&self.git, &onto))? {
            return Err(Failure(
                if crate::checks::unfinished_operation(self.git.git_dir()).is_some() {
                    "The rebase stopped. Solve it in Changes, then C goes on; X aborts."
                } else {
                    "The rebase did not happen."
                }
                .to_owned(),
            ));
        }
        self.record_rebase(current, previous, &shown)
    }

    /// Write down a finished rebase, and say what became of it.
    pub(super) fn record_rebase(
        &mut self,
        current: String,
        previous: String,
        onto: &str,
    ) -> Result<String, Failure> {
        let now = actions::head(&self.git)?.unwrap_or_default();
        let name = printable(current.as_bytes());
        if now == previous {
            return Ok(format!("Nothing to do: {name} already has {onto}."));
        }
        self.journal.push(Record::Rebase {
            branch: current,
            previous,
            now,
        })?;
        // Git keeps changes it set aside when they no longer fit.
        if Status::read(&self.git)?.has_conflicts() {
            return Err(Failure(
                "Rebased, but your unsaved changes clash with it. Solve them under \
                 Conflicts; git stash also keeps a copy."
                    .to_owned(),
            ));
        }
        Ok(format!("Rebased {name} onto {onto}. z takes it back."))
    }

    /// Go on with what stopped, and write down what that finished.
    pub(super) fn go_on(
        &mut self,
        operation: &str,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        // Git forgets where an operation started once it is done.
        let rebased = sync::interrupted_rebase(&self.git);
        let copied = self.interrupted_copy(operation)?;
        let succeeded = terminal.run(self.git.command([operation, "--continue"]))?;
        match crate::checks::unfinished_operation(self.git.git_dir()) {
            None if succeeded => {
                if let Some((branch, previous)) = rebased {
                    self.record_rebase(branch, previous, "its new base")?;
                } else if let Some((branch, previous, title)) = copied {
                    self.record_copy(branch, previous, title)?;
                } else {
                    return Ok(format!("The {operation} is finished."));
                }
                Ok(format!("The {operation} is finished. z takes it back."))
            }
            None => Err(Failure(format!("The {operation} did not go on."))),
            Some(_) => Err(Failure(format!(
                "The {operation} stopped again. Solve what is left, then press C."
            ))),
        }
    }

    /// The branch, its commit and the copied title of a stopped cherry-pick.
    fn interrupted_copy(
        &self,
        operation: &str,
    ) -> Result<Option<(String, String, String)>, Failure> {
        if operation != "cherry-pick" {
            return Ok(None);
        }
        let title =
            self.git
                .answer(["log", "-1", "--format=%s", "CHERRY_PICK_HEAD", "--"])?;
        let previous = actions::head(&self.git)?;
        let branch = sync::current(&self.git).ok();
        Ok(match (branch, previous, title) {
            (Some(branch), Some(previous), Some(title)) => {
                Some((branch, previous, title))
            }
            _ => None,
        })
    }

    /// Copy a commit onto the current branch with a new one.
    pub(super) fn copy(
        &mut self,
        commit: &Commit,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        branch::finish_first(&self.git)?;
        let current = sync::current(&self.git)?;
        let previous = actions::head(&self.git)?
            .ok_or_else(|| Failure("Commit something first.".to_owned()))?;
        let name = printable(current.as_bytes());
        let contained = ["merge-base", "--is-ancestor", &commit.hash, "HEAD"];
        if self.git.read(contained, 1).is_ok() {
            return Err(Failure(format!("That commit is already on {name}.")));
        }
        let command = self
            .git
            .command(["cherry-pick", "--end-of-options", &commit.hash]);
        if !terminal.run(command)? {
            return Err(Failure(
                if crate::checks::unfinished_operation(self.git.git_dir()).is_some() {
                    "The copy stopped. Solve it in Changes, then C goes on; X aborts."
                } else {
                    "The commit was not copied."
                }
                .to_owned(),
            ));
        }
        self.record_copy(current, previous, commit.title.clone())
    }

    /// Open the list of commits from `oldest` to tidy.
    pub(super) fn begin_tidy(&mut self, oldest: &str) -> Result<(), Failure> {
        branch::finish_first(&self.git)?;
        let current = sync::current(&self.git)?;
        let plan = tidy::read(&self.git, oldest)?;
        if plan.published && branch::MAIN_NAMES.contains(&current.as_str()) {
            return Err(Failure(format!(
                "Those commits are already shared on {}, so they stay as they are.",
                printable(current.as_bytes())
            )));
        }
        self.model.mode = Mode::Tidy(Box::new(Tidy { plan, selected: 0 }));
        Ok(())
    }

    pub(super) fn tidy(
        &mut self,
        plan: &Plan,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        branch::finish_first(&self.git)?;
        let current = sync::current(&self.git)?;
        let previous = actions::head(&self.git)?.unwrap_or_default();
        if plan.items.iter().all(|item| item.hash != previous) {
            return Err(Failure(
                "The branch changed meanwhile. Choose the commit again.".to_owned(),
            ));
        }
        let succeeded = terminal.run(tidy::command(&self.git, plan)?)?;
        if !succeeded {
            return Err(Failure(
                if crate::checks::unfinished_operation(self.git.git_dir()).is_some() {
                    "The rebase stopped. Solve it in Changes, then C goes on; X aborts."
                } else {
                    "The commits were left as they are."
                }
                .to_owned(),
            ));
        }
        self.record_rebase(current, previous, "the new order")
            .map(|said| said.replacen("Rebased", "Tidied", 1))
    }

    /// Write down a commit copied onto `current`.
    pub(super) fn record_copy(
        &mut self,
        current: String,
        previous: String,
        title: String,
    ) -> Result<String, Failure> {
        let now = actions::head(&self.git)?.unwrap_or_default();
        let name = printable(current.as_bytes());
        if now == previous {
            return Ok(format!("Nothing to copy: {name} has that change."));
        }
        self.journal.push(Record::Picked {
            branch: current,
            previous,
            now,
            title,
        })?;
        Ok(format!("Copied onto {name}. z takes it back."))
    }

    /// Fetch the followed branch and bring its new commits in.
    pub(super) fn integrate(
        &mut self,
        merge: bool,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        branch::finish_first(&self.git)?;
        let current = sync::current(&self.git)?;
        if let Some(remote) = sync::followed_remote(&self.git, &current)? {
            if !terminal.run(sync::fetch_one_command(&self.git, &remote))? {
                return Err(Failure("The remote could not be read.".to_owned()));
            }
        }
        let upstream = sync::upstream(&self.git)?;
        self.bring_in(&upstream, merge, terminal)
    }

    fn bring_in(
        &mut self,
        from: &sync::Base,
        merge: bool,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        if merge {
            self.merge(&from.name, &from.reference, terminal)
        } else {
            self.replay(&from.name, &from.reference, terminal)
        }
    }

    /// Fetch the main branch and bring its new commits into the current one.
    pub(super) fn update(
        &mut self,
        main: &str,
        merge: bool,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        branch::finish_first(&self.git)?;
        let remote = sync::source(&self.git, main)?;
        if let Some(remote) = &remote {
            if !terminal.run(sync::fetch_one_command(&self.git, remote))? {
                return Err(Failure("The remote could not be read.".to_owned()));
            }
        }
        let base = sync::base(&self.git, remote.as_deref(), main)?;
        self.bring_in(&base, merge, terminal)
    }
}
