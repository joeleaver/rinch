//! When the Android shell replaces a GPU device lost while the app is on
//! screen (#3887): by the desktop's rule (`crate::device_recovery`), kept apart
//! from `android_runtime` because that compiles only for Android and this is
//! tested on the host.
//!
//! A new window replaces a lost device at once itself (`GpuContext::attach`)
//! and starts the count again, so after giving up, Home and back is another
//! chance. Whether more tries follow when its own fails is decided here
//! ([`GpuRecovery::window_attached`]).

use std::time::{Duration, Instant};

use crate::device_recovery::{
    AfterLoss, GPU_REBUILD_FIRST_DELAY, GPU_REBUILD_LIMIT, GPU_REBUILD_MAX_DELAY, QuickLosses,
    gave_up_because,
};

#[derive(Debug, Default)]
enum State {
    /// Nothing to replace, that is known.
    #[default]
    Idle,
    /// The device is lost: a replacement is tried at `next`, for the last time
    /// at `deadline`; the try after a failed one waits `delay`.
    Trying {
        next: Instant,
        delay: Duration,
        deadline: Instant,
    },
    /// No replacement until the next window.
    GaveUp,
}

/// The replacement of a lost device under the window on screen.
#[derive(Debug, Default)]
pub(crate) struct GpuRecovery {
    losses: QuickLosses,
    state: State,
    /// Some window has had a device: kept across [`reset`](Self::reset). One
    /// that never started is not tried for again.
    made: bool,
}

impl GpuRecovery {
    /// Whether to try for a replacement now. `lost`: how long the device had
    /// run, if it is lost; asked again until the replacement is made, but one
    /// loss counts once.
    pub(crate) fn due(&mut self, lost: Option<Duration>, now: Instant) -> bool {
        if let (State::Idle, Some(uptime)) = (&self.state, lost) {
            self.state = match self.losses.note(uptime) {
                AfterLoss::Replace(wait) => {
                    log::warn!("GPU: replacing the lost device in {wait:?}");
                    State::Trying {
                        next: now + wait,
                        delay: GPU_REBUILD_FIRST_DELAY,
                        deadline: now + GPU_REBUILD_LIMIT,
                    }
                }
                AfterLoss::GiveUp => {
                    log::error!("{}; no GPU frames until the next window", gave_up_because());
                    State::GaveUp
                }
            };
        }
        matches!(self.state, State::Trying { next, .. } if now >= next)
    }

    /// The replacement is made and the window has a surface on it.
    pub(crate) fn replaced(&mut self) {
        self.state = State::Idle;
    }

    /// A try made no surface. `now` is when it ended, not when it began, so
    /// that the wait lies between a slow try and the next.
    pub(crate) fn failed(&mut self, now: Instant) {
        let State::Trying {
            next,
            delay,
            deadline,
        } = &mut self.state
        else {
            return;
        };
        if now >= *deadline {
            log::error!(
                "GPU: the lost device was not replaced within {} s; no GPU frames until the next \
                 window",
                GPU_REBUILD_LIMIT.as_secs()
            );
            self.state = State::GaveUp;
            return;
        }
        *next = (now + *delay).min(*deadline);
        *delay = (*delay * 2).min(GPU_REBUILD_MAX_DELAY);
    }

    /// The window is gone, or another came: nothing is owed to the old one, and
    /// the count starts again.
    pub(crate) fn reset(&mut self) {
        *self = Self {
            made: self.made,
            ..Self::default()
        };
    }

    /// A new window's own try ended at `now`, with a `surface` or not.
    /// `lost`: whether the device there now is lost, `None` without one. With
    /// no surface for want of a working device, after some window had one: go
    /// on trying.
    pub(crate) fn window_attached(&mut self, surface: bool, lost: Option<bool>, now: Instant) {
        self.made |= lost.is_some();
        if surface || lost == Some(false) || !self.made {
            return;
        }
        self.state = State::Trying {
            next: now + GPU_REBUILD_FIRST_DELAY,
            delay: GPU_REBUILD_FIRST_DELAY * 2,
            deadline: now + GPU_REBUILD_LIMIT,
        };
    }

    /// Whether a window is on screen that lost its device: it may have no
    /// surface, and the loop must go on without one.
    pub(crate) fn active(&self) -> bool {
        !matches!(self.state, State::Idle)
    }

    /// How soon the loop must come back for [`due`](Self::due); `lost` as there.
    pub(crate) fn due_in(&self, lost: bool, now: Instant) -> Option<Duration> {
        match self.state {
            // Not looked at yet: the loss came to light after this turn's look.
            State::Idle => lost.then_some(Duration::ZERO),
            State::Trying { next, .. } => Some(next.saturating_duration_since(now)),
            State::GaveUp => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUICK: Duration = Duration::from_millis(20);

    fn ms(v: u64) -> Duration {
        Duration::from_millis(v)
    }

    /// The wait before the device after one that ran for `uptime` is made.
    fn lose_after(r: &mut GpuRecovery, uptime: Duration, now: &mut Instant) -> Option<Duration> {
        assert_eq!(r.due_in(true, *now), Some(Duration::ZERO), "looked at once");
        let lost_at = *now;
        while !r.due(Some(uptime), *now) {
            *now += r.due_in(true, *now)?;
        }
        r.replaced();
        assert_eq!(r.due_in(false, *now), None, "asleep on a working device");
        Some(*now - lost_at)
    }

    /// The desktop's waits and limit; a device that ran well has a fresh
    /// allowance; and a new window ends the giving up.
    #[test]
    fn a_device_lost_on_screen_is_replaced_by_the_desktops_rule() {
        let (mut r, mut now) = (GpuRecovery::default(), Instant::now());
        for wait in [0, 500, 1000] {
            assert_eq!(lose_after(&mut r, QUICK, &mut now), Some(ms(wait)));
        }
        let hour = Duration::from_secs(3600);
        assert_eq!(lose_after(&mut r, hour, &mut now), Some(ms(0)));
        for wait in [500, 1000, 2000] {
            assert_eq!(lose_after(&mut r, QUICK, &mut now), Some(ms(wait)));
        }
        assert_eq!(lose_after(&mut r, QUICK, &mut now), None, "given up");
        assert!(r.active() && !r.due(Some(QUICK), now + hour));
        r.reset();
        assert_eq!(lose_after(&mut r, QUICK, &mut now), Some(ms(0)));
    }

    /// A device that does not come back is tried for at growing intervals and
    /// for the last time at the limit; then the loop sleeps, until a new
    /// window, whose own try may fail too.
    #[test]
    fn a_device_that_stays_away_is_given_up_on_at_the_limit() {
        let (mut r, t0) = (GpuRecovery::default(), Instant::now());
        let (mut now, mut tries) = (t0, Vec::new());
        // The failed try dropped the device: `None` from then on.
        let mut lost = Some(Duration::from_secs(60));
        loop {
            assert!(r.due(lost.take(), now));
            tries.push((now - t0).as_millis());
            r.failed(now);
            match r.due_in(false, now) {
                Some(wait) => now += wait,
                None => break,
            }
        }
        assert_eq!(tries, [0, 100, 300, 700, 1500, 2500, 3500, 4500, 5000]);
        assert!(r.active(), "the window still has input and no surface");

        r.reset();
        r.window_attached(false, None, now);
        assert!(!r.active(), "no window has had a device: not tried for");

        r.window_attached(true, Some(false), now);
        r.reset();
        r.window_attached(false, Some(false), now);
        assert!(
            !r.active(),
            "the device works: the surface failed otherwise"
        );
        // Twice over: `reset` keeps that a device was made, also once a
        // failed try has left none.
        for lost in [Some(true), None] {
            r.reset();
            r.window_attached(false, lost, now);
            assert!(!r.due(None, now) && r.due(None, now + ms(100)));
            assert_eq!(r.due_in(false, now), Some(ms(100)));
        }

        // A try that took long: the wait counts from its end, and the limit
        // stays where it was.
        let ended = now + ms(3000);
        r.failed(ended);
        assert_eq!(r.due_in(false, ended), Some(ms(200)));
        r.failed(now + ms(4900));
        assert_eq!(r.due_in(false, now + ms(4900)), Some(ms(100)));
        r.failed(now + ms(7000));
        assert_eq!(r.due_in(false, now + ms(7000)), None);
    }
}
