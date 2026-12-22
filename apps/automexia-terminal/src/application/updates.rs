//! The automatic update check (ADR 0114). A repeating timer tick hands a turn to
//! one worker, so neither a file nor the helper is waited for on the event loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use automexia_extension_runtime::BoundedWorker;

use super::{EventProxy, RioEvent, RioEventType};
use crate::automexia::update_background::{self, Notice};

pub(super) struct UpdateChecks {
    worker: BoundedWorker<()>,
    notices: mpsc::Receiver<Notice>,
    closing: Arc<AtomicBool>,
    not_before: Instant,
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

    pub(super) fn take_notice(&self) -> Option<Notice> {
        self.notices.try_recv().ok()
    }

    pub(super) fn request_shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        self.worker.request_shutdown();
    }

    pub(super) fn finish_shutdown(&self) -> bool {
        self.worker.shutdown_timeout(Duration::from_secs(2))
    }
}
