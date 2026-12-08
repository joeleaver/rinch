//! Sizing atomic inlines: fit checks, shrink-to-fit margins, percentage padding and margins, and
//! `AtomicContributions`.

use super::*;

/// Whether an atomic inline whose max-content width is `max` fits a line
/// `stretch` wide — the first half of its shrink-to-fit width
/// `min(max-content, max(min-content, stretch))` (#658). See
/// `RinchDocument::resolve_root_width_keyword` for the pixel of tolerance.
pub(crate) fn atomic_inline_fits(max: f32, stretch: f32) -> bool {
    max <= stretch + 1.0
}

/// The second half: the width a box that does not fit `stretch` is capped
/// at, or `None` when that is within a pixel of its max-content width (it
/// then keeps that).
pub(crate) fn atomic_inline_capped_width(min: f32, max: f32, stretch: f32) -> Option<f32> {
    let fit = stretch.max(min);
    (fit + 1.0 < max).then_some(fit)
}

/// What an atomic inline's own percentage inline sizes are resolved against
/// in a measure. See `RinchDocument::own_percentage_widths`.
#[derive(Clone, Copy)]
pub(super) enum OwnPercentageBasis {
    /// Resolve against this containing-block width (`None`: not known yet).
    ContainingBlock(Option<f32>),
    /// The box is laid out at a width already resolved and pinned.
    PinnedWidth,
}

/// An atomic inline's own percentage inline sizes as the Taffy values they
/// take against its containing block (#2140, #2146); `None` for a field left
/// as it is. See `RinchDocument::own_percentage_widths`.
pub(super) struct OwnPercentageWidths {
    pub(super) width: Option<taffy::Dimension>,
    pub(super) min: Option<taffy::LengthPercentageAuto>,
    pub(super) max: Option<taffy::LengthPercentageAuto>,
}

/// Whether an atomic inline's width is the plain shrink-to-fit of its
/// content, which an IFC measure can work out for any line width from the
/// box's min- and max-content sizes (#1476): an `auto` width, no percentage
/// `min-`/`max-width` (whose basis is the containing block), and margins that
/// are lengths. Returns the horizontal margins.
pub(crate) fn plain_shrink_to_fit_margins(
    style: &crate::computed_style::ComputedStyle,
) -> Option<f32> {
    use crate::computed_style::DimensionValue::{Auto, Calc, Percent};
    use crate::computed_style::LengthPercentageAutoValue as M;
    if !matches!(style.width, Auto)
        || matches!(style.min_width, Percent(_) | Calc { .. })
        || matches!(style.max_width, Percent(_) | Calc { .. })
        // Its min- and max-content sizes are measured with no basis for
        // the padding, which is resolved only against its containing block
        // (#1480): it is lined up at the size it has.
        || has_percentage_padding(style)
    {
        return None;
    }
    let margin = |m: M| match m {
        M::Auto => Some(0.0),
        M::Length(px) => Some(px),
        _ => None,
    };
    Some(margin(style.margin_left)? + margin(style.margin_right)?)
}

/// Whether a padding of this style is a percentage, alone or in a `calc()`:
/// of the containing block's width on every side.
pub(crate) fn has_percentage_padding(style: &crate::computed_style::ComputedStyle) -> bool {
    use crate::computed_style::LengthPercentageValue::{Calc, Percent};
    [
        style.padding_top,
        style.padding_right,
        style.padding_bottom,
        style.padding_left,
    ]
    .iter()
    .any(|p| matches!(p, Percent(_) | Calc { .. }))
}

/// The margins of an atomic inline whose `width` is a percentage, when they
/// are lengths or `auto`. Such a box's percentage is cyclic in a min-content
/// measure of the line it sits on, so there it contributes as `auto` does:
/// its min-content width (css-sizing-3 §5.2.1). An email's "responsive
/// columns" are exactly this, `display: inline-block; width: 100%` tables in
/// a cell: lined up at their one-line width instead, they made the cell, and
/// the table, as wide as their longest paragraph (#2159). A percentage
/// `min-width` or `max-width` is as cyclic there, and changes nothing: a
/// cyclic `max-width` is `none` and a cyclic `min-width` 0 in a min-content
/// contribution. MJML writes `width: 100%; max-width: 100%` on every column.
pub(crate) fn percent_width_margins(style: &crate::computed_style::ComputedStyle) -> Option<f32> {
    use crate::computed_style::DimensionValue::Percent;
    use crate::computed_style::LengthPercentageAutoValue as M;
    if !matches!(style.width, Percent(_)) {
        return None;
    }
    let margin = |m: M| match m {
        M::Auto => Some(0.0),
        M::Length(px) => Some(px),
        _ => None,
    };
    Some(margin(style.margin_left)? + margin(style.margin_right)?)
}

/// Whether an atomic inline's min-content width is measured and kept
/// (`AtomicInlineCaches::atomic_min_content`): a plain shrink-to-fit box, or one with
/// a percentage width ([`percent_width_margins`]).
pub(super) fn keeps_min_content(style: &crate::computed_style::ComputedStyle) -> bool {
    plain_shrink_to_fit_margins(style).is_some() || percent_width_margins(style).is_some()
}

/// What an IFC **measure** needs to size the atomic inlines on its lines
/// (#1476).
///
/// The paint layout lines an atomic inline up at the size it has
/// (`Node::layout`). A measure answers a question about a width the box may
/// never be laid out at — "how narrow can this be", "how wide would it like
/// to be", "how tall is it at 400px" — and CSS answers each from what the box
/// *contributes* at that width: its min-content size, its max-content size,
/// or its shrink-to-fit size `min(max-content, max(min-content, width))`.
/// Lined up at its current size instead, a box made every container sized
/// from that answer (a flex item, a grid `auto` track, a shrink-to-fit
/// absolute box, another `auto` atomic inline) as wide as itself, so the cap
/// `resolve_percentage_inline_blocks` puts on it could never bind — and once
/// one was capped, the container stayed that narrow when there was room
/// again.
///
/// Only for a box whose width is the plain shrink-to-fit of its content
/// ([`plain_shrink_to_fit_margins`]); any other is lined up at the size it
/// has, as before.
pub(crate) struct AtomicContributions<'a> {
    /// The width the measure breaks lines at: `None` for max-content,
    /// `Some(0.0)` for min-content.
    pub wrap_width: Option<f32>,
    /// `AtomicInlineCaches::atomic_min_content`.
    pub min_content: &'a HashMap<RawNodeId, f32>,
    /// `AtomicInlineCaches::keyword_inline_cb_width`: the containing-block width each
    /// resolved box was last resolved against.
    pub resolved_at: &'a HashMap<RawNodeId, f32>,
    /// `AtomicInlineCaches::percent_inline_cb_width`: the same for each box with a
    /// percentage inline size.
    pub percent_resolved_at: &'a HashMap<RawNodeId, f32>,
    /// `AtomicInlineCaches::atomic_min_requests`.
    pub requests: &'a std::cell::RefCell<Vec<RawNodeId>>,
    /// Whether this is the content measure of a box sized to fit its
    /// content: the box whose lines these are has no width yet (the measure
    /// is handed no known width), so a percentage of it has no basis. Only
    /// then is a
    /// compressible picture lined up at its shrink-to-fit size
    /// ([`crate::replaced::compressed_inline_fit`]); in a line of a box
    /// with a width it keeps the size resolved against that width, and
    /// overflows the line as in Chrome (#2445 review).
    pub fits_compressible: bool,
    /// Whether a percentage of the box's own width is cyclic in this
    /// measure, and counts 0 (#2628: a percentage `text-indent`): it sizes a
    /// box to fit ([`Self::fits_compressible`]) outside the layout run. In
    /// the layout run the box is laid out at its available width, which is
    /// then the basis.
    pub percent_cyclic: bool,
    /// The box's width when the measure is handed it: what a percentage of
    /// it is of, whatever room the lines are broken in.
    pub known_width: Option<f32>,
    /// Set when a compressible picture was lined up at its shrink-to-fit
    /// size: the measure is then not the one a line of the same width with
    /// a percentage basis gives, and is cached apart from it.
    pub fitted: std::cell::Cell<bool>,
}

impl AtomicContributions<'_> {
    /// The size to line atomic inline `id` up at.
    pub(super) fn size(&self, id: RawNodeId, node: &Node) -> (f32, f32) {
        let layout = (node.layout.width, node.layout.height);
        // Where the box was last resolved, if it has been since it was last
        // measured as `auto`. Only then can it have another size than its
        // natural one, and only then is the recorded one current: a box
        // that became an atomic inline by a restyle has never been measured
        // as one, and the size it was laid out at stands.
        let resolved_at = if self.resolved_at.is_empty() {
            None
        } else {
            self.resolved_at.get(&id).copied()
        };
        let natural = match resolved_at {
            Some(_) => node.natural_inline_size,
            None => layout,
        };
        // A box that has the width asked for is lined up as it is: its
        // height is then the real one (a box laid out again around a capped
        // one inside it keeps its width and grows).
        let at = |width: f32, height: f32| {
            if (width - layout.0).abs() <= 0.5 {
                layout
            } else {
                (width, height)
            }
        };
        let Some(wrap) = self.wrap_width else {
            // A percentage inline size is cyclic in a max-content measure
            // too, so the box contributes as `auto` does: its natural size,
            // not the width it was last resolved to (regress-017). Lined up
            // at that width, a table's `width: 100%` pictures gave their
            // columns the widths they had been resolved to, and a picture
            // that arrived after the first layout (measured at its natural
            // width) took a wider share than the ones before it: the columns
            // depended on the order the pictures loaded in.
            if !self.percent_resolved_at.is_empty() && self.percent_resolved_at.contains_key(&id) {
                let (w, h) = node.natural_inline_size;
                return at(w, h);
            }
            // Max-content: the box's own max-content size, whatever it has
            // been capped at since.
            return if natural == layout
                || plain_shrink_to_fit_margins(&node.computed_style).is_none()
            {
                layout
            } else {
                at(natural.0, natural.1)
            };
        };
        // A compressible replaced element contributes no min-content width
        // (css-sizing-3 §5.2.2, #2398).
        if wrap <= 0.0
            && let Some(width) = crate::replaced::compressed_inline_min_content(node)
        {
            return (width, layout.1);
        }
        // At a definite width, its shrink-to-fit contribution (#2424).
        if wrap > 0.0
            && self.fits_compressible
            && let Some(size) = crate::replaced::compressed_inline_fit(node, layout, wrap)
        {
            self.fitted.set(true);
            return size;
        }
        // A percentage width in a min-content measure is cyclic: the box
        // contributes its min-content width, as `auto` does (#2159).
        if wrap <= 0.0
            && let Some(margins) = percent_width_margins(&node.computed_style)
        {
            return match self.min_content.get(&id) {
                Some(&min_width) => (min_width + margins, layout.1),
                None => {
                    self.requests.borrow_mut().push(id);
                    layout
                }
            };
        }
        // Resolved against exactly this width: the size it has is the answer
        // (and the one the paint layout will use).
        if resolved_at.is_some_and(|w| (w - wrap).abs() < 0.01) {
            // Capped: its margin box, as below.
            return match plain_shrink_to_fit_margins(&node.computed_style) {
                Some(margins) if layout.0 + 0.5 < natural.0 => (layout.0 + margins, layout.1),
                _ => layout,
            };
        }
        let Some(margins) = plain_shrink_to_fit_margins(&node.computed_style) else {
            return layout;
        };
        let stretch = (wrap - margins).max(0.0);
        if atomic_inline_fits(natural.0, stretch) {
            return at(natural.0, natural.1);
        }
        let Some(&min_width) = self.min_content.get(&id) else {
            // Not measured yet, and a measure cannot start a compute: line
            // it up at its max-content size, as before #1476, and ask.
            self.requests.borrow_mut().push(id);
            return at(natural.0, natural.1);
        };
        // A capped box is lined up at its **margin box**: the line is then
        // as wide as what the box takes of it, so a container sized from
        // this answer leaves the box the width it was capped at here once
        // its margins come out again. (A box that fits is lined up without
        // them, as the paint layout lines every box up.)
        match atomic_inline_capped_width(min_width, natural.0, stretch) {
            None => at(natural.0, natural.1),
            // Its height at a width it has not been laid out at is not
            // known; the one it has stands in until
            // `resolve_percentage_inline_blocks` lays it out there — and is
            // the answer when it already has that width. Not the height of
            // its min-content compute, which breaks its text at every
            // opportunity: at its min-content *width* the short words share
            // lines (review of #1488).
            //
            // At the width its layout will round that to (a box laid out as
            // a root is `round(width)` wide), which is what the branch above
            // answers once it has been: a measure at this width then answers
            // the same before and after, so a container sized from it does
            // not move by the rounding between an incremental layout and a
            // fresh one, and is not a pixel narrower than the box it holds
            // (reviews of #1510).
            Some(fit) => (fit.round() + margins, layout.1),
        }
    }
}
