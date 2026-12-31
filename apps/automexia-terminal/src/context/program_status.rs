//! Program status (OSC 7501) of the panes: a copy of what each terminal holds,
//! safe to draw, and the focus rule that says when it has been seen.

use super::{Context, ContextManager};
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
        let settled = looked_at && self.unseen.take().is_some();
        let changed = settled || status != self.program_status;
        self.program_status = status;
        changed
    }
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
}

#[cfg(test)]
#[path = "program_status_tests.rs"]
mod tests;
