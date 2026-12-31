//! The box-level questions about a [`Node`]'s computed style: stacking
//! contexts, filters and transforms, scrolling and overflow clipping, and the
//! containing blocks it establishes for positioned descendants.

use super::{DisplayMode, Node};

impl Node {
    /// Check whether this node creates a CSS stacking context.
    ///
    /// A stacking context is formed when any of:
    /// - `position` is not `static` AND `z-index` is explicitly set (not `auto`)
    /// - `position` is `fixed` or `sticky`, whatever the `z-index`
    /// - this node is a flex or grid **item** — its layout parent's `display`
    ///   is flex/inline-flex/grid/inline-grid ([`Self::is_flex_or_grid_item`])
    ///   — with `z-index` explicitly set, even at `position: static`
    ///   (css-flexbox-1 §5.4, css-grid-1 §6; #542)
    /// - `opacity < 1.0`
    /// - a non-`none` `filter` ([`Self::has_filter`]; CSS Filter Effects
    ///   §2.1, #542, #2719)
    /// - `transform` is not `none` **and applies** ([`Self::has_transform`]) —
    ///   an identity such as `translateX(0)` counts (#415), a non-atomic
    ///   `display: inline` element does not, since it is not transformable
    ///   (#1080; see [`Self::transform_applies`])
    ///
    /// **Not the whole CSS list, and the shortfall is not only an
    /// expressibility one.** `clip-path`, `mask`, `isolation`,
    /// `mix-blend-mode`, `contain: paint` and `will-change` are absent from
    /// `ComputedStyle` altogether, so those need new style plumbing per
    /// property — tracked separately from #542, which closed the two creators
    /// that needed none: the filter arm above, and the flex/grid item one.
    ///
    /// **The filter arm** is any `filter` other than `none` (#2719): an
    /// identity function (`brightness(1)`) and a `blur()` count, as in
    /// Chrome 157. Before #2719 `ComputedStyle` kept only four colour
    /// scalars, so both were missed.
    ///
    /// One honest consequence of stage B, closed by #542: a box declaring
    /// **both** a filter (or a static flex/grid item's `z-index`) and a
    /// clipping `overflow` used to get a stacking context by accident, via the
    /// `overflow` arm this function no longer has — its clipping survived (the
    /// chain carries that) but its ordering did not. Both arms above now make
    /// such a box a stacking context on its own declared creator, so the
    /// ordering is correct again rather than merely latent.
    ///
    /// **`overflow` is not on the list.** It used to be, so that a hoisted
    /// descendant stayed inside the clip bracket paint opened around one
    /// stacking context's sequence; that cost the same user-visible bug twice
    /// (#317's dropdown backdrops, #534's menu-bar overlay), because two
    /// `z-index` values in different contexts were compared when CSS says they
    /// never are. #324 stage B decoupled the two: a hoisted
    /// [`crate::stacking::PaintEntry`] now carries the chain of clipping
    /// ancestors it was lifted past, and its consumer re-applies them. Clipping
    /// is [`Node::clips_overflow`] and stacking is this, and nothing needs them
    /// to be the same question.
    pub fn creates_stacking_context(&self) -> bool {
        use crate::computed_style::{DisplayValue, PositionValue};

        // A `display: contents` element generates no box (css-display-3 §2.5),
        // so nothing on the list above can make it a stacking context — nor
        // does `opacity` or `transform` apply to it at all (#1038, measured in
        // Chrome 153: its children paint at full strength and untranslated,
        // and a `z-index` on it scopes nothing). Answering `true` made the
        // collector stop at it, so everything under it was drawn inside the
        // clip chain of the wrapper's own entry, escaping boxes included.
        if self.computed_style.display == DisplayValue::Contents {
            return false;
        }
        match self.computed_style.position {
            // A fixed box is viewport-level content and a sticky box is
            // repositioned during scroll; both create a stacking context
            // unconditionally, so their descendants travel with them rather
            // than being hoisted out into a sequence they no longer share a
            // coordinate space with.
            PositionValue::Fixed | PositionValue::Sticky => return true,
            PositionValue::Static => {
                // css-flexbox-1 §5.4 / css-grid-1 §6: `z-index` applies to a
                // flex or grid item as though it were positioned, so a
                // `position: static` item with a non-`auto` `z-index` is a
                // stacking context too (#542) — `z_index.is_some()` alone
                // would be wrong here, since most of this repo's static,
                // non-item boxes never declare one, but a bare `z-index` on a
                // plain block does nothing in CSS and must not create one.
                if self.is_flex_or_grid_item.get() && self.computed_style.z_index.is_some() {
                    return true;
                }
            }
            _ => {
                if self.computed_style.z_index.is_some() {
                    return true;
                }
            }
        }
        if self.computed_style.opacity < 1.0 {
            return true;
        }
        // css-masking-1 §7.1: a `mask-image` other than `none` (#1798).
        if !self.computed_style.mask_image.is_empty() {
            return true;
        }
        if self.has_filter() {
            return true;
        }
        if self.has_transform() {
            return true;
        }
        false
    }

    /// The level this node's entry of a stacking sequence sorts at: its
    /// `z-index`, `auto` counting as `0`. A `z-index` applies to a positioned
    /// box and to a flex or grid item only (CSS 2.1 §9.9.1, css-flexbox-1
    /// §5.4), so a static box that is a stacking context for another reason
    /// (an `opacity`, a `transform`) is at `0` whatever it declares (#3956).
    pub fn stack_level(&self) -> i32 {
        let applies = self.computed_style.position != crate::computed_style::PositionValue::Static
            || self.is_flex_or_grid_item.get();
        if applies {
            self.computed_style.z_index.unwrap_or(0)
        } else {
            0
        }
    }

    /// Whether this node's `filter` is not `none` (#542, #2719): it is then a
    /// stacking context and the containing block of its absolute and fixed
    /// descendants.
    ///
    /// **A cached read, not a computation** (#542, perf review). The style
    /// question is [`crate::computed_style::ComputedStyle::has_filter`], run
    /// once at cascade time (`style_resolution/taffy_sync/cascade.rs`,
    /// `style_resolution/pseudo.rs`) into
    /// [`Self::filter_creates_stacking_context`]; this method just reads
    /// that field. `creates_stacking_context` is on the hit-test and paint
    /// hot paths — walked once per node per pointer move and per frame — and
    /// computing from `self.computed_style` there showed up as a real
    /// instruction-count regression in CI's Perf job
    /// (`shell::pointer_move_warm.warm_x50` +11.95%,
    /// `pointer_move_cold.cold` +9.76%, `hover_frame.partial_repaint`
    /// +3.56%).
    pub fn has_filter(&self) -> bool {
        self.filter_creates_stacking_context.get()
    }

    /// Whether `transform` **applies** to this node: it is not a non-atomic
    /// `display: inline` element (issue #1080).
    ///
    /// CSS Transforms 1 §1 applies `transform` to *transformable elements* —
    /// block-level, atomic inline-level and replaced ones. A plain `<span>` is
    /// none of those, so its `transform` moves nothing, establishes no
    /// containing block and creates no stacking context. Measured in Chrome
    /// 153: an `inline-block` inside `span { transform: translateX(30px) }`
    /// sits exactly where it does with no transform, and an absolute under
    /// that span resolves against the initial containing block
    /// (`offsetParent` is `BODY`). The **computed** value is kept —
    /// `getComputedStyle(span).transform` reports the matrix — so this is asked
    /// wherever the transform's *effect* is read, never by rewriting the
    /// style.
    ///
    /// The set is the one [`Self::clips_overflow`] excludes, for the same
    /// reason: an element whose [`DisplayMode`] is `Inline`, flowed, split or
    /// unmarked alike. A replaced element or form control at `display: inline`
    /// needs no carve-out: its `display_mode` is `InlineBlock` (#1089,
    /// [`is_atomic_at_display_inline`](super::is_atomic_at_display_inline)), so a transform applies to it, as in
    /// Chrome.
    ///
    /// `display: contents` is **not** decided here: the two predicates below
    /// exclude it themselves, and paint's transform composition treats it by
    /// its own (zero-size) rule.
    pub fn transform_applies(&self) -> bool {
        !(self.is_element() && self.display_mode == DisplayMode::Inline)
    }

    /// Whether this node carries a `transform` other than `none` that
    /// [applies](Self::transform_applies) — the question a transform's **side
    /// effects** ask: [`Self::creates_stacking_context`] and
    /// [`Self::establishes_abs_containing_block`] (#415).
    ///
    /// CSS keys both on the computed value not being `none`, not on the matrix
    /// it composes to, so `transform: translateX(0)`, `rotate(0deg)` and
    /// `scale(1)` count. Measured in Chrome 153: an `inset: 0` absolute under
    /// a `rotate(0deg)` div fills the div, and a `z-index: 5` box inside a
    /// `translateX(0)` parent paints below a `z-index: 1` sibling of that
    /// parent. rinch used to ask [`Self::has_applied_transform`] here, so a
    /// no-op transform did neither.
    ///
    /// Implied by [`Self::has_applied_transform`], never the other way round:
    /// an identity transform creates the context but has nothing to paint.
    pub fn has_transform(&self) -> bool {
        !self.computed_style.transform.is_none && self.transform_applies()
    }

    /// Whether this node carries a non-identity `transform` that
    /// [applies](Self::transform_applies) — the question every consumer of the
    /// transform's **geometry** asks: paint's composition
    /// ([`crate::paint::compose_node_transform`]), the painted state the
    /// damage walk replays, and hit testing's inverse. An identity transform
    /// answers `false`, so those skip a matrix that moves nothing; whether the
    /// box is a stacking context or a containing block is
    /// [`Self::has_transform`]'s question (#415).
    pub fn has_applied_transform(&self) -> bool {
        !self.computed_style.transform.is_identity && self.transform_applies()
    }

    /// The `position` this element's **box** is placed, anchored and stacked
    /// with: its computed `position`, except `static` for a `display:
    /// contents` element, which generates no box (css-display-3 §2.5) and so
    /// has nothing for `position` to apply to (#1038).
    ///
    /// Ask this, not `computed_style.position`, wherever the answer decides
    /// where a box — or anything under it — is anchored: a coordinate walk that
    /// stops at a `fixed` ancestor read a contents wrapper's `0,0` layout as a
    /// viewport position and put its whole subtree at the window's origin,
    /// where Chrome 153 lays it out in its parent. The computed value itself is
    /// untouched (`get_computed_styles` reports `fixed`, as Chrome's
    /// `getComputedStyle` does).
    ///
    /// A `position: fixed` box whose containing block is a transformed (or
    /// paint-contained) ancestor answers `absolute` (#1372): it is anchored,
    /// clipped and scrolled as an absolute box resolved against that ancestor
    /// (CSS Transforms 1 §2; Chrome 151 gives it the same box). It is still a
    /// stacking context ([`Node::creates_stacking_context`] reads the computed
    /// value).
    pub fn box_position(&self) -> crate::computed_style::PositionValue {
        if self.computed_style.display == crate::computed_style::DisplayValue::Contents {
            crate::computed_style::PositionValue::Static
        } else if self.fixed_contained {
            crate::computed_style::PositionValue::Absolute
        } else {
            self.computed_style.position
        }
    }

    /// Whether this is a `position: fixed` box whose containing block is an
    /// ancestor rather than the viewport (#1372): see [`Node::box_position`].
    pub fn is_contained_fixed(&self) -> bool {
        self.fixed_contained
    }

    /// Whether this element is a **scroll container** on the vertical axis:
    /// `overflow-y` is `auto` or `scroll`, and it generates a box. A
    /// `display: contents` element answers `false` (#1038): it has no box to
    /// scroll, and Chrome 153 scrolls the scroller above it. Every scroll finder
    /// asks this rather than matching `overflow_y` — the wheel's
    /// `find_scroll_container`, the scrollbar geometry, scroll-into-view,
    /// `clamp_scroll_offsets` — because a finder that picked a contents element
    /// wrote a `scroll_offset` onto a box-less node: nothing painted moved, but
    /// `compute_absolute_position` moved its children by the scroll.
    ///
    /// Nor does a non-atomic `display: inline` element scroll, as it does
    /// not clip ([`Self::clips_overflow`]): `overflow` does not apply to an
    /// inline box. A `<span>` with `overflow: auto` around a block kept a
    /// walk of that block as if it were its scroller, and the real scroller
    /// above it was never told the block had grown (#4001).
    pub fn scrolls_y(&self) -> bool {
        scrolls(self.computed_style.overflow_y) && self.has_scrollable_box()
    }

    /// [`Self::scrolls_y`] on the horizontal axis.
    pub fn scrolls_x(&self) -> bool {
        scrolls(self.computed_style.overflow_x) && self.has_scrollable_box()
    }

    /// Whether this element is a **scroll container**: `overflow` is
    /// `hidden`, `scroll` or `auto` on either axis and applies to it, by the
    /// rule of [`Self::scrolls_y`]. A `hidden` one has no bars and takes no
    /// wheel, but a write scrolls it. Anything else has no scroll offset
    /// (`NodeTree::put_offset_by`).
    pub fn is_scroll_container(&self) -> bool {
        use crate::computed_style::OverflowValue as O;
        let holds = |v: O| matches!(v, O::Hidden | O::Scroll | O::Auto);
        let cs = &self.computed_style;
        (holds(cs.overflow_x) || holds(cs.overflow_y)) && self.has_scrollable_box()
    }

    /// Whether `overflow` applies to this element: it generates a box, and
    /// not a non-atomic inline one.
    fn has_scrollable_box(&self) -> bool {
        self.computed_style.display != crate::computed_style::DisplayValue::Contents
            && !(self.is_element() && self.display_mode == DisplayMode::Inline)
    }

    /// Whether this box clips content that overflows it.
    ///
    /// **The** clip predicate: see [`crate::paint::clip`] for why it reads both
    /// axes and what still deviates from CSS. `overflow: clip` counts, which
    /// is the half the paint-side spellings used to miss (#324).
    ///
    /// This is a question about *clipping* and deliberately not about
    /// *scrollability* — `visible` and `clip` are the two non-scrollable
    /// values and only one of them clips. Code looking for the nearest scroll
    /// container (sticky positioning, wheel routing, the scrollbar overlays)
    /// wants a different predicate and must not borrow this one.
    ///
    /// **A non-atomic `display: inline` element never clips**, whatever its
    /// `overflow` computes to. `overflow` applies to block containers, flex
    /// containers and grid containers (css-overflow-3 §3) — an `inline-block`
    /// is a block container and still clips; an inline *box* is none of those,
    /// and a browser ignores `overflow: hidden` on a `<span>`. rinch has a
    /// second reason to say so here rather than leave it to the spec: a
    /// *flowed* inline element owns no box (its fragments' geometry is the
    /// line's — see [`Self::is_flowed_inline_element`]), so a clip derived from
    /// its `layout` was a `0x0` rect at its parent's origin, and
    /// `stacking::Collector::push_clip` pushed exactly that onto the clip chain of
    /// a positioned box hoisted out from under it whose entry carries the live
    /// chain — a `position: relative` box, or an `absolute` whose containing
    /// block is the span itself. (Not an `absolute` whose containing block is
    /// above the span: `Collector::span` truncates its chain at the containing
    /// block, so #591's own absolutely positioned child never carried this clip
    /// — measured `[]` on the base. Not a `fixed` box: its chain is empty by
    /// rule.) An `inline-block` button inside an `overflow: hidden` span was
    /// untappable.
    ///
    /// **This guard is deliberately wider than the boxless set.** It keys on
    /// "non-atomic inline element", not on [`Self::is_flowed_inline_element`]:
    /// a split inline (#513, `ifc_root` unset) and an *unmarked* inline element
    /// — one no IFC has claimed, which therefore keeps a real Taffy box — are
    /// inline boxes too, and `overflow` applies to neither. Narrowing the guard
    /// to the flowed predicate reads like a tidy unification and silently
    /// restores the clip on both; `clip_predicate_tests` pins each.
    ///
    /// The unmarked case used to have a natural producer and no longer does:
    /// the inner `<span>` of a re-measured `inline-block` was never marked,
    /// which was #630, and since #592 an `inline-block` is a block container
    /// whose inner inline **is** its IFC content (`ifc_root == Some(the
    /// inline-block)`, box `0x0` — measured). Keep the width anyway: the guard
    /// is about what `overflow` means on an inline box, not about which shapes
    /// happen to reach it today, and
    /// `taffy_reachability_tests::an_inline_inside_an_inline_block_is_ifc_content_and_an_unmarked_one_keeps_its_box`
    /// constructs the unmarked state rather than relying on one. Guarded in the predicate rather
    /// than in `clip_shape`, because everything that asks "does this clip" is
    /// required to ask here (`paint::clip`'s module doc), and a guard one layer
    /// down would leave hit testing's `check_children` gate and the dirty-region
    /// prune still believing the span clips.
    pub fn clips_overflow(&self) -> bool {
        let (x, y) = self.clip_axes();
        x || y
    }

    /// The same question as [`Self::clips_overflow`], asked of the
    /// inline/horizontal axis alone (`overflow-x`) — issue #535.
    ///
    /// CSS clips per axis; rinch used to clip per box, pushing one bracket
    /// covering both axes whenever either one asked for it, which is
    /// indistinguishable from the per-axis answer for `hidden`/`scroll`/`auto`
    /// (Stylo never pairs one of those with a `visible` on the other axis —
    /// see `paint::clip`'s module doc) but wrong for `clip`, the one value the
    /// spec lets stay asymmetric. [`crate::paint::clip_shape`] is what reads
    /// this and [`Self::clips_overflow_y`] separately to decide which axis, if
    /// either, actually bounds the clip shape.
    ///
    /// A caller that needs **both** axes (`check_children`'s per-axis gate,
    /// `flow_extent`, `mark_scrolled`, the dirty-region prune's both-axes
    /// test) should call [`Self::clip_axes`] once instead of this and
    /// [`Self::clips_overflow_y`] separately — each of those re-runs the
    /// shared `display`/`contents` guards below from scratch, and this
    /// predicate sits on the pointer-move hit-testing hot path, where that
    /// doubling measured as a +12% regression on `pointer_move_warm` (#535
    /// Perf CI, Callgrind) before `clip_axes` landed.
    pub fn clips_overflow_x(&self) -> bool {
        self.clip_axes().0
    }

    /// [`Self::clips_overflow_x`], for `overflow-y`. See its doc for why a
    /// caller that needs both axes should use [`Self::clip_axes`] instead.
    pub fn clips_overflow_y(&self) -> bool {
        self.clip_axes().1
    }

    /// `(`[`Self::clips_overflow_x`]`, `[`Self::clips_overflow_y`]`)`, the
    /// shared `display`/`display: contents` guards run once instead of twice.
    /// The hot-path entry point for any caller that needs both axes.
    #[inline]
    pub fn clip_axes(&self) -> (bool, bool) {
        use crate::computed_style::OverflowValue;

        if self.is_element() && self.display_mode == DisplayMode::Inline {
            return (false, false);
        }
        // A `display: contents` element generates no box, so there is nothing
        // for `overflow` to clip to (#1038; Chrome 153 clips nothing). Its
        // `layout` is `0x0`, so a clip derived from it hid everything a
        // descendant carried it to — hit testing's `check_children` gate, and
        // the chain of a positioned descendant hoisted past it.
        if self.computed_style.display == crate::computed_style::DisplayValue::Contents {
            return (false, false);
        }
        (
            !matches!(self.computed_style.overflow_x, OverflowValue::Visible),
            !matches!(self.computed_style.overflow_y, OverflowValue::Visible),
        )
    }

    /// Whether this node establishes a containing block for absolutely
    /// positioned descendants.
    ///
    /// Per CSS that is any *positioned* element — `position` other than
    /// `static` — plus, since a transform makes an element the containing block
    /// for all its descendants, any element with a `transform` other than
    /// `none` that **applies** ([`Self::has_transform`]) — an identity such as
    /// `rotate(0deg)` included (#415, Chrome 153: an `inset: 0` absolute under
    /// it fills it, `offsetParent` is the transformed div). A plain
    /// `display: inline` span is not transformable, so `span { transform: … }`
    /// contains nothing while `span { position: relative }` does (issue #1080,
    /// measured in Chrome 153 — the absolute's `offsetParent` is `BODY` in the
    /// first case and the span in the second). A `filter`, every box that
    /// contains fixed descendants ([`Self::establishes_fixed_containing_block`])
    /// and `will-change: position` are containing blocks too (#2719, #3065).
    /// Overflow deliberately does not count. It never established a containing
    /// block; it used to form a *stacking context*, and this line used to cite
    /// that as the reason the two questions are separate. Since #324 stage B it
    /// forms neither — see [`Node::creates_stacking_context`] — so `overflow` is
    /// simply absent from both lists, and the answer here is unchanged.
    ///
    /// A `display: contents` element answers `false` whatever its `position`
    /// and `transform` compute to (issue #994): it generates no box, so it
    /// establishes no containing block (css-display-3 §2.5), and `transform`
    /// does not apply to it. Measured in Chrome 153: an `inset: 0` absolute
    /// under a `display: contents; position: relative` wrapper fills the
    /// initial containing block. Asking here rather than at each caller is what
    /// keeps `out_of_flow_kind`, `contributes_to_scrollable_overflow`,
    /// `stacking::Collector`'s `cb_depth`, `layer_bounds`' `clipper_below_cb`,
    /// the damage clip chain (`paint::clip_chain_bounds`, through
    /// [`PaintedState::contains_abs`](super::PaintedState::contains_abs)) and the cascade's containing-block
    /// re-sync in agreement — each spells its own `match` on `position` but all
    /// of them ask this for the containing-block half. A caller that spells the
    /// rule itself goes out of step with paint: the damage clip chain did until
    /// #994's review, and a moved absolute under a positioned contents wrapper
    /// was damaged to nothing and ghosted. (Whether a contents element makes a
    /// *stacking context* is a separate question, `creates_stacking_context`,
    /// which also answers `false` for one — #1038.)
    ///
    /// `display: none` is deliberately **not** excluded, and
    /// `display_contents_containing_block_tests` pins that: nothing under it is
    /// laid out, so the answer there changes no box, and excluding it would add
    /// a containing-block flip — so an absolute-descendant re-sync in the
    /// cascade — to every `none` toggle of a positioned element.
    ///
    /// This is what stops the walk in `out_of_flow::out_of_flow_kind`, which is
    /// how issue #204's ICB case is told apart from a layout Taffy already gets
    /// right.
    pub fn establishes_abs_containing_block(&self) -> bool {
        if matches!(
            self.computed_style.display,
            crate::computed_style::DisplayValue::Contents
        ) {
            return false;
        }
        !matches!(
            self.computed_style.position,
            crate::computed_style::PositionValue::Static
        ) || self.has_transform()
            // A filter makes one too (Filter Effects 1 §5, #2719; Chrome 157:
            // an `inset: 0` absolute under a `filter: blur(0)` box fills it).
            || self.has_filter()
            // So does whatever contains fixed boxes (`contain: paint` or
            // `layout`, `perspective`, `backdrop-filter`, a `will-change`
            // naming one), and `will-change: position`: Chrome 158 and
            // Firefox 160 place an absolute child against such a box, and
            // make it the `offsetParent` (#3065).
            || self.establishes_fixed_containing_block()
            || self.computed_style.will_change_position
    }

    /// Whether this box is the containing block of a `position: fixed`
    /// descendant in place of the viewport (#1372): it has a `transform` that
    /// applies ([`Self::has_transform`], an identity included), or one of the
    /// other properties [`crate::computed_style::ComputedStyle::contains_fixed`]
    /// lists — `contain: paint`/`layout`, a `filter`, `backdrop-filter` or
    /// `perspective`, a `will-change` naming one (CSS Transforms 1 §2, CSS
    /// Containment 2 §3.2-3.3). A `display: contents` element generates no
    /// box and contains nothing. A `position: fixed` box itself is not one
    /// (Chrome 151: a fixed box inside a fixed box inside a transformed div
    /// is placed against the div).
    ///
    /// The walk that asks this is `out_of_flow::fixed_containing_block_is_viewport`,
    /// whose answer the cascade keeps on each fixed box (`Node::fixed_contained`,
    /// read through [`Self::box_position`]).
    pub fn establishes_fixed_containing_block(&self) -> bool {
        if matches!(
            self.computed_style.display,
            crate::computed_style::DisplayValue::Contents
        ) {
            return false;
        }
        // `contain` and `perspective` apply to a box, as `transform` does; a
        // filter applies to a non-atomic inline too (Chrome 151).
        self.has_transform()
            || self.computed_style.contains_fixed_inline
            || (self.computed_style.contains_fixed && self.transform_applies())
    }

    /// Whether this box is taken **out of flow** — CSS 2.1 §9.3.
    ///
    /// An out-of-flow box is neither inline content nor in-flow block content,
    /// and every inline-formatting-context decision has to say so explicitly:
    /// per §9.2.1.1 it does not force anonymous block box generation, and per
    /// §9.4.2 it does not break an inline formatting context — its inline
    /// siblings carry on across it, on the same line.
    ///
    /// `ifc/` used to have no such predicate at all, and excluded these boxes
    /// only *incidentally*: Stylo blockifies an out-of-flow box, so
    /// [`Self::is_inline`] answers `false`. That is the right answer where the
    /// question is "is this inline content" and the **wrong** one where it is
    /// "does this break the flow" — which is issues #406 and #289.
    ///
    /// Keys on `position`, and on an outside list marker (#1356), which is
    /// `static` for paint but out of flow for layout. `PositionValue::Static`
    /// is the default, so a text node — which never goes through style
    /// resolution — answers `false`, which is what #342 was about when a
    /// wrong default hoisted text nodes.
    pub fn is_out_of_flow(&self) -> bool {
        matches!(
            self.computed_style.position,
            crate::computed_style::PositionValue::Absolute
                | crate::computed_style::PositionValue::Fixed
        ) || self.outside_marker.is_some()
    }
}

/// Whether an `overflow` value gives its axis a scrollbar where needed.
fn scrolls(overflow: crate::computed_style::OverflowValue) -> bool {
    use crate::computed_style::OverflowValue;
    matches!(overflow, OverflowValue::Auto | OverflowValue::Scroll)
}
