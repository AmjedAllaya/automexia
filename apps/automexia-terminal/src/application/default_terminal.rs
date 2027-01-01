//! "Set as Default Terminal" and its reverse (ADR 0133). Reading and writing
//! the choice stays off the window thread; the answer comes back as a banner.

use rio_backend::event::WindowId;

use super::{Application, RioEvent, RioEventType};
use crate::automexia::default_terminal::{self, Action};

impl Application<'_> {
    pub(super) fn change_default_terminal(&mut self, set: bool, window: WindowId) {
        let action = if set { Action::Enable } else { Action::Disable };
        let proxy = self.event_proxy.clone();
        let started = std::thread::Builder::new()
            .name("default-terminal".into())
            .spawn(move || {
                let message = default_terminal::perform(action)
                    .unwrap_or_else(|error| error.to_string());
                proxy.send_event(RioEventType::Rio(RioEvent::Notice(message)), window);
            });
        if let Err(error) = started {
            tracing::warn!("could not change the default terminal: {error}");
            super::updates::banner_in(
                &mut self.router,
                window,
                "The default terminal could not be changed.",
            );
        }
    }
}
