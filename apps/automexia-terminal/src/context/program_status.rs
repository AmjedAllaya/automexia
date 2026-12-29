//! Program status (OSC 7501) of the panes: a copy of what each terminal holds,
//! safe to draw, and the focus rule that says when a result has been seen.

use super::{Context, ContextManager};
use crate::layout::ContextGridItem;
use rio_backend::ansi::program_status::{ProgramState, ProgramStatus};
use rio_backend::event::EventListener;

/// Text a program chose, without characters that could hide or reorder it.
fn shown(text: Option<String>) -> Option<String> {
    let text: String = text?
        .chars()
        .filter(|&character| !automexia_text::is_forbidden_in_shown_text(character))
        .collect();
    (!text.trim().is_empty()).then_some(text)
}

impl<T: EventListener> Context<T> {
    /// Copy the terminal's status. `looked_at` says the user has this pane
    /// in front of them. True when what is drawn changed.
    pub(crate) fn refresh_program_status(&mut self, looked_at: bool) -> bool {
        let status = {
            let mut terminal = self.terminal.lock();
            if looked_at {
                terminal.mark_program_status_seen();
            }
            terminal.take_program_status()
        };
        let status = status.map(|mut status| {
            status.title = shown(status.title);
            status.message = shown(status.message);
            status
        });
        let changed = status != self.program_status;
        self.program_status = status;
        changed
    }
}

/// The status that matters most; the first one among equals.
fn most_urgent<'a>(
    statuses: impl Iterator<Item = &'a ProgramStatus>,
) -> Option<&'a ProgramStatus> {
    statuses.reduce(|best, next| {
        if next.urgency() > best.urgency() {
            next
        } else {
            best
        }
    })
}

/// Worth going to: it waits for the user, or failed or finished unnoticed.
fn wants_a_look(status: &ProgramStatus) -> bool {
    status.needs_user() || (status.state == ProgramState::Done && !status.seen)
}

/// `panes` are in on-screen order, each with how pressing it is, or `None` when
/// there is nothing to go to. Picks the most pressing pane other than `from`,
/// the first one after it among equals, so that repeating the jump visits each.
fn next_after(panes: &[(usize, Option<u8>)], from: usize) -> Option<usize> {
    let start = panes
        .iter()
        .position(|&(route, _)| route == from)
        .map_or(0, |position| position + 1);
    let mut best: Option<(u8, usize)> = None;
    for &(route, urgency) in panes.iter().cycle().skip(start).take(panes.len()) {
        let Some(urgency) = urgency.filter(|_| route != from) else {
            continue;
        };
        if best.is_none_or(|(most, _)| urgency > most) {
            best = Some((urgency, route));
        }
    }
    best.map(|(_, route)| route)
}

impl<T: EventListener + Clone + std::marker::Send + 'static> ContextManager<T> {
    /// A pane announced a status change. True when the pane is still open and
    /// what is drawn for it changed.
    pub fn refresh_program_status(&mut self, route_id: usize) -> bool {
        let looked_at = self.focused_route == Some(route_id);
        self.get_by_route_id(route_id)
            .is_some_and(|context| context.refresh_program_status(looked_at))
    }

    /// The process behind a pane ended, so it is no longer working or waiting.
    pub fn end_program_status(&mut self, route_id: usize) -> bool {
        if let Some(context) = self.get_by_route_id(route_id) {
            context.terminal.lock().end_program_status();
        }
        self.refresh_program_status(route_id)
    }

    /// The pane, or local tab, to go to from the focused one, across all the
    /// window's tabs.
    pub(crate) fn next_pane_wanting_a_look(&self) -> Option<usize> {
        let panes: Vec<(usize, Option<u8>)> = self
            .contexts
            .iter()
            .flat_map(|grid| {
                let keys = grid.get_ordered_keys();
                keys.into_iter()
                    .filter_map(|key| grid.contexts().get(&key))
                    .flat_map(ContextGridItem::contexts)
            })
            .map(|context| {
                let urgency = context
                    .program_status
                    .as_ref()
                    .filter(|status| wants_a_look(status))
                    .map(ProgramStatus::urgency);
                (context.route_id, urgency)
            })
            .collect();
        next_after(&panes, self.current().route_id)
    }

    /// What a tab shows: the most urgent status of all its panes and their
    /// local tabs, in the order they are on screen.
    pub fn tab_program_status(&self, index: usize) -> Option<&ProgramStatus> {
        let grid = self.contexts.get(index)?;
        let panes = grid.get_ordered_keys();
        most_urgent(
            panes
                .iter()
                .filter_map(|key| grid.contexts().get(key))
                .flat_map(ContextGridItem::contexts)
                .filter_map(|context| context.program_status.as_ref()),
        )
    }
}

#[cfg(test)]
#[path = "program_status_tests.rs"]
mod tests;
