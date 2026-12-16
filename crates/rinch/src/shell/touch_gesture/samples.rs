//! The finger's recent positions, and the launch speed measured across them.

use super::*;

impl TouchGesture {
    // ── The finger's recent history ──────────────────────────────────────────

    /// Forget where the finger was. Called wherever a gesture ends or begins,
    /// so that one drag's samples can never be measured against the next one's
    /// — two fingers on opposite sides of the screen, a second apart, would
    /// otherwise describe one very fast flick between them.
    pub(super) fn forget_samples(&mut self) {
        self.samples = [None; SAMPLE_WINDOW];
        self.sample_count = 0;
    }

    /// Where the finger was when it was last reported, or `None` before the
    /// first sample of a drag.
    pub(super) fn newest_position(&self) -> Option<(f32, f32)> {
        let (_, x, y) = self.samples[..self.sample_count].last().copied()??;
        Some((x, y))
    }

    /// Record where the finger is, keeping the most recent [`SAMPLE_WINDOW`]
    /// positions.
    ///
    /// The same-timestamp arm below is what keeps the window's timestamps
    /// strictly increasing, which is the invariant [`Self::sample_velocity`]
    /// divides by. Two samples the device stamped identically *replace* one
    /// another rather than stacking up, and nothing is lost by that — a sample
    /// is an absolute position, so the newer one already carries the older
    /// one's travel, and a wheel delta taken against it is the same distance
    /// either way. It is rare now that [`EventClock`] gives each event its own
    /// time; it was every batch back when they were all stamped with the
    /// instant the loop woke.
    pub(super) fn push_sample(&mut self, now: Instant, x: f32, y: f32) {
        if let Some((t, _, _)) = self.samples[self.sample_count.saturating_sub(1)] {
            if t == now {
                self.samples[self.sample_count - 1] = Some((now, x, y));
                return;
            }
        }
        if self.sample_count == SAMPLE_WINDOW {
            self.samples.rotate_left(1);
            self.sample_count -= 1;
        }
        self.samples[self.sample_count] = Some((now, x, y));
        self.sample_count += 1;
    }

    /// How fast the finger was actually moving, in pixels per [`MOMENTUM_TICK`],
    /// from the real samples inside [`VELOCITY_WINDOW`].
    ///
    /// Zero when the newest sample is older than the window, which is a finger
    /// that has stopped being reported; zero as well when the window is full of
    /// samples that do not move, which is a finger that has stopped moving. The
    /// two cases arrive by different routes and want the same answer.
    pub(super) fn sample_velocity(&self, now: Instant) -> (f32, f32) {
        let filled = &self.samples[..self.sample_count];
        let Some(&Some((newest_at, newest_x, newest_y))) = filled.last() else {
            return (0.0, 0.0);
        };
        if now.saturating_duration_since(newest_at) > VELOCITY_WINDOW {
            return (0.0, 0.0);
        }
        let Some(&(oldest_at, oldest_x, oldest_y)) = filled
            .iter()
            .flatten()
            .find(|(t, _, _)| newest_at.saturating_duration_since(*t) <= VELOCITY_WINDOW)
        else {
            return (0.0, 0.0);
        };
        let span = newest_at.saturating_duration_since(oldest_at).as_secs_f32();
        if span <= 0.0 {
            return (0.0, 0.0);
        }
        // A distance over a duration, said in the per-tick unit the fling is
        // tuned in — which is the whole correction. See [`VELOCITY_WINDOW`].
        let per_tick = MOMENTUM_TICK.as_secs_f32() / span;
        // Clamped, because a quotient is only as bounded as its denominator and
        // `span` comes from the device's own clock. See [`MAX_FLING_VELOCITY`]:
        // on a conforming device this never engages. Per axis, as Android's own
        // `computeCurrentVelocity(units, maxVelocity)` does.
        let ceiling = MAX_FLING_VELOCITY * MOMENTUM_TICK.as_secs_f32();
        (
            ((newest_x - oldest_x) * per_tick).clamp(-ceiling, ceiling),
            ((newest_y - oldest_y) * per_tick).clamp(-ceiling, ceiling),
        )
    }
}
