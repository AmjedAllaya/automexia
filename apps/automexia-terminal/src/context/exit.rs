//! A program that fails before anything was typed into it, such as a WSL
//! distribution that cannot start, would take its error message with it when
//! its pane closes. Such a pane stays open instead, until it is dismissed.

use super::ContextManager;
use crate::event::RioEvent;
use rio_backend::crosswords::ResizePolicy;
use rio_backend::event::{EventListener, TerminalDamage};
use rio_backend::performer::handler::Processor;

/// Why a program failed, or `None` when it ended well. `status` is the raw
/// wait status on Unix and the exit code on Windows.
fn failure(status: i32) -> Option<String> {
    #[cfg(unix)]
    let status = {
        use std::os::unix::process::ExitStatusExt;
        let status = std::process::ExitStatus::from_raw(status);
        let Some(code) = status.code() else {
            let signal = status.signal().unwrap_or_default();
            return Some(format!("was stopped by signal {signal}"));
        };
        code
    };
    match status {
        0 => None,
        // Windows reports crashes as large values that read best in hexadecimal.
        code if code < 0 => Some(format!("ended with exit code 0x{code:08X}")),
        code => Some(format!("ended with exit code {code}")),
    }
}

impl<T: EventListener + Clone + Send + 'static> ContextManager<T> {
    /// Hold the pane of a program that failed before any input and say how to
    /// close it. Every other exit closes the pane as before.
    pub(crate) fn hold_failed_exit(&mut self, route_id: usize, status: Option<i32>) {
        let Some(reason) = status.and_then(failure) else {
            return;
        };
        // Only panes of open tabs: a closed tab kept for reopening stays closed.
        let Some(context) = self
            .contexts
            .iter_mut()
            .find_map(|grid| grid.get_by_route_id(route_id))
        else {
            return;
        };
        // A failed installation closes, and its own dialog reports it. A program
        // that Windows handed over closes too, as its console window would:
        // one that fails in the background must not leave a window behind.
        if context.handed_over
            || context.received_input
            || context.launch_descriptor.is_wsl_setup_install()
        {
            return;
        }
        context.held = true;
        // The process is gone. Forget it, so that nothing signals or inspects
        // whatever takes over its numbers while the pane stays open.
        context.shell_pid = 0;
        #[cfg(not(target_os = "windows"))]
        {
            context.main_fd = std::sync::Arc::new(-1);
        }
        let mut terminal = context.terminal.lock();
        // Nothing is left to repaint a resized pane.
        terminal.set_resize_policy(ResizePolicy::Reflow);
        let notice = format!(
            "\r\n\x1b[0m[The program {reason}. Press Enter to close this pane.]\r\n"
        );
        Processor::default().advance(&mut *terminal, notice.as_bytes());
        drop(terminal);
        context
            .renderable_content
            .pending_update
            .set_terminal_damage(TerminalDamage::Full);
    }

    /// Close the focused pane if it is held, the way an exited program's pane
    /// closes. Says whether it was held.
    pub(crate) fn dismiss_held(&mut self) -> bool {
        let context = self.current_mut();
        if !std::mem::take(&mut context.held) {
            return false;
        }
        let route = context.route_id;
        self.event_proxy
            .send_event(RioEvent::CloseTerminal(route), self.window_id);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::paste::PasteError;
    use crate::event::VoidListener;
    use rio_backend::crosswords::CrosswordsSize;
    use rio_backend::event::WindowId;

    fn manager() -> ContextManager<VoidListener> {
        let manager =
            ContextManager::start_with_capacity(1, VoidListener {}, WindowId::from(0))
                .unwrap();
        // Wide enough to hold the notice on one row.
        let size = CrosswordsSize::new(120, 10);
        manager.current().terminal.lock().resize(size);
        manager
    }

    /// The raw status of a program that exited with `code`.
    fn exited(code: i32) -> Option<i32> {
        Some(if cfg!(unix) { code << 8 } else { code })
    }

    fn screen(manager: &ContextManager<VoidListener>) -> String {
        let terminal = manager.current().terminal.lock();
        let rows = terminal.visible_rows();
        rows.iter()
            .flat_map(|row| row.inner.iter().map(|square| square.c()))
            .collect()
    }

    #[test]
    fn a_failure_before_any_input_holds_the_pane_until_dismissed() {
        let mut manager = manager();
        let route = manager.current().route_id;
        manager.hold_failed_exit(route, exited(7));
        assert!(manager.current().held);
        assert_eq!(manager.current().shell_pid, 0);
        assert!(screen(&manager).contains("ended with exit code 7. Press Enter"));
        assert!(manager.running_work(&[route]).is_empty());
        let target = manager.current().paste_target();
        assert_eq!(
            manager.deliver_paste(target, "ignored", true),
            Err(PasteError::Closed)
        );
        assert!(manager.dismiss_held());
        assert!(!manager.current().held);
        assert!(!manager.dismiss_held());
    }

    #[test]
    fn a_clean_exit_or_an_exit_after_input_closes_as_before() {
        let mut manager = manager();
        let route = manager.current().route_id;
        manager.hold_failed_exit(route, exited(0));
        manager.hold_failed_exit(route, None);
        manager.hold_failed_exit(route + 1_000, exited(1));
        assert!(!manager.current().held);
        manager.current_mut().received_input = true;
        manager.hold_failed_exit(route, exited(1));
        assert!(!manager.current().held);
        assert!(!screen(&manager).contains("Press Enter"));
    }

    #[test]
    fn a_handed_over_program_closes_even_when_it_fails() {
        let mut manager = manager();
        let route = manager.current().route_id;
        manager.current_mut().handed_over = true;
        manager.hold_failed_exit(route, exited(1));
        assert!(!manager.current().held);
        assert!(!screen(&manager).contains("Press Enter"));
    }

    #[test]
    fn a_status_reads_as_a_person_would_say_it() {
        assert_eq!(failure(exited(0).unwrap()), None);
        assert_eq!(
            failure(exited(3).unwrap()).unwrap(),
            "ended with exit code 3"
        );
        #[cfg(windows)]
        assert_eq!(
            failure(-1_073_741_502).unwrap(),
            "ended with exit code 0xC0000142"
        );
        #[cfg(unix)]
        assert_eq!(failure(9).unwrap(), "was stopped by signal 9");
    }
}
