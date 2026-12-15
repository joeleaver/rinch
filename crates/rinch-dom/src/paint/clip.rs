//! One answer to "does this box clip, and to what shape".
//!
//! [`Node::clips_overflow`](crate::node::Node::clips_overflow) is the predicate
//! and [`clip_shape`] is the geometry, and everything that needs either asks
//! here: paint's clip bracket, its dirty-region subtree prune, the layer-bounds
//! walk, the hoisted entry's clip chain in [`crate::stacking`], and — across
//! the crate boundary — hit testing's `check_children` gate and `RinchApp`'s
//! two viewport clip walks.
//!
//! `creates_stacking_context` was on that list until #324 **stage B**, and is
//! deliberately not any more: clipping and stacking are separate questions now,
//! and the chain is what replaced the coupling. See
//! [`Node::creates_stacking_context`](crate::node::Node::creates_stacking_context).
//!
//! Those seven sites used to hold **four** different predicates (#324), which
//! was more than a tidiness complaint. Paint, `layer_bounds` and
//! `creates_stacking_context` matched `overflow_y` against
//! `Hidden | Scroll | Auto`; the dirty-region prune matched the same three on
//! either axis; hit testing and `viewport_clip_rect` asked `!= Visible` on
//! either axis; `viewport_rect_with_radius` asked `!= Visible` on `overflow_y`
//! alone. They part company exactly where one axis is `clip`, so an
//! `overflow: clip` box **clipped clicks and painted unclipped** — content
//! drawn and not clickable.
//!
//! ## "Does it clip" is not "is the layer worth pushing"
//!
//! A third question sits on top of these two and is answered somewhere else:
//! whether the clip this module describes is worth handing to the painter at
//! all. A clip whose rect contains the whole render target, or one nothing
//! inside reaches past, removes no pixel anybody sees, and a clip layer is not
//! free — Vello implements each as a blend-stack layer, two extra passes over
//! the clipped area, paid whether or not it cuts anything. `paint_node` may
//! therefore decline to push a bracket for a box that answers `clips_overflow`,
//! using `layer_bounds::clip_cuts_nothing` and the render target (card K43).
//!
//! **That does not weaken any of the answers here, and consumers must not
//! assume it does.** The predicate and the shape are unchanged; the elision is
//! a fact about one bracket on one painter's stack. Everything that reasons
//! about *where content ends up* — the hoisted entry's clip chain, hit testing,
//! `layer_bounds`' own intersection — keeps applying this clip, because the
//! elision only ever drops a restriction that was already vacuous. What it does
//! break is the reverse inference: "this node clips, therefore a bracket is
//! open" is no longer true, which is why
//! `paint_children_with_stacking` is *told* whether one is rather than deducing
//! it. Both cases require square corners: a rounded clip cuts the corners of
//! its own box, so a subtree fitting the box does not mean the shape cuts
//! nothing.
//!
//! ## Why both axes, and why `clip` is the case that reaches it
//!
//! CSS forces a `visible` to compute to `auto` when the other axis is neither
//! `visible` nor `clip` (css-overflow-3 §3), and Stylo's style adjuster does
//! implement that — measured, not assumed, and pinned by
//! `clip_predicate_tests::stylo_pairs_a_non_visible_axis_with_auto`. So for
//! `hidden`/`scroll`/`auto` the asymmetric case is unreachable and the two
//! spellings could never actually disagree.
//!
//! `clip` is the exception the spec carves out: `overflow-x: clip;
//! overflow-y: visible` is a legal computed pair and stays asymmetric. That is
//! the whole of the reachable defect, and it is why the shared predicate reads
//! both axes rather than mirroring the old `overflow_y`-only one.
//!
//! The same probe pins the other half of that rule, which narrows the surface
//! further than "`clip` can be asymmetric": Stylo also **rewrites `clip` to
//! `hidden`** when the other axis holds a scrolling value, so
//! `overflow-x: clip; overflow-y: auto` computes to `Hidden`/`Auto`. Between
//! the two rules, `Clip` reaches a `ComputedStyle` in exactly two shapes —
//! `Clip`/`Clip` and `Clip`/`Visible` — and never beside `Hidden`, `Scroll` or
//! `Auto` at all.
//!
//! ## What never clips at all
//!
//! A `display: contents` element answers `false` (#1038): it generates no box,
//! so there is nothing to clip to, and Chrome 153 clips nothing. Its `layout` is
//! `0x0`, so the rect the shape derived from it hid every descendant a chain or
//! hit testing's gate carried it to.
//!
//! A non-atomic `display: inline` element answers `false` to the predicate
//! whatever its `overflow` computes to (#591 PR 1). `overflow` applies to block,
//! flex and grid containers (css-overflow-3 §3); an inline *box* is none of
//! those, while an `inline-block` is a block container and still clips. The
//! guard lives in [`Node::clips_overflow`](crate::node::Node::clips_overflow)
//! rather than in [`clip_shape`] for the reason this module exists: every site
//! that asks "does this clip" asks the predicate, and a guard on the shape alone
//! would leave hit testing's gate and the dirty-region prune disagreeing with
//! the chain. A *flowed* inline element also owns no box — its `layout` is
//! zeroed, see `Node::is_flowed_inline_element` — so the rect the shape derived
//! from it was a `0x0` at its parent's origin, which `stacking::Collector::push_clip`
//! pushed onto the chain of a positioned box hoisted out from under it whenever
//! that box's entry carries the live chain (a `relative` box; an `absolute`
//! whose containing block is the span itself — not one truncated at a
//! containing block above the span, and not a `fixed` box). The guard is
//! deliberately **wider** than that boxless set: a split inline and an unmarked
//! inline element — one no IFC has claimed, which therefore keeps a real Taffy
//! box — are inline boxes too, and `overflow` applies to neither. (The unmarked
//! case had one natural producer, the inner `<span>` of a re-measured
//! `inline-block`; #592 made an `inline-block` a block container, so that span
//! is now its IFC content and owns no box. The guard stays wide regardless —
//! see [`crate::node::Node::clips_overflow`].)
//!
//! ## Per-axis clipping (#535)
//!
//! CSS clips per axis; [`clip_shape`] used to clip both axes with one rect
//! whenever either one asked for it, so an `overflow-x: clip; overflow-y:
//! visible` box clipped vertically too, which CSS does not. [`Node::clips_overflow_x`](crate::node::Node::clips_overflow_x)
//! and [`Node::clips_overflow_y`](crate::node::Node::clips_overflow_y) are the
//! per-axis halves of the shared predicate — [`Node::clips_overflow`](crate::node::Node::clips_overflow)
//! stays their `||`, "is there anything to push" — and [`clip_shape`] reads
//! them separately: an axis that does not clip is left unbounded (extended by
//! `AXIS_UNBOUNDED` in both directions) rather than cut at the box's own
//! edge.
//!
//! Since `clip_shape` is the one derivation every consumer this module's doc
//! lists asks (directly, or — for the hoisted entry's clip chain — through the
//! `ClipRect` it builds), making the shape itself per-axis carries the fix to
//! `layer_bounds`'s intersection, the stacking chain and the off-window cull
//! for free. Three consumers that read the box's insets *directly*, in logical
//! px, for their own reasons (`hit_testing`'s `check_children` gate and
//! `RinchApp`'s two viewport walks, all three outside this crate; plus this
//! crate's own `clip_chain_bounds`, which asks a *painted* ancestor's axes
//! through [`crate::node::PaintedState::clips_x`]/`clips_y`) apply the same
//! per-axis test by hand instead. The dirty-region subtree prune
//! (`paints_nothing_without_visit`) and `paint_node`'s own "nothing to redraw,
//! skip drawing but still recurse" branch both used to treat `clips_overflow()`
//! as "children cannot reach outside this box" — true only when **both** axes
//! clip; either now tests `clips_overflow_x() && clips_overflow_y()` instead,
//! since a box open on one axis lets its children paint past it on exactly
//! that axis.
//!
//! **Rounded corners with one axis open draw no curve at all — measured in
//! Chrome 153, not assumed.** A clip open on one axis is an infinite strip
//! bounded by two parallel lines on the other axis; there is no actual box
//! corner inside it for a radius to round against; a `border-radius` on such a
//! box still rounds the *border itself* (painted separately, before any clip
//! bracket opens), but the overflow clip over content is square. So
//! `clip_shape` hands back all-zero radii unless `clips_overflow_x() &&
//! clips_overflow_y()`; `padding_box_radii` is asked only then.
//!
//! `clip_predicate_tests::overflow_x_clip_clips_without_the_other_axis_saying_anything`
//! used to pin the old (wrong) per-box answer as a documented known-defect;
//! fixing this flipped that assertion, and the comment explaining why it was
//! wrong is gone with it.
//!
//! ## The box: padding, not border (#536)
//!
//! CSS clips overflowing content to a box's **padding** box (css-overflow-3
//! §3: "the box's content is clipped to the box's padding edge"), and
//! [`clip_shape`] now does too — it used to clip to the border box, which let
//! a clipping container with a non-zero `border-width` paint its content over
//! its own border (border paints *before* the clip bracket opens, so nothing
//! else caught it). With no border the two boxes coincide, which is every
//! clipping box in the component library, so this was correctness debt rather
//! than a live visual bug until something actually set a border.
//!
//! [`padding_box_insets`] is the one place that measures the four border
//! widths for this; [`clip_shape`] scales and applies them, and so does every
//! cross-crate consumer the module doc above names — `layer_bounds`, the
//! viewport-clip walks in `RinchApp`, and hit testing's `check_children` gate,
//! which reads [`padding_box_insets`] directly rather than re-deriving it
//! (`crates/rinch/src/app/hit_testing/walk.rs`). The radii shrink to match:
//! [`padding_box_radii`] reduces each of [`border_radii`]'s (outer) corners by
//! the border widths that meet there — the horizontal radius by the left or
//! right width, the vertical one by the top or bottom width (css-backgrounds-3
//! §5.5, #977). It used to take the *average* of the two widths off one
//! circular radius, which was exact only for a uniform border.
//!
//! ## The radii (#977)
//!
//! [`border_radii`] is the one place `border-radius` is resolved: each corner
//! is a `(horizontal, vertical)` pair, a percentage resolves against the
//! border box's width for the horizontal radius and its height for the
//! vertical one, and the four corners are scaled by CSS's overlap factor. See
//! [`super::radii`].

use peniko::kurbo::{Rect, Vec2};

use super::radii::BorderRadii;

use crate::computed_style::LengthPercentageValue;
use crate::node::Node;

/// How far [`clip_shape`] extends the clip past the box on an axis whose own
/// `overflow` computes to `visible` (#535) — large enough that no real
/// document geometry reaches it, and small enough to stay well inside f32/f64
/// precision through a transform. The same bound `layer_bounds::UNBOUNDED`
/// already uses for "no limit here" (it cannot be reused directly: that
/// constant is a whole `Rect`, this is one axis's half-extent).
///
/// `pub(crate)` so [`crate::paint::clip_chain_bounds`] — which computes a
/// *painted* ancestor's clip by hand rather than calling [`clip_shape`]
/// (its two frames, current and painted, do not both have a `Node` to ask) —
/// extends the same way on an axis [`crate::node::PaintedState::clips_x`]/
/// `clips_y` says did not clip.
pub(crate) const AXIS_UNBOUNDED: f64 = 1.0e7;

/// This box's **outer** `border-radius` — the border box's corners — resolved
/// and scaled to painter units, as CSS draws them (css-backgrounds-3 §5.5,
/// #977): each corner's horizontal radius resolved against the border box's
/// width and its vertical radius against its height, then every radius scaled
/// by the overlap factor so the corners along a side never add up to more
/// than the side.
///
/// This is the radii the background, border, outline and outer shadow paint
/// with; [`clip_shape`]'s own (smaller, padding-box) radii come from
/// [`padding_box_radii`].
pub fn border_radii(node: &Node, scale: f64) -> BorderRadii {
    let cs = &node.computed_style;
    let (w, h) = (node.layout.width, node.layout.height);
    let r = |x: &LengthPercentageValue, y: &LengthPercentageValue| {
        Vec2::new(
            x.resolve(w).max(0.0) as f64 * scale,
            y.resolve(h).max(0.0) as f64 * scale,
        )
    };
    BorderRadii::new(
        r(&cs.border_radius_top_left, &cs.border_radius_top_left_y),
        r(&cs.border_radius_top_right, &cs.border_radius_top_right_y),
        r(
            &cs.border_radius_bottom_right,
            &cs.border_radius_bottom_right_y,
        ),
        r(
            &cs.border_radius_bottom_left,
            &cs.border_radius_bottom_left_y,
        ),
    )
    .fitted(w.max(0.0) as f64 * scale, h.max(0.0) as f64 * scale)
}

/// How far the padding box sits inside the border box on each side, in
/// logical (unscaled) CSS px — the same unit as `node.layout` — as
/// `(left, top, right, bottom)`.
///
/// Clamped so the four widths can never claim more than the box itself has:
/// a `left + right` (or `top + bottom`) past the box's own width (or height)
/// is scaled back proportionally-by-side as a hard clamp (right/bottom give
/// up whatever left/top already claimed) rather than left to produce a
/// negative-size padding box. `border-width` takes no percentage in CSS, so
/// `to_px()` — the same resolution `paint/borders.rs` uses for the border
/// stroke itself — needs no basis.
///
/// Logical units so a caller already working in CSS px (hit testing, and
/// `RinchApp`'s viewport-clip walks, neither of which carries a DPI scale)
/// uses this as-is; [`clip_shape`] is the one caller that scales it.
///
/// Clamps against `node.layout`'s **current** border-box size. A caller
/// clipping against a *different* size for the same node — `clip_chain_bounds`
/// asks about a `Frame::Painted` ancestor's `prev_layout`, since the damage
/// chain can be built against either frame — wants that size's own clamp
/// instead, which [`padding_box_insets_for_size`] gives it.
pub fn padding_box_insets(node: &Node) -> (f32, f32, f32, f32) {
    padding_box_insets_for_size(node, node.layout.width, node.layout.height)
}

/// [`padding_box_insets`], clamped against an explicit `(width, height)`
/// rather than `node.layout`'s own — for a caller clipping against a border
/// box it is *not* reading from `node.layout` itself (a painted/previous
/// frame's size, say). The border widths still come from `node`'s **current**
/// computed style either way: there is no record of a painted border width to
/// ask for instead, the same approximation [`clip_shape`]'s radii already make
/// for every caller.
pub fn padding_box_insets_for_size(node: &Node, width: f32, height: f32) -> (f32, f32, f32, f32) {
    let cs = &node.computed_style;
    let w = width.max(0.0);
    let h = height.max(0.0);
    let left = cs.border_left_width.to_px().max(0.0).min(w);
    let right = cs
        .border_right_width
        .to_px()
        .max(0.0)
        .min((w - left).max(0.0));
    let top = cs.border_top_width.to_px().max(0.0).min(h);
    let bottom = cs
        .border_bottom_width
        .to_px()
        .max(0.0)
        .min((h - top).max(0.0));
    (left, top, right, bottom)
}

/// [`border_radii`] (the border box's corners) reduced to the padding box's:
/// each horizontal radius less the left or right border width and each
/// vertical one less the top or bottom width, floored at zero
/// (css-backgrounds-3 §5.5; [`BorderRadii::inner`]).
pub fn padding_box_radii(node: &Node, scale: f64) -> BorderRadii {
    let (left, top, right, bottom) = padding_box_insets(node);
    border_radii(node, scale).inner(
        top as f64 * scale,
        right as f64 * scale,
        bottom as f64 * scale,
        left as f64 * scale,
    )
}

/// The shape `node` clips its content to, or `None` if it clips nothing.
///
/// `x`/`y` is the node's painted origin and `scale` the DPI scale, i.e. exactly
/// what `paint_node` holds when it opens the clip bracket.
///
/// The rect is the **padding** box (#536) — CSS clips overflowing content to
/// a box's padding edge (css-overflow-3 §3), inset from the border box by
/// [`padding_box_insets`] and scaled here; with no border the two boxes
/// coincide; see the module doc. Each clipped edge is on the device grid
/// (#2368, `padding_edges`), as Chrome snaps the clip rect at a fractional
/// scale; an unbounded axis is not snapped. `layer_bounds` and the viewport-clip walks in
/// `RinchApp` ask this same function (or, where they work in unscaled logical
/// px, [`padding_box_insets`]/[`padding_box_radii`] directly) so nothing can
/// drift back out of agreement with it.
///
/// The radii come back alongside rather than baked in because the caller picks
/// the shape: `paint_node` pushes [`BorderRadii::shape`] of the two, which is
/// a plain `Rect` when every corner is square.
///
/// Per axis (#535): an axis whose own `overflow` computes to `visible` is left
/// unbounded, extended by `AXIS_UNBOUNDED` on both sides rather than cut at
/// the box's padding edge — CSS clips per axis, and `overflow-x: clip;
/// overflow-y: visible` must not stop content escaping vertically. The radii
/// come back all-zero unless **both** axes clip: a clip open on one axis is an
/// infinite strip with no actual box corner inside it, so there is nothing for
/// a radius to round against on that axis — measured in Chrome 153, not
/// assumed (see the module doc).
pub fn clip_shape(node: &Node, scale: f64, x: f64, y: f64) -> Option<(Rect, BorderRadii)> {
    clip_shape_with(node, scale, x, y, padding_edges)
}

/// [`clip_shape`] with the edges where layout put them, off the device grid:
/// for the walk that measures a subtree's reach at no particular scale
/// (`layer_bounds::measure_subtree_reach`), whose snap gain bounds the
/// snapped clip at the scale it is read at.
pub(crate) fn unsnapped_clip_shape(
    node: &Node,
    scale: f64,
    x: f64,
    y: f64,
) -> Option<(Rect, BorderRadii)> {
    clip_shape_with(node, scale, x, y, |start, size, near, far| {
        let a = start + near;
        (a, a + (size - near - far).max(0.0))
    })
}

/// [`clip_shape`], each clipped axis's edges from `edges` (`padding_edges`'
/// arguments).
fn clip_shape_with(
    node: &Node,
    scale: f64,
    x: f64,
    y: f64,
    edges: impl Fn(f64, f64, f64, f64) -> (f64, f64),
) -> Option<(Rect, BorderRadii)> {
    let (clip_x, clip_y) = node.clip_axes();
    if !clip_x && !clip_y {
        return None;
    }
    let w = node.layout.width as f64 * scale;
    let h = node.layout.height as f64 * scale;
    let (left, top, right, bottom) = padding_box_insets(node);
    let (left, top, right, bottom) = (
        left as f64 * scale,
        top as f64 * scale,
        right as f64 * scale,
        bottom as f64 * scale,
    );
    let (x0, x1) = if clip_x {
        edges(x, w, left, right)
    } else {
        (x - AXIS_UNBOUNDED, x + AXIS_UNBOUNDED)
    };
    let (y0, y1) = if clip_y {
        edges(y, h, top, bottom)
    } else {
        (y - AXIS_UNBOUNDED, y + AXIS_UNBOUNDED)
    };
    let radii = if clip_x && clip_y {
        padding_box_radii(node, scale)
    } else {
        BorderRadii::ZERO
    };
    Some((Rect::new(x0, y0, x1, y1), radii))
}

/// One axis of a clipping box's padding edges: the border box from `start`,
/// `size` long, inset by `near` and `far` (all physical px), each edge on the
/// device grid (#2368) as Chrome snaps an overflow clip rect, and never
/// inverted. The one rule [`clip_shape`] and the damage walk's clip chain
/// (`clip_chain_walk`) both cut with, so the clip paint pushes and the clip
/// damage is bounded by are the same pixels.
pub(crate) fn padding_edges(start: f64, size: f64, near: f64, far: f64) -> (f64, f64) {
    let inner = (size - near - far).max(0.0);
    let a = super::pixel_snap::snap_edge(start + near);
    let b = super::pixel_snap::snap_edge(start + near + inner);
    (a, b.max(a))
}
