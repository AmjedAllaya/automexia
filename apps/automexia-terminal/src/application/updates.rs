//! The automatic update check (ADR 0114): the one question about it, and the
//! check itself. A repeating timer tick hands a turn to one worker, so neither a
//! file nor the helper is waited for on the event loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use automexia_extension_runtime::BoundedWorker;

use rio_window::event_loop::ActiveEventLoop;

use super::{Application, EventProxy, RioEvent, RioEventType};
use crate::automexia::update_background::{self, Notice};
use crate::router::routes::RoutePath;

pub(super) struct UpdateChecks {
    worker: BoundedWorker<()>,
    notices: mpsc::Receiver<Notice>,
    closing: Arc<AtomicBool>,
    not_before: Instant,
    /// Cleared once the question was shown, or found to be answered.
    ask: bool,
}

impl UpdateChecks {
    /// `None` while in-app updates are switched off, so that neither a thread
    /// nor a timer exists for them.
    pub(super) fn new(proxy: EventProxy) -> Option<Self> {
        if !update_background::switched_on() {
            return None;
        }
        let (sender, notices) = mpsc::sync_channel(1);
        let closing = Arc::new(AtomicBool::new(false));
        let stop = closing.clone();
        let worker = BoundedWorker::new("update-check", 1, move |()| {
            let cancelled = || stop.load(Ordering::Acquire);
            if let Some(notice) = update_background::check_if_due(cancelled) {
                if sender.try_send(notice).is_ok() {
                    // Only wakes the loop, which then takes the notice.
                    proxy.send_event(
                        RioEventType::Rio(RioEvent::Render),
                        rio_backend::event::WindowId::from(0),
                    );
                }
            }
        });
        Some(Self {
            worker,
            notices,
            closing,
            not_before: Instant::now() + update_background::first_wait(),
            ask: true,
        })
    }

    /// `enabled` is the person's setting as it is now, so a change to it takes
    /// effect at the next tick.
    pub(super) fn tick(&self, enabled: bool) {
        if enabled && Instant::now() >= self.not_before {
            // A turn that is still running answers for this tick too.
            let _ = self.worker.try_submit(());
        }
    }

    pub(super) fn request_shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        self.worker.request_shutdown();
    }

    pub(super) fn finish_shutdown(&self) -> bool {
        self.worker.shutdown_timeout(Duration::from_secs(2))
    }
}

impl Application<'_> {
    /// Called whenever the loop is about to wait: announce a release that was
    /// found, and ask once, in a window that is ready for it, whether to check.
    pub(super) fn finish_update_checks(&mut self, event_loop: &ActiveEventLoop) {
        let Some(checks) = &mut self.update_checks else {
            return;
        };
        let notice = checks.notices.try_recv().ok();
        let answer = self.router.routes.values_mut().find_map(|route| {
            route
                .window
                .screen
                .renderer
                .confirm_quit
                .take_update_answer()
        });
        if checks.ask && self.recovery.settled() {
            if update_background::choice_made(&self.base_config, &self.user_preferences) {
                checks.ask = false;
            } else {
                let focused = self.router.get_focused_route().or_else(|| {
                    // Not every window system reports focus at once.
                    (self.router.routes.len() == 1)
                        .then(|| self.router.routes.keys().next().copied())
                        .flatten()
                });
                if let Some(route) =
                    focused.and_then(|id| self.router.routes.get_mut(&id))
                {
                    let renderer = &route.window.screen.renderer;
                    let free = route.path == RoutePath::Terminal
                        && !renderer.confirm_quit.is_active()
                        && !renderer.assistant.is_active()
                        && !renderer.command_palette.is_enabled();
                    if free {
                        route
                            .window
                            .screen
                            .renderer
                            .confirm_quit
                            .show_update_question();
                        route.request_overlay_redraw();
                        checks.ask = false;
                    }
                }
            }
        }
        if let Some(notice) = notice {
            self.handle_desktop_notification(&notice.title, &notice.body);
        }
        if let Some(enabled) = answer {
            self.user_preferences.general.check_updates = Some(enabled);
            self.publish_user_preferences(event_loop, false);
        }
    }
}
