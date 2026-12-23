//! The branches view: which branch the cursor is on, and what its keys ask for.

use crate::branches::{finished, short_of, About, Branch};
use crate::screen::keys::Key;
use crate::screen::model::{Effect, Focus, Mode, Model, TextArea};
use crate::sync;
use crate::text::printable;
use crate::worktree;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Branches {
    pub list: Vec<Branch>,
    pub selected: usize,
    /// What is said beside the selected branch.
    pub about: About,
    pub scroll: usize,
    /// The branch marked to be compared with another.
    pub marked: Option<String>,
}

impl Branches {
    pub fn branch(&self) -> Option<&Branch> {
        self.list.get(self.selected)
    }

    /// Replace the list, keeping the cursor on the same branch.
    pub fn update(&mut self, list: Vec<Branch>) {
        let previous = self.branch().map(|branch| branch.reference.clone());
        self.list = list;
        let gone = self.marked.as_ref().is_some_and(|marked| {
            !self.list.iter().any(|branch| &branch.reference == marked)
        });
        if gone {
            self.marked = None;
        }
        self.selected = previous
            .and_then(|reference| {
                self.list
                    .iter()
                    .position(|branch| branch.reference == reference)
            })
            .unwrap_or_else(|| self.selected.min(self.list.len().saturating_sub(1)));
    }

    fn move_to(&mut self, selected: usize) {
        self.selected = selected.min(self.list.len().saturating_sub(1));
    }

    fn scroll_to(&mut self, line: usize) {
        self.scroll = line.min(self.about.lines.lines.len().saturating_sub(1));
    }
}

/// Branch names shown in a question before "and more".
const NAMED: usize = 8;

impl Model {
    /// The keys of the branches view.
    pub(super) fn branch_key(&mut self, key: &Key) -> Option<Effect> {
        let reading = self.focus == Focus::Diff;
        let page = self.page.max(1);
        let branches = &mut self.branches;
        match key {
            Key::Escape | Key::Left | Key::BackTab | Key::Char('h') | Key::Tab
                if reading =>
            {
                self.focus = Focus::List;
            }
            Key::Enter | Key::Tab | Key::Right | Key::Char('l')
                if !reading && branches.branch().is_some() =>
            {
                self.focus = Focus::Diff;
            }
            Key::Char('j') | Key::Down if reading => {
                branches.scroll_to(branches.scroll + 1);
            }
            Key::Char('k') | Key::Up if reading => {
                branches.scroll_to(branches.scroll.saturating_sub(1));
            }
            Key::PageDown | Key::Control('d') if reading => {
                branches.scroll_to(branches.scroll + page);
            }
            Key::PageUp | Key::Control('u') if reading => {
                branches.scroll_to(branches.scroll.saturating_sub(page));
            }
            Key::Escape if branches.marked.is_some() => {
                branches.marked = None;
                self.say("Unmarked.");
            }
            Key::Char('j') | Key::Down => branches.move_to(branches.selected + 1),
            Key::Char('k') | Key::Up => {
                branches.move_to(branches.selected.saturating_sub(1));
            }
            Key::Char('g') | Key::Home => branches.move_to(0),
            Key::Char('G') | Key::End => branches.move_to(usize::MAX),
            Key::PageDown | Key::Control('d') => {
                branches.move_to(branches.selected + page);
            }
            Key::PageUp | Key::Control('u') => {
                branches.move_to(branches.selected.saturating_sub(page));
            }
            Key::Char(' ') => return self.ask_switch(),
            Key::Char('w') => return self.ask_worktree(),
            Key::Char('n') => {
                self.mode = Mode::Name {
                    area: TextArea::default(),
                    start: None,
                };
            }
            Key::Char('M') => self.ask_merge(),
            Key::Char('r') => self.ask_rebase(),
            Key::Char('u') => self.ask_update(),
            Key::Char('d') => self.ask_delete(),
            Key::Char('D') => self.ask_tidy(),
            Key::Char('=') => return self.ask_compare(),
            _ => {}
        }
        None
    }

    /// Changes to tracked files that a switch would carry or set aside.
    fn unsaved(&self) -> usize {
        self.status
            .entries
            .iter()
            .filter(|entry| !entry.untracked)
            .count()
    }

    fn ask_switch(&mut self) -> Option<Effect> {
        let branch = self.branches.branch()?.clone();
        let name = printable(branch.name.as_bytes());
        if branch.current {
            self.say(format!("You are on {name} already."));
            return None;
        }
        if let Some(folder) = branch.worktree {
            return Some(Effect::Open(folder));
        }
        if self.status.has_conflicts() {
            self.say("Solve the conflicts before switching.");
            return None;
        }
        let switch = |set_aside| Effect::Switch {
            branch: Box::new(branch.clone()),
            set_aside,
        };
        // Commits made without a branch are only reachable from here.
        if self.status.branch.is_none() && self.status.commit.is_some() {
            self.ask(
                format!("Switch to {name}?"),
                vec![
                    "You are on no branch. Commits made here may be lost;".to_owned(),
                    "press n to keep them on a new branch first.".to_owned(),
                ],
                switch(false),
            );
            return None;
        }
        let unsaved = self.unsaved();
        if unsaved == 0 {
            return Some(switch(false));
        }
        self.mode = Mode::Choose {
            question: format!("Switch to {name} with {unsaved} unsaved file(s)?"),
            detail: vec![
                "c  take them along".to_owned(),
                "s  set them aside; z brings them back".to_owned(),
                "esc  stay here".to_owned(),
            ],
            choices: vec![
                ('c', "carry", switch(false)),
                ('s', "set aside", switch(true)),
            ],
        };
        None
    }

    fn ask_merge(&mut self) {
        let Some(branch) = self.branches.branch().cloned() else {
            return;
        };
        let name = printable(branch.name.as_bytes());
        let Some(current) = self.status.branch.clone() else {
            self.say("Switch to a branch first.");
            return;
        };
        if branch.current {
            self.say("Choose the branch to merge in, not the one you are on.");
            return;
        }
        if branch.merged {
            self.say(format!("{name} is already in {current}."));
            return;
        }
        self.ask(
            format!("Merge {name} into {current}?"),
            vec!["Your hooks and signing run as usual.".to_owned()],
            Effect::Merge(Box::new(branch)),
        );
    }

    fn ask_rebase(&mut self) {
        let Some(branch) = self.branches.branch().cloned() else {
            return;
        };
        let name = printable(branch.name.as_bytes());
        let Some(current) = self.status.branch.clone() else {
            self.say("Switch to a branch first.");
            return;
        };
        if branch.current {
            self.say("Choose the branch to rebase onto, not the one you are on.");
            return;
        }
        if branch.merged {
            self.say(format!("{name} is already in {current}."));
            return;
        }
        let mut detail = vec![format!(
            "Your commits that {name} lacks are made again on it."
        )];
        if let Some(upstream) = &self.status.upstream {
            let upstream = printable(upstream.as_bytes());
            detail.push(format!(
                "If some are on {upstream}, P then asks to replace it."
            ));
        }
        detail.push("z takes it back.".to_owned());
        self.ask(
            format!("Rebase {current} onto {name}?"),
            detail,
            Effect::Rebase(Box::new(branch)),
        );
    }

    fn ask_update(&mut self) {
        let Some(current) = self.status.branch.clone() else {
            self.say("Switch to a branch first.");
            return;
        };
        let Some(base) = sync::main_branch(&self.branches.list) else {
            self.say("No main branch was found. Select one and press r or M.");
            return;
        };
        if base == current {
            self.say(format!(
                "{current} is the main branch. p gets its new commits."
            ));
            return;
        }
        let shown = printable(base.as_bytes());
        let update = |merge| Effect::Update {
            base: base.clone(),
            merge,
        };
        self.mode = Mode::Choose {
            question: format!("Get the newest {shown} into {current}?"),
            detail: vec![
                "r  rebase: your commits are made again on top".to_owned(),
                "m  merge: a merge commit joins them".to_owned(),
                "esc  not now".to_owned(),
            ],
            choices: vec![('r', "rebase", update(false)), ('m', "merge", update(true))],
        };
    }

    /// `p`: a pull, or a choice when both sides have new commits.
    pub(super) fn pull(&mut self) -> Option<Effect> {
        let status = &self.status;
        let diverged = status.ahead > 0 && status.behind > 0;
        let (Some(upstream), true) = (&status.upstream, diverged) else {
            return Some(Effect::Pull);
        };
        let upstream = printable(upstream.as_bytes());
        self.mode = Mode::Choose {
            question: format!("Bring the new commits of {upstream} into yours?"),
            detail: vec![
                "r  rebase: your commits are made again on top".to_owned(),
                "m  merge: a merge commit joins them".to_owned(),
                "After your own rebase or amend, use P to replace it.".to_owned(),
                "esc  not now".to_owned(),
            ],
            choices: vec![
                ('r', "rebase", Effect::Integrate { merge: false }),
                ('m', "merge", Effect::Integrate { merge: true }),
            ],
        };
        None
    }

    /// `w`: open the branch's own folder, or make one.
    fn ask_worktree(&mut self) -> Option<Effect> {
        let branch = self.branches.branch()?.clone();
        let name = printable(branch.name.as_bytes());
        if branch.current {
            self.say(format!("{name} is checked out right here."));
            return None;
        }
        if let Some(folder) = branch.worktree {
            return Some(Effect::Open(folder));
        }
        self.ask(
            format!("Make a folder of its own for {name}?"),
            vec![
                "A worktree beside this one; your work here stays as it is.".to_owned(),
                "z removes it again.".to_owned(),
            ],
            Effect::AddWorktree(Box::new(branch)),
        );
        None
    }

    fn ask_delete(&mut self) {
        let Some(branch) = self.branches.branch().cloned() else {
            return;
        };
        let name = printable(branch.name.as_bytes());
        if branch.remote {
            self.say("Remote branches are not deleted from here.");
            return;
        }
        if branch.current {
            self.say("Switch to another branch before deleting this one.");
            return;
        }
        if let Some(folder) = &branch.worktree {
            let folder_name = worktree::folder_name(folder);
            self.ask(
                format!("Remove the folder {folder_name}?"),
                vec![
                    format!("The branch {name} stays; d again deletes it."),
                    "Git refuses when the folder has unsaved changes.".to_owned(),
                ],
                Effect::RemoveWorktree {
                    path: folder.clone(),
                    branch: branch.name.clone(),
                },
            );
            return;
        }
        let only = self.branches.about.only_here;
        let mut detail = if only == 0 {
            vec!["Its commits stay on other branches.".to_owned()]
        } else {
            vec![format!("{only} commit(s) exist only there.")]
        };
        if let Some(upstream) = &branch.upstream {
            let upstream = printable(short_of(upstream).as_bytes());
            detail.push(format!("{upstream} on the remote is not touched."));
        }
        detail.push("z brings it back.".to_owned());
        self.ask(
            format!("Delete branch {name}?"),
            detail,
            Effect::DeleteBranches(vec![branch]),
        );
    }

    fn ask_tidy(&mut self) {
        let done = finished(&self.branches.list);
        if done.is_empty() {
            self.say("No merged branches to tidy up.");
            return;
        }
        let mut detail: Vec<String> = done
            .iter()
            .take(NAMED)
            .map(|branch| printable(branch.name.as_bytes()))
            .collect();
        if done.len() > NAMED {
            detail.push(format!("and {} more", done.len() - NAMED));
        }
        detail
            .push("All their commits are in this branch. z brings them back.".to_owned());
        self.ask(
            format!("Delete {} merged branch(es)?", done.len()),
            detail,
            Effect::DeleteBranches(done),
        );
    }

    /// The keys of the box that names a new branch.
    pub(super) fn name_key(&mut self, key: Key) -> Option<Effect> {
        let Mode::Name { area, start } = &mut self.mode else {
            return None;
        };
        match key {
            Key::Escape | Key::Control('c') => self.mode = Mode::Browse,
            Key::Enter if !area.text.trim().is_empty() => {
                let effect = Effect::NewBranch {
                    name: area.text.trim().to_owned(),
                    start: start.clone(),
                };
                self.mode = Mode::Browse;
                return Some(effect);
            }
            Key::Enter => {}
            Key::Paste(text) => area.insert(&text.replace(['\r', '\n'], "")),
            // Spaces are not allowed in names; a dash says the same.
            Key::Char(' ') => area.insert("-"),
            other => area.key(&other),
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::checks::Findings;
    use crate::screen::model::View;
    use crate::status::parse;

    fn branch(name: &str, current: bool, merged: bool) -> Branch {
        Branch {
            name: name.to_owned(),
            reference: format!("refs/heads/{name}"),
            current,
            merged,
            ..Branch::default()
        }
    }

    fn model(records: &str) -> Model {
        let mut model = Model::new("repo".to_owned());
        model.update(parse(records.as_bytes()), Findings::default());
        model.key(Key::Char('3'));
        assert_eq!(model.view, View::Branches);
        model.branches.update(vec![
            branch("work", true, true),
            branch("done", false, true),
            branch("main", false, true),
            branch("open", false, false),
        ]);
        model
    }

    const CLEAN: &str = "# branch.oid abc\0# branch.head work\0";

    #[test]
    fn a_clean_switch_is_immediate_and_a_dirty_one_offers_choices() {
        let mut clean = model(CLEAN);
        assert_eq!(clean.key(Key::Char(' ')), None, "already there");
        clean.key(Key::Char('j'));
        assert!(matches!(
            clean.key(Key::Char(' ')),
            Some(Effect::Switch {
                set_aside: false,
                ..
            })
        ));

        let dirty = "# branch.oid abc\0# branch.head work\0\
                     1 .M N... 0 0 0 0 0 f\0";
        let mut dirty = model(dirty);
        dirty.key(Key::Char('j'));
        assert_eq!(dirty.key(Key::Char(' ')), None);
        assert!(matches!(dirty.mode, Mode::Choose { .. }));
        assert_eq!(dirty.key(Key::Enter), None);
        assert!(matches!(dirty.mode, Mode::Choose { .. }));
        assert!(matches!(
            dirty.key(Key::Char('s')),
            Some(Effect::Switch {
                set_aside: true,
                ..
            })
        ));
        dirty.key(Key::Char(' '));
        assert_eq!(dirty.key(Key::Escape), None);
        assert_eq!(dirty.mode, Mode::Browse);
    }

    #[test]
    fn tidying_keeps_the_current_and_default_branches() {
        let mut model = model(CLEAN);
        model.key(Key::Char('D'));
        let Some(Effect::DeleteBranches(gone)) = model.key(Key::Char('y')) else {
            panic!("{:?}", model.mode);
        };
        let names: Vec<&str> = gone.iter().map(|branch| branch.name.as_str()).collect();
        assert_eq!(names, ["done"]);
        model.key(Key::Char('d'));
        assert_eq!(
            model.mode,
            Mode::Browse,
            "the current branch is not deleted"
        );
    }

    #[test]
    fn a_name_is_typed_with_dashes_for_spaces() {
        let mut model = model(CLEAN);
        model.key(Key::Char('n'));
        assert_eq!(model.key(Key::Enter), None);
        for key in [
            Key::Char('a'),
            Key::Char(' '),
            Key::Paste("b\nc".to_owned()),
        ] {
            model.key(key);
        }
        assert_eq!(
            model.key(Key::Enter),
            Some(Effect::NewBranch {
                name: "a-bc".to_owned(),
                start: None
            })
        );
    }
}
