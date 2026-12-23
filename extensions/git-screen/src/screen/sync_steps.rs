//! What the session does when a branch and its remote move: push, pull, fetch,
//! merge, rebase, update and replace.

use crate::actions::{self, Failure};
use crate::branches::{self as branch, Branch};
use crate::status::Status;
use crate::sync::{self, Replacement};
use crate::text::printable;
use crate::undo::Record;

use super::model::Effect;
use super::{Handover, Session};

impl Session<'_> {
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
        Ok(Some("Pushed.".to_owned()))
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
