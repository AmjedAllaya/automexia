//! Activating a `file:line` link. `automexia::file_link` decides what may be
//! opened and how; this supplies the pane's context and starts the editor.

use super::Screen;
use crate::automexia::file_link::{self, Action, Location};
use rio_backend::error::{RioError, RioErrorLevel, RioErrorType};
use rio_backend::event::{EventListener, RioEvent};

fn warning(reason: &'static str) -> RioError {
    RioError {
        level: RioErrorLevel::Warning,
        report: RioErrorType::FileLinkNotOpened(reason),
    }
}

impl Screen<'_> {
    pub(super) fn open_file_link(&mut self, location: &Location<'_>) {
        if let Err(reason) = self.try_open_file_link(location) {
            self.renderer.assistant.set_error(warning(reason));
            self.context_manager.request_render();
        }
    }

    fn try_open_file_link(
        &mut self,
        location: &Location<'_>,
    ) -> Result<(), &'static str> {
        let current = self.context_manager.current();
        let (cwd, remote) = {
            let terminal = current.terminal.lock();
            (
                terminal.current_directory.clone(),
                terminal.integration_scope_active(),
            )
        };
        // A remote shell's files are not on this computer.
        if remote {
            return Err(file_link::REMOTE);
        }
        // The terminal lock is released before anything reads the filesystem.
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
        let target =
            file_link::resolve(location, cwd.as_deref(), distribution.as_deref())
                .ok_or(file_link::NOT_FOUND)?;
        let action = file_link::action(
            &target,
            self.profile_base_config.hints.open_file.as_ref(),
            &rio_backend::config::config_dir_path(),
        )?;
        match action {
            // The user turned file opening off.
            None => Ok(()),
            Some(Action::Url(url)) => {
                let (events, window_id) = self.report_target.clone();
                file_link::open_url(&url, move || {
                    EventListener::send_event(
                        &events,
                        RioEvent::ReportToAssistant(warning(file_link::LAUNCH_FAILED)),
                        window_id.into(),
                    );
                })
                .map_err(|_| file_link::LAUNCH_FAILED)
            }
            Some(Action::Run {
                program,
                args,
                split: false,
            }) => {
                #[cfg(unix)]
                let launched = teletypewriter::spawn_daemon(
                    &program,
                    &args,
                    *current.main_fd,
                    current.shell_pid,
                );
                #[cfg(windows)]
                let launched = teletypewriter::spawn_daemon(&program, &args);
                launched.map_err(|_| file_link::LAUNCH_FAILED)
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
                if let Some(directory) = file_link::local_directory(cwd.as_deref()) {
                    config.working_dir = Some(directory);
                }
                let panes = self.context_manager.current_grid_len();
                self.split_right_with_config(config);
                if self.context_manager.current_grid_len() > panes {
                    Ok(())
                } else {
                    Err(file_link::LAUNCH_FAILED)
                }
            }
        }
    }
}
