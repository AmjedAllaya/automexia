//! What the session does about where content is kept: submodules, `.gitignore`
//! and Git LFS.

use crate::actions::Failure;
use crate::status::Entry;
use crate::storage;
use crate::submodule::{self, Plan};
use crate::undo::Record;

use super::model::Effect;
use super::{Handover, Session};

impl Session<'_> {
    pub(super) fn act_on_storage(
        &mut self,
        effect: Effect,
        terminal: &mut dyn Handover,
    ) -> Result<Option<String>, Failure> {
        let message = match effect {
            Effect::BeginSubmodules => {
                let plan = submodule::plan(&self.git, &self.model.status)?;
                self.model.ask(
                    plan.question(),
                    plan.detail(),
                    Effect::UpdateSubmodules(plan),
                );
                return Ok(None);
            }
            Effect::UpdateSubmodules(plan) => self.update_submodules(&plan, terminal)?,
            Effect::Ignore(entry) => {
                storage::ignore(&self.git, &mut self.journal, &entry)?
            }
            Effect::BeginLfs(entry) => return self.begin_lfs(entry).map(|()| None),
            Effect::Lfs(entry) => {
                storage::keep_in_lfs(&self.git, &mut self.journal, &entry)?
            }
            other => return self.act_on_pull_request(other),
        };
        Ok(Some(message))
    }

    fn update_submodules(
        &mut self,
        plan: &Plan,
        terminal: &mut dyn Handover,
    ) -> Result<String, Failure> {
        let ran = terminal.run(plan.command(&self.git));
        // What did move can be taken back, even when another one failed.
        let moved = plan.done(&self.git);
        if !moved.is_empty() {
            self.journal.push(Record::Submodules { moved })?;
        }
        if !ran? {
            return Err(Failure(
                "Not every submodule was updated. z takes back what was.".to_owned(),
            ));
        }
        Ok("The submodules match this branch now.".to_owned())
    }

    fn begin_lfs(&mut self, entry: Entry) -> Result<(), Failure> {
        if let Some(reason) = storage::lfs_refusal(&entry) {
            return Err(Failure(reason.to_owned()));
        }
        if !storage::lfs_available(&self.git) {
            return Err(Failure(
                "Git LFS is not installed. i leaves a new file out of Git instead."
                    .to_owned(),
            ));
        }
        let name = entry.path.shown();
        let mut detail = vec![
            "A line in .gitattributes is added and staged with the file.".to_owned(),
            "Commits already made keep their content.".to_owned(),
        ];
        if !storage::lfs_configured(&self.git)? {
            detail.push("Runs git lfs install for this repository first.".to_owned());
        }
        self.model.ask(
            format!("Keep {name} in Git LFS?"),
            detail,
            Effect::Lfs(entry),
        );
        Ok(())
    }
}
