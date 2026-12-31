//! What a pane wants the user to know: the status its program reports, and what
//! happened in it while the user was not looking.

use super::{Context, ContextManager};
use crate::layout::ContextGridItem;
use crate::renderer::tab_sidebar::PaneEntry;
use rio_backend::ansi::program_status::{BlockedKind, ProgramState, ProgramStatus};
use rio_backend::event::EventListener;
use std::borrow::Cow;

/// What a pane shows. Later variants are more pressing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Marker {
    Bell,
    Done,
    Working,
    Failed,
    Blocked,
}

impl Marker {
    /// The marker for a program's status; `None` when there is nothing to tell.
    pub(crate) fn of(status: &ProgramStatus) -> Option<Self> {
        match status.state {
            ProgramState::Blocked => Some(Self::Blocked),
            ProgramState::Working => Some(Self::Working),
            ProgramState::Error if !status.seen => Some(Self::Failed),
            ProgramState::Done if !status.seen => Some(Self::Done),
            _ => None,
        }
    }
}

/// Something that happened in a pane nobody was looking at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unseen {
    Bell,
    CommandDone,
    CommandFailed,
}

impl Unseen {
    fn marker(self) -> Marker {
        match self {
            Self::Bell => Marker::Bell,
            Self::CommandDone => Marker::Done,
            Self::CommandFailed => Marker::Failed,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Bell => "Bell",
            Self::CommandDone => "Command finished",
            Self::CommandFailed => "Command failed",
        }
    }
}

/// A program's status in words, such as `codex needs permission`.
pub(crate) fn status_label(status: &ProgramStatus) -> Cow<'static, str> {
    let name = status
        .app
        .as_deref()
        .or(status.title.as_deref())
        .unwrap_or("Program");
    let text = match (status.state, status.kind, status.progress) {
        (ProgramState::Blocked, Some(BlockedKind::Permission), _) => {
            format!("{name} needs permission")
        }
        (ProgramState::Blocked, Some(BlockedKind::Question), _) => {
            format!("{name} has a question")
        }
        (ProgramState::Blocked, Some(BlockedKind::Auth), _) => {
            format!("{name} needs you to sign in")
        }
        (ProgramState::Blocked, None, _) => format!("{name} is waiting for you"),
        (ProgramState::Working, _, Some(progress)) => {
            format!("{name} is working · {progress}%")
        }
        (ProgramState::Working, _, None) => format!("{name} is working"),
        (ProgramState::Done, _, _) => format!("{name} finished"),
        (ProgramState::Error, _, _) => format!("{name} failed"),
        (ProgramState::Idle, _, _) => format!("{name} is idle"),
    };
    Cow::Owned(text)
}

impl<T: EventListener> Context<T> {
    fn status_marker(&self) -> Option<Marker> {
        self.program_status.as_ref().and_then(Marker::of)
    }

    /// The most pressing thing this pane has to tell.
    pub(crate) fn marker(&self) -> Option<Marker> {
        self.status_marker().max(self.unseen.map(Unseen::marker))
    }

    /// [`Self::marker`] in words.
    pub(crate) fn marker_label(&self) -> Option<Cow<'static, str>> {
        let marker = self.marker()?;
        match &self.program_status {
            Some(status) if self.status_marker() == Some(marker) => {
                Some(status_label(status))
            }
            _ => self.unseen.map(|unseen| Cow::Borrowed(unseen.label())),
        }
    }
}

/// `panes` are in on-screen order, each with its marker when there is something
/// to go to. Picks the most pressing pane other than `from`, the first one after
/// it among equals, so that repeating the jump visits each.
fn next_after(panes: &[(usize, Option<Marker>)], from: usize) -> Option<usize> {
    let start = panes
        .iter()
        .position(|&(route, _)| route == from)
        .map_or(0, |position| position + 1);
    let mut best: Option<(Marker, usize)> = None;
    for &(route, marker) in panes.iter().cycle().skip(start).take(panes.len()) {
        let Some(marker) = marker.filter(|_| route != from) else {
            continue;
        };
        if best.is_none_or(|(most, _)| marker > most) {
            best = Some((marker, route));
        }
    }
    best.map(|(_, route)| route)
}

impl<T: EventListener + Clone + std::marker::Send + 'static> ContextManager<T> {
    /// What a tab shows: the most pressing marker of all its panes and their
    /// local tabs.
    pub(crate) fn tab_marker(&self, index: usize) -> Option<Marker> {
        self.contexts
            .get(index)?
            .contexts()
            .values()
            .flat_map(ContextGridItem::contexts)
            .filter_map(Context::marker)
            .max()
    }

    /// The panes and local tabs of a tab that report a status or have
    /// something unseen, in on-screen order.
    pub(crate) fn tab_panes(&self, index: usize) -> Vec<PaneEntry> {
        let Some(grid) = self.contexts.get(index) else {
            return Vec::new();
        };
        let focused = (index == self.current_index()).then(|| self.current().route_id);
        grid.get_ordered_keys()
            .into_iter()
            .filter_map(|key| grid.contexts().get(&key))
            .flat_map(ContextGridItem::contexts)
            .filter_map(|context| {
                let label = context
                    .marker_label()
                    .or_else(|| context.program_status.as_ref().map(status_label))?;
                Some(PaneEntry {
                    route_id: context.route_id,
                    label: label.into_owned(),
                    marker: context.marker(),
                    focused: focused == Some(context.route_id),
                })
            })
            .collect()
    }

    /// The pane, or local tab, to go to from the focused one, across all the
    /// window's tabs. Work in progress is not a reason to go there.
    pub(crate) fn next_pane_wanting_a_look(&self) -> Option<usize> {
        let panes: Vec<(usize, Option<Marker>)> = self
            .contexts
            .iter()
            .flat_map(|grid| {
                grid.get_ordered_keys()
                    .into_iter()
                    .filter_map(|key| grid.contexts().get(&key))
                    .flat_map(ContextGridItem::contexts)
            })
            .map(|context| {
                let marker = context.marker().filter(|&marker| marker != Marker::Working);
                (context.route_id, marker)
            })
            .collect();
        next_after(&panes, self.current().route_id)
    }

    /// Mark a pane for something that happened there, unless the user is looking
    /// at it. True when they are not.
    pub(crate) fn note_unseen(&mut self, route_id: usize, unseen: Unseen) -> bool {
        if self.focused_route == Some(route_id) {
            return false;
        }
        let Some(context) = self.get_by_route_id(route_id) else {
            return false;
        };
        if context
            .unseen
            .is_none_or(|old| unseen.marker() > old.marker())
        {
            context.unseen = Some(unseen);
        }
        true
    }

    /// The title and body of a desktop notification for what a program in the
    /// pane newly says: that it waits, finished or failed. Each report is
    /// offered once, whether or not the caller shows it.
    pub(crate) fn take_program_announcement(
        &mut self,
        route_id: usize,
    ) -> Option<(String, String)> {
        let context = self.get_by_route_id(route_id)?;
        let status = context.program_status.as_ref()?;
        let news = matches!(
            status.state,
            ProgramState::Blocked | ProgramState::Done | ProgramState::Error
        );
        if !news || status.revision <= context.announced_revision {
            return None;
        }
        let announcement = (
            status_label(status).into_owned(),
            status.message.clone().unwrap_or_default(),
        );
        context.announced_revision = status.revision;
        Some(announcement)
    }
}

/// A duration as a person would say it: `45 s`, `2 min 5 s`, `1 h 3 min`.
fn spoken_duration(elapsed_ms: u64) -> String {
    let seconds = elapsed_ms / 1000;
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    match (hours, minutes) {
        (0, 0) => format!("{seconds} s"),
        (0, _) => format!("{minutes} min {seconds} s"),
        _ => format!("{hours} h {minutes} min"),
    }
}

/// The title and body of the desktop notification for a finished command. It
/// never holds the command, which could be private on a lock screen.
pub(crate) fn command_announcement(
    elapsed_ms: u64,
    exit_code: Option<i32>,
) -> (Unseen, String, String) {
    let duration = spoken_duration(elapsed_ms);
    match exit_code.filter(|&code| code != 0) {
        Some(code) => (
            Unseen::CommandFailed,
            Unseen::CommandFailed.label().to_owned(),
            format!("Exit code {code} after {duration}"),
        ),
        None => (
            Unseen::CommandDone,
            Unseen::CommandDone.label().to_owned(),
            format!("After {duration}"),
        ),
    }
}

#[cfg(test)]
#[path = "attention_tests.rs"]
mod tests;
