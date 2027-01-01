//! "Report a Problem": show what would be filled in, ask, then open the form.

use super::Screen;
use crate::automexia::problem_report::{self, System};

impl Screen<'_> {
    /// Ask before opening the bug form, naming what it is filled with.
    pub(super) fn report_problem(&mut self) {
        // A question is already on screen and owns the answer.
        if self.renderer.confirm_quit.is_active() {
            return;
        }
        let system = System::of(
            std::env::consts::OS,
            &self.window_system,
            self.context_manager.current().launch_descriptor.is_wsl(),
        );
        self.table_view.close();
        self.renderer.command_palette.set_enabled(false);
        self.renderer
            .confirm_quit
            .show_report_question(problem_report::details(system));
        self.mark_dirty();
    }

    /// Open the form once its question has been answered with yes.
    pub fn answer_report_question(&mut self) {
        let Some(details) = self.renderer.confirm_quit.take_report_agreement() else {
            return;
        };
        self.renderer.confirm_quit.notice(problem_report::OPENING);
        self.mark_dirty();
        problem_report::open(&details);
    }
}
