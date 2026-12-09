//! Percentage sizes of atomic inlines: sizing-box widths, own percentage widths, and containing-
//! block sizes.

use super::*;

impl RinchDocument {
    /// The `width` that makes Taffy node `taffy_id`, styled `style`,
    /// `border_box` wide: the border-box width itself for a `border-box` box,
    /// less its horizontal padding and border for a `content-box` one. A
    /// measured width written back as a border-box width made a padded
    /// `content-box` box grow by its padding, and again on every layout
    /// (#1278). The padding is resolved against `cb_width`, the containing
    /// block's width, when it is known; otherwise the box's last layout's is
    /// taken (a percentage padding resolves against the containing block,
    /// which a detached atomic inline's own compute does not have).
    pub(super) fn sizing_box_width(
        &self,
        taffy_id: taffy::NodeId,
        style: &taffy::Style,
        border_box: f32,
        cb_width: Option<f32>,
    ) -> f32 {
        use taffy::ResolveOrZero;
        if style.box_sizing == taffy::BoxSizing::BorderBox {
            return border_box;
        }
        let inset = match cb_width {
            Some(cb) => {
                let padding = style.padding.resolve_or_zero(Some(cb), |_, _| 0.0);
                let border = style.border.resolve_or_zero(Some(cb), |_, _| 0.0);
                padding.left + padding.right + border.left + border.right
            }
            None => {
                let l = self.tree.taffy.unrounded_layout(taffy_id);
                l.padding.left + l.padding.right + l.border.left + l.border.right
            }
        };
        (border_box - inset).max(0.0)
    }

    /// Whether a box in `root`'s own Taffy subtree (not `root` itself, and not
    /// inside a nested atomic inline, which is a root of its own) has a
    /// percentage that resolves against its containing block's width (#662):
    /// an inline size, a flex basis, a padding or margin on any side, a gap,
    /// or a horizontal inset. Asked when an `auto`-width atomic inline is
    /// measured with no containing-block width, so it costs one walk per
    /// measure, not one per layout pass.
    pub(super) fn subtree_uses_percentage(&self, root: taffy::NodeId) -> bool {
        use taffy::CompactLength as C;
        let pct = |c: taffy::CompactLength| c.tag() == C::PERCENT_TAG;
        let mut stack = self.tree.taffy.children(root).unwrap_or_default();
        while let Some(n) = stack.pop() {
            let Ok(s) = self.tree.taffy.style(n) else {
                continue;
            };
            if pct(s.size.width.into_raw())
                || pct(s.min_size.width.into_raw())
                || pct(s.max_size.width.into_raw())
                || pct(s.flex_basis.into_raw())
                || pct(s.padding.left.into_raw())
                || pct(s.padding.right.into_raw())
                || pct(s.padding.top.into_raw())
                || pct(s.padding.bottom.into_raw())
                || pct(s.margin.left.into_raw())
                || pct(s.margin.right.into_raw())
                || pct(s.margin.top.into_raw())
                || pct(s.margin.bottom.into_raw())
                || pct(s.gap.width.into_raw())
                || pct(s.inset.left.into_raw())
                || pct(s.inset.right.into_raw())
            {
                return true;
            }
            if let Ok(children) = self.tree.taffy.children(n) {
                stack.extend(children);
            }
        }
        false
    }

    /// The Taffy values an atomic inline's own percentage `width`,
    /// `min-width` and `max-width` take when it is measured against a
    /// containing block `cb_width` wide, or `None` when it has none.
    ///
    /// A detached atomic inline is a Taffy *root*, and a root resolves its
    /// own percentages against the available space it is computed under.
    /// That is the containing block only while nothing widens it, and
    /// `measure_inline_blocks` does: its pass B never hands a box less than a
    /// width resolved for it, and its pass C recomputes at the box's own
    /// used width. A `max-width: 100%` over content wider than the block
    /// was so resolved against the content's width and capped nothing
    /// (#2140; Chrome caps it at the block and lets the content overflow).
    /// A mixed `calc()` has no Taffy form at all — its Taffy style holds only
    /// its length part (`DimensionValue::to_taffy`) — and a root's is not
    /// reached by `resolve_layout_calcs`, so `width: calc(50% + 10px)` was
    /// laid out at `10px` (#2146). Both are resolved here to lengths.
    ///
    /// With no containing-block width (the measure before the root
    /// compute), a plain percentage is left to Taffy, which resolves it
    /// against max-content space as `auto`; a `calc()` is made `auto` the
    /// same way, not its length part. [`Self::resolve_percentage_inline_blocks`]
    /// measures the box again once the block has a width.
    ///
    /// For [`OwnPercentageBasis::PinnedWidth`] (the box laid out again at the
    /// width it has, its `width` pinned there) the pin is kept, and a
    /// percentage `min-width`/`max-width` is made `auto`: the pinned width
    /// already obeys them, and the only basis that pass has is the box's own
    /// width. Resolved against that, a `width: 50%` box halved on every
    /// layout (review of #2152), and a `calc()` one kept only its length part.
    pub(super) fn own_percentage_widths(
        &self,
        taffy_id: taffy::NodeId,
        basis: OwnPercentageBasis,
    ) -> Option<OwnPercentageWidths> {
        use crate::computed_style::DimensionValue as D;
        let nid = self.tree.dom_node_of(taffy_id)?;
        let style = &self.tree.nodes[nid].computed_style;
        if !Self::has_percentage_inline_size(style) {
            return None;
        }
        // `Some(length)` for a resolved size, `Some(None)` for `auto`, `None`
        // to leave the Taffy value as it is.
        let (cb_width, pinned) = match basis {
            OwnPercentageBasis::ContainingBlock(cb) => (cb, false),
            OwnPercentageBasis::PinnedWidth => (None, true),
        };
        let resolve = |v: D| -> Option<Option<f32>> {
            match (v, cb_width) {
                (D::Percent(_) | D::Calc { .. }, _) if pinned => Some(None),
                (D::Percent(p), Some(cb)) => Some(Some((p * cb).max(0.0))),
                (D::Calc { .. }, Some(cb)) => Some(v.resolve_calc(cb)),
                (D::Calc { .. }, None) => Some(None),
                _ => None,
            }
        };
        let own = OwnPercentageWidths {
            width: resolve(style.width).filter(|_| !pinned).map(|w| match w {
                Some(w) => taffy::Dimension::length(w),
                None => taffy::Dimension::auto(),
            }),
            min: resolve(style.min_width).map(|w| match w {
                Some(w) => taffy::LengthPercentageAuto::length(w),
                None => taffy::LengthPercentageAuto::auto(),
            }),
            max: resolve(style.max_width).map(|w| match w {
                Some(w) => taffy::LengthPercentageAuto::length(w),
                None => taffy::LengthPercentageAuto::auto(),
            }),
        };
        (own.width.is_some() || own.min.is_some() || own.max.is_some()).then_some(own)
    }

    /// Pin into `style` (the Taffy style of atomic inline `nid`) the values
    /// of the box's own that an in-flow child resolves against its parent
    /// and a detached root cannot: a percentage or `calc()` `height`,
    /// `min-height` or `max-height` and a `height: stretch`, against the
    /// containing block's content height `cb_height` (`Some` only where it
    /// is definite), and a percentage or `calc()` padding against its width
    /// `cb_width`. Returns whether it changed anything.
    ///
    /// A Taffy root's percentage basis is the available space it is
    /// computed under (`compute_root_layout` hands `available_space` down as
    /// `parent_size`), and `measure_inline_blocks` computes every box under
    /// max-content height, and an `auto` box that fits under max-content
    /// width. So `height: 50%` in a 300px block came out `auto` (#1420), a
    /// root's own `height: stretch` is resolved by nobody (#1277), and
    /// `padding: 0 10%` on a box that fits resolved against nothing (#1480).
    /// Pinned as lengths, they are the values Taffy gives an in-flow child
    /// with that `parent_size`: a length `height` goes into the root's known
    /// height, definite, so a percentage inside the box resolves against it
    /// too.
    ///
    /// An indefinite height leaves a percentage to Taffy (no basis: `auto`,
    /// CSS 2.1 §10.5), and makes a `calc()` with a percentage `auto` the
    /// same way, not its length part; `stretch` is then `auto` as well.
    pub(super) fn pin_containing_block_sizes(
        &self,
        nid: RawNodeId,
        style: &mut taffy::Style,
        cb_width: f32,
        cb_height: Option<f32>,
    ) -> bool {
        use crate::computed_style::DimensionValue as D;
        use crate::computed_style::IntrinsicSize::Stretch;
        use crate::computed_style::LengthPercentageValue as P;
        let cs = &self.tree.nodes[nid].computed_style;
        let mut changed = false;
        // `Some(Some(px))` a length, `Some(None)` `auto`, `None` untouched.
        let block = |v: D| -> Option<Option<f32>> {
            match (v, cb_height) {
                (D::Percent(p), Some(h)) => Some(Some((p * h).max(0.0))),
                (D::Calc { .. }, Some(h)) => Some(v.resolve_calc(h)),
                (D::Calc { .. }, None) => Some(None),
                _ => None,
            }
        };
        let height = match (cs.height, cb_height) {
            (D::Intrinsic(Stretch), Some(h)) => {
                // The margin box fills the containing block (css-sizing-4
                // §3.1); a vertical margin's percentage is of its width.
                let m = cs.margin_top.resolve(cb_width).unwrap_or(0.0)
                    + cs.margin_bottom.resolve(cb_width).unwrap_or(0.0);
                let mut border_box = (h - m).max(0.0);
                if style.box_sizing == taffy::BoxSizing::ContentBox {
                    let pad = |p: P| p.resolve(cb_width).max(0.0);
                    border_box = (border_box
                        - pad(cs.padding_top)
                        - pad(cs.padding_bottom)
                        - cs.border_top_width.to_px()
                        - cs.border_bottom_width.to_px())
                    .max(0.0);
                }
                Some(Some(border_box))
            }
            (D::Intrinsic(Stretch), None) => Some(None),
            (v, _) => block(v),
        };
        if let Some(h) = height {
            style.size.height = h.map_or(taffy::Dimension::auto(), taffy::Dimension::length);
            changed = true;
        }
        let lpa = |h: Option<f32>| {
            h.map_or(taffy::LengthPercentageAuto::auto(), |h| {
                taffy::LengthPercentageAuto::length(h)
            })
        };
        if let Some(h) = block(cs.min_height) {
            style.min_size.height = lpa(h);
            changed = true;
        }
        if let Some(h) = block(cs.max_height) {
            style.max_size.height = lpa(h);
            changed = true;
        }
        let pad = |p: P, slot: &mut taffy::LengthPercentage| {
            if matches!(p, P::Percent(_) | P::Calc { .. }) {
                *slot = taffy::LengthPercentage::length(p.resolve(cb_width).max(0.0));
                true
            } else {
                false
            }
        };
        changed |= pad(cs.padding_top, &mut style.padding.top);
        changed |= pad(cs.padding_right, &mut style.padding.right);
        changed |= pad(cs.padding_bottom, &mut style.padding.bottom);
        changed |= pad(cs.padding_left, &mut style.padding.left);
        changed
    }

    /// Whether any of this style's block-axis sizes resolves against the
    /// containing block's height: a percentage or `calc()` `height`,
    /// `min-height` or `max-height`, or `height: stretch`
    /// ([`Self::pin_containing_block_sizes`]).
    pub(super) fn needs_containing_block_height(
        style: &crate::computed_style::ComputedStyle,
    ) -> bool {
        use crate::computed_style::DimensionValue::{Calc, Intrinsic, Percent};
        use crate::computed_style::IntrinsicSize::Stretch;
        matches!(style.height, Percent(_) | Calc { .. } | Intrinsic(Stretch))
            || matches!(style.min_height, Percent(_) | Calc { .. })
            || matches!(style.max_height, Percent(_) | Calc { .. })
    }

    /// Whether any of this style's own values is resolved against its
    /// containing block by [`Self::pin_containing_block_sizes`]: a block-axis
    /// size, or a percentage padding (#1480).
    pub(super) fn pins_containing_block_sizes(
        style: &crate::computed_style::ComputedStyle,
    ) -> bool {
        Self::needs_containing_block_height(style) || has_percentage_padding(style)
    }

    /// The content height of the box an atomic inline in `root_id`'s IFC is
    /// laid out in — the root, or its parent for an anonymous block box —
    /// where it is definite as the last layout took it
    /// ([`Node::containing_block_height_definite`], #2427) **and does not
    /// depend on the box itself**.
    ///
    /// The last layout's height of that block includes the box at the size
    /// it was pinned to, so it can be the basis only where the block's height
    /// does not come from its content. Fed back otherwise, it grows on every
    /// layout: a `<td height=200>` around an `<img style="height: 100%">`
    /// was 200 tall, then 204 (the line's strut below the picture), 208, …
    /// So the basis is
    /// - for a **table cell**, its own specified `height` as a content
    ///   height (Chrome 157: `height: 200px; padding: 10px` gives a
    ///   `height: 50%` child 100, at `border-box` 90) — never the height it
    ///   was laid out at, which grows with its content, and nothing for a
    ///   cell with none, even in a taller row (Chrome: `auto`). Not
    ///   Chrome's: Chrome also resolves it in a cell of a `<table
    ///   height>` (a 200px table's cell gives 194), rinch takes it as
    ///   `auto` there;
    /// - for a block whose own `height` is not `auto`, its laid-out content
    ///   height (that height is its specified one);
    /// - for an `auto`-height block Taffy calls definite, its laid-out height
    ///   only where its parent fixes it: a flex or grid item of a container
    ///   with a non-`auto` height, or an absolutely positioned box with both
    ///   `top` and `bottom`. A stretched item of an `auto`-height container
    ///   is sized by its line, which the box itself is in (not Chrome's:
    ///   Chrome takes the line's height with the box as `auto`).
    pub(super) fn containing_block_inner_height(&self, root_id: RawNodeId) -> Option<f32> {
        use crate::computed_style::DimensionValue as D;
        use crate::computed_style::LengthPercentageAutoValue as M;
        use crate::computed_style::PositionValue as P;
        let root = self.tree.nodes.get(root_id)?;
        if !root.containing_block_height_definite.get() {
            return None;
        }
        let cb = root
            .parent
            .filter(|_| root.is_anonymous_block_box)
            .and_then(|p| self.tree.nodes.get(p))
            .unwrap_or(root);
        let cs = &cb.computed_style;
        let layout = self
            .tree
            .taffy
            .unrounded_layout(self.tree.taffy.taffy_of_node(cb.id)?);
        let inset_y =
            layout.padding.top + layout.padding.bottom + layout.border.top + layout.border.bottom;
        if cb.table_cell.is_some() {
            let D::Length(h) = cs.height else {
                return None;
            };
            let inner = if cs.box_sizing_border_box {
                h - inset_y
            } else {
                h
            };
            return Some(inner.max(0.0));
        }
        let fixed = match cs.height {
            D::Auto => {
                let parent_fixed = cb.is_flex_or_grid_item.get()
                    && cb
                        .parent
                        .and_then(|p| self.tree.nodes.get(p))
                        .is_some_and(|p| !matches!(p.computed_style.height, D::Auto));
                let inset_fixed = matches!(cs.position, P::Absolute | P::Fixed)
                    && !matches!(cs.top, M::Auto)
                    && !matches!(cs.bottom, M::Auto);
                parent_fixed || inset_fixed
            }
            D::Length(_) | D::Percent(_) | D::Calc { .. } => true,
            // `stretch` fills its parent; the content keywords are sized
            // from the content.
            D::Intrinsic(k) => matches!(k, crate::computed_style::IntrinsicSize::Stretch),
        };
        if !fixed {
            return None;
        }
        let inner = layout.size.height - inset_y;
        inner.is_finite().then_some(inner.max(0.0))
    }

    /// Whether any of this style's inline-axis sizes is a percentage, alone
    /// or in a mixed `calc()` (#2146).
    pub(super) fn has_percentage_inline_size(style: &crate::computed_style::ComputedStyle) -> bool {
        use crate::computed_style::DimensionValue::{Calc, Percent};
        matches!(style.width, Percent(_) | Calc { .. })
            || matches!(style.min_width, Percent(_) | Calc { .. })
            || matches!(style.max_width, Percent(_) | Calc { .. })
    }

    /// Whether any of this style's inline-axis sizes needs a containing-block
    /// width to resolve against: a percentage (alone or in a `calc()`,
    /// #2146), a `fit-content` or `stretch`
    /// width (#691 — see [`Self::resolve_root_width_keyword`]), or an `auto`
    /// one, which is shrink-to-fit and so capped at the containing block
    /// (#658).
    pub(super) fn needs_containing_block_width(
        style: &crate::computed_style::ComputedStyle,
    ) -> bool {
        use crate::computed_style::DimensionValue::{Auto, Calc, Intrinsic, Percent};
        use crate::computed_style::IntrinsicSize::{FitContent, Stretch};
        matches!(
            style.width,
            Auto | Percent(_) | Calc { .. } | Intrinsic(FitContent | Stretch)
        ) || matches!(style.min_width, Percent(_) | Calc { .. })
            || matches!(style.max_width, Percent(_) | Calc { .. })
    }
}
