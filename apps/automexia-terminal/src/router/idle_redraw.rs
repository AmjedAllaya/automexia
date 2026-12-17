//! Whether the two-second title tick repaints the window.
//!
//! The tick has always asked for a frame, which kept anything that decides
//! what to show from the clock when it is drawn (a timed notice, a progress
//! bar that expires) current without every such surface scheduling itself.
//! A repaint with nothing new to show still costs a frame on an idle window,
//! so the tick now repaints only when a title changed or a surface that is
//! known to depend on elapsed time is showing. Every `SAFETY_NET_TICKS`-th
//! quiet tick repaints anyway, so a time-dependent surface that is not listed
//! is at most `SAFETY_NET_TICKS` ticks late, never stuck.
//!
//! The policy holds no clock: it counts ticks, so tests drive it directly.

/// Quiet ticks between repaints that nothing asked for (ten seconds).
pub const SAFETY_NET_TICKS: u32 = 5;

#[derive(Clone, Copy, Debug, Default)]
pub struct IdleRedraw {
    quiet_ticks: u32,
}

impl IdleRedraw {
    /// One tick. `titles_changed` is the result of the title refresh and
    /// `time_driven_surface` says whether anything on screen depends on the
    /// clock. Returns whether to request a frame.
    pub fn should_redraw(
        &mut self,
        titles_changed: bool,
        time_driven_surface: bool,
    ) -> bool {
        if titles_changed || time_driven_surface {
            self.quiet_ticks = 0;
            return true;
        }
        self.quiet_ticks += 1;
        if self.quiet_ticks >= SAFETY_NET_TICKS {
            self.quiet_ticks = 0;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quiet_window_repaints_only_on_the_safety_net() {
        let mut policy = IdleRedraw::default();
        let repaints: Vec<bool> = (0..3 * SAFETY_NET_TICKS)
            .map(|_| policy.should_redraw(false, false))
            .collect();
        let expected: Vec<bool> = (1..=3 * SAFETY_NET_TICKS)
            .map(|tick| tick.is_multiple_of(SAFETY_NET_TICKS))
            .collect();
        assert_eq!(repaints, expected);
    }

    #[test]
    fn a_changed_title_or_a_timed_surface_repaints_at_once_and_restarts_the_count() {
        let mut policy = IdleRedraw::default();
        assert!(!policy.should_redraw(false, false));
        assert!(policy.should_redraw(true, false));
        assert!(policy.should_redraw(false, true));
        assert!(policy.should_redraw(true, true));
        // The count restarted: a full interval of quiet ticks follows.
        let quiet = (1..SAFETY_NET_TICKS)
            .filter(|_| policy.should_redraw(false, false))
            .count();
        assert_eq!(quiet, 0);
        assert!(policy.should_redraw(false, false));
    }

    #[test]
    fn no_sequence_of_ticks_leaves_the_window_unpainted_for_long() {
        // Whatever mix of signals arrives, the gap between repaints never
        // exceeds the safety net, so an unlisted timed surface is never stuck.
        let mut seed = 0x2545_F491_4F6C_DD1D_u64;
        for _ in 0..200 {
            let mut policy = IdleRedraw::default();
            let mut gap = 0;
            for _ in 0..500 {
                seed ^= seed << 13;
                seed ^= seed >> 7;
                seed ^= seed << 17;
                let changed = seed.is_multiple_of(11);
                let timed = seed.is_multiple_of(7);
                if policy.should_redraw(changed, timed) {
                    gap = 0;
                } else {
                    gap += 1;
                    assert!(gap < SAFETY_NET_TICKS, "{gap} quiet ticks in a row");
                }
            }
        }
    }

    #[test]
    fn an_idle_hour_costs_a_fifth_of_the_frames_it_used_to() {
        // The tick fires every two seconds; the old code painted every time.
        let ticks = 3_600 / 2;
        let mut policy = IdleRedraw::default();
        let painted = (0..ticks)
            .filter(|_| policy.should_redraw(false, false))
            .count();
        assert_eq!(painted * SAFETY_NET_TICKS as usize, ticks);
        assert!(painted * 5 <= ticks);
    }
}
