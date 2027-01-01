//! "Open as Administrator" (ADR 0132). The window asks; Windows decides.

use rio_backend::event::WindowId;

use super::{Application, RioEvent, RioEventType};

const FAILED: &str = "Windows could not open an administrator window.";

impl Application<'_> {
    pub(super) fn open_administrator_window(&mut self, window: WindowId) {
        let Some(route) = self.router.routes.get(&window) else {
            return;
        };
        let request = route.window.screen.context_manager.administrator_request();
        let proxy = self.event_proxy.clone();
        let started =
            crate::automexia::elevation::open(&request, u64::from(window), move || {
                proxy.send_event(
                    RioEventType::Rio(RioEvent::Notice(FAILED.into())),
                    window,
                );
            });
        if let Err(error) = started {
            tracing::warn!("could not ask for an administrator window: {error}");
            super::updates::banner_in(&mut self.router, window, FAILED);
        }
    }
}
