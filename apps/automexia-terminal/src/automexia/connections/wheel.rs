//! Deterministic mouse-wheel and trackpad accumulation for Hub lists.
//!
//! Hub lists move one row at a time, exactly like the arrow keys. A wheel notch
//! reports one line and a precision trackpad reports logical pixels, so both
//! are folded into whole rows here and the remainder is carried to the next
//! event. The type holds no clock, timer or I/O: the same events always give
//! the same rows.

/// Logical pixels that make one row. One wheel notch (one line) is one row.
pub(super) const WHEEL_ROW_PIXELS: f64 = 44.0;

/// A single event can never skip more than this many rows, so a malformed or
/// runaway delta cannot fling the selection to the end of a long list.
pub(super) const MAX_WHEEL_ROWS_PER_EVENT: f64 = 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct WheelAccumulator {
    /// Unconsumed motion toward the top of the list, in logical pixels.
    pixels: f64,
}

impl WheelAccumulator {
    /// Add motion measured in logical pixels, positive toward the top of the
    /// list (winit's convention), and return the whole rows to move toward the
    /// end of the list (negative moves toward the top). Reversing direction
    /// discards stale remainder so the first reversed event is never absorbed.
    pub(super) fn push_pixels(&mut self, pixels_toward_top: f64) -> isize {
        if !pixels_toward_top.is_finite() || pixels_toward_top == 0.0 {
            return 0;
        }
        let limit = MAX_WHEEL_ROWS_PER_EVENT * WHEEL_ROW_PIXELS;
        let pixels = pixels_toward_top.clamp(-limit, limit);
        if self.pixels != 0.0 && self.pixels.signum() != pixels.signum() {
            self.pixels = 0.0;
        }
        self.pixels = (self.pixels + pixels).clamp(-limit, limit);
        let rows_toward_top = (self.pixels / WHEEL_ROW_PIXELS).trunc();
        self.pixels -= rows_toward_top * WHEEL_ROW_PIXELS;
        (-rows_toward_top) as isize
    }

    /// Add motion measured in wheel lines, positive toward the top.
    pub(super) fn push_lines(&mut self, lines_toward_top: f32) -> isize {
        self.push_pixels(f64::from(lines_toward_top) * WHEEL_ROW_PIXELS)
    }

    /// Forget any partial row, at the start or end of a gesture or when the
    /// list cannot move any further.
    pub(super) fn reset(&mut self) {
        self.pixels = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notch_up_moves_toward_the_top_and_a_notch_down_toward_the_end() {
        let mut wheel = WheelAccumulator::default();
        assert_eq!(wheel.push_lines(1.0), -1);
        assert_eq!(wheel.push_lines(-1.0), 1);
        assert_eq!(wheel.push_lines(3.0), -3);
        assert_eq!(wheel.push_lines(-2.0), 2);
    }

    #[test]
    fn partial_rows_accumulate_and_reversal_starts_fresh() {
        let mut wheel = WheelAccumulator::default();
        let quarter = WHEEL_ROW_PIXELS / 4.0;
        assert_eq!(wheel.push_pixels(-quarter), 0);
        assert_eq!(wheel.push_pixels(-quarter), 0);
        assert_eq!(wheel.push_pixels(-quarter), 0);
        assert_eq!(wheel.push_pixels(-quarter), 1);
        // Half a row down, then back up: the leftover half row is dropped.
        assert_eq!(wheel.push_pixels(-2.0 * quarter), 0);
        assert_eq!(wheel.push_pixels(quarter), 0);
        assert_eq!(wheel.push_pixels(quarter), 0);
        assert_eq!(wheel.push_pixels(2.0 * quarter), -1);
    }

    #[test]
    fn one_event_cannot_skip_more_than_the_per_event_limit() {
        let mut wheel = WheelAccumulator::default();
        assert_eq!(
            wheel.push_lines(1000.0),
            -(MAX_WHEEL_ROWS_PER_EVENT as isize)
        );
        wheel.reset();
        assert_eq!(wheel.push_lines(-1000.0), MAX_WHEEL_ROWS_PER_EVENT as isize);
        wheel.reset();
        assert_eq!(
            wheel.push_pixels(f64::MAX),
            -(MAX_WHEEL_ROWS_PER_EVENT as isize)
        );
    }

    #[test]
    fn malformed_deltas_move_nothing_and_keep_the_remainder() {
        let mut wheel = WheelAccumulator::default();
        assert_eq!(wheel.push_pixels(WHEEL_ROW_PIXELS * 0.5), 0);
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 0.0] {
            assert_eq!(wheel.push_pixels(bad), 0);
        }
        assert_eq!(wheel.push_lines(f32::NAN), 0);
        // The half row from before the malformed events is still pending.
        assert_eq!(wheel.push_pixels(WHEEL_ROW_PIXELS * 0.5), -1);
    }

    #[test]
    fn reset_drops_the_partial_row() {
        let mut wheel = WheelAccumulator::default();
        assert_eq!(wheel.push_pixels(WHEEL_ROW_PIXELS * 0.75), 0);
        wheel.reset();
        assert_eq!(wheel.push_pixels(WHEEL_ROW_PIXELS * 0.75), 0);
        assert_eq!(wheel.push_pixels(WHEEL_ROW_PIXELS * 0.5), -1);
    }
}
