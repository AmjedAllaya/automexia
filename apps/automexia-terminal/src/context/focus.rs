//! Terminal focus reports (DECSET 1004).

use super::ContextManager;
use rio_backend::crosswords::Mode;
use rio_backend::event::EventListener;

impl<T: EventListener + Clone + std::marker::Send + 'static> ContextManager<T> {
    /// Tell programs that asked for focus reports which pane has the keyboard.
    ///
    /// Call after anything that can move focus: a window focus or blur, or a
    /// pane or tab switch, split, close or restore. It compares the focused
    /// route with the last one reported, so it covers each of them, and it
    /// locks a terminal only when focus has actually moved.
    pub fn sync_terminal_focus(&mut self, window_focused: bool) {
        let focused = self
            .contexts
            .get(self.current_index)
            .filter(|_| window_focused)
            .map(|grid| grid.current().route_id);
        if focused == self.focused_route {
            return;
        }
        if let Some(previous) = std::mem::replace(&mut self.focused_route, focused) {
            self.report_focus(previous, b"\x1b[O");
        }
        if let Some(route_id) = focused {
            self.report_focus(route_id, b"\x1b[I");
            // The user now sees what this pane finished or failed.
            self.refresh_program_status(route_id);
        }
    }

    fn report_focus(&mut self, route_id: usize, report: &'static [u8]) {
        // A closed tab that can still be restored keeps its program running,
        // so it hears that it lost focus. A closed pane's program is gone.
        let parked = self
            .parked_topologies
            .iter_mut()
            .map(|entry| &mut entry.grid);
        let context = self
            .contexts
            .iter_mut()
            .chain(parked)
            .find_map(|grid| grid.get_by_route_id(route_id));
        if let Some(context) = context {
            if context.terminal.lock().mode().contains(Mode::FOCUS_IN_OUT) {
                context.messenger.send_write(report);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{create_mock_context, Context, ContextDimension};
    use super::*;
    use crate::event::{Msg, VoidListener};
    use crate::messenger::Messenger;
    use rio_backend::event::WindowId;
    use rio_backend::performer::handler::Processor;

    const FOCUS_IN: &[u8] = b"\x1b[I";
    const FOCUS_OUT: &[u8] = b"\x1b[O";

    type Manager = ContextManager<VoidListener>;
    type Input = corcovado::channel::Receiver<Msg>;

    fn manager() -> Manager {
        Manager::start_with_capacity(8, VoidListener {}, WindowId::from(71))
            .expect("dead context manager")
    }

    fn enable_reports(context: &Context<VoidListener>) {
        Processor::default().advance(&mut *context.terminal.lock(), b"\x1b[?1004h");
    }

    /// Capture what the pane's program receives.
    fn listen(context: &mut Context<VoidListener>) -> Input {
        let (sender, receiver) = corcovado::channel::channel();
        context.messenger = Messenger::new(sender);
        receiver
    }

    /// Capture the input of a program that asked for focus reports.
    fn watch(context: &mut Context<VoidListener>) -> Input {
        enable_reports(context);
        listen(context)
    }

    fn received(input: &Input) -> Vec<u8> {
        let mut bytes = Vec::new();
        while let Ok(message) = input.try_recv() {
            if let Msg::Input(chunk) = message {
                bytes.extend_from_slice(&chunk);
            }
        }
        bytes
    }

    fn new_context() -> (Context<VoidListener>, Input) {
        let mut context = create_mock_context(
            VoidListener {},
            WindowId::from(71),
            1,
            ContextDimension::default(),
        );
        let input = watch(&mut context);
        (context, input)
    }

    /// Two top-level tabs, the first one focused.
    fn two_tabs() -> (Manager, Input, Input) {
        let mut manager = manager();
        manager.add_context(false, 1);
        let first = watch(manager.contexts[0].current_mut());
        let second = watch(manager.contexts[1].current_mut());
        manager.sync_terminal_focus(true);
        assert_eq!(received(&first), b"");
        assert_eq!(received(&second), b"");
        (manager, first, second)
    }

    #[test]
    fn switching_tabs_moves_focus_between_their_programs() {
        let (mut manager, first, second) = two_tabs();

        manager.set_current(1);
        manager.sync_terminal_focus(true);
        assert_eq!(received(&first), FOCUS_OUT);
        assert_eq!(received(&second), FOCUS_IN);

        // Nothing moved, so nothing is reported again.
        manager.sync_terminal_focus(true);
        assert_eq!(received(&first), b"");
        assert_eq!(received(&second), b"");

        manager.switch_to_next();
        manager.sync_terminal_focus(true);
        assert_eq!(received(&first), FOCUS_IN);
        assert_eq!(received(&second), FOCUS_OUT);
    }

    #[test]
    fn splitting_and_selecting_panes_moves_focus() {
        let mut manager = manager();
        let left = watch(manager.current_mut());
        let (context, right) = new_context();

        assert!(manager.current_grid_mut().split_right_core(context));
        manager.select_route_from_current_grid();
        manager.sync_terminal_focus(true);
        assert_eq!(received(&left), FOCUS_OUT);
        assert_eq!(received(&right), FOCUS_IN);

        manager.select_prev_split();
        manager.sync_terminal_focus(true);
        assert_eq!(received(&right), FOCUS_OUT);
        assert_eq!(received(&left), FOCUS_IN);

        manager.select_next_split();
        manager.sync_terminal_focus(true);
        assert_eq!(received(&left), FOCUS_OUT);
        assert_eq!(received(&right), FOCUS_IN);
    }

    #[test]
    fn a_new_pane_tab_takes_focus_from_the_one_it_covers() {
        let mut manager = manager();
        let first = watch(manager.current_mut());
        let (context, second) = new_context();

        manager
            .current_grid_mut()
            .current_item_mut()
            .expect("focused pane")
            .push_tab_core(context);
        manager.select_route_from_current_grid();
        manager.sync_terminal_focus(true);

        assert_eq!(received(&first), FOCUS_OUT);
        assert_eq!(received(&second), FOCUS_IN);
    }

    #[test]
    fn closing_a_tab_with_undo_and_restoring_it_moves_focus() {
        let (mut manager, first, second) = two_tabs();
        manager.set_current(1);
        manager.sync_terminal_focus(true);
        received(&first);
        received(&second);

        // The closed tab's program keeps running until the undo window ends.
        assert!(manager.test_park_current_topology());
        manager.sync_terminal_focus(true);
        assert_eq!(received(&second), FOCUS_OUT);
        assert_eq!(received(&first), FOCUS_IN);

        assert!(manager.test_undo_topology());
        manager.sync_terminal_focus(true);
        assert_eq!(received(&first), FOCUS_OUT);
        assert_eq!(received(&second), FOCUS_IN);
    }

    #[test]
    fn a_closed_program_hears_nothing_and_the_survivor_gets_focus() {
        let (mut manager, first, second) = two_tabs();
        manager.set_current(1);
        manager.sync_terminal_focus(true);
        received(&first);
        received(&second);

        let closed = manager.current_route();
        assert!(manager.test_park_current_topology());
        assert!(manager.close_parked_route(closed));
        manager.sync_terminal_focus(true);

        assert_eq!(received(&second), b"");
        assert_eq!(received(&first), FOCUS_IN);
    }

    #[test]
    fn window_blur_and_focus_report_to_the_focused_pane_only() {
        let (mut manager, first, second) = two_tabs();

        manager.sync_terminal_focus(false);
        assert_eq!(received(&first), FOCUS_OUT);
        manager.sync_terminal_focus(false);
        assert_eq!(received(&first), b"");

        // No program has focus while the window does not.
        manager.set_current(1);
        manager.sync_terminal_focus(false);
        assert_eq!(received(&first), b"");
        assert_eq!(received(&second), b"");

        manager.sync_terminal_focus(true);
        assert_eq!(received(&first), b"");
        assert_eq!(received(&second), FOCUS_IN);
    }

    #[test]
    fn only_programs_that_asked_are_told() {
        let mut manager = manager();
        manager.add_context(false, 1);
        let quiet = listen(manager.contexts[0].current_mut());
        let asked = watch(manager.contexts[1].current_mut());

        manager.set_current(1);
        manager.sync_terminal_focus(true);
        assert_eq!(received(&quiet), b"");
        assert_eq!(received(&asked), FOCUS_IN);

        // Asking while unfocused still gets the next change.
        enable_reports(manager.contexts[0].current());
        manager.set_current(0);
        manager.sync_terminal_focus(true);
        assert_eq!(received(&quiet), FOCUS_IN);
        assert_eq!(received(&asked), FOCUS_OUT);
    }
}
