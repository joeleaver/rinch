//! Pushing inline spans and splitting inline ancestors.

use super::*;

impl RinchDocument {
    /// Push the spans `owner` contributes over `start..end` — its background, if
    /// it has a visible one, and its wavy underline, if it has one.
    ///
    /// The one place an inline box becomes a span, so the ordinary `display:
    /// inline` arm and the split-inline bridge below cannot disagree about
    /// padding, radius, or which elements get a squiggle.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_inline_spans(
        nodes: &crate::node_slab::NodeSlab,
        owner: &Node,
        start: usize,
        end: usize,
        has_edges: bool,
        background_spans: &mut Vec<crate::node::InlineBackgroundSpan>,
        decoration_spans: &mut Vec<crate::node::InlineDecorationSpan>,
        vertical_align_spans: &mut Vec<crate::node::InlineVerticalAlignSpan>,
        relative_spans: &mut Vec<crate::node::InlineRelativeSpan>,
    ) {
        // #1425/#2346: a relatively positioned inline element moves its text
        // and its atomic inlines, even when it holds no text of its own.
        // Recorded with no offset: the offset is resolved against the
        // containing block once the root's box is known
        // (`resolve_relative_spans`), and a span left at zero is dropped then.
        // #2869: so does a static one that is a stacking context (a
        // `filter`, an `opacity`, a mask), whose range its own entry paints
        // (`paint::paints_in_own_entry`); its offset resolves to zero.
        if owner.computed_style.position == crate::computed_style::PositionValue::Relative
            || is_static_inline_layer(&owner.computed_style)
        {
            relative_spans.push(crate::node::InlineRelativeSpan {
                owner: owner.id,
                start,
                end: end.max(start),
                dx: 0.0,
                dy: 0.0,
            });
        }
        // `vertical-align` (#724), recorded for an element that holds no
        // text too (an `<img>` alone in a span): its background and border
        // move with the atomic inlines parley moved (#3829). Parley places
        // the glyphs by it and grows the line for it (#1357, [`Self::span_vertical_align`]); this span
        // records where they went — the shifts of the elements around it
        // added up as parley adds them — for what is still measured from the
        // line box rather than from the glyphs: the caret, the glyph bounds,
        // the element's background and border. The "parent's box" the spec
        // shifts against (CSS 2.1 §10.8.1) is each element's own DOM parent,
        // which may sit above whatever enclosing span called in once a split
        // inline or a `display: contents` bridge is in the way.
        if owner.computed_style.vertical_align != VerticalAlignValue::Baseline {
            let from_layout = Self::vertical_align_from_metrics(|id| nodes.get_live(id), owner.id);
            let shift = if from_layout {
                0.0
            } else {
                Self::composed_vertical_align_shift(|id| nodes.get_live(id), owner.id)
            };
            if shift != 0.0 || from_layout {
                vertical_align_spans.push(crate::node::InlineVerticalAlignSpan {
                    owner: owner.id,
                    start,
                    end: end.max(start),
                    shift_px: shift,
                    from_layout,
                });
            }
        }
        if end <= start {
            // An element with no text still has its edge boxes (#1426), and
            // draws its background and border over them.
            if has_edges && let Some(span) = inline_background_span(owner, start, end) {
                background_spans.push(span);
            }
            return;
        }
        // A wavy underline is not a Parley style, so it is recorded as a span and
        // painted as a path; `inline_style_props` correspondingly declines to push
        // the straight `Underline` for the same element.
        if owner.computed_style.text_decoration.is_wavy_underline() {
            decoration_spans.push(crate::node::InlineDecorationSpan {
                owner: owner.id,
                start,
                end,
                color: wavy_underline_color(&owner.computed_style),
            });
        }
        if let Some(span) = inline_background_span(owner, start, end) {
            background_spans.push(span);
        }
    }

    /// The `is_split_inline` DOM ancestors of `node_id` below `stop_at`,
    /// outermost first (#513).
    ///
    /// A split inline is flattened out of the box tree, so its run members are
    /// walked by the anonymous block box directly and the element itself is never
    /// walked — which is why anything it would have contributed to the line has to
    /// be reached from its descendants instead.
    pub(super) fn split_inline_ancestors(
        nodes: &crate::node_slab::NodeSlab,
        node_id: RawNodeId,
        stop_at: Option<RawNodeId>,
    ) -> Vec<RawNodeId> {
        let mut chain = Vec::new();
        let mut cur = nodes.get(node_id).and_then(|n| n.parent);
        let cap = nodes.len() + 1;
        let mut hops = 0;
        while let Some(id) = cur {
            if Some(id) == stop_at || hops > cap {
                break;
            }
            hops += 1;
            let Some(node) = nodes.get(id) else { break };
            if node.is_split_inline() {
                chain.push(id);
            }
            cur = node.parent;
        }
        chain.reverse();
        chain
    }
}
