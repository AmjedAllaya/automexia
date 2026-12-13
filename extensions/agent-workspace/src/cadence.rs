//! How often the host looks at the spool.
//!
//! A hook process waits for the host's answer, so the host's pause between
//! looks is a floor under every gated tool call. Agents work in bursts: a
//! tool call is usually followed by another within a second. The cadence is
//! therefore quick for a short window after any activity and relaxed
//! otherwise. A call after a quiet period waits half the idle pause on
//! average, and a call inside a burst waits half the active pause. The price
//! is that an idle board looks at the spool 20 times a second instead of 10;
//! each look lists one empty directory and checks a clock.
//!
//! The type holds no clock of its own; callers pass the current instant, so
//! the behavior is testable without sleeping.

use std::time::{Duration, Instant};

/// Pause between looks while requests are flowing.
pub const ACTIVE_INTERVAL: Duration = Duration::from_millis(5);
/// Pause between looks when nothing has happened for a while.
pub const IDLE_INTERVAL: Duration = Duration::from_millis(50);
/// How long after the last activity the quick pace is kept.
pub const ACTIVE_WINDOW: Duration = Duration::from_secs(2);

/// Chooses the next pause for a loop that pumps the host.
#[derive(Clone, Copy, Debug, Default)]
pub struct PumpCadence {
    active_until: Option<Instant>,
}

impl PumpCadence {
    /// The pause before the next look. `activity` is true when the last look
    /// handled requests, answered the user or otherwise changed what is shown.
    pub fn next(&mut self, activity: bool, now: Instant) -> Duration {
        if activity {
            self.active_until = now.checked_add(ACTIVE_WINDOW);
        }
        match self.active_until {
            Some(until) if now < until => ACTIVE_INTERVAL,
            _ => IDLE_INTERVAL,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_idle_host_relaxes_and_a_burst_keeps_it_quick() {
        let start = Instant::now();
        let mut cadence = PumpCadence::default();
        assert_eq!(cadence.next(false, start), IDLE_INTERVAL);
        assert_eq!(cadence.next(true, start), ACTIVE_INTERVAL);
        // Quiet looks inside the window stay quick, so the next tool call of
        // the burst is noticed at once.
        for step in 1..=(ACTIVE_WINDOW.as_millis() / 100 - 1) as u32 {
            let now = start + Duration::from_millis(100) * step;
            assert_eq!(cadence.next(false, now), ACTIVE_INTERVAL, "step {step}");
        }
        assert_eq!(cadence.next(false, start + ACTIVE_WINDOW), IDLE_INTERVAL);
        assert_eq!(
            cadence.next(false, start + ACTIVE_WINDOW * 10),
            IDLE_INTERVAL
        );
    }

    #[test]
    fn fresh_activity_extends_the_window() {
        let start = Instant::now();
        let mut cadence = PumpCadence::default();
        cadence.next(true, start);
        let later = start + ACTIVE_WINDOW - Duration::from_millis(1);
        assert_eq!(cadence.next(true, later), ACTIVE_INTERVAL);
        let still = later + ACTIVE_WINDOW - Duration::from_millis(1);
        assert_eq!(cadence.next(false, still), ACTIVE_INTERVAL);
        assert_eq!(cadence.next(false, later + ACTIVE_WINDOW), IDLE_INTERVAL);
    }

    #[test]
    fn the_paces_stay_within_the_documented_wake_budget() {
        // The board used to look every 100 ms. Idle may be at most twice as
        // busy as that, and the quick pace is bounded to a short window.
        assert!(IDLE_INTERVAL >= Duration::from_millis(50));
        assert!(IDLE_INTERVAL <= Duration::from_millis(100));
        assert!(ACTIVE_INTERVAL >= Duration::from_millis(1));
        assert!(ACTIVE_INTERVAL < IDLE_INTERVAL);
        assert!(ACTIVE_WINDOW <= Duration::from_secs(5));
    }
}
