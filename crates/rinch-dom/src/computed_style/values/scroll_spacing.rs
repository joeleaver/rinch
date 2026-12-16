//! `scroll-padding` and `scroll-margin` (css-scroll-snap-1 §5): the insets a
//! scroll container's scrollport is reduced by, and the outsets a box is
//! grown by, when a box is scrolled into view.
//!
//! Stylo 0.22 parsed both for Gecko only, so the servo build dropped them at
//! parse; rinch's Stylo fork parses them behind `layout.unimplemented`, which
//! rinch turns on (`docs/internals/dependencies.md`, "Stylo Fork"). The
//! scroll into view (`rinch/src/app/scroll_into_view.rs`) reads them: a
//! scroller's `nearest` scroll brings the target, grown by its
//! `scroll-margin`, into the scrollport less the scroller's
//! `scroll-padding`, as Chrome's `scrollIntoView` and focus scroll do.
//! Scroll snapping (`crate::scroll_snap`) reads them too: the snapport and
//! each snap area.

use serde::Serialize;

use super::LengthPercentageAutoValue;

/// A scroll container's `scroll-padding`, its four physical sides (Stylo
/// maps the logical longhands onto them). Each is `auto`, a length, a
/// percentage of the scrollport's size along its axis, or a mix of the two.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ScrollPaddingValue {
    pub top: LengthPercentageAutoValue,
    pub right: LengthPercentageAutoValue,
    pub bottom: LengthPercentageAutoValue,
    pub left: LengthPercentageAutoValue,
}

/// Sides in px, `[top, right, bottom, left]`.
pub type ScrollSidesPx = [f64; 4];

impl ScrollPaddingValue {
    /// The insets, in px, of a scrollport `width` x `height`: a percentage
    /// of the scrollport's width for `left` and `right` and of its height
    /// for `top` and `bottom`, and `auto` 0, as in Chrome (css-scroll-snap-1
    /// leaves `auto` to the UA). Never negative. Worked in `f64`, the
    /// scroll offsets' type: in `f32` a `calc()` sum is off by a few
    /// millionths of a pixel, past the slack the device-pixel snap of a
    /// scroll offset allows, and the scroll would stop a pixel short.
    pub fn resolve(&self, width: f64, height: f64) -> ScrollSidesPx {
        let side = |v: LengthPercentageAutoValue, basis: f64| {
            let px = match v {
                LengthPercentageAutoValue::Auto => 0.0,
                LengthPercentageAutoValue::Length(px) => f64::from(px),
                LengthPercentageAutoValue::Percent(pct) => f64::from(pct) * basis,
                LengthPercentageAutoValue::Calc { px, pct } => {
                    f64::from(px) + f64::from(pct) * basis
                }
            };
            px.max(0.0)
        };
        [
            side(self.top, height),
            side(self.right, width),
            side(self.bottom, height),
            side(self.left, width),
        ]
    }
}

/// A box's `scroll-margin`, its four physical sides in px. Lengths only
/// (css-scroll-snap-1 §5.2), and they may be negative.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ScrollMarginValue {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl ScrollMarginValue {
    /// The sides in px, `[top, right, bottom, left]`.
    pub fn px(&self) -> ScrollSidesPx {
        [self.top, self.right, self.bottom, self.left].map(f64::from)
    }

    /// Whether every side is zero.
    pub fn is_zero(&self) -> bool {
        self.px() == [0.0; 4]
    }
}
