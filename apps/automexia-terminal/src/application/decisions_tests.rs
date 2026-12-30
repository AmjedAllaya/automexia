use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;

use super::*;

/// A provider whose one card goes away when it is answered.
#[derive(Default)]
struct Fake {
    wanted: AtomicBool,
    answers: Mutex<Vec<(u64, DecisionAnswer)>>,
    closed: AtomicBool,
}

struct Session {
    fake: &'static Fake,
    pending: Option<Vec<DecisionCard>>,
}

impl DecisionProvider for &'static Fake {
    fn wanted(&self) -> bool {
        self.wanted.load(Ordering::SeqCst)
    }

    fn open(&self) -> Box<dyn DecisionSession> {
        Box::new(Session {
            fake: self,
            pending: Some(vec![DecisionCard::new(5, "Question", "make")]),
        })
    }
}

impl DecisionSession for Session {
    fn poll(&mut self) -> Option<Vec<DecisionCard>> {
        self.pending.take()
    }

    fn poll_after(&self) -> Duration {
        Duration::from_millis(5)
    }

    fn answer(&mut self, id: u64, answer: DecisionAnswer) {
        self.fake.answers.lock().unwrap().push((id, answer));
        self.pending = Some(Vec::new());
    }

    fn close(&mut self) {
        self.fake.closed.store(true, Ordering::SeqCst);
    }
}

fn leaked() -> (&'static Fake, &'static dyn DecisionProvider) {
    let fake: &'static Fake = Box::leak(Box::default());
    let provider: &'static &'static Fake = Box::leak(Box::new(fake));
    (fake, provider)
}

#[test]
fn nothing_runs_until_wanted_and_answers_reach_the_provider() {
    let (fake, provider) = leaked();
    let (woken, wakes) = mpsc::channel();
    let mut decisions = Decisions::new(vec![provider], move || {
        let _ = woken.send(());
    });
    decisions.follow();
    assert!(decisions.worker.is_none(), "no thread while off");
    assert!(decisions.cards().is_empty());

    fake.wanted.store(true, Ordering::SeqCst);
    decisions.follow();
    wakes.recv_timeout(Duration::from_secs(5)).expect("a card");
    let cards = decisions.cards();
    assert_eq!(cards.len(), 1);
    assert_eq!((cards[0].provider, cards[0].card.id()), (0, 5));

    decisions.answer(0, 5, DecisionAnswer::Deny);
    wakes.recv_timeout(Duration::from_secs(5)).expect("gone");
    assert!(decisions.cards().is_empty());
    assert_eq!(*fake.answers.lock().unwrap(), [(5, DecisionAnswer::Deny)]);

    // Turned off: the worker closes its session and ends on its own.
    fake.wanted.store(false, Ordering::SeqCst);
    let started = Instant::now();
    while decisions
        .worker
        .as_ref()
        .is_some_and(|worker| !worker.thread.is_finished())
    {
        assert!(started.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(fake.closed.load(Ordering::SeqCst));
    decisions.follow();
    assert!(decisions.worker.is_none());
}

#[test]
fn exit_closes_the_sessions() {
    let (fake, provider) = leaked();
    fake.wanted.store(true, Ordering::SeqCst);
    let mut decisions = Decisions::new(vec![provider], || {});
    decisions.follow();
    decisions.request_shutdown();
    assert!(decisions.finish_shutdown());
    assert!(fake.closed.load(Ordering::SeqCst));
}
