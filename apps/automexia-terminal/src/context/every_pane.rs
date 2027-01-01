//! Typing into every pane of a tab at once: getting the same input to each.

use super::{Context, ContextManager};
use crate::event::PasteRequest;
use rio_backend::crosswords::grid::Scroll;
use rio_backend::crosswords::Mode;
use rio_backend::event::EventListener;
use std::sync::atomic::Ordering;

impl<T: EventListener> Context<T> {
    /// Whether a program is there to read what is typed.
    pub(crate) fn accepts_input(&self) -> bool {
        !self.held && !self.shutdown_requested.load(Ordering::Acquire)
    }

    /// What a pane does before it gets a typed key: show its prompt again, and
    /// let go of the selection.
    pub(crate) fn prepare_for_typing(&mut self) {
        self.received_input = true;
        self.renderable_content.command_rows.follow();
        let mut terminal = self.terminal.lock();
        let scrolled_back = !terminal.following_active_cursor();
        if scrolled_back {
            terminal.scroll_display(Scroll::Bottom);
        }
        terminal.selection.take();
        drop(terminal);
        self.set_selection(None);
    }
}

impl<T: EventListener + Clone + Send + 'static> ContextManager<T> {
    /// Whether the tab in front types into every pane.
    #[inline]
    pub(crate) fn types_into_every_pane(&self) -> bool {
        self.current_grid().types_into_every_pane()
    }

    /// Type into every pane of the tab in front, panes added later included, or
    /// into the focused one only. Returns whether it is on now: a tab with one
    /// pane stays off.
    pub(crate) fn set_type_into_every_pane(&mut self, on: bool) -> bool {
        self.current_grid_mut().set_type_into_every_pane(on)
    }

    /// The other panes that get what is typed in the focused one now.
    #[inline]
    pub(crate) fn typing_receivers(&self) -> Vec<(usize, Mode)> {
        self.current_grid().typing_receivers()
    }

    /// The same text for each of the other panes that get what is typed.
    pub(super) fn paste_into_other_panes(&mut self, paste: &PasteRequest) {
        for (route_id, _) in self.typing_receivers() {
            let target = self
                .get_by_route_id(route_id)
                .map(|context| context.paste_target());
            let Some((target, copy)) = target.zip(paste.for_another_pane()) else {
                continue;
            };
            if let Err(error) = self.send_paste(target, copy, None) {
                // Nothing to undo: each pane has its own program, and one that
                // just ended takes no text.
                tracing::debug!(?error, "a pane did not take the repeated paste");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::{create_dead_context, next_rich_text_id};
    use crate::event::{Msg, VoidListener};
    use crate::messenger::Messenger;
    use rio_backend::event::WindowId;

    type Receiver = corcovado::channel::Receiver<Msg>;

    fn listen(context: &mut Context<VoidListener>) -> Receiver {
        let (sender, receiver) = corcovado::channel::channel();
        context.messenger = Messenger::new(sender);
        receiver
    }

    /// Two panes side by side, the second one focused.
    fn two_panes() -> (ContextManager<VoidListener>, Receiver, Receiver) {
        let window = WindowId::from(0);
        let mut manager =
            ContextManager::start_with_capacity(2, VoidListener {}, window).unwrap();
        let other = listen(manager.current_mut());
        let mut split = create_dead_context(
            VoidListener {},
            window,
            9_001,
            next_rich_text_id(),
            crate::layout::ContextDimension::default(),
        );
        let focused = listen(&mut split);
        assert!(manager.current_grid_mut().split_right_core(split));
        assert_eq!(manager.current().route_id, 9_001);
        (manager, focused, other)
    }

    fn pasted(receiver: &Receiver) -> Option<String> {
        match receiver.try_recv().ok()? {
            Msg::Paste(paste) => Some(paste.text().to_owned()),
            other => panic!("expected a paste, got {other:?}"),
        }
    }

    #[test]
    fn a_paste_goes_to_every_pane_once_while_it_is_on() {
        let (mut manager, focused, other) = two_panes();
        let target = manager.current().paste_target();
        assert_eq!(manager.deliver_paste(target, "one", true), Ok(true));
        assert_eq!(pasted(&focused).as_deref(), Some("one"));
        assert_eq!(pasted(&other), None);

        assert!(manager.set_type_into_every_pane(true));
        let target = manager.current().paste_target();
        assert_eq!(manager.deliver_action_insert(target, "two"), Ok(true));
        for receiver in [&focused, &other] {
            assert_eq!(pasted(receiver).as_deref(), Some("two"));
            assert_eq!(pasted(receiver), None);
        }
    }

    #[test]
    fn a_review_of_the_focused_pane_does_not_stop_the_others() {
        let (mut manager, focused, other) = two_panes();
        assert!(manager.set_type_into_every_pane(true));
        let mut paste = PasteRequest::from_clipboard("a\nb".into()).unwrap();
        let destination = manager.current().terminal.lock().paste_destination();
        paste.guard_clipboard_review(destination);
        let target = manager.current().paste_target();
        assert_eq!(manager.deliver_paste_request(target, paste), Ok(true));
        assert_eq!(pasted(&focused).as_deref(), Some("a\nb"));
        assert_eq!(pasted(&other).as_deref(), Some("a\nb"));
    }

    #[test]
    fn a_paste_that_fails_or_is_meant_for_one_pane_is_not_repeated() {
        let (mut manager, focused, other) = two_panes();
        assert!(manager.set_type_into_every_pane(true));

        let paste = PasteRequest::new("for one", true).unwrap();
        let target = manager.current().paste_target();
        assert_eq!(manager.deliver_paste_to_pane(target, paste), Ok(true));
        assert_eq!(pasted(&focused).as_deref(), Some("for one"));
        assert_eq!(pasted(&other), None);

        // A paste for a pane without focus stays there.
        let route = manager.typing_receivers()[0].0;
        let target = manager.get_by_route_id(route).unwrap().paste_target();
        assert_eq!(manager.deliver_paste(target, "late", true), Ok(true));
        assert_eq!(pasted(&other).as_deref(), Some("late"));
        assert_eq!(pasted(&focused), None);

        drop(focused);
        let target = manager.current().paste_target();
        assert!(manager.deliver_paste(target, "lost", true).is_err());
        assert_eq!(pasted(&other), None);
    }

    #[test]
    fn a_command_approved_for_one_prompt_has_no_copy() {
        let prompt = rio_backend::crosswords::command_actions::WorkflowPrompt {
            generation: 1,
            scope: 1,
            input_revision: 1,
            prompt: 1,
        };
        let approved = PasteRequest::reviewed_workflow_command("ls", prompt).unwrap();
        assert!(approved.for_another_pane().is_none());
        let typed = PasteRequest::new("ls", true).unwrap();
        assert_eq!(typed.for_another_pane().unwrap().text(), "ls");
    }

    #[test]
    fn typing_shows_the_prompt_again_and_lets_go_of_the_selection() {
        use rio_backend::crosswords::pos::{Column, Line, Pos, Side};
        use rio_backend::selection::{Selection, SelectionType};
        let (mut manager, _focused, _other) = two_panes();
        let context = manager.current_mut();
        context.terminal.lock().selection = Some(Selection::new(
            SelectionType::Simple,
            Pos::new(Line(0), Column(0)),
            Side::Left,
        ));
        context.prepare_for_typing();
        assert!(context.received_input);
        assert!(context.terminal.lock().selection.is_none());
        assert!(context.terminal.lock().following_active_cursor());
    }
}
