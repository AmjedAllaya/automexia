//! Activating a link with the `Open` action. `automexia::file_link` decides what
//! may be opened and how; this supplies the pane's context and starts it.

use super::{remote_hint_can_open, Screen};
use crate::automexia::file_link::{self, Action, Local, Location, Target};
use rio_backend::error::{RioError, RioErrorLevel, RioErrorType};
use rio_backend::event::{EventListener, RioEvent};
use std::path::{Path, PathBuf};

/// Where the pane that printed a link is.
pub(super) struct Pane {
    pub(super) cwd: Option<PathBuf>,
    pub(super) distribution: Option<String>,
}

fn warning(reason: &'static str) -> RioError {
    RioError {
        level: RioErrorLevel::Warning,
        report: RioErrorType::FileLinkNotOpened(reason),
    }
}

impl Screen<'_> {
    pub(super) fn open_link(&mut self, link: &str) {
        if let Err(reason) = self.try_open_link(link) {
            self.renderer.assistant.set_error(warning(reason));
            self.context_manager.request_render();
        }
    }

    fn try_open_link(&mut self, link: &str) -> Result<(), &'static str> {
        if let Some(location) = file_link::parse(link) {
            return self.open_position(&location);
        }
        if file_link::is_web_link(link) {
            // A remote shell may only name web addresses.
            if !self.pane_is_remote() || remote_hint_can_open(link) {
                self.open_with_default_handler(link);
            }
            return Ok(());
        }
        let pane = self.local_pane()?;
        let cwd = pane.cwd.as_deref();
        match file_link::locate(link, cwd, pane.distribution.as_deref())
            .ok_or(file_link::NOT_FOUND)?
        {
            Local::Folder(path) => {
                file_link::show_folder(&path).map_err(|_| file_link::FOLDER_FAILED)
            }
            Local::Document(path) => {
                self.open_with_default_handler(&path);
                Ok(())
            }
            Local::File(target) => {
                if self.open_in_editor(&target, cwd)? {
                    return Ok(());
                }
                // Opening in an editor is turned off: show where the file is.
                let folder = Path::new(&target.path).parent().and_then(Path::to_str);
                file_link::show_folder(folder.ok_or(file_link::FOLDER_FAILED)?)
                    .map_err(|_| file_link::FOLDER_FAILED)
            }
        }
    }

    fn open_position(&mut self, location: &Location<'_>) -> Result<(), &'static str> {
        let pane = self.local_pane()?;
        let cwd = pane.cwd.as_deref();
        let target = file_link::resolve(location, cwd, pane.distribution.as_deref())
            .ok_or(file_link::NOT_FOUND)?;
        // Nothing happens when the user turned file opening off.
        self.open_in_editor(&target, cwd).map(|_| ())
    }

    fn pane_is_remote(&self) -> bool {
        self.context_manager
            .current()
            .terminal
            .lock()
            .integration_scope_active()
    }

    pub(super) fn local_pane(&self) -> Result<Pane, &'static str> {
        // A remote shell's files are not on this computer.
        if self.pane_is_remote() {
            return Err(file_link::REMOTE);
        }
        let current = self.context_manager.current();
        // The terminal lock is released before anything reads the filesystem.
        let cwd = current.terminal.lock().current_directory.clone();
        let cwd = cwd.or_else(|| current.renderable_content.current_directory.clone());
        #[cfg(unix)]
        let cwd = cwd.or_else(|| {
            teletypewriter::foreground_process_path(*current.main_fd, current.shell_pid)
                .ok()
        });
        let cwd = cwd.or_else(|| {
            current
                .launch_descriptor
                .starting_directory()
                .map(Into::into)
        });
        let distribution =
            current.renderable_content.shell_distro.clone().or_else(|| {
                current
                    .launch_descriptor
                    .wsl_distro()
                    .map(ToOwned::to_owned)
            });
        Ok(Pane { cwd, distribution })
    }

    /// `false` when the user turned opening files in an editor off.
    fn open_in_editor(
        &mut self,
        target: &Target,
        cwd: Option<&Path>,
    ) -> Result<bool, &'static str> {
        let action = file_link::action(
            target,
            self.profile_base_config.hints.open_file.as_ref(),
            &rio_backend::config::config_dir_path(),
        )?;
        match action {
            None => return Ok(false),
            Some(Action::Url(url)) => {
                let (events, window_id) = self.report_target.clone();
                file_link::open_url(&url, move || {
                    EventListener::send_event(
                        &events,
                        RioEvent::ReportToAssistant(warning(file_link::LAUNCH_FAILED)),
                        window_id.into(),
                    );
                })
                .map_err(|_| file_link::LAUNCH_FAILED)?;
            }
            Some(Action::Run {
                program,
                args,
                split: false,
            }) => {
                #[cfg(unix)]
                let launched = {
                    let current = self.context_manager.current();
                    teletypewriter::spawn_daemon(
                        &program,
                        &args,
                        *current.main_fd,
                        current.shell_pid,
                    )
                };
                #[cfg(windows)]
                let launched = teletypewriter::spawn_daemon(&program, &args);
                launched.map_err(|_| file_link::LAUNCH_FAILED)?;
            }
            Some(Action::Run {
                program,
                args,
                split: true,
            }) => {
                let mut config = self.profile_base_config.clone();
                config.shell = rio_backend::config::Shell {
                    program: Some(program),
                    args,
                };
                if let Some(directory) = file_link::local_directory(cwd) {
                    config.working_dir = Some(directory);
                }
                let panes = self.context_manager.current_grid_len();
                self.split_right_with_config(config);
                if self.context_manager.current_grid_len() <= panes {
                    return Err(file_link::LAUNCH_FAILED);
                }
            }
        }
        Ok(true)
    }
}
