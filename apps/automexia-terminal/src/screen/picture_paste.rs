//! Insert the path of a pasted picture or a dropped file into a pane.
//!
//! The pane is chosen when the person pastes. Reading, saving and naming the
//! file happen on a worker, and the path is delivered only if that pane still
//! takes input the way it did.

use super::*;
use crate::automexia::paste_image::{self, path_text::Destination, Pane};
use rio_backend::event::{EventListener, RioEvent};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, TryRecvError},
};

pub(super) struct PendingPicturePaste {
    target: context::paste::PasteTarget,
    destination: rio_backend::crosswords::PasteDestination,
    result: Receiver<Result<Option<String>, &'static str>>,
}

fn is_ssh(program: Option<&str>) -> bool {
    program
        .and_then(|program| program.rsplit(['/', '\\']).next())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("ssh") || name.eq_ignore_ascii_case("ssh.exe")
        })
}

/// The WSL launcher, where the system has one.
fn wsl_launcher() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        crate::context::launch_broker::windows_system_directory()
            .map(|directory| directory.join("wsl.exe"))
    }
    #[cfg(not(windows))]
    {
        None
    }
}

impl Screen<'_> {
    /// How the current pane's program reads a path on this computer.
    fn path_pane(&self) -> Pane {
        let current = self.context_manager.current();
        if current.terminal.lock().integration_scope_active()
            || is_ssh(current.launch_descriptor.program())
        {
            return Pane::Remote;
        }
        let content = &current.renderable_content;
        let windows = cfg!(windows);
        if windows
            && (current.launch_descriptor.is_wsl() || content.shell_distro.is_some())
        {
            return Pane::Local(Destination::Wsl {
                distribution: content.shell_distro.clone().or_else(|| {
                    current
                        .launch_descriptor
                        .wsl_distro()
                        .map(ToOwned::to_owned)
                }),
            });
        }
        let shell = content
            .shell_name
            .as_deref()
            .or_else(|| current.launch_descriptor.program());
        Pane::Local(Destination::from_shell(windows, shell))
    }

    /// Insert a dropped file's path, written for the shell in the current pane.
    pub(crate) fn paste_dropped_file(&mut self, file: &Path) {
        match paste_image::dropped_text(file, &self.path_pane()) {
            Some(text) => self.paste(&text, true),
            None => self.report_paste_rejected(),
        }
    }

    /// Decide, before a binding's actions run, whether they may paste a picture.
    pub(super) fn limit_paste_for_binding(&mut self, performable: bool) {
        self.paste_text_only = performable && !paste_image::read::PRESENCE_IS_KNOWN;
    }

    /// The clipboard had no text. Start saving its picture, if it has one.
    /// Returns whether this system already knows that there is a picture.
    pub(super) fn paste_clipboard_picture(
        &mut self,
        target: context::paste::PasteTarget,
        destination: rio_backend::crosswords::PasteDestination,
    ) -> bool {
        if !self.profile_base_config.paste_images || self.paste_text_only {
            return false;
        }
        let Some(source) = paste_image::read::clipboard_picture() else {
            return false;
        };
        if self.picture_paste.is_some() {
            // One picture at a time; the key that asked is still answered.
            return paste_image::read::PRESENCE_IS_KNOWN;
        }
        let pane = self.path_pane();
        let (sender, result) = std::sync::mpsc::channel();
        let (events, window_id) = self.report_target.clone();
        let started = std::thread::Builder::new()
            .name("paste-picture".into())
            .spawn(move || {
                let outcome = paste_image::run(
                    source,
                    &pane,
                    paste_image::store::directory(),
                    std::time::SystemTime::now(),
                    |file, distribution| {
                        paste_image::wsl_guest_path(&wsl_launcher()?, file, distribution)
                    },
                );
                let _ = sender.send(outcome);
                EventListener::send_event(
                    &events,
                    RioEvent::ClipboardPictureSaved,
                    window_id.into(),
                );
            });
        if started.is_err() {
            self.report_picture_failure(paste_image::NOT_SAVED);
            return false;
        }
        self.picture_paste = Some(PendingPicturePaste {
            target,
            destination,
            result,
        });
        paste_image::read::PRESENCE_IS_KNOWN
    }

    /// Paste the saved picture's path, once the worker has it.
    pub(crate) fn finish_picture_paste(&mut self) {
        let Some(pending) = &self.picture_paste else {
            return;
        };
        let outcome = match pending.result.try_recv() {
            Ok(outcome) => outcome,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err(paste_image::NOT_SAVED),
        };
        let Some(pending) = self.picture_paste.take() else {
            return;
        };
        match outcome {
            Ok(Some(text)) => {
                let Some(mut paste) = crate::event::PasteRequest::from_clipboard(text)
                else {
                    return self.report_paste_rejected();
                };
                paste.guard_clipboard_review(pending.destination);
                if self
                    .context_manager
                    .deliver_paste_request(pending.target, paste)
                    .is_err()
                {
                    self.report_paste_rejected();
                }
            }
            Ok(None) => {}
            Err(reason) => self.report_picture_failure(reason),
        }
    }

    fn report_picture_failure(&mut self, reason: &'static str) {
        self.renderer.assistant.set_error(RioError {
            level: RioErrorLevel::Warning,
            report: RioErrorType::PicturePasteFailed(reason),
        });
        self.context_manager.request_render();
    }
}

#[cfg(test)]
mod tests {
    use super::is_ssh;

    #[test]
    fn a_pane_that_runs_ssh_is_on_another_machine() {
        for program in ["ssh", "SSH.EXE", "/usr/bin/ssh", r"C:\Tools\ssh.exe"] {
            assert!(is_ssh(Some(program)), "{program}");
        }
        for program in [Some("ssh-agent"), Some("bash"), None] {
            assert!(!is_ssh(program), "{program:?}");
        }
    }
}
