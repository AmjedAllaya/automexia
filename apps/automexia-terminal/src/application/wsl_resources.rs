//! The Settings rows for WSL resources: one off-thread reading or change of
//! WSL at a time, and the rows built from its last answer.

use super::*;
use crate::automexia::wsl_resources::after_close::AfterClose;
use crate::automexia::wsl_resources::{Snapshot, Unsupported};
use crate::settings_wsl::Request;
use automexia_ui_model::settings::{Catalog, SettingsError};

pub(super) struct WslResources {
    snapshot: Snapshot,
    /// The Low memory size the person picked, in gigabytes. It reaches
    /// `.wslconfig` only when they apply the profile.
    limit_gib: Option<u64>,
    #[cfg(windows)]
    worker: worker::Worker,
}

impl WslResources {
    pub(super) fn new(proxy: EventProxy) -> Self {
        #[cfg(not(windows))]
        let _ = proxy;
        Self {
            snapshot: if cfg!(windows) {
                Snapshot::Checking
            } else {
                Snapshot::Unsupported(Unsupported::NotWindows)
            },
            limit_gib: None,
            #[cfg(windows)]
            worker: worker::Worker::new(proxy),
        }
    }

    #[cfg(windows)]
    pub(super) fn request_shutdown(&self) {
        self.worker.request_shutdown();
    }

    #[cfg(windows)]
    pub(super) fn finish_shutdown(&self) -> bool {
        self.worker.finish_shutdown()
    }
}

impl Application<'_> {
    /// The full Settings catalogue with the WSL rows. They never keep Settings
    /// from opening: a catalogue they do not fit in is shown without them.
    pub(super) fn with_wsl_rows(
        &self,
        catalog: Result<Catalog, SettingsError>,
    ) -> Result<Catalog, SettingsError> {
        let catalog = catalog?;
        let warm = crate::settings_wsl::Warm {
            keep_warm: self.config.wsl.keep_warm,
            configured: self.config.wsl.keep_warm_after_close_minutes,
            #[cfg(windows)]
            chosen: crate::automexia::wsl::keep_warm::after_close_choice(),
            #[cfg(not(windows))]
            chosen: None,
        };
        let Ok(rows) = crate::settings_wsl::rows(
            &self.wsl_resources.snapshot,
            &warm,
            self.wsl_resources.limit_gib,
        ) else {
            return Ok(catalog);
        };
        let mut entries = catalog.entries().to_vec();
        entries.extend(rows);
        entries.sort_by_key(|row| row.section.order());
        Catalog::new(catalog.revision(), entries).or(Ok(catalog))
    }

    /// Read WSL again. The rows update when the answer arrives.
    pub(super) fn check_wsl_resources(
        &mut self,
        window_id: rio_backend::event::WindowId,
    ) {
        #[cfg(windows)]
        self.wsl_resources
            .worker
            .submit(window_id, worker::Action::Check);
        #[cfg(not(windows))]
        let _ = window_id;
    }

    /// Choose how long keep-warm holds WSL after closing, or follow the
    /// configuration with None.
    pub(super) fn choose_wsl_after_close(
        &mut self,
        revision: u64,
        choice: Option<AfterClose>,
    ) {
        if revision == self.settings_revision {
            #[cfg(windows)]
            crate::automexia::wsl::keep_warm::choose_after_close(choice);
            #[cfg(not(windows))]
            let _ = choice;
        }
        self.refresh_settings_catalogs();
    }

    /// Pick the Low memory size, or go back to the suggestion with None.
    pub(super) fn choose_wsl_limit(&mut self, revision: u64, gib: Option<u64>) {
        if revision == self.settings_revision {
            self.wsl_resources.limit_gib = gib;
        }
        self.refresh_settings_catalogs();
    }

    /// An activated WSL row. A change was already confirmed in Settings.
    pub(super) fn activate_wsl_resources(
        &mut self,
        window_id: rio_backend::event::WindowId,
        revision: u64,
        request: Request,
    ) {
        if revision != self.settings_revision {
            self.refresh_settings_catalogs();
            return;
        }
        #[cfg(windows)]
        let status = self.submit_wsl_request(window_id, request);
        #[cfg(not(windows))]
        let status = {
            let _ = request;
            "WSL is only available on Windows."
        };
        self.set_wsl_status(window_id, status);
    }

    #[cfg(windows)]
    fn submit_wsl_request(
        &mut self,
        window_id: rio_backend::event::WindowId,
        request: Request,
    ) -> &'static str {
        use crate::automexia::wsl_resources::ConfigState;
        let action = if request == Request::Check {
            worker::Action::Check
        } else {
            let Snapshot::Ready(ready) = &self.wsl_resources.snapshot else {
                return "WSL is not ready. Check it again.";
            };
            let ConfigState::Loaded { exists, file } = &ready.config else {
                return "Automexia cannot edit this .wslconfig.";
            };
            let shown = exists.then(|| file.encode());
            match request {
                Request::Apply(profile) => worker::Action::Apply {
                    shown,
                    profile,
                    host_bytes: ready.host_bytes,
                    chosen_gib: self.wsl_resources.limit_gib,
                },
                _ => worker::Action::Undo { shown },
            }
        };
        if !self.wsl_resources.worker.submit(window_id, action) {
            return "WSL is still being read or changed. Try again in a moment.";
        }
        match request {
            Request::Check => "Checking WSL…",
            _ => "Updating .wslconfig…",
        }
    }

    fn set_wsl_status(&mut self, window_id: rio_backend::event::WindowId, status: &str) {
        if let Some(route) = self.router.routes.get_mut(&window_id) {
            route.window.screen.settings_view.set_status(status);
            route.request_overlay_redraw();
        }
    }

    /// Publish an answer from the worker, if one arrived.
    #[cfg(windows)]
    pub(super) fn finish_wsl_resources(&mut self) {
        let Some(done) = self.wsl_resources.worker.take() else {
            return;
        };
        let changed = self.wsl_resources.snapshot != done.snapshot;
        self.wsl_resources.snapshot = done.snapshot;
        // A refresh closes pending confirmations, so only real news causes one.
        if changed || done.status.is_some() {
            self.refresh_settings_catalogs();
        }
        if let Some(status) = done.status {
            self.set_wsl_status(done.window, status);
        }
    }
}

#[cfg(windows)]
mod worker {
    use super::{EventProxy, RioEvent, RioEventType, Snapshot};
    use crate::automexia::wsl_resources::profile::Profile;
    use crate::automexia::wsl_resources::{self as resources, Failure, Paths};
    use automexia_extension_runtime::{BoundedWorker, RefreshSubmission};
    use rio_backend::event::WindowId;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};

    pub(super) enum Action {
        Check,
        Apply {
            shown: Option<Vec<u8>>,
            profile: Profile,
            host_bytes: Option<u64>,
            chosen_gib: Option<u64>,
        },
        Undo {
            shown: Option<Vec<u8>>,
        },
    }

    pub(super) struct Done {
        pub(super) window: WindowId,
        pub(super) snapshot: Snapshot,
        /// What to tell the person, after a change.
        pub(super) status: Option<&'static str>,
    }

    pub(super) struct Worker {
        worker: BoundedWorker<(WindowId, Action)>,
        completed: mpsc::Receiver<Done>,
        busy: Arc<AtomicBool>,
    }

    fn change(action: &Action) -> Option<&'static str> {
        let root = rio_backend::config::config_dir_path();
        let paths = dirs::home_dir().map(|home| Paths::new(&home, &root));
        let outcome = |result: Result<(), Failure>, done| {
            Some(result.map_or_else(Failure::message, |()| done))
        };
        match action {
            Action::Check => None,
            Action::Apply {
                shown,
                profile,
                host_bytes,
                chosen_gib,
            } => outcome(
                paths.ok_or(Failure::Write).and_then(|paths| {
                    resources::apply(
                        &paths,
                        shown.as_deref(),
                        *profile,
                        *host_bytes,
                        *chosen_gib,
                    )
                }),
                "Saved. It applies when WSL next starts; `wsl --shutdown` restarts it now and closes running WSL programs.",
            ),
            Action::Undo { shown } => outcome(
                paths.ok_or(Failure::Write).and_then(|paths| {
                    resources::undo(&paths, shown.as_deref())
                }),
                "Restored. It applies when WSL next starts.",
            ),
        }
    }

    impl Worker {
        pub(super) fn new(proxy: EventProxy) -> Self {
            let (sender, completed) = mpsc::sync_channel(1);
            let busy = Arc::new(AtomicBool::new(false));
            let owner = Arc::clone(&busy);
            let worker = BoundedWorker::new(
                "wsl-resources",
                1,
                move |(window, action): (WindowId, Action)| {
                    let status = change(&action);
                    let program =
                        crate::context::launch_broker::windows_system_directory()
                            .map(|directory| directory.join("wsl.exe"));
                    let snapshot = resources::probe(
                        &rio_backend::config::config_dir_path(),
                        program.as_deref(),
                    );
                    let delivered = sender
                        .try_send(Done {
                            window,
                            snapshot,
                            status,
                        })
                        .is_ok();
                    owner.store(false, Ordering::Release);
                    if delivered {
                        proxy.send_event(RioEventType::Rio(RioEvent::Render), window);
                    }
                },
            );
            Self {
                worker,
                completed,
                busy,
            }
        }

        /// False while an earlier reading or change is still running.
        pub(super) fn submit(&self, window: WindowId, action: Action) -> bool {
            if self.busy.swap(true, Ordering::AcqRel) {
                return false;
            }
            let queued =
                self.worker.try_submit((window, action)) == RefreshSubmission::Queued;
            if !queued {
                self.busy.store(false, Ordering::Release);
            }
            queued
        }

        pub(super) fn take(&self) -> Option<Done> {
            self.completed.try_recv().ok()
        }

        pub(super) fn request_shutdown(&self) {
            self.worker.request_shutdown();
        }

        pub(super) fn finish_shutdown(&self) -> bool {
            self.worker
                .shutdown_timeout(std::time::Duration::from_secs(2))
        }
    }
}
