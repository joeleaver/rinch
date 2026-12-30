//! The move and resize gesture rinch runs for a Wayland layer surface
//! (issue #1523), which the compositor has none for: it follows the pointer
//! from the press to the release and sets the surface's margins and size,
//! keeping a resize inside the window's size limits (issue #3296).

use rinch_platform::ResizeDirection;

use crate::size_limits::SizeLimits;

/// The smallest size a resize gesture leaves, logical.
pub(crate) const MIN_SIZE: f64 = 16.0;

/// What a gesture changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GestureKind {
    Move,
    Resize(ResizeDirection),
}

/// A move or resize of a layer surface that follows the pointer from the
/// press that started it to the release (issue #1523). Positions are the
/// surface's top-left on its output, sizes its surface size, both logical.
///
/// The pointer is reported relative to the surface, and the surface moves
/// under it, so the pointer's place on the output is `applied + local`,
/// where `applied` is the position the compositor last applied (the
/// position committed with the last frame): a position set but not yet
/// committed has not moved the surface the pointer is reported against.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Gesture {
    pub kind: GestureKind,
    /// The pointer whose press started it (`SurfacePointer::id`): it follows
    /// that one alone, and only that one's press or release ends it (#3951).
    pub pointer: u64,
    /// The pointer on the output at the start.
    start_pointer: (f64, f64),
    start_position: (f64, f64),
    start_size: (f64, f64),
    /// The smallest size a resize leaves: [`MIN_SIZE`], or the window's
    /// minimum when it is larger ([`Self::within`]).
    min: (f64, f64),
    /// The largest size a resize leaves: unbounded, or the window's maximum.
    max: (f64, f64),
}

impl Gesture {
    /// Start at `pointer`'s `local` position over a surface at `position`
    /// of `size`.
    pub(crate) fn start(
        kind: GestureKind,
        pointer: u64,
        local: (f64, f64),
        position: (f64, f64),
        size: (f64, f64),
    ) -> Self {
        Gesture {
            kind,
            pointer,
            start_pointer: (position.0 + local.0, position.1 + local.1),
            start_position: position,
            start_size: size,
            min: (MIN_SIZE, MIN_SIZE),
            max: (f64::INFINITY, f64::INFINITY),
        }
    }

    /// This gesture with the window's size limits (`WindowProps::min_size`
    /// / `max_size`, issue #3296), in the gesture's unit (the display's
    /// logical px: [`SizeLimits::zoomed`]): a resize stops at them, its
    /// opposite edges staying put. Never below [`MIN_SIZE`].
    pub(crate) fn within(mut self, limits: SizeLimits) -> Self {
        if let Some((w, h)) = limits.min {
            self.min = (w.max(MIN_SIZE), h.max(MIN_SIZE));
        }
        if let Some((w, h)) = limits.max {
            self.max = (w.max(self.min.0), h.max(self.min.1));
        }
        self
    }

    /// The position and size for the pointer at `local` over the surface
    /// as last applied at `applied`.
    pub(crate) fn update(
        &self,
        local: (f64, f64),
        applied: (f64, f64),
    ) -> ((f64, f64), (f64, f64)) {
        let dx = (applied.0 + local.0 - self.start_pointer.0).round();
        let dy = (applied.1 + local.1 - self.start_pointer.1).round();
        let (x0, y0) = self.start_position;
        let (w0, h0) = self.start_size;
        let dir = match self.kind {
            GestureKind::Move => return ((x0 + dx, y0 + dy), (w0, h0)),
            GestureKind::Resize(dir) => dir,
        };
        use ResizeDirection as D;
        let west = matches!(dir, D::West | D::NorthWest | D::SouthWest);
        let east = matches!(dir, D::East | D::NorthEast | D::SouthEast);
        let north = matches!(dir, D::North | D::NorthEast | D::NorthWest);
        let south = matches!(dir, D::South | D::SouthEast | D::SouthWest);
        let width = |w: f64| w.clamp(self.min.0, self.max.0);
        let height = |h: f64| h.clamp(self.min.1, self.max.1);
        // An edge that moves takes the position with it; the opposite edge
        // stays where it was, also once the size reaches a limit.
        let (x, w) = if west {
            let w = width(w0 - dx);
            (x0 + w0 - w, w)
        } else if east {
            (x0, width(w0 + dx))
        } else {
            (x0, w0)
        };
        let (y, h) = if north {
            let h = height(h0 - dy);
            (y0 + h0 - h, h)
        } else if south {
            (y0, height(h0 + dy))
        } else {
            (y0, h0)
        };
        ((x, y), (w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A move keeps the grabbed point under the pointer: off the identity,
    /// the surface at (100, 50), grabbed at (10, 7), pointer moved by
    /// (+33, -12) — reported against the surface as last applied.
    #[test]
    fn a_move_follows_the_pointer_against_the_applied_position() {
        let g = Gesture::start(
            GestureKind::Move,
            1,
            (10.0, 7.0),
            (100.0, 50.0),
            (200.0, 80.0),
        );
        // Not applied yet: the surface is still at (100, 50).
        assert_eq!(
            g.update((43.0, -5.0), (100.0, 50.0)),
            ((133.0, 38.0), (200.0, 80.0))
        );
        // Applied: the same pointer is reported at the grab point again.
        assert_eq!(
            g.update((10.0, 7.0), (133.0, 38.0)),
            ((133.0, 38.0), (200.0, 80.0))
        );
    }

    /// Each edge: the opposite edge stays put, also at the minimum size.
    #[test]
    fn a_resize_moves_only_the_dragged_edges() {
        use ResizeDirection as D;
        let start = |d| {
            Gesture::start(
                GestureKind::Resize(d),
                1,
                (0.0, 0.0),
                (100.0, 50.0),
                (200.0, 80.0),
            )
        };
        let at = (100.0, 50.0);
        // East/south grow from the top-left.
        assert_eq!(
            start(D::SouthEast).update((25.0, 9.0), at),
            ((100.0, 50.0), (225.0, 89.0))
        );
        // West: the right edge (300) stays.
        assert_eq!(
            start(D::West).update((-30.0, 4.0), at),
            ((70.0, 50.0), (230.0, 80.0))
        );
        // North at the minimum: the bottom edge (130) stays.
        assert_eq!(
            start(D::North).update((0.0, 500.0), at),
            ((100.0, 130.0 - MIN_SIZE), (200.0, MIN_SIZE))
        );
        // East and south at the minimum: the top-left stays.
        assert_eq!(
            start(D::SouthEast).update((-500.0, -500.0), at),
            ((100.0, 50.0), (MIN_SIZE, MIN_SIZE))
        );
        assert_eq!(
            start(D::NorthWest).update((10.0, 10.0), at),
            ((110.0, 60.0), (190.0, 70.0))
        );
    }

    /// #3296: a resize stops at the window's limits, and the edge opposite
    /// the dragged one stays put there, as it does at [`MIN_SIZE`].
    #[test]
    fn a_resize_stops_at_the_windows_limits() {
        use ResizeDirection as D;
        let limits = SizeLimits {
            min: Some((150.0, 60.0)),
            max: Some((260.0, 120.0)),
        };
        let start = |d| {
            Gesture::start(
                GestureKind::Resize(d),
                1,
                (0.0, 0.0),
                (100.0, 50.0),
                (200.0, 80.0),
            )
            .within(limits)
        };
        let at = (100.0, 50.0);
        // Grown past the maximum from the bottom-right: the top-left stays.
        assert_eq!(
            start(D::SouthEast).update((500.0, 500.0), at),
            ((100.0, 50.0), (260.0, 120.0))
        );
        // Shrunk past the minimum from the top-left: the bottom-right edge
        // (300, 130) stays.
        assert_eq!(
            start(D::NorthWest).update((400.0, 400.0), at),
            ((150.0, 70.0), (150.0, 60.0))
        );
        // Grown past the maximum from the west: the right edge (300) stays.
        assert_eq!(
            start(D::West).update((-300.0, 0.0), at),
            ((40.0, 50.0), (260.0, 80.0))
        );
        // Inside the limits it is the gesture it was.
        assert_eq!(
            start(D::SouthEast).update((25.0, 9.0), at),
            ((100.0, 50.0), (225.0, 89.0))
        );
        // A move ignores them.
        let moved = Gesture::start(GestureKind::Move, 1, (0.0, 0.0), at, (200.0, 80.0))
            .within(limits)
            .update((500.0, 0.0), at);
        assert_eq!(moved, ((600.0, 50.0), (200.0, 80.0)));
    }

    /// A minimum below [`MIN_SIZE`] does not lower it; a maximum below the
    /// minimum is raised to it.
    #[test]
    fn the_gestures_own_minimum_and_order_hold_under_limits() {
        use ResizeDirection as D;
        let g = Gesture::start(
            GestureKind::Resize(D::SouthEast),
            1,
            (0.0, 0.0),
            (0.0, 0.0),
            (100.0, 100.0),
        );
        let tiny = g.within(SizeLimits {
            min: Some((1.0, 1.0)),
            max: None,
        });
        assert_eq!(
            tiny.update((-500.0, -500.0), (0.0, 0.0)).1,
            (MIN_SIZE, MIN_SIZE)
        );
        let crossed = g.within(SizeLimits {
            min: Some((80.0, 80.0)),
            max: Some((40.0, 40.0)),
        });
        assert_eq!(crossed.update((500.0, -500.0), (0.0, 0.0)).1, (80.0, 80.0));
    }
}
