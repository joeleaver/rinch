//! Where a dropdown goes: the pure placement decision of [`super::arm`]
//! (issue #1764), its geometry types and the collision rules (#2168).

/// Space kept between a dropdown and the viewport's edge.
pub(crate) const EDGE_MARGIN: f32 = 8.0;

/// The side of the anchor a dropdown opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    fn opposite(self) -> Side {
        match self {
            Side::Top => Side::Bottom,
            Side::Bottom => Side::Top,
            Side::Left => Side::Right,
            Side::Right => Side::Left,
        }
    }

    /// Whether the dropdown is above or below the anchor (its cross axis is
    /// horizontal).
    pub(crate) fn vertical(self) -> bool {
        matches!(self, Side::Top | Side::Bottom)
    }
}

/// Where on the cross axis a dropdown is aligned with its anchor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Align {
    Start,
    Center,
    End,
}

/// A box in viewport-relative logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// What [`decide`] answers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Decision {
    /// The side the dropdown goes on.
    pub side: Side,
    /// Its start on the cross axis: its left edge for a top or bottom
    /// dropdown, its top edge for a left or right one.
    pub cross: f32,
    /// A `max-height` when it fits on neither side (top/bottom only).
    pub cap: Option<f32>,
}

/// Which corrections [`decide`] makes, and the space it keeps from the
/// viewport's edge when it makes one (#2168: each is a `Popover` prop).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Collision {
    /// Open on the opposite side when the dropdown does not fit on its own
    /// but fits there (Floating UI's `flip`). Off, it stays on its side,
    /// capped to the room there when it is a top or bottom one.
    pub flip: bool,
    /// Move it back inside the viewport along the cross axis when it runs
    /// past an edge (Floating UI's `shift`). Off, it keeps its natural
    /// alignment with the anchor.
    pub shift: bool,
    /// Space kept from the viewport's edge by a shift and a cap.
    pub padding: f32,
}

impl Default for Collision {
    fn default() -> Self {
        Self {
            flip: true,
            shift: true,
            padding: EDGE_MARGIN,
        }
    }
}

/// Where a `size` dropdown goes against `anchor` in a `viewport`, `offset`
/// px off the anchor, preferring `side`, under the `collision` rules.
pub(crate) fn decide(
    anchor: Rect,
    size: (f32, f32),
    viewport: (f32, f32),
    side: Side,
    align: Align,
    offset: f32,
    collision: Collision,
) -> Decision {
    let margin = collision.padding;
    let (w, h) = size;
    let (vw, vh) = viewport;
    // The room on a side, keeping `keep` from the viewport's edge.
    let room = |s: Side, keep: f32| match s {
        Side::Bottom => vh - keep - (anchor.y + anchor.h + offset),
        Side::Top => anchor.y - offset - keep,
        Side::Right => vw - keep - (anchor.x + anchor.w + offset),
        Side::Left => anchor.x - offset - keep,
    };
    let need = if side.vertical() { h } else { w };
    let opposite = side.opposite();
    // "Fits" is inside the viewport itself: a dropdown that fits is left
    // where the caller put it, margin or not. The margin is kept by what
    // moves one: a cap, and a shift.
    let (side_used, cap) = if need <= room(side, 0.0) {
        (side, None)
    } else if !collision.flip {
        // Kept on its side: capped to the room there, as one that fits on
        // neither side is.
        (side, side.vertical().then(|| room(side, margin).max(0.0)))
    } else if need <= room(opposite, 0.0) {
        (opposite, None)
    } else {
        let s = if room(opposite, margin) > room(side, margin) {
            opposite
        } else {
            side
        };
        (s, side.vertical().then(|| room(s, margin).max(0.0)))
    };
    let (a0, alen, len, vlen) = if side.vertical() {
        (anchor.x, anchor.w, w, vw)
    } else {
        (anchor.y, anchor.h, h, vh)
    };
    let natural = match align {
        Align::Start => a0,
        Align::Center => a0 + alen / 2.0 - len / 2.0,
        Align::End => a0 + alen - len,
    };
    let max = vlen - margin - len;
    let cross = if !collision.shift || (natural >= 0.0 && natural + len <= vlen) {
        natural
    } else if max < margin {
        margin
    } else {
        natural.clamp(margin, max)
    };
    Decision {
        side: side_used,
        cross,
        cap,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VP: (f32, f32) = (800.0, 480.0);

    fn trigger(x: f32, y: f32) -> Rect {
        Rect {
            x,
            y,
            w: 40.0,
            h: 20.0,
        }
    }

    #[test]
    fn it_stays_below_when_it_fits() {
        let d = decide(
            trigger(100.0, 50.0),
            (222.0, 322.0),
            VP,
            Side::Bottom,
            Align::Start,
            4.0,
            Collision::default(),
        );
        assert_eq!(
            d,
            Decision {
                side: Side::Bottom,
                cross: 100.0,
                cap: None
            }
        );
    }

    #[test]
    fn it_flips_up_and_shifts_left_at_the_bottom_right_corner() {
        let d = decide(
            trigger(700.0, 430.0),
            (222.0, 322.0),
            VP,
            Side::Bottom,
            Align::Start,
            4.0,
            Collision::default(),
        );
        assert_eq!(
            d,
            Decision {
                side: Side::Top,
                cross: 800.0 - 8.0 - 222.0,
                cap: None
            }
        );
    }

    #[test]
    fn a_preferred_top_that_does_not_fit_flips_down() {
        let d = decide(
            trigger(300.0, 30.0),
            (200.0, 100.0),
            VP,
            Side::Top,
            Align::Center,
            8.0,
            Collision::default(),
        );
        assert_eq!(d.side, Side::Bottom);
        assert_eq!(d.cross, 300.0 + 20.0 - 100.0);
    }

    #[test]
    fn taller_than_both_sides_takes_the_larger_and_is_capped() {
        // 150 above (minus offset and margin), 290 below.
        let d = decide(
            trigger(10.0, 162.0),
            (200.0, 400.0),
            VP,
            Side::Top,
            Align::Start,
            4.0,
            Collision::default(),
        );
        assert_eq!(d.side, Side::Bottom);
        assert_eq!(d.cap, Some(480.0 - 8.0 - (162.0 + 20.0 + 4.0)));
        assert_eq!(d.cross, 10.0);
    }

    #[test]
    fn a_left_edge_shifts_right_and_a_wide_one_starts_at_the_margin() {
        let d = decide(
            trigger(2.0, 40.0),
            (200.0, 50.0),
            VP,
            Side::Bottom,
            Align::Center,
            8.0,
            Collision::default(),
        );
        assert_eq!(d.cross, 8.0);
        let d = decide(
            trigger(400.0, 40.0),
            (900.0, 50.0),
            VP,
            Side::Bottom,
            Align::End,
            8.0,
            Collision::default(),
        );
        assert_eq!(d.cross, 8.0);
    }

    #[test]
    fn one_that_fits_within_the_margin_is_not_moved() {
        // Flush with the left edge, and 2px from the bottom: it fits.
        let d = decide(
            trigger(0.0, 340.0),
            (200.0, 114.0),
            VP,
            Side::Bottom,
            Align::Start,
            4.0,
            Collision::default(),
        );
        assert_eq!(
            d,
            Decision {
                side: Side::Bottom,
                cross: 0.0,
                cap: None
            }
        );
    }

    #[test]
    fn a_right_side_flips_left_and_shifts_vertically() {
        let d = decide(
            trigger(700.0, 460.0),
            (150.0, 60.0),
            VP,
            Side::Right,
            Align::Start,
            8.0,
            Collision::default(),
        );
        assert_eq!(d.side, Side::Left);
        assert_eq!(d.cross, 480.0 - 8.0 - 60.0);
        assert_eq!(d.cap, None);
    }

    #[test]
    fn without_flip_it_stays_on_its_side_and_is_capped_there() {
        // The bottom-right corner case above, which flips up by default.
        let no_flip = Collision {
            flip: false,
            ..Collision::default()
        };
        let d = decide(
            trigger(700.0, 430.0),
            (222.0, 322.0),
            VP,
            Side::Bottom,
            Align::Start,
            4.0,
            no_flip,
        );
        assert_eq!(d.side, Side::Bottom);
        assert_eq!(
            d.cap,
            Some((480.0f32 - 8.0 - (430.0 + 20.0 + 4.0)).max(0.0))
        );
        assert_eq!(d.cross, 800.0 - 8.0 - 222.0, "still shifted");
    }

    #[test]
    fn without_shift_it_keeps_its_natural_cross_position() {
        let no_shift = Collision {
            shift: false,
            ..Collision::default()
        };
        let d = decide(
            trigger(700.0, 430.0),
            (222.0, 322.0),
            VP,
            Side::Bottom,
            Align::Start,
            4.0,
            no_shift,
        );
        assert_eq!(d.side, Side::Top, "still flipped");
        assert_eq!(
            d.cross, 700.0,
            "start-aligned with the trigger, past the edge"
        );
    }

    #[test]
    fn the_collision_padding_is_the_space_a_shift_keeps() {
        let wide = Collision {
            padding: 24.0,
            ..Collision::default()
        };
        let d = decide(
            trigger(2.0, 40.0),
            (200.0, 50.0),
            VP,
            Side::Bottom,
            Align::Center,
            8.0,
            wide,
        );
        assert_eq!(d.cross, 24.0);
    }
}
