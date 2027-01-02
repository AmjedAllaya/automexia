//! Asking to be the default terminal, changing that choice, and running the
//! files that macOS then opens with Automexia (ADR 0133 and 0134). Reading and
//! writing the choice stays off the window thread.

use std::collections::VecDeque;

use rio_backend::event::WindowId;

use super::{Application, RioEvent, RioEventType};
use crate::automexia::default_terminal::{self, Action, Standing};
use crate::renderer::confirm_quit::{RunFile, TerminalAnswer};
use crate::router::routes::RoutePath;
use crate::router::{Route, Router};

/// Where the one question of this start stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asking {
    /// This start never asks, or the question is over.
    Done,
    /// Waiting for a window that the question would not interrupt.
    Waiting,
    /// A worker is looking whether to ask.
    Checking,
    /// To be shown.
    Ready,
}

pub(super) struct DefaultTerminal {
    asking: Asking,
    /// Files that were opened and wait for their question.
    files: VecDeque<RunFile>,
}

/// Opened files waiting beyond this many are dropped, so that a folder full of
/// them cannot queue questions without end.
#[cfg(target_os = "macos")]
const MOST_FILES: usize = 8;

impl DefaultTerminal {
    /// `apart` is a window that leaves the ordinary session's services alone.
    pub(super) fn new(apart: bool) -> Self {
        Self {
            asking: if apart { Asking::Done } else { Asking::Waiting },
            files: VecDeque::new(),
        }
    }
}

/// The window that a question would not interrupt: the one in use, showing a
/// terminal that nothing covers and that nothing was typed into.
fn quiet_window<'a, 'r>(router: &'r mut Router<'a>) -> Option<&'r mut Route<'a>> {
    let quake = router.quake_window_id;
    let id = router.get_focused_route().or_else(|| {
        // Not every window system reports focus at once.
        (router.routes.len() == 1)
            .then(|| router.routes.keys().next().copied())
            .flatten()
    })?;
    if Some(id) == quake {
        return None;
    }
    router.routes.get_mut(&id).filter(|route| {
        route.path == RoutePath::Terminal
            && !route.window.screen.renderer.confirm_quit.is_active()
            && route.window.screen.is_quiet()
    })
}

fn any_question(router: &Router) -> bool {
    router
        .routes
        .values()
        .any(|route| route.window.screen.renderer.confirm_quit.is_question())
}

/// Whether the person has already typed somewhere, after which it is too late to
/// ask without interrupting.
fn typed(router: &Router) -> bool {
    router
        .routes
        .values()
        .any(|route| route.window.screen.context_manager.current().received_input)
}

/// Run `task` on a thread of its own; say nothing if there is none to spare.
fn in_background(task: impl FnOnce() + Send + 'static) -> bool {
    std::thread::Builder::new()
        .name("default-terminal".into())
        .spawn(task)
        .inspect_err(|error| {
            tracing::warn!("could not look after the default terminal: {error}");
        })
        .is_ok()
}

/// A moved or updated copy keeps the person's default terminal working.
#[cfg(windows)]
pub(super) fn repair_moved_copy() {
    in_background(default_terminal::repair);
}

impl Application<'_> {
    /// This start was made to run one program, so it does not ask.
    pub(crate) fn do_not_ask_about_default_terminal(&mut self) {
        self.default_terminal.asking = Asking::Done;
    }

    pub(super) fn change_default_terminal(&mut self, set: bool, window: WindowId) {
        let action = if set { Action::Enable } else { Action::Disable };
        let proxy = self.event_proxy.clone();
        let started = in_background(move || {
            let message = default_terminal::perform(action)
                .unwrap_or_else(|error| error.to_string());
            proxy.send_event(RioEventType::Rio(RioEvent::Notice(message)), window);
        });
        if !started {
            super::updates::banner_in(
                &mut self.router,
                window,
                "The default terminal could not be changed.",
            );
        }
    }

    /// A worker looked whether to ask.
    pub(super) fn default_terminal_question(&mut self, ask: bool) {
        if self.default_terminal.asking == Asking::Checking {
            self.default_terminal.asking = if ask { Asking::Ready } else { Asking::Done };
        }
    }

    /// Ask to run `file` once a window can take the question.
    #[cfg(target_os = "macos")]
    pub(super) fn ask_to_run(&mut self, file: RunFile) {
        if self.default_terminal.files.len() < MOST_FILES {
            self.default_terminal.files.push_back(file);
        }
    }

    /// Called whenever the loop is about to wait.
    pub(super) fn finish_default_terminal(&mut self) {
        let mut answer = None;
        let mut run = None;
        for (id, route) in &mut self.router.routes {
            let card = &mut route.window.screen.renderer.confirm_quit;
            if let Some(taken) = card.take_default_terminal_answer() {
                answer = Some((*id, taken));
            }
            if run.is_none() {
                run = card.take_run_answer().map(|file| (*id, file));
            }
        }
        match answer {
            Some((window, TerminalAnswer::Set)) => {
                self.change_default_terminal(true, window)
            }
            Some((_, TerminalAnswer::Later)) => {
                in_background(default_terminal::ask_later);
            }
            Some((_, TerminalAnswer::Never)) => {
                in_background(default_terminal::stop_asking);
            }
            None => {}
        }
        if let Some((window, file)) = run {
            self.run_opened_file(window, &file);
        }

        if !self.recovery.settled() {
            return;
        }
        if !self.default_terminal.files.is_empty() && !any_question(&self.router) {
            if let Some(route) = super::updates::free_window(&mut self.router) {
                if let Some(file) = self.default_terminal.files.pop_front() {
                    route
                        .window
                        .screen
                        .renderer
                        .confirm_quit
                        .show_run_question(file);
                    route.request_overlay_redraw();
                }
            }
        }

        // One question at a time, and one that follows another, or typing,
        // waits for the next start.
        match self.default_terminal.asking {
            Asking::Waiting | Asking::Ready
                if any_question(&self.router) || typed(&self.router) =>
            {
                self.default_terminal.asking = Asking::Done;
            }
            Asking::Waiting => {
                if let Some(route) = quiet_window(&mut self.router) {
                    let window = route.window.winit_window.id().into();
                    let proxy = self.event_proxy.clone();
                    self.default_terminal.asking = Asking::Checking;
                    let started = in_background(move || {
                        // Taking the turn notes that the question was shown.
                        let ask =
                            matches!(default_terminal::standing(), Ok(Standing::Other))
                                && default_terminal::claim_question();
                        proxy.send_event(
                            RioEventType::Rio(RioEvent::DefaultTerminalQuestion(ask)),
                            window,
                        );
                    });
                    if !started {
                        self.default_terminal.asking = Asking::Done;
                    }
                }
            }
            Asking::Ready => {
                if let Some(route) = quiet_window(&mut self.router) {
                    route
                        .window
                        .screen
                        .renderer
                        .confirm_quit
                        .show_default_terminal_question();
                    route.request_overlay_redraw();
                    self.default_terminal.asking = Asking::Done;
                }
            }
            Asking::Checking | Asking::Done => {}
        }
    }

    /// Run a file that was opened, in a new tab of its folder.
    fn run_opened_file(&mut self, window: WindowId, file: &RunFile) {
        let Some(config) = run_config(&self.config, file) else {
            super::updates::banner_in(
                &mut self.router,
                window,
                "This file cannot be run.",
            );
            return;
        };
        if let Some(route) = self.router.routes.get_mut(&window) {
            if !route.window.screen.create_profile_tab(&config) {
                super::updates::banner_in(
                    &mut self.router,
                    window,
                    "Close a tab to run this file.",
                );
                return;
            }
            route.request_redraw();
        }
    }
}

/// The file that an opened link asks to run: a program, or a script that
/// macOS runs when it is opened. Anything else is opened as before.
#[cfg(any(target_os = "macos", all(test, unix)))]
pub(super) fn run_request(url: &str) -> Option<RunFile> {
    use std::os::unix::fs::PermissionsExt as _;

    let path = url::Url::parse(url).ok()?.to_file_path().ok()?;
    // A hidden character in the name would make the question show something
    // other than what runs.
    if path.to_str()?.chars().any(char::is_control) {
        return None;
    }
    let data = std::fs::metadata(&path).ok()?;
    let script = path.extension().is_some_and(|extension| {
        extension.eq_ignore_ascii_case("command")
            || extension.eq_ignore_ascii_case("tool")
    });
    let runs = data.is_file() && (script || data.permissions().mode() & 0o111 != 0);
    runs.then(|| RunFile {
        downloaded: downloaded(&path),
        path,
    })
}

/// Whether macOS still marks the file as downloaded.
#[cfg(target_os = "macos")]
fn downloaded(path: &std::path::Path) -> bool {
    use std::os::unix::ffi::OsStrExt as _;

    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return false;
    };
    // SAFETY: both strings end in a zero and live for the call, and a null
    // buffer of length zero only asks whether the attribute is there.
    let length = unsafe {
        libc::getxattr(
            path.as_ptr(),
            c"com.apple.quarantine".as_ptr(),
            std::ptr::null_mut(),
            0,
            0,
            0,
        )
    };
    length >= 0
}

#[cfg(all(test, unix, not(target_os = "macos")))]
fn downloaded(_: &std::path::Path) -> bool {
    false
}

/// The settings of the tab that runs `file`: a login shell, so that the script
/// finds the same programs as in any terminal, that stays open afterwards.
///
/// The path is an argument of its own and is never read as shell text.
fn run_config(
    config: &rio_backend::config::Config,
    file: &RunFile,
) -> Option<rio_backend::config::Config> {
    let path = file.path.to_str()?;
    let folder = file.path.parent()?.to_str()?;
    let personal = config
        .shell
        .program
        .clone()
        .or_else(|| std::env::var("SHELL").ok())
        .filter(|shell| !shell.is_empty())
        .unwrap_or_else(|| "/bin/zsh".into());
    // Another kind of shell reads the words after its command differently.
    let name = personal.rsplit('/').next().unwrap_or_default();
    let runner = if matches!(name, "zsh" | "bash" | "sh" | "ksh" | "dash") {
        personal.clone()
    } else {
        "/bin/zsh".into()
    };
    let mut config = config.clone();
    config.shell = rio_backend::config::Shell {
        program: Some(runner),
        args: ["-l", "-i", "-c", r#""$0"; exec "$1" -l"#, path, &personal]
            .map(str::to_owned)
            .to_vec(),
    };
    config.working_dir = Some(folder.to_owned());
    Some(config)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_opened_file_is_an_argument_and_not_shell_text() {
        let file = RunFile {
            path: "/tmp/a b/$(touch x); 'y'.command".into(),
            downloaded: false,
        };
        let mut config = rio_backend::config::Config::default();
        config.shell.program = Some("/usr/local/bin/fish".into());
        let run = run_config(&config, &file).unwrap();
        assert_eq!(run.shell.program.as_deref(), Some("/bin/zsh"));
        assert_eq!(
            run.shell.args,
            [
                "-l",
                "-i",
                "-c",
                r#""$0"; exec "$1" -l"#,
                "/tmp/a b/$(touch x); 'y'.command",
                // The tab stays open in the person's own shell.
                "/usr/local/bin/fish",
            ]
        );
        assert_eq!(run.working_dir.as_deref(), Some("/tmp/a b"));

        config.shell.program = Some("/bin/bash".into());
        let run = run_config(&config, &file).unwrap();
        assert_eq!(run.shell.program.as_deref(), Some("/bin/bash"));
    }

    #[cfg(unix)]
    #[test]
    fn only_a_program_or_a_command_script_is_asked_about() {
        use std::os::unix::fs::PermissionsExt as _;

        let root = tempfile::tempdir().unwrap();
        let make = |name: &str, mode: u32| {
            let path = root.path().join(name);
            std::fs::write(&path, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))
                .unwrap();
            url::Url::from_file_path(path).unwrap().to_string()
        };
        for (name, mode, runs) in [
            ("tool", 0o755, true),
            ("setup.command", 0o644, true),
            ("build.tool", 0o644, true),
            ("notes.txt", 0o644, false),
            ("script.sh", 0o644, false),
            ("bad\nname.command", 0o755, false),
        ] {
            let url = make(name, mode);
            assert_eq!(run_request(&url).is_some(), runs, "{name:?}");
        }
        let folder = url::Url::from_directory_path(root.path()).unwrap();
        assert_eq!(run_request(folder.as_str()), None);
        assert_eq!(run_request("https://example.com/a.command"), None);
        assert_eq!(run_request("automexia://open"), None);
    }

    #[test]
    fn a_start_apart_never_asks() {
        assert_eq!(DefaultTerminal::new(true).asking, Asking::Done);
        assert_eq!(DefaultTerminal::new(false).asking, Asking::Waiting);
    }
}
