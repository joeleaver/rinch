//! `CaptureConfig::max_fps` for a PipeWire screencast.
//!
//! A screencast sends a buffer only when the picture changes. So a buffer
//! that comes too soon after the last delivered one cannot simply be
//! dropped: if the screen then goes still, it is the last picture there
//! will be, and the far side would keep the one before it. A buffer that
//! comes too soon is held instead (the newest one wins), and the capture
//! loop's timer delivers it once its turn comes ([`Throttle::due`]).

use std::time::{Duration, Instant};

/// When a frame may be delivered, at most `max_fps` a second.
pub(super) struct Throttle {
    gap: Option<Duration>,
    last: Option<Instant>,
}

impl Throttle {
    /// `max_fps` 0 is no limit.
    pub(super) fn new(max_fps: u32) -> Self {
        Self {
            gap: (max_fps > 0).then(|| Duration::from_secs(1) / max_fps),
            last: None,
        }
    }

    /// Whether a frame may be delivered at `now`. A buffer up to an eighth
    /// of a gap early still counts as on time: a 60 Hz source's buffers
    /// jitter around their 16.7 ms ticks, and a strict `>=` turned 15 fps
    /// into about 12.
    pub(super) fn due(&self, now: Instant) -> bool {
        match (self.gap, self.last) {
            (Some(gap), Some(last)) => now.saturating_duration_since(last) >= gap - gap / 8,
            _ => true,
        }
    }

    /// A frame was delivered at `now`.
    pub(super) fn delivered(&mut self, now: Instant) {
        self.last = Some(now);
    }

    /// How often the capture loop checks for a held frame (and for a stop):
    /// half a gap, so a held frame waits at most half a gap past its turn,
    /// and never more than 100 ms (nor under 1 ms: a zero interval would
    /// disarm the timer, and the stop with it).
    pub(super) fn tick(&self) -> Duration {
        let max = Duration::from_millis(100);
        self.gap
            .map_or(max, |gap| (gap / 2).clamp(Duration::from_millis(1), max))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_limit_is_always_due_and_ticks_at_100_ms() {
        let mut t = Throttle::new(0);
        let now = Instant::now();
        t.delivered(now);
        assert!(t.due(now));
        assert_eq!(t.tick(), Duration::from_millis(100));
    }

    #[test]
    fn a_frame_is_due_a_gap_after_the_last_less_an_eighth() {
        let mut t = Throttle::new(10); // a 100 ms gap
        let start = Instant::now();
        assert!(t.due(start), "the first frame is always due");
        t.delivered(start);
        assert!(!t.due(start + Duration::from_millis(50)));
        assert!(!t.due(start + Duration::from_millis(87)));
        assert!(t.due(start + Duration::from_millis(88)));
        assert!(t.due(start + Duration::from_millis(500)));
        assert_eq!(t.tick(), Duration::from_millis(50));
        assert_eq!(Throttle::new(u32::MAX).tick(), Duration::from_millis(1));
    }

    /// 60 Hz buffers with a millisecond of jitter, throttled to 15 fps,
    /// deliver every fourth one: 15 a second, not 12.
    #[test]
    fn a_jittery_60_hz_source_at_15_fps_gives_15_a_second() {
        let mut t = Throttle::new(15);
        let start = Instant::now();
        let mut delivered = 0;
        for i in 0..60u64 {
            let jitter = if i % 2 == 0 { 0 } else { 1_000 };
            let now = start + Duration::from_micros(i * 16_667 + jitter)
                - Duration::from_micros(if i % 4 == 0 { 1_000 } else { 0 });
            if t.due(now) {
                t.delivered(now);
                delivered += 1;
            }
        }
        assert_eq!(delivered, 15);
    }
}
