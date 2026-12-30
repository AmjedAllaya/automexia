//! OSC 7501 program status of one terminal: who reported what, and when the
//! report stops being true. The protocol itself is in
//! [`crate::ansi::program_status`].

use super::{Crosswords, EventListener};
use crate::ansi::program_status::{
    ProgramStatus, ProgramStatusRecords, ProgramStatusRequest, SUPPORT_REPLY,
};
use crate::event::RioEvent;

#[derive(Debug, Default)]
pub(super) struct ProgramStatusState {
    records: ProgramStatusRecords,
    /// A change event is waiting for the host. It keeps a program that reports
    /// in a loop from filling the host's event queue.
    announced: bool,
}

impl<U: EventListener> Crosswords<U> {
    /// What this terminal shows for the programs that reported to it.
    pub fn program_status(&self) -> Option<ProgramStatus> {
        self.program_status.records.summary()
    }

    /// Read the status in answer to [`RioEvent::ProgramStatus`], so that the
    /// next change raises a new event.
    pub fn take_program_status(&mut self) -> Option<ProgramStatus> {
        self.program_status.announced = false;
        self.program_status()
    }

    /// The user is looking at this terminal. True when a finished or failed
    /// record was still unseen.
    pub fn mark_program_status_seen(&mut self) -> bool {
        self.program_status.records.mark_seen()
    }

    /// The process on the PTY has ended.
    pub fn end_program_status(&mut self) {
        if self.program_status.records.end_program() {
            self.announce_program_status();
        }
    }

    pub(super) fn apply_program_status(
        &mut self,
        request: ProgramStatusRequest,
        terminator: &str,
    ) {
        if request == ProgramStatusRequest::Query {
            let reply = format!("\x1b]{SUPPORT_REPLY}{terminator}");
            self.event_proxy
                .send_event(RioEvent::PtyWrite(self.route_id, reply), self.window_id);
            return;
        }
        if self.program_status.records.apply(request) {
            self.announce_program_status();
        }
    }

    /// OSC 133 `A`: the shell is back, so whatever it ran has ended.
    pub(super) fn program_status_at_prompt(&mut self) {
        self.end_program_status();
    }

    /// OSC 133 `C`: the user moved on to another command.
    pub(super) fn program_status_at_command(&mut self) {
        if self.program_status.records.start_command() {
            self.announce_program_status();
        }
    }

    /// RIS removes every record.
    pub(super) fn reset_program_status(&mut self) {
        if self.program_status.records.reset() {
            self.announce_program_status();
        }
    }

    fn announce_program_status(&mut self) {
        if self.program_status.announced {
            return;
        }
        self.program_status.announced = true;
        self.event_proxy
            .send_event(RioEvent::ProgramStatus(self.route_id), self.window_id);
    }
}

#[cfg(test)]
#[path = "program_status_tests.rs"]
mod tests;
