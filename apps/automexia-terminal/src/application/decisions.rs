//! Questions extensions ask the person: one worker thread watches every
//! provider that is wanted and publishes their cards, and the windows show
//! them. Neither the thread nor a timer exists while nothing is wanted.

use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use automexia_extension_api::decision::{
    DecisionAnswer, DecisionCard, DecisionProvider, DecisionSession,
};
use rio_window::window::UserAttentionType;

use super::Application;
use crate::renderer::decision_card::WaitingCard;
use crate::router::routes::RoutePath;

/// Answers waiting for the worker; a person cannot fill this.
const COMMANDS: usize = 64;
/// How long exit waits for the worker to hand waiting questions back.
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

enum Command {
    Answer {
        provider: usize,
        card: u64,
        answer: DecisionAnswer,
    },
    Stop,
}

struct Worker {
    commands: mpsc::SyncSender<Command>,
    thread: thread::JoinHandle<()>,
}

/// Tells the application that the waiting cards changed.
type Wake = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct Decisions {
    providers: Arc<[&'static dyn DecisionProvider]>,
    cards: Arc<Mutex<Vec<WaitingCard>>>,
    worker: Option<Worker>,
    wake: Wake,
}

impl Decisions {
    pub(crate) fn new(
        providers: Vec<&'static dyn DecisionProvider>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        Self {
            providers: providers.into(),
            cards: Arc::default(),
            worker: None,
            wake: Arc::new(wake),
        }
    }

    /// Start watching when something is wanted. Reads memory only, so it may
    /// run on every turn of the event loop. The worker stops by itself once
    /// nothing is wanted.
    pub(crate) fn follow(&mut self) {
        if self
            .worker
            .as_ref()
            .is_some_and(|worker| worker.thread.is_finished())
        {
            self.worker = None;
        }
        if self.worker.is_some()
            || !self.providers.iter().any(|provider| provider.wanted())
        {
            return;
        }
        let (commands, received) = mpsc::sync_channel(COMMANDS);
        let providers = Arc::clone(&self.providers);
        let cards = Arc::clone(&self.cards);
        let wake = Arc::clone(&self.wake);
        match thread::Builder::new()
            .name("decisions".to_owned())
            .spawn(move || watch(&providers, &received, &cards, &wake))
        {
            Ok(thread) => self.worker = Some(Worker { commands, thread }),
            Err(error) => tracing::warn!("approval cards cannot be shown: {error}"),
        }
    }

    /// The person answered a card.
    pub(crate) fn answer(&self, provider: usize, card: u64, answer: DecisionAnswer) {
        if let Some(worker) = &self.worker {
            let _ = worker.commands.try_send(Command::Answer {
                provider,
                card,
                answer,
            });
        }
    }

    /// Every waiting card, as last published.
    pub(crate) fn cards(&self) -> Vec<WaitingCard> {
        self.cards
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn request_shutdown(&self) {
        if let Some(worker) = &self.worker {
            let _ = worker.commands.try_send(Command::Stop);
        }
    }

    /// Wait a little for the worker to close its sessions. `false` when it is
    /// still busy; the questions then expire on their own.
    pub(crate) fn finish_shutdown(&mut self) -> bool {
        let Some(worker) = self.worker.take() else {
            return true;
        };
        let started = Instant::now();
        while !worker.thread.is_finished() {
            if started.elapsed() >= SHUTDOWN_WAIT {
                return false;
            }
            thread::sleep(Duration::from_millis(10));
        }
        worker.thread.join().is_ok()
    }
}

fn watch(
    providers: &[&'static dyn DecisionProvider],
    commands: &mpsc::Receiver<Command>,
    published: &Mutex<Vec<WaitingCard>>,
    wake: &Wake,
) {
    let mut sessions: Vec<Option<Box<dyn DecisionSession>>> =
        providers.iter().map(|_| None).collect();
    let mut latest: Vec<Vec<DecisionCard>> = vec![Vec::new(); providers.len()];
    let publish = |latest: &[Vec<DecisionCard>]| {
        let merged = latest
            .iter()
            .enumerate()
            .flat_map(|(provider, cards)| {
                cards.iter().map(move |card| WaitingCard {
                    provider,
                    card: card.clone(),
                })
            })
            .collect();
        *published.lock().unwrap_or_else(PoisonError::into_inner) = merged;
        wake();
    };
    loop {
        let mut changed = false;
        for ((provider, session), cards) in
            providers.iter().zip(&mut sessions).zip(&mut latest)
        {
            if provider.wanted() {
                let session = session.get_or_insert_with(|| provider.open());
                if let Some(waiting) = session.poll() {
                    *cards = waiting;
                    changed = true;
                }
            } else if let Some(mut closing) = session.take() {
                closing.close();
                changed |= !cards.is_empty();
                cards.clear();
            }
        }
        if changed {
            publish(&latest);
        }
        let Some(pause) = sessions
            .iter()
            .flatten()
            .map(|session| session.poll_after())
            .min()
        else {
            break;
        };
        match commands.recv_timeout(pause) {
            Ok(Command::Answer {
                provider,
                card,
                answer,
            }) => {
                if let Some(Some(session)) = sessions.get_mut(provider) {
                    session.answer(card, answer);
                }
            }
            Ok(Command::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
    for session in sessions.iter_mut().flatten() {
        session.close();
    }
    let had_cards = latest.iter().any(|cards| !cards.is_empty());
    latest.iter_mut().for_each(Vec::clear);
    if had_cards {
        publish(&latest);
    }
}

impl Application<'_> {
    /// Give each window the cards of its own panes. A question from a pane of
    /// another instance goes to the focused window; one from a pane that has
    /// closed is not shown.
    pub(super) fn show_decision_cards(&mut self) {
        let windows: Vec<_> = self
            .router
            .routes
            .iter()
            .map(|(id, route)| (*id, route.window.screen.ctx().route_ids()))
            .collect();
        // Only a window that shows terminals draws cards.
        let shows_terminals = |id: &_| {
            self.router
                .routes
                .get(id)
                .is_some_and(|route| route.path == RoutePath::Terminal)
        };
        let fallback = self
            .router
            .get_focused_route()
            .filter(|id| shows_terminals(id))
            .or_else(|| {
                windows
                    .iter()
                    .map(|(id, _)| *id)
                    .find(|id| shows_terminals(id))
            });
        let mut placed: Vec<_> =
            windows.iter().map(|(id, _)| (*id, Vec::new())).collect();
        for card in self.decisions.cards() {
            let window = match card.card.route_id() {
                Some(pane) => windows
                    .iter()
                    .find(|(_, panes)| panes.contains(&pane))
                    .map(|(id, _)| *id),
                None => fallback,
            };
            if let Some((_, cards)) =
                placed.iter_mut().find(|(id, _)| Some(*id) == window)
            {
                cards.push(card);
            }
        }
        for (id, cards) in placed {
            let Some(route) = self.router.routes.get_mut(&id) else {
                continue;
            };
            let (changed, arrived) = route.window.screen.set_decision_cards(cards);
            if arrived && !route.window.is_focused {
                route
                    .window
                    .winit_window
                    .request_user_attention(Some(UserAttentionType::Informational));
            }
            if changed {
                route.request_redraw();
            }
        }
    }
}

#[cfg(test)]
#[path = "decisions_tests.rs"]
mod tests;
