//! Where a pointer is on an `<input type=range>`'s track, as Chrome's slider
//! reads it (Blink's `SliderThumbElement::SetPositionFromPoint`; #3730).
//!
//! The track runs across the input's content box, and the thumb is a 16px
//! square centred on the content box's middle line. The thumb's centre
//! follows the pointer: a pointer `x` from the content box's left edge sets
//! the fraction `(x - 8) / (width - 16)`, clamped to `0..=1` (from the
//! right in a right-to-left input), and the value is that fraction of the
//! range clamped onto the step ([`StepRange::range_value_at`]). Measured in
//! Chrome 159 on a 200px input from 0 to 100: a press 50px in sets 23,
//! 150px in sets 77, 192px in and beyond sets 100.
//!
//! This geometry is where `paint::range_control` draws the thumb, and what a
//! press and a drag are measured against, so a page that draws its own
//! slider over an `appearance: none` range lines up with it.

use super::step::StepRange;
use crate::node::{LayoutTree, Node, NodeTree};

/// The side of a range input's thumb, in CSS px (Chrome's default thumb).
pub const RANGE_THUMB_SIZE: f32 = 16.0;

/// The content-box width of a range input with an `auto` width: Chrome 159's
/// default track length (#3738).
pub const RANGE_DEFAULT_WIDTH: f32 = 129.0;

/// The content-box height of a range input with an `auto` height: its
/// thumb's (#3738).
pub const RANGE_DEFAULT_HEIGHT: f32 = RANGE_THUMB_SIZE;

/// A range input's intrinsic content size, `(width, height)`, or `None` for
/// any other element (#3738). Measured in Chrome 159: an unsized
/// `<input type=range>` has a 129x16 content box (with the UA sheet's 2px
/// margin, a 133x20 margin box), whatever its font, `direction` or
/// `appearance` (`none` too), and whether it is inline, `display: block`, a
/// flex or grid item or a float. An author `width` or `height` replaces one
/// axis and leaves the other (`width: 300px` is 300x16, no aspect ratio),
/// padding and border go outside it under `content-box`, and the box never
/// shrinks below it unless sized: 129 in a 50px container, 16 in a 5px flex
/// column, 129 as a `min-content` grid track.
///
/// Not modelled: a vertical `writing-mode`, under which Chrome swaps the
/// axes (16x129) and runs the track top to bottom (bottom to top in `rtl`).
/// rinch's Stylo build leaves `writing-mode` unparsed
/// (`layout.writing-mode.enabled` is off), so every range is horizontal here.
pub fn range_content_size(node: &Node) -> Option<(f32, f32)> {
    super::step::is_range_input(node).then_some((RANGE_DEFAULT_WIDTH, RANGE_DEFAULT_HEIGHT))
}

/// A range input's track: its content box, in the input's own border-box
/// space (the space `point_in_painted_box` maps a pointer into), and its
/// direction.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RangeTrack {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    /// Right to left: the minimum is at the right end.
    pub rtl: bool,
}

impl RangeTrack {
    /// The track of `node` as layout placed it.
    pub fn of(tree: &NodeTree, node: &Node) -> Self {
        Self::laid_out(&tree.taffy, node)
    }

    /// [`RangeTrack::of`], for a caller that holds only the layout.
    pub(crate) fn laid_out(taffy: &LayoutTree, node: &Node) -> Self {
        let (l, t, r, b) = crate::paint::content_box_insets_laid_out(taffy, node);
        Self {
            left: l,
            top: t,
            width: (node.layout.width - l - r).max(0.0),
            height: (node.layout.height - t - b).max(0.0),
            rtl: node.computed_style.direction_rtl,
        }
    }

    /// How far the thumb's left edge can travel: the content width less the
    /// thumb's. Negative in an input narrower than the thumb.
    fn travel(&self) -> f32 {
        self.width - RANGE_THUMB_SIZE
    }

    /// The fraction of the track a pointer at `x` sets.
    pub fn fraction_at(&self, x: f32) -> f64 {
        let travel = self.travel();
        let position = (x - self.left - RANGE_THUMB_SIZE / 2.0)
            .min(travel)
            .max(0.0);
        // An input no wider than its thumb has no travel: Chrome's ratio is
        // then 0 (0 over a negative size), the minimum's end.
        let ratio = if travel > 0.0 {
            (position / travel) as f64
        } else {
            0.0
        };
        if self.rtl { 1.0 - ratio } else { ratio }
    }

    /// The value a pointer at `x` sets.
    pub fn value_at(&self, range: &StepRange, x: f32) -> f64 {
        range.range_value_at(self.fraction_at(x))
    }

    /// Whether `(x, y)` is on the thumb drawn for `value`: a press there
    /// grabs it where it is, and only the moves after it set the value.
    pub fn thumb_contains(&self, range: &StepRange, value: f64, x: f32, y: f32) -> bool {
        let f = range.range_fraction(value) as f32;
        let f = if self.rtl { 1.0 - f } else { f };
        let left = self.left + f * self.travel();
        let top = self.top + (self.height - RANGE_THUMB_SIZE) / 2.0;
        (left..left + RANGE_THUMB_SIZE).contains(&x) && (top..top + RANGE_THUMB_SIZE).contains(&y)
    }
}

#[cfg(test)]
#[path = "range_track_tests.rs"]
mod tests;
