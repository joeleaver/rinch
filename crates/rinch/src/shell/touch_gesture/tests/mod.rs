//! Synthetic finger scripts driven through the recogniser on the host.

use super::*;

mod momentum;
mod press;
mod velocity;

/// One short line per event, so a test can assert the *whole* emitted
/// sequence. The failures that matter here are extra events — a long press
/// that also clicks, a scroll that also opens a menu — and only an exact
/// sequence catches those.
fn summarize(events: &[PlatformEvent]) -> Vec<String> {
    events
        .iter()
        .map(|e| match e {
            PlatformEvent::MouseMove { x, y } => format!("move {x} {y}"),
            PlatformEvent::MouseDown { x, y, button } => format!("down {button:?} {x} {y}"),
            PlatformEvent::MouseUp { x, y, button } => format!("up {button:?} {x} {y}"),
            PlatformEvent::MouseWheel {
                x,
                y,
                delta_x,
                delta_y,
            } => format!("wheel {x} {y} {delta_x} {delta_y}"),
            PlatformEvent::PointerCancel => "cancel".to_string(),
            other => format!("{other:?}"),
        })
        .collect()
}

/// A finger driven off one base instant, so a test reads as a script and
/// holding still for half a second costs nothing.
struct Finger {
    gesture: TouchGesture,
    t0: Instant,
    events: Vec<PlatformEvent>,
}

impl Finger {
    fn new() -> Self {
        Self {
            gesture: TouchGesture::new(),
            t0: Instant::now(),
            events: Vec::new(),
        }
    }

    /// A motion event *and* the turn of the loop that consumed it, in that
    /// order, which is how `collect_input_events` runs: the drain first,
    /// then the clocks.
    fn act(&mut self, ms: u64, action: TouchAction, x: f32, y: f32) {
        let now = self.t0 + Duration::from_millis(ms);
        self.gesture.process(action, x, y, now, &mut self.events);
        self.gesture.tick_long_press(now, &mut self.events);
        self.gesture.tick_momentum(now, &mut self.events);
    }

    /// One turn of the event loop with nothing in the queue, which is where
    /// both clocks are driven — same order as `collect_input_events`.
    fn tick(&mut self, ms: u64) {
        let now = self.t0 + Duration::from_millis(ms);
        self.gesture.tick_long_press(now, &mut self.events);
        self.gesture.tick_momentum(now, &mut self.events);
    }

    /// Turn the loop every 16ms from `from_ms` until the fling settles.
    /// Answers the instant it settled on and how far the list travelled
    /// after `from_ms` — the two numbers every stall fixture below is
    /// about.
    fn coast_from(&mut self, from_ms: u64) -> (u64, f64) {
        let before = self.events.len();
        let mut t = from_ms;
        self.tick(t);
        while self.gesture.has_momentum() {
            t += 16;
            assert!(t < 60_000, "a fling that never settles is a hung list");
            self.tick(t);
        }
        let travelled = self.events[before..]
            .iter()
            .filter_map(|e| match e {
                PlatformEvent::MouseWheel { delta_y, .. } => Some(delta_y.abs()),
                _ => None,
            })
            .sum();
        (t, travelled)
    }

    /// Everything emitted since the gesture began.
    fn emitted(&self) -> Vec<String> {
        summarize(&self.events)
    }
}
