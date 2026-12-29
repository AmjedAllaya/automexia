//! Keeps the review being written in step with the comments AI apps drafted:
//! they are put in when a pull request is read, and forgotten once the person
//! has sent or deleted them.

use std::collections::{BTreeMap, BTreeSet};

use crate::forge::Source;
use crate::suggest::Suggestions;

use super::model::{Mode, Model, Notice};

#[derive(Debug, Default)]
pub struct Drafted {
    held: Option<Suggestions>,
    /// By server and pull request: the drafted comments put in its review.
    shown: BTreeMap<(String, String), BTreeSet<u64>>,
}

impl Drafted {
    pub fn new(held: Option<Suggestions>) -> Self {
        Self {
            held,
            shown: BTreeMap::new(),
        }
    }

    /// Forget the drafted comments the person sent or deleted.
    pub fn forget(&mut self, model: &mut Model) {
        let Some(held) = &self.held else {
            return;
        };
        for ((host, reference), shown) in &mut self.shown {
            let kept = model.offered(reference);
            let gone: Vec<u64> = shown.difference(&kept).copied().collect();
            if gone.is_empty() {
                continue;
            }
            match held.remove(host, reference, &gone) {
                Ok(()) => shown.retain(|id| kept.contains(id)),
                Err(why) => model.notice = Some(Notice::Error(why)),
            }
        }
    }

    /// Add what has been drafted for the pull request on screen.
    pub fn offer(&mut self, model: &mut Model, sources: &[Source]) {
        let (Some(held), Some(pull)) = (&self.held, &model.pull) else {
            return;
        };
        // Back on the list, it is no longer being read.
        if model.mode == Mode::Inbox {
            return;
        }
        let Some(source) = sources.get(model.account) else {
            return;
        };
        let (host, reference) = (source.host.clone(), pull.reference());
        let drafted = match held.list(&host, &reference) {
            Ok(drafted) => drafted,
            Err(why) => {
                model.notice = Some(Notice::Error(why));
                return;
            }
        };
        let added = model.offer(&drafted);
        let kept = model.offered(&reference);
        self.shown.insert((host, reference), kept);
        if added == 0 {
            return;
        }
        let said = if added == 1 {
            "1 drafted comment was added. It is sent only if you send it.".to_owned()
        } else {
            format!("{added} drafted comments were added. Sent only if you send them.")
        };
        model.notice = Some(match model.notice.take() {
            Some(Notice::Error(why)) => Notice::Error(why),
            Some(Notice::Info(done)) => Notice::Info(format!("{done} {said}")),
            None => Notice::Info(said),
        });
    }
}
