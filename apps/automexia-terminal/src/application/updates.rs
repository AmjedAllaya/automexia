//! In-app updates as the terminal shows them (ADR 0114): the one question about
//! checking, the daily check, and the offer to install what it found. Every
//! file and helper is waited for on one worker, never on the event loop.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use automexia_extension_runtime::{BoundedWorker, RefreshSubmission};
use rio_backend::event::WindowId;
use rio_window::event_loop::ActiveEventLoop;

use super::{Application, EventProxy, RioEvent, RioEventType};
use crate::automexia::update_background::{self, Installed, Looked, Notice};
use crate::automexia::whats_new::NoteLine;
use crate::router::routes::RoutePath;
use crate::router::{Route, Router};

/// Room for one long job and the few short ones that can follow it.
const QUEUE: usize = 4;

enum Work {
    Check,
    /// A check the person asked for.
    Now,
    /// What an update brought that has not been shown.
    Notes,
    NotesSeen,
    Offer,
    Postpone,
    Install,
}

enum Outcome {
    Notice(Notice),
    Looked(Looked),
    WhatsNew(Vec<NoteLine>),
    Offer(String),
    Installed(Installed),
}

pub(super) struct UpdateChecks {
    worker: BoundedWorker<Work>,
    outcomes: mpsc::Receiver<Outcome>,
    closing: Arc<AtomicBool>,
    not_before: Instant,
    /// Cleared once the question was shown, or found to be answered.
    ask: bool,
    /// Cleared once what the last check found has been looked up.
    look_up: bool,
    /// Cleared once the kept notes have been looked up.
    read_notes: bool,
    /// What changed, waiting for a window that can show it.
    whats_new: Option<Vec<NoteLine>>,
    /// A release waiting for a window that can show the offer.
    offer: Option<String>,
    /// The person asked for that offer, so it does not depend on the setting.
    requested: bool,
    installing: bool,
    /// Set once this run installed a release, after which it checks no more:
    /// the helper on disk is then newer than the running terminal.
    installed: bool,
}

impl UpdateChecks {
    /// `None` while in-app updates are switched off, so that neither a thread
    /// nor a timer exists for them.
    pub(super) fn new(proxy: EventProxy) -> Option<Self> {
        if !update_background::switched_on() {
            return None;
        }
        let (sender, outcomes) = mpsc::sync_channel(QUEUE);
        let closing = Arc::new(AtomicBool::new(false));
        let stop = closing.clone();
        let worker = BoundedWorker::new("update", QUEUE, move |work: Work| {
            let cancelled = || stop.load(Ordering::Acquire);
            let outcome = match work {
                Work::Check => {
                    update_background::check_if_due(cancelled).map(Outcome::Notice)
                }
                Work::Now => {
                    Some(Outcome::Looked(update_background::check_now(cancelled)))
                }
                Work::Notes => Some(update_background::unseen_notes())
                    .filter(|lines| !lines.is_empty())
                    .map(Outcome::WhatsNew),
                Work::NotesSeen => {
                    update_background::notes_seen();
                    None
                }
                Work::Offer => update_background::offer().map(Outcome::Offer),
                Work::Postpone => {
                    update_background::postpone();
                    None
                }
                Work::Install => Some(Outcome::Installed(update_background::install())),
            };
            if outcome.is_some_and(|outcome| sender.try_send(outcome).is_ok()) {
                // Only wakes the loop, which then takes the outcome.
                proxy.send_event(RioEventType::Rio(RioEvent::Render), WindowId::from(0));
            }
        });
        Some(Self {
            worker,
            outcomes,
            closing,
            not_before: Instant::now() + update_background::first_wait(),
            ask: true,
            look_up: true,
            read_notes: true,
            whats_new: None,
            offer: None,
            requested: false,
            installing: false,
            installed: false,
        })
    }

    /// `enabled` is the person's setting as it is now, so a change to it takes
    /// effect at the next tick.
    pub(super) fn tick(&self, enabled: bool) {
        let idle = !self.installing && !self.installed;
        if enabled && idle && Instant::now() >= self.not_before {
            // A turn that is still running answers for this tick too.
            self.submit(Work::Check);
        }
    }

    fn submit(&self, work: Work) -> bool {
        self.worker.try_submit(work) == RefreshSubmission::Queued
    }

    pub(super) fn request_shutdown(&self) {
        self.closing.store(true, Ordering::Release);
        self.worker.request_shutdown();
    }

    /// An installation that is running is left to finish in the helper.
    pub(super) fn finish_shutdown(&self) -> bool {
        self.worker.shutdown_timeout(Duration::from_secs(2))
    }
}

/// The window that can take a card now, if there is one: it shows the terminal
/// and nothing else is asking for an answer.
pub(super) fn free_window<'a, 'r>(
    router: &'r mut Router<'a>,
) -> Option<&'r mut Route<'a>> {
    let id = router.get_focused_route().or_else(|| {
        // Not every window system reports focus at once.
        (router.routes.len() == 1)
            .then(|| router.routes.keys().next().copied())
            .flatten()
    })?;
    router.routes.get_mut(&id).filter(|route| {
        let renderer = &route.window.screen.renderer;
        route.path == RoutePath::Terminal
            && !renderer.confirm_quit.is_active()
            && !renderer.assistant.is_active()
            && !renderer.command_palette.is_enabled()
    })
}

fn banner(router: &mut Router, text: impl Into<String>) {
    let id = router
        .get_focused_route()
        .or_else(|| router.routes.keys().next().copied());
    if let Some(id) = id {
        banner_in(router, id, text);
    }
}

pub(super) fn banner_in(router: &mut Router, id: WindowId, text: impl Into<String>) {
    if let Some(route) = router.routes.get_mut(&id) {
        route
            .window
            .screen
            .renderer
            .confirm_quit
            .notice(text.into());
        route.request_overlay_redraw();
    }
}

impl Application<'_> {
    /// "Update Automexia": say at once that it was heard, then what was found.
    pub(super) fn look_for_update_now(&mut self, window: WindowId) {
        let Some(checks) = &mut self.update_checks else {
            if crate::automexia::elevation::is_administrator_window() {
                banner_in(
                    &mut self.router,
                    window,
                    "Check for updates in a window without administrator rights.",
                );
            }
            return;
        };
        let said = if checks.installing {
            "Automexia is already updating."
        } else if checks.installed {
            "Restart Automexia to finish updating."
        } else if checks.submit(Work::Now) {
            "Looking for a newer release…"
        } else {
            "Still busy. Try again in a moment."
        };
        banner_in(&mut self.router, window, said);
    }

    /// Called whenever the loop is about to wait.
    pub(super) fn finish_update_checks(&mut self, event_loop: &ActiveEventLoop) {
        let Some(checks) = &mut self.update_checks else {
            return;
        };
        let mut notice = None;
        let mut installed = None;
        let mut said = None;
        while let Ok(outcome) = checks.outcomes.try_recv() {
            match outcome {
                Outcome::Notice(found) => notice = Some(found),
                Outcome::Looked(Looked::Offer(version)) => {
                    checks.offer = Some(version);
                    checks.requested = true;
                }
                Outcome::Looked(Looked::UpToDate(lines)) => {
                    checks.whats_new = Some(lines)
                }
                Outcome::Looked(Looked::Said(text)) => said = Some(text),
                Outcome::WhatsNew(lines) => checks.whats_new = Some(lines),
                Outcome::Offer(version) => checks.offer = Some(version),
                Outcome::Installed(done) => {
                    checks.installing = false;
                    checks.installed = done.succeeded;
                    installed = Some(done);
                }
            }
        }

        let (mut question, mut offer) = (None, None);
        for route in self.router.routes.values_mut() {
            let card = &mut route.window.screen.renderer.confirm_quit;
            question = question.or_else(|| card.take_update_answer());
            offer = offer.or_else(|| card.take_offer_answer());
        }
        match offer {
            Some(true) if checks.submit(Work::Install) => {
                checks.installing = true;
                banner(
                    &mut self.router,
                    "Updating Automexia. You can keep working.",
                );
            }
            Some(false) => {
                checks.submit(Work::Postpone);
            }
            _ => {}
        }

        let enabled = self.config.updates.check_automatically;
        if self.recovery.settled() {
            if checks.ask {
                if update_background::choice_made(
                    &self.base_config,
                    &self.user_preferences,
                ) {
                    checks.ask = false;
                } else if let Some(route) = free_window(&mut self.router) {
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
            if checks.read_notes {
                checks.read_notes = !checks.submit(Work::Notes);
            }
            if checks.whats_new.is_some() {
                if let Some(route) = free_window(&mut self.router) {
                    if let Some(lines) = checks.whats_new.take() {
                        route.window.screen.show_whats_new(lines);
                        route.request_overlay_redraw();
                        checks.submit(Work::NotesSeen);
                    }
                }
            }
            if checks.look_up && enabled {
                checks.look_up = !checks.submit(Work::Offer);
            }
            if (enabled || checks.requested) && checks.offer.is_some() {
                if let Some(route) = free_window(&mut self.router) {
                    if let Some(version) = checks.offer.take() {
                        checks.requested = false;
                        route
                            .window
                            .screen
                            .renderer
                            .confirm_quit
                            .show_update_offer(version);
                        route.request_overlay_redraw();
                    }
                }
            }
        }

        if let Some(said) = said {
            banner(&mut self.router, said);
        }
        if let Some(notice) = notice {
            self.handle_desktop_notification(&notice.title, &notice.body);
        }
        if let Some(done) = installed {
            let line = done
                .message
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            banner(&mut self.router, line);
            self.handle_desktop_notification("Automexia update", &done.message);
        }
        if let Some(enabled) = question {
            self.user_preferences.general.check_updates = Some(enabled);
            self.publish_user_preferences(event_loop, false);
        }
    }
}
