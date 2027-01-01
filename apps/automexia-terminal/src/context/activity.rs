//! What closing would end: the sessions a close request reaches, and whether
//! any of them is still running something.

use super::{Context, ContextGridItem, ContextManager};
use rio_backend::crosswords::Mode;
use rio_backend::event::EventListener;
use teletypewriter::Foreground;

/// A person's request to close something.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseRequest {
    /// The focused pane-local tab, else its pane, else the window tab.
    PaneOrTab,
    /// The focused pane-local tab, else the window tab.
    Tab,
    /// The pane-local tab, in the focused pane, that holds this session.
    LocalTab(usize),
    /// The focused window tab with all its panes.
    WindowTab,
    /// Every window tab but the focused one.
    OtherTabs,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClosingScope {
    Pane,
    LocalTab,
    WindowTab,
    OtherTabs,
}

/// What a request would close now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Closing {
    pub scope: ClosingScope,
    pub routes: Vec<usize>,
    /// Nothing is left behind, so the window goes with it.
    pub closes_window: bool,
}

/// Work that closing one session would interrupt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    Program(String),
    /// A shell on another machine, or in a container.
    RemoteSession,
    /// The terminal can see that something runs but not what it is.
    Command,
}

/// What the shell and the terminal state say, beside the process table.
#[derive(Clone, Copy, Debug, Default)]
struct Signals {
    remote: bool,
    at_prompt: bool,
    full_screen: bool,
    command: bool,
}

/// `trust_prompt` is false where a shell integration marks its prompt but not
/// the start of a command, so a prompt mark may be stale.
fn judge(foreground: Foreground, signals: Signals, trust_prompt: bool) -> Option<Work> {
    if let Foreground::Program(name) = foreground {
        // A shell drawn by a wrapper, or nested and waiting, is idle.
        let idle_shell = trust_prompt
            && signals.at_prompt
            && !signals.remote
            && teletypewriter::is_shell(&name);
        if !idle_shell {
            return Some(match printable(&name) {
                name if name.is_empty() => Work::Command,
                name => Work::Program(name),
            });
        }
    }
    if signals.remote {
        Some(Work::RemoteSession)
    } else if signals.at_prompt {
        None
    } else if signals.full_screen || signals.command {
        Some(Work::Command)
    } else {
        None
    }
}

/// A process chooses its own name, so bound it and drop what would disturb the
/// card that shows it.
fn printable(name: &str) -> String {
    name.chars()
        .filter(|&character| {
            !character.is_control()
                && !matches!(
                    character,
                    '\u{200b}'..='\u{200f}'
                        | '\u{2028}'..='\u{202e}'
                        | '\u{2066}'..='\u{2069}'
                        | '\u{feff}'
                )
        })
        .take(40)
        .collect()
}

impl<T: EventListener> Context<T> {
    /// The work closing this session would interrupt. This asks the system
    /// about processes, so call it for a close request only.
    pub(crate) fn running_work(&self) -> Option<Work> {
        // A held pane's program has already ended.
        if self.is_app_screen || self.held {
            return None;
        }
        #[cfg(unix)]
        let foreground = teletypewriter::foreground(*self.main_fd, self.shell_pid);
        #[cfg(windows)]
        let foreground = teletypewriter::foreground(self.shell_pid);
        let signals = {
            let terminal = self.terminal.lock();
            Signals {
                remote: terminal.integration_scope_active(),
                at_prompt: terminal.at_shell_prompt(),
                full_screen: terminal.mode().contains(Mode::ALT_SCREEN),
                command: terminal.command_running(),
            }
        };
        // CMD, on Windows, marks prompts but never the start of a command.
        judge(foreground, signals, cfg!(unix))
    }
}

impl<T: EventListener + Clone + Send + 'static> ContextManager<T> {
    /// What `request` would close, or `None` when it closes no session.
    pub fn closing(&self, request: CloseRequest) -> Option<Closing> {
        // Closing a window's last tab closes the window on macOS and does
        // nothing elsewhere.
        self.closing_on(request, cfg!(target_os = "macos"))
    }

    fn closing_on(
        &self,
        request: CloseRequest,
        last_tab_closes_window: bool,
    ) -> Option<Closing> {
        let grid = self.contexts.get(self.current_index)?;
        let item = grid.current_item()?;
        let several_local = item.tab_count() > 1;
        let local = |route| Closing {
            scope: ClosingScope::LocalTab,
            routes: vec![route],
            closes_window: false,
        };
        let window_tab = || {
            let last = self.contexts.len() == 1;
            (!last || last_tab_closes_window).then(|| Closing {
                scope: ClosingScope::WindowTab,
                routes: grid.route_ids(),
                closes_window: last,
            })
        };
        match request {
            CloseRequest::LocalTab(route) => {
                (several_local && item.contains_route(route)).then(|| local(route))
            }
            CloseRequest::PaneOrTab | CloseRequest::Tab if several_local => {
                Some(local(item.val.route_id))
            }
            CloseRequest::PaneOrTab if grid.len() > 1 => Some(Closing {
                scope: ClosingScope::Pane,
                routes: item.route_ids().collect(),
                closes_window: false,
            }),
            CloseRequest::PaneOrTab | CloseRequest::Tab | CloseRequest::WindowTab => {
                window_tab()
            }
            CloseRequest::OtherTabs => (self.contexts.len() > 1).then(|| Closing {
                scope: ClosingScope::OtherTabs,
                routes: self
                    .contexts
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| *index != self.current_index)
                    .flat_map(|(_, grid)| grid.route_ids())
                    .collect(),
                closes_window: false,
            }),
        }
    }

    /// The work in these sessions that closing them would interrupt.
    pub fn running_work(&self, routes: &[usize]) -> Vec<Work> {
        self.contexts
            .iter()
            .flat_map(|grid| grid.contexts().values())
            .flat_map(ContextGridItem::contexts)
            .filter(|context| routes.contains(&context.route_id))
            .filter_map(Context::running_work)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context::create_mock_context;
    use crate::event::VoidListener;
    use crate::layout::ContextDimension;
    use rio_backend::event::WindowId;
    use rio_backend::performer::handler::Processor;

    fn program(name: &str) -> Foreground {
        Foreground::Program(name.to_owned())
    }

    const PROMPT: Signals = Signals {
        remote: false,
        at_prompt: true,
        full_screen: false,
        command: false,
    };

    #[test]
    fn a_shell_at_its_prompt_is_idle() {
        for foreground in [Foreground::Shell, Foreground::Unknown] {
            assert_eq!(judge(foreground.clone(), PROMPT, true), None);
            // A program that left the alternate screen behind does not count.
            let stale = Signals {
                full_screen: true,
                ..PROMPT
            };
            assert_eq!(judge(foreground.clone(), stale, true), None);
            assert_eq!(judge(foreground, Signals::default(), true), None);
        }
    }

    #[test]
    fn a_program_in_the_foreground_is_named() {
        for signals in [Signals::default(), PROMPT] {
            assert_eq!(
                judge(program("vim"), signals, true),
                Some(Work::Program("vim".to_owned()))
            );
        }
        assert_eq!(
            judge(program(""), Signals::default(), true),
            Some(Work::Command)
        );
        assert_eq!(
            judge(program("a\u{1b}[2J\u{202e}b"), Signals::default(), true),
            Some(Work::Program("a[2Jb".to_owned()))
        );
        let long = "x".repeat(400);
        assert_eq!(
            judge(program(&long), Signals::default(), true),
            Some(Work::Program("x".repeat(40)))
        );
    }

    #[test]
    fn a_nested_shell_waiting_at_a_trusted_prompt_is_idle() {
        assert_eq!(judge(program("zsh"), PROMPT, true), None);
        // Without marks, or where marks can be stale, it counts.
        let busy = Some(Work::Program("zsh".to_owned()));
        assert_eq!(judge(program("zsh"), Signals::default(), true), busy);
        assert_eq!(judge(program("zsh"), PROMPT, false), busy);
    }

    fn pane(window: WindowId) -> Context<VoidListener> {
        create_mock_context(VoidListener {}, window, 0, ContextDimension::default())
    }

    fn print(context: &Context<VoidListener>, text: &str) {
        Processor::default().advance(&mut *context.terminal.lock(), text.as_bytes());
    }

    #[test]
    fn a_request_reaches_only_what_it_would_close() {
        use CloseRequest::{LocalTab, OtherTabs, PaneOrTab, Tab, WindowTab};
        let window = WindowId::from(93);
        let mut manager =
            ContextManager::start_with_capacity(4, VoidListener {}, window).unwrap();
        let first = manager.current().route_id;
        for request in [PaneOrTab, Tab, WindowTab, OtherTabs, LocalTab(first)] {
            assert_eq!(manager.closing_on(request, false), None, "{request:?}");
        }
        // On macOS the window closes with its only tab.
        for request in [PaneOrTab, Tab, WindowTab] {
            assert_eq!(
                manager.closing_on(request, true),
                Some(Closing {
                    scope: ClosingScope::WindowTab,
                    routes: vec![first],
                    closes_window: true,
                }),
                "{request:?}"
            );
        }
        for request in [OtherTabs, LocalTab(first)] {
            assert_eq!(manager.closing_on(request, true), None, "{request:?}");
        }

        manager.add_context(true, 0);
        let second = manager.current().route_id;
        let closing = |scope, routes: &[usize]| {
            Some(Closing {
                scope,
                routes: routes.to_vec(),
                closes_window: false,
            })
        };
        for request in [PaneOrTab, Tab, WindowTab] {
            assert_eq!(
                manager.closing(request),
                closing(ClosingScope::WindowTab, &[second])
            );
        }
        assert_eq!(
            manager.closing(OtherTabs),
            closing(ClosingScope::OtherTabs, &[first])
        );

        assert!(manager.current_grid_mut().split_right_core(pane(window)));
        let split = manager.current_grid().current().route_id;
        manager.current_route = split;
        assert_eq!(
            manager.closing(PaneOrTab),
            closing(ClosingScope::Pane, &[split])
        );
        let whole = manager.closing(Tab).unwrap();
        assert_eq!(whole.scope, ClosingScope::WindowTab);
        assert_eq!(whole.routes.len(), 2);

        let local = pane(window);
        let local_route = local.route_id;
        let grid = manager.current_grid_mut();
        let node = grid.current;
        grid.contexts_mut()
            .get_mut(&node)
            .unwrap()
            .push_tab_core(local);
        for request in [PaneOrTab, Tab, LocalTab(local_route)] {
            assert_eq!(
                manager.closing(request),
                closing(ClosingScope::LocalTab, &[local_route])
            );
        }
        assert_eq!(
            manager.closing(LocalTab(split)),
            closing(ClosingScope::LocalTab, &[split])
        );
        assert_eq!(manager.closing(LocalTab(first)), None);
        assert_eq!(manager.closing(WindowTab).unwrap().routes.len(), 3);
    }

    #[test]
    fn only_the_sessions_asked_about_report_their_work() {
        let window = WindowId::from(94);
        let mut manager =
            ContextManager::start_with_capacity(4, VoidListener {}, window).unwrap();
        let first = manager.current().route_id;
        manager.add_context(true, 0);
        let second = manager.current().route_id;
        assert_eq!(manager.running_work(&[first, second]), []);

        print(
            manager.current(),
            "\x1b]133;A;aid=1\x07$ \x1b]133;B\x07make\r\n\x1b]133;C\x07",
        );
        assert_eq!(manager.running_work(&[first]), []);
        assert_eq!(manager.running_work(&[second]), [Work::Command]);

        print(
            manager.current(),
            "\x1b]133;D;0\x07\x1b]133;A;aid=2\x07$ \x1b]133;B\x07",
        );
        assert_eq!(manager.running_work(&[second]), []);
        print(manager.current(), "\x1b[?1049h");
        // A full-screen program without shell marks still counts.
        manager.switch_to_prev();
        print(manager.current(), "\x1b[?1049h");
        assert_eq!(manager.running_work(&[first]), [Work::Command]);
        manager.current_mut().is_app_screen = true;
        assert_eq!(manager.running_work(&[first]), []);
    }

    #[test]
    fn marks_and_screen_stand_in_where_processes_cannot_be_seen() {
        for foreground in [Foreground::Shell, Foreground::Unknown] {
            for signals in [
                Signals {
                    command: true,
                    ..Signals::default()
                },
                Signals {
                    full_screen: true,
                    ..Signals::default()
                },
            ] {
                assert_eq!(
                    judge(foreground.clone(), signals, true),
                    Some(Work::Command)
                );
            }
            let remote = Signals {
                remote: true,
                ..PROMPT
            };
            assert_eq!(judge(foreground, remote, true), Some(Work::RemoteSession));
        }
    }
}
