//! Closing panes and tabs at a person's request, asking first when something
//! there is still running.

use rio_backend::clipboard::Clipboard;

use super::Screen;
use crate::context::activity::{CloseRequest, Closing, ClosingScope, Work};

/// A close that waits for an answer, and the session that was focused when it
/// was asked.
#[derive(Clone, Copy, Debug)]
pub(super) struct PendingClose {
    request: CloseRequest,
    focused: usize,
    closes_window: bool,
}

impl Screen<'_> {
    /// Close what was asked for, after asking when it would end running work.
    pub fn request_close(&mut self, request: CloseRequest, clipboard: &mut Clipboard) {
        // A question is already on screen and owns the answer.
        if self.renderer.confirm_quit.is_active() {
            return;
        }
        let asked = self
            .profile_base_config
            .confirm_before_close
            .then(|| self.context_manager.closing(request))
            .flatten()
            .map(|closing| {
                let work = self.context_manager.running_work(&closing.routes);
                (closing, work)
            })
            .filter(|(_, work)| !work.is_empty());
        match asked {
            Some((closing, work)) => self.ask_to_close(request, &closing, &work),
            None => self.close_now(request, clipboard),
        }
    }

    fn ask_to_close(&mut self, request: CloseRequest, closing: &Closing, work: &[Work]) {
        self.pending_close = Some(PendingClose {
            request,
            focused: self.context_manager.current().route_id,
            closes_window: closing.closes_window,
        });
        self.table_view.close();
        self.renderer.command_palette.set_enabled(false);
        // Only a whole window tab is retained; see `close_current_context`.
        let reopenable = closing.scope == ClosingScope::WindowTab
            && !closing.closes_window
            && self.context_manager.retains_current_tab_on_close();
        self.renderer
            .confirm_quit
            .show_close_question(closing.scope, work, reopenable);
        self.mark_dirty();
    }

    /// Carry out a close once its question has been answered with yes.
    pub fn answer_close_question(&mut self, clipboard: &mut Clipboard) {
        let Some(close) = self.renderer.confirm_quit.take_close_answer() else {
            return;
        };
        let pending = self.pending_close.take();
        self.mark_dirty();
        // A program that ended while the question was open can move the focus.
        // What is focused now was not asked about.
        if let Some(pending) = pending.filter(|pending| {
            close && self.context_manager.current().route_id == pending.focused
        }) {
            if pending.closes_window {
                // This answer also stands for the window's own question.
                self.window_close_agreed = true;
                self.context_manager.close_window();
            } else {
                self.close_now(pending.request, clipboard);
            }
        }
    }

    /// Whether the window close that is on its way was already agreed to.
    pub fn take_window_close_agreement(&mut self) -> bool {
        std::mem::take(&mut self.window_close_agreed)
    }

    fn close_now(&mut self, request: CloseRequest, clipboard: &mut Clipboard) {
        match request {
            CloseRequest::PaneOrTab => self.close_split_or_tab(clipboard),
            CloseRequest::Tab => self.close_tab(clipboard),
            CloseRequest::LocalTab(route) => {
                let index =
                    self.context_manager
                        .current_grid()
                        .current_item()
                        .and_then(|item| {
                            item.route_ids().position(|candidate| candidate == route)
                        });
                if index.is_some_and(|index| {
                    self.context_manager
                        .close_local_tab(index, &mut self.sugarloaf)
                }) {
                    self.relayout_current_grid();
                    self.clear_selection();
                    self.cancel_search(clipboard);
                    self.mark_dirty();
                }
            }
            CloseRequest::WindowTab => self.close_window_tab(clipboard),
            CloseRequest::OtherTabs => self.close_other_tabs(clipboard),
        }
    }

    fn close_other_tabs(&mut self, clipboard: &mut Clipboard) {
        self.clear_selection();
        self.cancel_search(clipboard);
        if self.context_manager.len() <= 1 {
            return;
        }
        self.context_manager.close_unfocused_tabs();
        if let Some(ref mut island) = self.renderer.island {
            island.dismiss_color_picker();
        }
        self.resize_top_or_bottom_line();
        self.mark_dirty();
    }
}
