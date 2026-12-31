//! The hit test's walk: one call of [`hit_test_node`] per level of the tree.
//!
//! The walk recurses once per level, as layout and paint do, so the stack a
//! probe needs is the tree's depth times what each level holds while the
//! levels below it are probed (#3554, after #3177 for layout and paint).
//! [`hit_test_node`] is a spine: [`enter`] decides everything about the node
//! that comes before its children and returns before the walk goes down; the
//! children are probed by [`sequence::probe_sequence`] (a stacking root's
//! sequence) or [`flow::probe_flow`] (a plain box's children), each of which
//! keeps only what it needs across the call into the level below; and
//! [`own_hit`] runs after them. What a level keeps is a [`Level`].

mod flow;
mod sequence;

use super::extent::stacking_context_misses;
use super::probe::{PlainHit, Probe, bar_under};
use super::targets::{hides_own_hit, inline_box_outside, shows_below, visible_text_at};

/// Simple hit testing: find the deepest node whose layout rect contains (x, y).
/// Respects CSS stacking contexts so that elements with higher z-index
/// are tested before visually-behind siblings, and CSS transforms so that a
/// transformed subtree is hit where it is *painted* (#199).
pub(crate) fn hit_test(tree: &rinch_dom::NodeTree, x: f32, y: f32) -> Option<u64> {
    tree.perf.bump(rinch_dom::perf::Counter::HitTests);
    hit_test_node(&PlainHit, tree, tree.body_id, 0.0, 0.0, x, y, x, y, None)
}

/// Map `(px, py)` — a point in the coordinate space the node's layout box lives
/// in — into the node's own space by inverting the node's CSS transform.
///
/// `paint_node` draws a node's *untransformed* box under the affine composed by
/// [`rinch_dom::paint::compose_node_transform`] and hands that same affine to the
/// node's children. So the mirror image on the input side is to push the probe
/// point through the inverse: every bounds test then happens in the box's own
/// space, against the plain layout rect. Composition falls out for free — each
/// level inverts only its own step, and the product of those inverses is the
/// inverse of paint's accumulated transform.
///
/// `scale = 1.0` because hit testing works in layout pixels while paint works in
/// physical pixels. `compose_node_transform` is covariant in that argument — it
/// multiplies the CSS-px translate components by `scale`, and the linear part
/// (scale/rotate/skew) is unit-invariant — so composing at `scale = 1.0` yields
/// exactly paint's transform expressed in layout pixels, at any DPI (#202).
///
/// Returns `None` when the transform is not invertible (`scale(0)`, a degenerate
/// matrix): such a subtree paints to zero area, so nothing in it can be hit.
fn local_point(node: &rinch_dom::Node, nx: f32, ny: f32, px: f32, py: f32) -> Option<(f32, f32)> {
    use peniko::kurbo::{Affine, Point};

    // A plain inline span's transform does not apply (#1080), and paint's
    // composition skips it, so the inverse must too.
    if !node.has_applied_transform() {
        return Some((px, py));
    }
    // A display:contents node has no box, so paint gives it no transform box
    // either — `paint_node`'s zero-size branch passes the parent transform
    // straight through to the children.
    if node.computed_style.display == rinch_dom::computed_style::DisplayValue::Contents
        && (node.layout.width == 0.0 || node.layout.height == 0.0)
    {
        return Some((px, py));
    }

    let t =
        rinch_dom::paint::compose_node_transform(node, nx as f64, ny as f64, 1.0, Affine::IDENTITY);
    let det = t.determinant();
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let p = t.inverse() * Point::new(px as f64, py as f64);
    if !p.x.is_finite() || !p.y.is_finite() {
        return None;
    }
    Some((p.x as f32, p.y as f32))
}

/// One level of a top-down probe-point descent: where the node's box is, and
/// where the probe point is once it has been moved into the node's own space.
///
/// Every walk in this file that asks "what is under this point" goes through
/// [`descend`] to produce one, so the scroll searches and the scrollbar search
/// cannot drift away from `hit_test` — or from paint — the way four hand-rolled
/// copies of the arithmetic did (#203).
#[derive(Clone, Copy)]
pub(super) struct Frame {
    /// The node's painted origin, in the space `x`/`y` are expressed in.
    pub(super) nx: f32,
    pub(super) ny: f32,
    /// The probe point in this node's own space — the space paint draws the
    /// node's untransformed box in, so a plain rect test is valid against it.
    pub(super) x: f32,
    pub(super) y: f32,
    /// The probe point in viewport space, carried down for `position: fixed`
    /// descendants.
    pub(super) vx: f32,
    pub(super) vy: f32,
}

/// Enter a node during a top-down probe-point walk, mirroring `paint_node`'s
/// own descent.
///
/// Four adjustments, in paint's order:
///
/// - a `position: fixed` box is viewport-relative, because paint gives its entry
///   zeroed offsets and the body's transform wherever it is hoisted to (#545) —
///   so the probe resumes from `vx`/`vy` and the node's own
///   `layout.x`/`layout.y` alone;
/// - an inline-block an IFC positions stores `layout.x`/`layout.y` against the
///   IFC root's *content* box while the offsets accumulated here are border-box
///   origins, so [`rinch_dom::paint::ifc_content_box_offset`] bridges the two
///   (a fixed box is exempt — paint never routes it through
///   `paint_inline_layout`);
/// - the node's CSS transform is inverted into the probe point ([`local_point`]),
///   so everything below works in the box's own space;
/// - the body re-seeds viewport space from its own post-transform point, which
///   is the space paint hands every fixed entry, whichever stacking context
///   hoisted it (`body_paint_transform`, #545).
///
/// `None` means nothing in this subtree can be under any point: the transform is
/// not invertible, so the subtree paints to zero area.
#[allow(clippy::too_many_arguments)]
pub(super) fn descend(
    tree: &rinch_dom::NodeTree,
    node: &rinch_dom::Node,
    node_id: u64,
    offset_x: f32,
    offset_y: f32,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
) -> Option<Frame> {
    let is_fixed = node.box_position() == rinch_dom::computed_style::PositionValue::Fixed;
    let (x, y) = if is_fixed { (vx, vy) } else { (x, y) };
    let (nx, ny) = if is_fixed {
        (node.layout.x, node.layout.y)
    } else {
        let (dx, dy) = rinch_dom::paint::ifc_content_box_offset(tree, node);
        (offset_x + node.layout.x + dx, offset_y + node.layout.y + dy)
    };

    let (x, y) = local_point(node, nx, ny, x, y)?;

    // Fixed descendants resolve against the viewport, which paint models as the
    // body level — so viewport space is body's *post*-transform space.
    let (vx, vy) = if node_id == tree.body_id {
        (x, y)
    } else {
        (vx, vy)
    };

    Some(Frame {
        nx,
        ny,
        x,
        y,
        vx,
        vy,
    })
}

/// Hit-test a subtree.
///
/// `x`/`y` is the probe point in the coordinate space `offset_x`/`offset_y` live
/// in — i.e. the local (pre-transform) space of the nearest transformed ancestor,
/// which is the same space paint accumulates its offsets in. `vx`/`vy` is the
/// probe point in viewport space, kept for `position: fixed` subtrees, which
/// paint places with zeroed offsets and the body's transform however deep the
/// stacking context that owns them (#545).
///
/// `clipped` names the outermost clip on the way here that the probe point
/// is outside of, by its clipping box: one that a `position: fixed`
/// descendant escapes (#549) — a clip between this node and the nearest
/// ancestor that contains fixed descendants
/// ([`rinch_dom::paint::contains_fixed_descendants`]), or the viewport — or
/// that an absolute descendant whose containing block is above it does
/// (#2815). Paint lifts exactly those clips around such an entry, so the walk
/// goes on looking for one — through stacking contexts that hold one, and
/// nowhere else — and hits nothing else on the way.
///
/// A spine (#3554): it holds the node, its [`Level`] and its arguments while
/// the levels below it are probed, and nothing else. What it decides before
/// the children is [`enter`], after them [`own_hit`], both out of line.
#[allow(clippy::too_many_arguments)]
pub(super) fn hit_test_node<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    node_id: u64,
    offset_x: f32,
    offset_y: f32,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    clipped: Option<u64>,
) -> Option<u64> {
    tree.perf.bump(P::VISITS);
    let node = tree.get_live(node_id)?;
    let level = match enter(
        probe, tree, node, node_id, offset_x, offset_y, x, y, vx, vy, clipped,
    ) {
        Ok(level) => level,
        Err(answer) => return answer,
    };

    // `check_children` is deliberately not a gate around a stacking root's
    // sequence: a `position: fixed` entry of it is not clipped by this root
    // (#545), so it must be probed even when the point is outside these
    // bounds. `probe_sequence` applies it per entry instead.
    //
    // The cost was weighed rather than overlooked: a stacking-context root
    // builds its `stacking_paint_order` and walks it even when the probe misses
    // its box, skipping every non-fixed entry. That is real work per probe on a
    // tree with many out-of-bounds clipping stacking contexts, and probes run
    // per pointer move. Nothing cheaper is correct — knowing whether a subtree
    // holds a fixed box is what building the sequence answers — and if it ever
    // shows up in a profile the fix is a per-node "has a fixed descendant" bit
    // maintained at style time, not moving this gate back.
    let below = if node_id == tree.body_id || node.creates_stacking_context() {
        sequence::probe_sequence(probe, tree, node, node_id, &level, clipped)
    } else if level.check_children && clipped.is_none() {
        // Not a stacking-context root: nothing here can be a fixed box (one
        // creates a stacking context unconditionally, so it is an entry of
        // some ancestor's sequence instead), so the plain bounds gate holds.
        flow::probe_flow(probe, tree, node, &level)
    } else {
        None
    };
    if below.is_some() {
        return below;
    }
    own_hit(probe, tree, node, node_id, &level, clipped)
}

/// What [`hit_test_node`] decided about a node before its children, and keeps
/// for them and for [`own_hit`] after them.
#[derive(Clone, Copy)]
pub(super) struct Level {
    /// Where the node's box is, and the probe point in its own space.
    pub(super) frame: Frame,
    /// The node is `visibility: hidden` and so is not hit itself, though a
    /// visible descendant may be (#843).
    hidden: bool,
    /// The probe point is inside the node's border box.
    point_in_bounds: bool,
    /// The node clips its children on each axis (`clip_axes`).
    clip_x: bool,
    clip_y: bool,
    /// The probe point is inside the region the node's clip lets its
    /// children paint in: everywhere on an axis it does not clip.
    pub(super) check_children: bool,
}

/// Everything [`hit_test_node`] decides about a node before it probes the
/// children: `Err` with the answer when the walk ends at this node, `Ok` with
/// the [`Level`] to go on with.
///
/// Out of line (#3554): it runs before the walk goes down a level, so its
/// locals are popped by the time the children are probed, rather than held in
/// the spine's frame on every level.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn enter<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    node: &rinch_dom::Node,
    node_id: u64,
    offset_x: f32,
    offset_y: f32,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    clipped: Option<u64>,
) -> Result<Level, Option<u64>> {
    // The `position: fixed` hoist, the IFC content-box offset, the transform
    // inverse and the body's viewport re-seed all live in `descend`, which every
    // probe-point walk in this file shares.
    let Some(frame) = descend(tree, node, node_id, offset_x, offset_y, x, y, vx, vy) else {
        return Err(None);
    };
    let Frame { nx, ny, x, y, .. } = frame;

    // A box that contains its fixed descendants keeps every clip above it
    // around them, as paint does (#549): a probe already clipped away from it
    // reaches nothing under it.
    if clipped.is_some() && rinch_dom::paint::contains_fixed_descendants(node) {
        return Err(None);
    }

    // A stacking context whose subtree hoists nothing paints exactly its flow
    // walk, so a point outside its flow extent hits nothing in it: answered
    // before its sequence is built (#1719). The sequence walk prunes such an
    // entry before entering it; this is the transformed one, which only its
    // own inverse — `descend`, above — can place.
    if stacking_context_misses(tree, node, node_id, nx, ny, x, y) {
        return Err(None);
    }

    let nw = node.layout.width;
    let nh = node.layout.height;

    // A hidden box is not hit itself, but `visibility` is inherited and a
    // descendant may set it back to `visible`: that descendant is painted
    // (#829) and hit, as in Chrome (#843). So a hidden node's subtree is
    // skipped only when nothing below it is visible — the common case, which
    // keeps the old whole-subtree skip — and otherwise walked for the visible
    // boxes alone.
    let hidden = hides_own_hit(tree, node);
    if hidden && !shows_below(tree, node_id) {
        return Err(None);
    }

    let point_in_bounds = x >= nx && x <= nx + nw && y >= ny && y <= ny + nh;

    // A `mask-image` clips everything the box paints to its border box
    // (`mask-clip`), and Chrome 155 hit-tests the same way: nothing of a
    // masked box is hit outside it (the mask's own alpha is not consulted
    // inside it). #1798.
    if !point_in_bounds
        && !node.computed_style.mask_image.is_empty()
        && node.computed_style.display != rinch_dom::computed_style::DisplayValue::Contents
    {
        return Err(None);
    }

    // The scrollbar search: this node's own bars, which paint draws over
    // everything it draws itself — after its in-flow content, and for a
    // stacking context after its whole sequence — unless the sequence it is
    // in draws them later, after its last contained entry (below, #1717).
    // So they are tried before its children, and whatever is drawn over them
    // has already been tried before this node (#1727).
    if let Some(search) = probe.bars()
        && !hidden
        && clipped.is_none()
        && (node.scrolls_y() || node.scrolls_x())
        && !search.deferred.borrow().contains(&node_id)
        && let Some(axis) = bar_under(tree, node, node_id, x - nx, y - ny)
    {
        return Err(search.found(node_id, axis));
    }

    // Nodes with overflow clipping must restrict child hit testing to within
    // the same box paint clips pixels to (#324) — the **padding** box, not
    // the border box (#536): `rinch_dom::paint::padding_box_insets` is the
    // one function that measures it, the same one `clip_shape` scales for
    // paint, so a click on the container's own border resolves to the
    // container (`point_in_bounds`, above, is unaffected and stays the border
    // box — the border itself is still part of the element's own hit target)
    // rather than falling through to content that cannot be drawn there.
    //
    // Per axis (#535), matching `clip_shape`: an axis whose own `overflow`
    // computes to `visible` does not bound children at all, so
    // `overflow-x: clip; overflow-y: visible` only restricts `x`.
    //
    // `clip_axes()` (not the two single-axis predicates) runs the shared
    // display/contents guards once per node instead of twice, and the common
    // "neither axis clips" case skips `padding_box_insets` entirely — this is
    // the hottest node-visit site in the pointer-move path (every visited
    // node, every probe), and both cost a measured +12% on
    // `pointer_move_warm` in CI's Callgrind before this (#535 Perf CI).
    let (clip_x, clip_y) = node.clip_axes();
    let check_children = if !clip_x && !clip_y {
        true
    } else {
        let (left, top, right, bottom) = rinch_dom::paint::padding_box_insets(node);
        let x_ok = !clip_x || (x >= nx + left && x <= nx + nw - right);
        let y_ok = !clip_y || (y >= ny + top && y <= ny + nh - bottom);
        x_ok && y_ok
    };

    Ok(Level {
        frame,
        hidden,
        point_in_bounds,
        clip_x,
        clip_y,
        check_children,
    })
}

/// Whether the node itself is the answer, once nothing painted over it among
/// its descendants was: the last step of [`hit_test_node`].
///
/// Out of line (#3554), so its locals are not part of the spine's frame.
#[inline(never)]
fn own_hit<P: Probe>(
    probe: &P,
    tree: &rinch_dom::NodeTree,
    node: &rinch_dom::Node,
    node_id: u64,
    level: &Level,
    clipped: Option<u64>,
) -> Option<u64> {
    let Level {
        frame: Frame { nx, ny, x, y, .. },
        hidden,
        point_in_bounds,
        clip_x,
        clip_y,
        check_children,
    } = *level;
    // An inline element's padding or border past the root's box (#2647).
    let in_inline_box = !point_in_bounds
        && !hidden
        && !clip_x
        && !clip_y
        && inline_box_outside(tree, node, x - nx, y - ny);
    // Text on a line that overflows the root's box (#2956): Chrome 158 hits
    // the line's text, as it draws it, wherever the line is. Not where the
    // root clips, per axis as paint does: `check_children` is the region its
    // clip lets through (all of it on an axis that does not clip), so an
    // `overflow-x: clip` root's line below it is hit and one past its right
    // edge is not. `flow_extent` holds the lines on the open axes, so the
    // prune reaches them.
    let on_overflowing_line = !point_in_bounds
        && !in_inline_box
        && check_children
        && node.text_layout.is_some()
        && visible_text_at(tree, node, x - nx, y - ny);
    // A native range's thumb, past a box that does not hold it: hit where it
    // is drawn, as in Chrome.
    let on_thumb = !point_in_bounds
        && !hidden
        && rinch_dom::paint::range_thumb_hit(tree, node, x - nx, y - ny);
    if clipped.is_some()
        || !(point_in_bounds || in_inline_box || on_overflowing_line || on_thumb)
        || (hidden && !visible_text_at(tree, node, x - nx, y - ny))
    {
        return None;
    }

    // Skip this element if pointer-events: none (children still checked above)
    if matches!(
        node.computed_style.pointer_events,
        rinch_dom::computed_style::PointerEventsValue::None
    ) {
        return None;
    }

    probe.accepts(tree, node_id).then_some(node_id)
}
