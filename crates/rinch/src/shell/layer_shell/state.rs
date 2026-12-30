//! A layer surface's position state and the origin a `Moved` reports.

use super::*;

/// A layer surface's position state (#1523): where rinch has put it, and
/// where the compositor has it.
///
/// A move sets the margins and commits at once, but the compositor keeps
/// reporting the pointer over the surface's old place until it has processed
/// that commit. The winit fork follows each margin commit with a
/// `wl_display.sync` and delivers a `WindowEvent::Moved` when its callback
/// is done, in order with the pointer's events: a pointer position before it
/// is over the old place, one after it over the new one. So every position
/// is read against [`LayerState::applied`], the origin the last `Moved`
/// reported, and none is dropped or counted twice. Reading them against the
/// position last *set* instead added each move again for every position
/// already on its way, and a fast drag swung further each way until the
/// window was off every screen. That holds for a **move**. A west or north
/// resize also changes the size, which the compositor applies with a later
/// buffer than the margin commit the sync follows, so at high pointer rates
/// (about 8 ms between events) it can still land off (#1604).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct LayerState {
    /// Top-left on its output, logical: its margins, as last set. `None`
    /// while the compositor centres it (no position was given yet).
    pub position: Option<(f64, f64)>,
    /// Where the compositor has the surface: the origin pointer positions
    /// are relative to. Follows [`Self::position`] once a `Moved` confirms it.
    applied: Option<(f64, f64)>,
    /// A move or resize following the pointer.
    pub gesture: Option<Gesture>,
    /// The app's own [`LayerSurface`] (#2413): it places the surface by its
    /// anchors and margins, so rinch runs no gesture, never re-anchors it,
    /// and has no position for it ([`Self::position`] stays `None`).
    pub app_placed: bool,
}

impl LayerState {
    /// A surface created at `position` (`None`: centred by the compositor).
    pub(crate) fn new(position: Option<(f64, f64)>) -> Self {
        LayerState {
            position,
            applied: position,
            gesture: None,
            app_placed: false,
        }
    }

    /// A surface the app places itself ([`Self::app_placed`]).
    pub(crate) fn app_placed() -> Self {
        LayerState {
            app_placed: true,
            ..Default::default()
        }
    }

    /// The surface is moved to `position`; the compositor has it once its
    /// `Moved` arrives.
    pub(crate) fn place(&mut self, position: (f64, f64)) {
        self.position = Some(position);
    }

    /// A surface the compositor centred, found at `position` and anchored
    /// there: it is where the compositor already has it.
    pub(crate) fn place_centred(&mut self, position: (f64, f64)) {
        self.position = Some(position);
        self.applied = Some(position);
    }

    /// The compositor has processed a move: pointer positions from here on
    /// are over the surface at `origin` (logical).
    pub(crate) fn moved(&mut self, origin: (f64, f64)) {
        self.applied = Some(origin);
    }

    /// Where the compositor has the surface.
    pub(crate) fn applied(&self) -> Option<(f64, f64)> {
        self.applied.or(self.position)
    }

    /// Whether a gesture follows `pointer` (`SurfacePointer::id`).
    pub(crate) fn gesture_follows(&self, pointer: u64) -> bool {
        self.gesture.is_some_and(|g| g.pointer == pointer)
    }

    /// `pointer` pressed, released or was taken away: a gesture of its is
    /// over. Another pointer's goes on (#3951).
    pub(crate) fn end_gesture_of(&mut self, pointer: u64) {
        if self.gesture_follows(pointer) {
            self.gesture = None;
        }
    }

    /// The position and size the gesture gives for the pointer at `local`
    /// (logical, over the surface as the compositor has it); `None` when no
    /// gesture is running.
    pub(crate) fn follow(&self, local: (f64, f64)) -> Option<((f64, f64), (f64, f64))> {
        Some(self.gesture?.update(local, self.applied()?))
    }
}

/// The origin a `WindowEvent::Moved` reports for a layer surface, logical:
/// the fork sends the margins times the scale, and margins are whole logical
/// pixels.
pub(crate) fn moved_origin(physical: (i32, i32), scale: f64) -> (f64, f64) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    (
        (physical.0 as f64 / scale).round(),
        (physical.1 as f64 / scale).round(),
    )
}
