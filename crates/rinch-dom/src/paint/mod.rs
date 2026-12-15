//! Abstract scene building for rinch-dom.
//!
//! Walks the node tree and emits drawing commands via the `Painter` trait
//! for backgrounds, borders, and text.

pub(crate) mod backdrop;
pub(crate) mod background;
mod blur;
mod border_dashes;
mod borders;
mod children;
pub mod clip;
#[cfg(feature = "glyph-atlas")]
mod colr;
mod contenteditable;
pub mod damage;
mod document;
mod drawn_text;
mod evicted_ink;
pub(crate) mod filter;
mod frame_blob;
#[cfg(feature = "glyph-atlas")]
pub mod glyph_atlas;
mod gradient;
pub mod image;
mod img_element;
mod img_placeholder;
mod layer_bounds;
use children::paint_children_with_stacking;
mod node_paint;
use node_paint::{paint_masked, paint_node_unmasked};
pub mod painter;
mod phases;
use phases::Phase;
pub mod pixel_snap;
pub mod radii;
pub(crate) mod raster_cache;
pub use raster_cache::BUDGET_BYTES as RASTER_CACHE_BUDGET_BYTES;
pub mod scrollbar;
mod select;
pub mod slicing;
mod subtree;
mod svg;
mod text;
mod text_clip;
mod text_outline;
pub mod text_rasterization;
mod text_shadow;
pub mod tooltip;
pub mod vello_painter;

#[cfg(feature = "filter-raster")]
pub mod skia_painter;

use borders::*;
pub use clip::{
    border_radii, clip_shape, padding_box_insets, padding_box_insets_for_size, padding_box_radii,
};
use contenteditable::*;
pub use damage::{DamageRegion, MAX_DAMAGE_RECTS, MAX_SOFTWARE_DAMAGE_RECTS};
pub use document::paint_document;
#[cfg(feature = "software-renderer")]
pub use document::paint_document_damage;
pub(crate) use layer_bounds::measure_subtree_reach;
pub use layer_bounds::{UNBOUNDED, opacity_layer_bounds};
use layer_bounds::{
    clip_cuts_nothing, opacity_layer_shape, subtree_is_entirely_outside, subtree_paint_extent,
};
pub use subtree::{paint_subtree, paint_subtree_at, paint_subtree_bounds};
pub(crate) use svg::parse_paint_order;
use svg::*;
pub(crate) use svg::{
    UserUnits as SvgUserUnits, content_root as svg_content_root, max_stretch as affine_max_stretch,
    record_content_inks as record_svg_content_inks, user_units as svg_user_units,
};
pub(crate) use text::LayeredSpans;
pub use text::paints_in_own_entry;
pub(crate) use text::take_span_line_visits;
use text::*;
pub use text::{inline_box_reach, inline_element_at, inline_element_at_where};
pub use text::{set_reference_text_walk, take_text_glyphs_collected, take_text_line_walks};
pub use text_shadow::{
    TAP_GLYPH_BUDGET, TAP_GLYPHS_PER_SHADOW, clear_text_shadow_cache, force_tapped_text_shadows,
    text_shadow_scratch_size,
};

use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, Point, Rect, RoundedRect, Vec2};
use peniko::{Brush, Fill};
use radii::BorderRadii;

use painter::{BlendMode, PaintShape, Painter};

use crate::computed_style::{
    BackgroundValue, DisplayValue, OverflowValue, PositionValue, VisibilityValue,
};
use crate::node::{Node, NodeKind, NodeTree, RawNodeId};
use crate::stacking::{
    ClipSpan, PaintKind, PaintOrderKey, paints_at_stacking_root, shared_clip_prefix,
    stacking_paint_order,
};

/// The fraction of the surface at or above which a dirty region is not worth
/// clipping to, and the software renderer repaints in full instead.
/// [`compute_dirty_region`] stops measuring once its region reaches it.
pub const FULL_REPAINT_FRACTION: f64 = 0.5;

/// Compute the dirty region (union of all paint-dirty node rects) in physical pixels.
///
/// Returns `None` if no nodes are dirty. For every dirty node the region takes
/// two rects:
///
/// - **where it is now**, grown by how far its own ink (outset `box-shadow`,
///   `outline`) reaches past its box;
/// - **where it was last painted** ([`previous_painted_rect`]), from the
///   parent-relative state the last paint recorded
///   ([`NodeTree::consume_paint_dirty`]) summed up its box-tree chain — so it
///   is exact however many layout passes ran since, when an ancestor moved
///   rather than the node, and when its ink or transform changed in the same
///   frame.
///
/// A box whose position changed also grows both rects by how far its painted
/// subtree reaches past it ([`opacity_layer_bounds`]): a dragged panel's
/// overflowing children move with it without being dirty themselves, and so
/// does the absolute badge of a `relative` row, whether an author moved it or
/// reflow shifted it — the resized parent's rect does not reach a descendant
/// that overflows it. Static boxes are walked too since #2222 (a margin change
/// left a static box's overflowing child, contained absolute badge, child's
/// shadow and overflowing text at their old place), except one that clips on
/// both axes now and as painted, whose own rect holds its in-flow content.
/// A box whose clip axes changed since it was painted, moved or not, is
/// walked with its own clip left out, so the overflow it painted unclipped is
/// cleared.
/// Descendants that *are* dirty or removed bring their own painted rects,
/// which is what keeps a child that closed or flipped side in the same frame
/// covered.
///
/// A box whose **place in the paint order** changed since it was painted is
/// walked the same way, whatever its `position` (`reorders_subtree`, #1384):
/// starting or ending a stacking context, becoming a positioned layer, or a
/// new `z-index` reorders what its subtree paints against the boxes around
/// it, wherever the subtree reaches. Those rects are clipped as an absolute
/// box at the node would be when something under it is absolute against a
/// box above it (`subtree_has_escaping_absolute`), and the frame repaints in
/// full when an absolute under it escapes a clipper at or below the node
/// (`subtree_has_partially_escaping_absolute`), which the reach cannot hold.
///
/// Once the region reaches [`FULL_REPAINT_FRACTION`] of the surface the answer
/// is the whole surface, and nothing further is measured.
///
/// This is the bounding box of [`compute_damage`]'s rects (the whole surface
/// when that is full), kept for callers that want one rect. The software
/// renderer paints the rects themselves.
pub fn compute_dirty_region(
    tree: &NodeTree,
    scale: f64,
    viewport_w: f64,
    viewport_h: f64,
) -> Option<Rect> {
    if tree.damage.paint_dirty_nodes.is_empty() {
        return None;
    }
    let damage = compute_damage(tree, scale, viewport_w, viewport_h);
    if damage.is_full() {
        return Some(Rect::new(0.0, 0.0, viewport_w, viewport_h));
    }
    damage.bounds()
}

/// The damage the paint-dirty nodes name, as a short list of rects in
/// physical pixels ([`DamageRegion`]). The rects are the ones
/// [`compute_dirty_region`] documents; they are merged only where they overlap
/// or where one rect is cheaper than two, so two small changes far apart cost
/// their own areas and not the span between them.
///
/// Empty when nothing paint-dirty is on screen. Full once the rects' **total**
/// area reaches [`FULL_REPAINT_FRACTION`] of the surface, or when a moved
/// subtree cannot be bounded.
pub fn compute_damage(
    tree: &NodeTree,
    scale: f64,
    viewport_w: f64,
    viewport_h: f64,
) -> DamageRegion {
    compute_damage_impl(tree, scale, viewport_w, viewport_h, MAX_DAMAGE_RECTS, None)
}

/// [`compute_damage`] into a region keeping up to `max_rects` rects
/// ([`DamageRegion::with_max_rects`]): the software renderer's
/// [`MAX_SOFTWARE_DAMAGE_RECTS`], which it paints a pass per rect (#3312).
pub fn compute_damage_with_max_rects(
    tree: &NodeTree,
    scale: f64,
    viewport_w: f64,
    viewport_h: f64,
    max_rects: usize,
) -> DamageRegion {
    compute_damage_impl(tree, scale, viewport_w, viewport_h, max_rects, None)
}

/// What one change named in [`compute_damage_attributed`]: its rects, and
/// the node whose painting draws them (`node`), so the runtime can place the
/// change in paint order against a split surface (#1865, S4). `None` when
/// the change cannot be placed by one node's paint: a removed node's old
/// rect, a reordered box, a box with a negatively z-indexed descendant
/// hoisted out of it (painted before the box starts), a split inline's
/// fragments, a box-less wrapper's subtree, a node drawn by an owner.
#[derive(Clone, Debug)]
pub struct NodeDamage {
    pub node: Option<RawNodeId>,
    pub rects: Vec<Rect>,
}

/// [`compute_damage`], and each change's rects with the node that paints
/// them ([`NodeDamage`]). The region is the same; a full region carries no
/// list.
pub fn compute_damage_attributed(
    tree: &NodeTree,
    scale: f64,
    viewport_w: f64,
    viewport_h: f64,
) -> (DamageRegion, Vec<NodeDamage>) {
    let mut by_node = Vec::new();
    let region = compute_damage_impl(
        tree,
        scale,
        viewport_w,
        viewport_h,
        MAX_DAMAGE_RECTS,
        Some(&mut by_node),
    );
    if region.is_full() {
        by_node.clear();
    }
    (region, by_node)
}

fn compute_damage_impl(
    tree: &NodeTree,
    scale: f64,
    viewport_w: f64,
    viewport_h: f64,
    max_rects: usize,
    mut by_node: Option<&mut Vec<NodeDamage>>,
) -> DamageRegion {
    let mut region = DamageRegion::with_max_rects(viewport_w, viewport_h, max_rects);
    if tree.damage.paint_dirty_nodes.is_empty() {
        return region;
    }
    // The rects the node being measured names, and the node that paints
    // them, when attributing.
    let named_rects: RefCell<Vec<Rect>> = RefCell::new(Vec::new());
    let located: Cell<Option<RawNodeId>> = Cell::new(None);
    let attributing = by_node.is_some();

    let margin = 4.0; // pixels margin for anti-aliasing
    // Whether the node being measured has named any rect yet. A paint-dirty
    // node that names none is not "nothing changed": see the fallback at the
    // end of the loop.
    let named = Cell::new(false);
    // How far the raster filters above the node being measured spread its
    // change (#2719, [`filter::ancestor_reach`]): every rect it names, and
    // the clip it is cut to, are grown by it. `0` with no such filter.
    let spread = Cell::new(0.0_f64);
    // `clip`: what the rect's node is clipped to (`clip_chain_bounds`, #909).
    // A rect clipped away entirely still counts as *named* — the node said
    // where it paints, and it paints nowhere visible — so the owner fallback
    // below does not stand in for it with a box the clip was cutting away.
    let mut add = |r: Rect, clip: Option<Rect>| -> bool {
        if r.width() > 0.0 && r.height() > 0.0 {
            named.set(true);
        }
        let m = margin + spread.get();
        let r = Rect::new(r.x0 - m, r.y0 - m, r.x1 + m, r.y1 + m);
        let clip = clip.map(|c| c.inflate(spread.get(), spread.get()));
        let r = match clip {
            // Tested before `add` snaps it: an empty intersection at a
            // fractional edge would snap out to a 1px sliver.
            Some(c) => match r.intersect(c) {
                r if r.width() > 0.0 && r.height() > 0.0 => r,
                _ => return false,
            },
            None => r,
        };
        if attributing {
            named_rects.borrow_mut().push(r);
        }
        region.add(r)
    };

    // The boxes with a paint-dirty node (or a removed subtree's parent)
    // under them, built the first time a moved box asks: such a box's
    // recorded subtree reach describes its old subtree only (#2222).
    // Sorted, for a binary search: a reflow's moved rows share a parent, so
    // the list is a handful of ids however many rows moved, and hashing each
    // row was most of what the check cost.
    let dirty_ancestors: std::cell::OnceCell<Vec<RawNodeId>> = std::cell::OnceCell::new();
    let has_dirty_below = |id: RawNodeId| {
        dirty_ancestors
            .get_or_init(|| {
                let mut above = Vec::new();
                let mut last = None;
                let starts = tree
                    .damage
                    .paint_dirty_nodes
                    .iter()
                    .map(|&d| tree.get(d).and_then(|n| n.parent))
                    .chain(tree.damage.bar_check_parents.iter().map(|&p| Some(p)));
                for start in starts {
                    // A sibling of the last one: its chain is in already.
                    if start.is_none() || start == last {
                        continue;
                    }
                    last = start;
                    let mut cur = start;
                    while let Some(a) = cur {
                        above.push(a);
                        cur = tree.get(a).and_then(|n| n.parent);
                    }
                }
                above.sort_unstable();
                above.dedup();
                above
            })
            .binary_search(&id)
            .is_ok()
    };

    // Deduplicate — paint_dirty_nodes may have duplicates
    let mut seen = HashSet::new();
    for &node_id in &tree.damage.paint_dirty_nodes {
        if !seen.insert(node_id) {
            continue;
        }
        let Some(node) = tree.get(node_id) else {
            continue;
        };
        named.set(false);
        named_rects.borrow_mut().clear();
        located.set(Some(node_id));
        spread.set(filter::ancestor_reach(tree, node_id, scale));

        // SVG content (#3308): a shape or a group has no box, and its
        // `<svg>` paints it. Its ink now and as it was painted, where its
        // `<svg>` is and was, under the `<svg>`'s clip; the `<svg>` places it.
        if let Some((svg_id, now)) = svg::content_ink(&|id| tree.get_live(id), node) {
            located.set(Some(svg_id));
            let clips = (
                clip_chain_bounds(tree, svg_id, scale, false),
                clip_chain_bounds(tree, svg_id, scale, true),
            );
            let full = svg::content_damage(tree, node, svg_id, now, scale, &mut |r, painted| {
                add(r, if painted { clips.1 } else { clips.0 })
            });
            if full {
                return DamageRegion::full(viewport_w, viewport_h);
            }
            record_named(by_node.as_deref_mut(), tree, &named_rects, located.get());
            continue;
        }

        // Current position. CSS transforms displace where a node renders, so
        // use the transform-aware absolute rect — the region must cover the
        // node's visual position, not its untransformed layout rect (#143).
        let (ax, ay, transform) = compute_absolute_position_and_transform(tree, node_id, scale);
        let w = node.layout.width as f64 * scale;
        let h = node.layout.height as f64 * scale;

        let mut ink = Outsets::from_css(
            ink_outsets_in(node, tree.walks_inline_members(), |id| tree.get_live(id)),
            scale,
        );
        // A box that moved carries its whole painted subtree with it, static
        // or positioned (see the doc above, #2222). A subtree the walk cannot
        // bound answers `UNBOUNDED` and the frame repaints in full.
        // A transform that changed carries it too: a translate written frame
        // by frame by a `transform` transition moves no layout, and the box
        // stays a stacking context throughout, so neither the layout test
        // nor `reordered` below sees what its subtree painted past the box
        // (a sortable item's `::before` slot, left at the item's old place).
        // Asked only of a box with a transform of its own, now or as painted.
        let moved = node.painted.as_ref().is_some_and(|p| {
            node.prev_layout.x != node.layout.x
                || node.prev_layout.y != node.layout.y
                || ((p.transform.is_some() || node.has_applied_transform())
                    && position_and_transform_in(tree, node_id, scale, Frame::Painted).2
                        != transform)
        });
        // A box that started or stopped clipping its content since it was
        // painted: what it painted unclipped is cleared or what it paints
        // unclipped now is drawn, past its own rect (#2222). Walked with its
        // own clip left out.
        let clip_changed = node
            .painted
            .as_ref()
            .is_some_and(|p| (p.clips_x, p.clips_y) != node.clip_axes());
        // A static box that clips on both axes, now and as it was painted,
        // holds its in-flow content inside its own rect, so the walk would
        // add nothing to its own ink: skipped, which keeps a moved scroller
        // of more rows than the walk's budget from repainting the window.
        // (What escapes its clip is absolute against a box above it, which
        // the walk narrows at the clip too, #550.)
        let walk_moved = moved
            && (matches!(
                node.computed_style.position,
                PositionValue::Absolute | PositionValue::Fixed | PositionValue::Relative
            ) || node.clip_axes() != (true, true)
                || clip_changed);
        // A box whose place in the paint order changed — it started or
        // stopped being a stacking context or a positioned layer, or its
        // `z-index` moved — reorders what its subtree paints against the
        // boxes around it, wherever the subtree reaches (#1384). One compare
        // for a node whose order held.
        let reordered = reorders_subtree(node);
        // A box with a `filter` that moves pixels, now or as it was painted
        // (#2719): its whole stacking context's ink is spread by the reach,
        // so a change to the box damages the subtree's extent, grown by the
        // old reach too.
        let old_filter_reach = node.painted.as_ref().map_or(0.0, |p| p.filter_reach);
        let filtered = old_filter_reach > 0.0
            || (!node.computed_style.filter.is_empty() && node.computed_style.has_raster_filter());
        // A reordered box's place against a split surface may have changed:
        // not placed by its own start (S4).
        if attributing && reordered {
            located.set(None);
        }
        // Whether the rects below are clipped as an absolute box at this
        // node would be, instead of by the node's own chain: a reordered
        // descendant that is absolute against a box above this one escapes
        // the clippers in between (and stops escaping them when this box
        // becomes a stacking context, whose entry's chain is pushed around
        // everything under it but a fixed box — #549). Clippers above that
        // containing block clip either way.
        let mut escapes = false;
        if (walk_moved || clip_changed || reordered || filtered) && w > 0.0 && h > 0.0 {
            let bounds = if clip_changed {
                layer_bounds::unclipped_root_bounds(tree, node_id, scale, ax, ay)
            } else if reordered || filtered {
                opacity_layer_bounds(tree, node_id, scale, ax, ay)
            } else {
                // Only moved: the reach its last paint recorded holds where it
                // was and where it is, while nothing under it has changed
                // (#2222). Otherwise walked, its fixed descendants left out:
                // they do not move with it.
                // The reach is unsnapped; placing it adds what snapping its
                // boxes to this scale's device grid can (#2368).
                match node.painted.as_ref().and_then(|p| p.subtree_reach) {
                    Some(crate::node::SubtreeReach::Within { rect, snap_gain })
                        if !has_dirty_below(node_id) =>
                    {
                        layer_bounds::placed_subtree_reach(rect, snap_gain, scale, ax, ay)
                    }
                    _ => layer_bounds::moved_subtree_bounds(tree, node_id, scale, ax, ay),
                }
            };
            if bounds == UNBOUNDED {
                return DamageRegion::full(viewport_w, viewport_h);
            }
            let old = old_filter_reach as f64 * scale;
            let bounds = bounds.inflate(old, old);
            let reach = Outsets {
                left: ax - bounds.x0,
                top: ay - bounds.y0,
                right: bounds.x1 - (ax + w),
                bottom: bounds.y1 - (ay + h),
            };
            if reordered {
                let contains = node.establishes_abs_containing_block()
                    && node.painted.as_ref().is_some_and(|p| p.contains_abs);
                // An absolute that escapes a clipper at or below this box
                // (#550): `opacity_layer_bounds` narrowed it at that clipper,
                // so the reach above does not hold it. Repaint in full.
                let clipped_here = !contains
                    && (node.clips_overflow()
                        || node
                            .painted
                            .as_ref()
                            .is_some_and(|p| p.clips_x || p.clips_y));
                if subtree_has_partially_escaping_absolute(tree, node_id, clipped_here) {
                    return DamageRegion::full(viewport_w, viewport_h);
                }
                escapes = !contains && subtree_has_escaping_absolute(tree, node_id);
            }
            ink = ink.max(reach);
        }
        // A box whose rect now and rect as painted, each grown by its ink and
        // reach, both lie off the surface names nothing visible: every rect
        // below would be clamped away. Skipped before its clip chains are
        // walked, which is most of what a reflow's off-window rows cost
        // (#2948's review). Only for a box with a rect of its own: a box-less
        // node and a split inline name other boxes' rects below.
        // The box and its snapped self (#2368), for both the off-surface test
        // and the rect added below; both ask only of a box with an area.
        let own_box = if w > 0.0 && h > 0.0 {
            pixel_snap::box_reach(ax, ay, w, h)
        } else {
            Rect::ZERO
        };
        if w > 0.0 && h > 0.0 && !node.is_split_inline() {
            let m = margin + spread.get();
            let surface = Rect::new(-m, -m, viewport_w + m, viewport_h + m);
            let off = |r: Rect| {
                r.x1 <= surface.x0 || r.y1 <= surface.y0 || r.x0 >= surface.x1 || r.y0 >= surface.y1
            };
            let now = transform.transform_rect_bbox(ink.grow(own_box));
            if off(now) && painted_rect_with(tree, node_id, scale, ink).is_none_or(off) {
                continue;
            }
        }
        let clip_of = |id: RawNodeId, painted: bool| {
            if escapes {
                clip_chain_walk(tree, id, scale, painted, true, &mut 0)
            } else {
                clip_chain_bounds(tree, id, scale, painted)
            }
        };
        let clip_now = |id: RawNodeId| clip_of(id, false);
        let clip_then = |id: RawNodeId| clip_of(id, true);

        if w > 0.0
            && h > 0.0
            && add(
                transform.transform_rect_bbox(ink.grow(own_box)),
                clip_now(node_id),
            )
        {
            return DamageRegion::full(viewport_w, viewport_h);
        }

        // A split inline's (#513) own text is drawn by the boxes around its
        // fragments, which belong to its container: neither its own rect nor
        // an `ifc_root` of its own names them. A change that reaches only how
        // that text paints — a colour frame, which re-shapes nothing (#679) —
        // damages each of those boxes, found as its text children's roots.
        if node.is_split_inline() {
            located.set(None);
            for &child in &node.children {
                let Some(root_id) = tree
                    .get(child)
                    .filter(|c| matches!(c.kind, crate::node::NodeKind::Text(_)))
                    .and_then(|c| c.ifc_root)
                else {
                    continue;
                };
                let Some(root) = tree.get(root_id) else {
                    continue;
                };
                let (rx, ry, rt) = compute_absolute_position_and_transform(tree, root_id, scale);
                let rw = root.layout.width as f64 * scale;
                let rh = root.layout.height as f64 * scale;
                if rw > 0.0
                    && rh > 0.0
                    && add(
                        rt.transform_rect_bbox(pixel_snap::box_reach(rx, ry, rw, rh)),
                        clip_now(root_id),
                    )
                {
                    return DamageRegion::full(viewport_w, viewport_h);
                }
            }
        }

        // A flowed inline element owns no box (`0x0`): its glyphs, its
        // decorations and its background are drawn by the IFC root it
        // flows into. So a restyle that changes only how it *paints* —
        // `visibility` above all, which is read at paint time and moves
        // nothing (#829) — has to dirty that root's rect, or the change
        // never reaches the incremental frame. Only for a box-less node:
        // anything with a box of its own is covered by that box.
        //
        // Deliberately NOT recorded in `seen`: the root may be paint-dirty
        // in its own right (it moved), and its own entry must still add
        // its *previous* rect. Marking it seen here skipped that and left
        // the line painted where it used to be (#844 review, round 2). A
        // root reached from several spans adds the same rect repeatedly,
        // which the union absorbs.
        if (w <= 0.0 || h <= 0.0)
            && let Some(root_id) = node.ifc_root
            && root_id != node_id
            && let Some(root) = tree.get(root_id)
        {
            // Drawn by the root's paint.
            located.set(located.get().map(|_| root_id));
            let (rx, ry, rt) = compute_absolute_position_and_transform(tree, root_id, scale);
            let rw = root.layout.width as f64 * scale;
            let rh = root.layout.height as f64 * scale;
            // Grown by the shadows the root's text casts, the node's own
            // among them (#1048): where they are now, and — from the ink the
            // root was last painted with — where they were.
            let root_ink = Outsets::from_css(
                ink_outsets_in(root, tree.walks_inline_members(), |id| tree.get_live(id)),
                scale,
            );
            // A span's own `filter` (#2869, drawn in its own entry through
            // `filter::paint_filtered_span`) spreads what it draws by its
            // reach, now and as it was painted: a filter added, removed or
            // changed damages the root's ink grown by the larger of the two.
            // The span's fragments are inside that ink.
            let own_reach = {
                let now = if node.computed_style.filter.is_empty() {
                    0.0
                } else {
                    filter::list_outsets(&node.computed_style.filter)
                        .into_iter()
                        .fold(0.0_f32, f32::max)
                };
                let (sx, sy) = filter::axis_scales(rt);
                now.max(old_filter_reach) as f64 * scale * sx.max(sy)
            };
            if rw > 0.0
                && rh > 0.0
                && add(
                    rt.transform_rect_bbox(root_ink.grow(pixel_snap::box_reach(rx, ry, rw, rh)))
                        .inflate(own_reach, own_reach),
                    clip_now(root_id),
                )
            {
                return DamageRegion::full(viewport_w, viewport_h);
            }
            if let Some(r) = painted_rect_with(tree, root_id, scale, Outsets::ZERO)
                && add(r.inflate(own_reach, own_reach), clip_then(root_id))
            {
                return DamageRegion::full(viewport_w, viewport_h);
            }
        }

        // A box-less element that is not a flowed inline — a
        // `display: contents` wrapper, a zero-size parent or positioned
        // anchor — still has children whose paint its restyle or move can
        // reach (an inherited colour, a descendant selector, a tooltip under a
        // 0x0 anchor). Its own rect is empty, so cover what its subtree paints
        // now and, when it has been painted before, the same subtree where it
        // was then: children that did not move relative to it are not dirty
        // themselves and would otherwise be left behind.
        if (w <= 0.0 || h <= 0.0)
            && node.ifc_root.is_none()
            && !node.children.is_empty()
            && !matches!(node.computed_style.display, DisplayValue::None)
        {
            located.set(None);
            // A subtree that paints nothing now — a block whose only content
            // was just hidden — adds nothing here; its old pixels are named by
            // its painted rect below.
            let Some(bounds) = subtree_paint_extent(tree, node_id, scale, ax, ay) else {
                return DamageRegion::full(viewport_w, viewport_h);
            };
            if bounds.width() > 0.0 && bounds.height() > 0.0 {
                // Unclipped: the subtree's own boxes may escape clippers the
                // wrapper does not (an absolute child), and one chain cannot
                // speak for all of them.
                if add(transform.transform_rect_bbox(bounds), None) {
                    return DamageRegion::full(viewport_w, viewport_h);
                }
                if node.painted.is_some() {
                    let (px, py, pt) =
                        position_and_transform_in(tree, node_id, scale, Frame::Painted);
                    let old = bounds + (Vec2::new(px - ax, py - ay));
                    if add(pt.transform_rect_bbox(old), None) {
                        return DamageRegion::full(viewport_w, viewport_h);
                    }
                }
            }
        }

        // Where it was last painted, with the ink it was painted with — and,
        // for a moved out-of-flow box, the subtree reach measured above (the
        // same subtree, translated; a descendant that changed brings its own
        // painted rect).
        if let Some(r) = painted_rect_with(tree, node_id, scale, ink)
            && add(r, clip_then(node_id))
        {
            return DamageRegion::full(viewport_w, viewport_h);
        }

        // A node that was marked paint-dirty and named no rect at all — an
        // `<option>` (`display: none`, painted by its `<select>`), a text node
        // under one, an element painted by an ancestor — still changed
        // something. Damage the ancestor that paints it: the nearest one with
        // a box, where it is and where it was painted. A node that is detached
        // or inside a `display: none` subtree paints nothing and names nothing.
        if !named.get()
            && let Some(owner) = boxed_owner(tree, node_id)
        {
            // Drawn by the owner's paint, along with whatever else the owner
            // draws: not placed (#1923 review: a path no case reaches above
            // a surface, kept conservative rather than untested).
            located.set(None);
            if let Some(owner_node) = tree.get(owner) {
                let (ox, oy, ot) = compute_absolute_position_and_transform(tree, owner, scale);
                let ow = owner_node.layout.width as f64 * scale;
                let oh = owner_node.layout.height as f64 * scale;
                let ink = Outsets::from_css(
                    ink_outsets_in(owner_node, tree.walks_inline_members(), |id| {
                        tree.get_live(id)
                    }),
                    scale,
                );
                if add(
                    ot.transform_rect_bbox(ink.grow(pixel_snap::box_reach(ox, oy, ow, oh))),
                    clip_now(owner),
                ) {
                    return DamageRegion::full(viewport_w, viewport_h);
                }
            }
            if let Some(r) = painted_rect_with(tree, owner, scale, Outsets::ZERO)
                && add(r, clip_then(owner))
            {
                return DamageRegion::full(viewport_w, viewport_h);
            }
        }
        record_named(by_node.as_deref_mut(), tree, &named_rects, located.get());
    }

    // Include rects from removed nodes (saved before deletion), already grown
    // by their ancestors' filter reach.
    spread.set(0.0);
    named_rects.borrow_mut().clear();
    for &(rx, ry, rw, rh) in &tree.damage.paint_dirty_removed_rects {
        // Rects stored at scale=1; apply current scale
        if rw > 0.0
            && rh > 0.0
            && add(
                Rect::new(rx * scale, ry * scale, (rx + rw) * scale, (ry + rh) * scale),
                None,
            )
        {
            return DamageRegion::full(viewport_w, viewport_h);
        }
    }

    // A removed node's old pixels are placed by no paint.
    if let Some(out) = by_node.as_deref_mut() {
        let rects = std::mem::take(&mut *named_rects.borrow_mut());
        if !rects.is_empty() {
            out.push(NodeDamage { node: None, rects });
        }
    }

    // A scroll container whose bars moved with its range: the strip of each
    // axis whose bar changed, which holds the bar where it was and where it
    // is (see `bar_watch_scrollers`).
    for scroller in bar_watch_scrollers(tree) {
        let now = scrollbar::scrollbars(tree, scroller, 1.0);
        // A container with no record painted no bar: every scroll container
        // a paint draws is recorded (`NodeTree::consume_paint_dirty`).
        let was =
            tree.damage
                .painted_bars
                .get(&scroller)
                .copied()
                .unwrap_or(scrollbar::Scrollbars {
                    vertical: None,
                    horizontal: None,
                    ..now
                });
        if was == now {
            continue;
        }
        // Only the tracks differ: the axes whose track did (a bar that
        // appears on one axis shortens the other's track, so that one
        // differs too). Drawn otherwise: both.
        let tracks_only = scrollbar::Scrollbars {
            vertical: now.vertical,
            horizontal: now.horizontal,
            ..was
        } == now;
        let (vertical, horizontal) = if tracks_only {
            (
                was.vertical != now.vertical,
                was.horizontal != now.horizontal,
            )
        } else {
            (true, true)
        };
        let Some(node) = tree.get(scroller) else {
            continue;
        };
        let (w, h) = (node.layout.width as f64, node.layout.height as f64);
        if w <= 0.0 || h <= 0.0 {
            continue;
        }
        let (ax, ay, transform) = compute_absolute_position_and_transform(tree, scroller, scale);
        let clip = clip_chain_bounds(tree, scroller, scale, false);
        // The widest bar's footprint from the edge (a 6px bar 2px in), and
        // its anti-aliased edge.
        let strip = (scrollbar::THICKNESS + 2.0 * scrollbar::MARGIN)
            .min(w)
            .min(h);
        // In device pixels, the outer edges snapped out and the edge the two
        // strips share rounded once: two strips that touch stay two rects
        // (`DamageRegion` merges any two that overlap, and the union of the
        // two is the container's whole box).
        let (x0, y0) = (ax.floor(), ay.floor());
        let (x1, y1) = ((ax + w * scale).ceil(), (ay + h * scale).ceil());
        let inner_x = (ax + (w - strip) * scale).round();
        let inner_y = (ay + (h - strip) * scale).round();
        let mut strips = Vec::with_capacity(2);
        if vertical {
            let bottom = if horizontal { inner_y } else { y1 };
            strips.push(Rect::new(inner_x, y0, x1, bottom));
        }
        if horizontal {
            strips.push(Rect::new(x0, inner_y, x1, y1));
        }
        for r in strips {
            let r = transform.transform_rect_bbox(r);
            let r = match clip {
                Some(c) => r.intersect(c),
                None => r,
            };
            if !(r.width() > 0.0 && r.height() > 0.0) {
                continue;
            }
            if attributing {
                named_rects.borrow_mut().push(r);
            }
            if region.add(r) {
                return DamageRegion::full(viewport_w, viewport_h);
            }
        }
    }
    // Bars are drawn by the container's paint or after its last positioned
    // descendant (#1717): placed by no one node's start.
    if let Some(out) = by_node {
        let rects = std::mem::take(&mut *named_rects.borrow_mut());
        if !rects.is_empty() {
            out.push(NodeDamage { node: None, rects });
        }
    }

    // A change behind a backdrop element spreads through its filter, inside
    // its box (#2719).
    backdrop::grow_damage(tree, scale, &mut region);

    // Every rect was clamped to the surface as it was added.
    region
}

/// The scroll containers whose bars may have moved since the last paint
/// consumed the tree, with none of their own boxes dirty (#770's follow-up,
/// batch #2062).
///
/// A container's bars are drawn from its scroll **range**, which its content
/// sets: a box moved past its edge, a row grown, a child removed. None of
/// those makes the container dirty — its box did not move — so a partial frame
/// kept the old bar: no thumb where one had appeared, a thumb of the old
/// length. Since #770 every absolute box counts in the range of the scroll
/// container at its containing block (the page's is the `<body>`'s), so any
/// absolute box moved past the window's edge changed the page's bars.
///
/// The answer: every scroll container (`overflow` `auto` or `scroll` on an
/// axis) that is an ancestor of a paint-dirty node whose **geometry** may have
/// changed — never painted, its box moved or resized since, its `position`
/// changed, or a transform on it now or when painted — or of a parent a
/// subtree was removed or moved from (`PaintDamage::bar_check_parents`). Any box
/// whose range a node can reach is an ancestor of it: an absolute box's
/// container is at or above its containing block. A dirty node whose geometry
/// held (a colour, a caret blink) asks nothing, so it measures no range. Each
/// ancestor is walked once.
///
/// The damage compares each one's bars now against `PaintDamage::painted_bars`
/// and names its two bar strips when they differ (or were never recorded);
/// `NodeTree::consume_paint_dirty` records them.
pub(crate) fn bar_watch_scrollers(tree: &NodeTree) -> Vec<RawNodeId> {
    let mut out = Vec::new();
    if tree.damage.paint_dirty_nodes.is_empty() && tree.damage.bar_check_parents.is_empty() {
        return out;
    }
    let mut seen: HashSet<RawNodeId> = HashSet::new();
    let mut climb = |from: Option<RawNodeId>, out: &mut Vec<RawNodeId>| {
        let mut current = from;
        while let Some(id) = current {
            if !seen.insert(id) {
                break;
            }
            let Some(node) = tree.get_live(id) else {
                break;
            };
            if node.scrolls_x() || node.scrolls_y() {
                out.push(id);
            }
            current = node.parent;
        }
    };
    // Checked: `paint_dirty_nodes` and `bar_check_parents` can name a node
    // freed since it was pushed (`NodeTree::remove_subtree` leaves these
    // frame-scoped lists to their readers, #723). The climb from a live node
    // follows `parent` links, which are live.
    for &id in &tree.damage.paint_dirty_nodes {
        let Some(node) = tree.get(id) else {
            continue;
        };
        // The node itself, when it is a container: its bars are recorded
        // with the rest of what it painted.
        if node.scrolls_x() || node.scrolls_y() {
            climb(Some(id), &mut out);
        } else if geometry_may_have_moved(tree, node) {
            climb(node.parent, &mut out);
        }
    }
    for &id in &tree.damage.bar_check_parents {
        if tree.nodes.contains(id) {
            climb(Some(id), &mut out);
        }
    }
    out
}

/// Whether `node`'s box may sit elsewhere in its ancestors' scroll ranges than
/// when it was last painted: never painted, moved or resized, positioned
/// otherwise, or transformed (now or then — a transform's value is not
/// compared) — or its **unrounded** rect changed while the rounded one held:
/// a scroller's range is measured unrounded (#2116), so 100.4px of content
/// growing to 100.55px gives it a pixel's range with no rounded rect moving.
/// The unrounded rect is read only when everything else held.
pub(crate) fn geometry_may_have_moved(tree: &NodeTree, node: &Node) -> bool {
    let Some(painted) = node.painted.as_ref() else {
        return true;
    };
    node.prev_layout != node.layout
        || painted.position != node.box_position()
        || painted.transform.is_some()
        || node.has_applied_transform()
        || painted.unrounded != crate::node::unrounded_rect(&tree.taffy, node)
}

/// Whether `node`'s place in the paint order has changed since it was last
/// painted (#1384) — so that the damage owes the subtree's whole reach, where
/// it is and where it was painted, and not only the node's own rect.
///
/// Any difference in the [`PaintOrderKey`] counts. There is no cheaper answer
/// for a box whose own entry stays put (a positioned `z-index: auto` box that
/// becomes a `z` 0 context): see [`PaintOrderKey::context`].
///
/// `false` for a node never painted: nothing of its subtree is on screen
/// under the old order.
fn reorders_subtree(node: &Node) -> bool {
    node.painted
        .as_ref()
        .is_some_and(|painted| painted.order != PaintOrderKey::of(node))
}

/// Whether something under `node_id` is an absolute box whose containing
/// block is above `node_id` — one that escapes the clippers between the two,
/// which `node_id`'s own clip chain therefore cannot speak for. `node_id`
/// itself is not asked (the caller knows whether it is, or was, a containing
/// block).
///
/// Linear in the subtree, and asked once, on a frame in which the node's
/// paint order changed. **Not** bounded by [`opacity_layer_bounds`]' visit
/// budget, though that walk has just answered for the same subtree: it does
/// not enter an `opacity: 0` or collapsed child, and this one skips only
/// `display: none`.
fn subtree_has_escaping_absolute(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    for &child_id in &node.children {
        let Some(child) = tree.get_live(child_id) else {
            continue;
        };
        if matches!(child.computed_style.display, DisplayValue::None) {
            continue;
        }
        if matches!(
            child.box_position(),
            PositionValue::Absolute | PositionValue::Fixed
        ) {
            return true;
        }
        // Contained: absolutes below resolve against it and take its clips.
        if child.establishes_abs_containing_block() {
            continue;
        }
        if subtree_has_escaping_absolute(tree, child_id) {
            return true;
        }
    }
    false
}

/// Nodes [`hoists_negative_z`] visits before it answers `true` unasked.
const HOIST_WALK_BUDGET: u32 = 256;

/// Whether a box under `node_id` paints in an **ancestor's** negative layer:
/// positioned with a negative `z-index`, under `node_id` with no stacking
/// context between (one would hold it). Such a box paints before `node_id`
/// starts, so a change to `node_id` that reaches it is not placed by
/// `node_id`'s start (#1865 S4). `false` when `node_id` is itself a stacking
/// context. Bounded: past [`HOIST_WALK_BUDGET`] nodes it answers `true`, which
/// only stops a frame from keeping below. Each node visited is counted on
/// `split_hoist_walk_nodes`.
fn hoists_negative_z(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    if node.creates_stacking_context() {
        return false;
    }
    let mut stack: Vec<RawNodeId> = node.children.clone();
    let mut visited = 0u32;
    while let Some(id) = stack.pop() {
        visited += 1;
        if visited > HOIST_WALK_BUDGET {
            tree.perf.add(
                crate::perf::Counter::SplitHoistWalkNodes,
                u64::from(visited),
            );
            return true;
        }
        let Some(child) = tree.get_live(id) else {
            continue;
        };
        if matches!(child.computed_style.display, DisplayValue::None) {
            continue;
        }
        if child.box_position() != PositionValue::Static
            && child.computed_style.z_index.is_some_and(|z| z < 0)
        {
            tree.perf.add(
                crate::perf::Counter::SplitHoistWalkNodes,
                u64::from(visited),
            );
            return true;
        }
        // A stacking context holds the negative layers under it.
        if !child.creates_stacking_context() {
            stack.extend(child.children.iter().copied());
        }
    }
    tree.perf.add(
        crate::perf::Counter::SplitHoistWalkNodes,
        u64::from(visited),
    );
    false
}

/// Whether something under `node_id` is an absolute box with a clipper
/// between it and its containing block, that clipper being under `node_id`
/// (or `node_id` itself, when `crossed`).
///
/// [`opacity_layer_bounds`] narrows such a box at that clipper although paint
/// does not clip it there (#550), so the reach of a reordered `node_id` does
/// not hold it; the caller repaints in full. With `crossed` set for a node
/// that clips (now or as painted) and is not a containing block in both
/// frames, this is also the box that starts or stops clipping its absolute
/// descendants in (#1408). Linear in the subtree and unbudgeted, like
/// [`subtree_has_escaping_absolute`].
fn subtree_has_partially_escaping_absolute(
    tree: &NodeTree,
    node_id: RawNodeId,
    crossed: bool,
) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    for &child_id in &node.children {
        let Some(child) = tree.get_live(child_id) else {
            continue;
        };
        if matches!(child.computed_style.display, DisplayValue::None) {
            continue;
        }
        if crossed && matches!(child.box_position(), PositionValue::Absolute) {
            return true;
        }
        let below = if child.establishes_abs_containing_block() {
            false
        } else {
            crossed || child.clips_overflow()
        };
        if subtree_has_partially_escaping_absolute(tree, child_id, below) {
            return true;
        }
    }
    false
}

/// The screen rect every clipping ancestor of `node_id` confines its paint to
/// — in the current frame, or as it was last painted — or `None` when nothing
/// is known to clip it (#909).
///
/// Damage is intersected with it: a change a scroller clips away cannot reach
/// a pixel, so a row moved below the scroller's viewport names nothing. The
/// walk follows what clips a box in paint, and errs **wide** in the cases
/// below, since a rect too large costs a repaint and a rect too small leaves
/// stale pixels:
///
/// - a `position: fixed` box, or anything inside one, is clipped by nothing
///   above the fixed box (paint still clips one by the clips above a
///   transformed, filtered or masked ancestor, and a transformed or filtered
///   one's own, #549 — never less);
/// - an `absolute` box escapes every clipper below its containing block; the
///   block's own clip applies, as it does in `Collector::span`;
/// - a clipper with no box (`display: contents`, a degenerate axis) is not
///   taken; nothing above the body is asked (paint starts there).
///
/// `painted` asks about the pixels on screen: each node's clipping, position
/// and box **as it was painted** (`PaintedState`, `prev_layout`), placed by
/// [`Frame::Painted`], and it answers `None` — no clip — the moment a node on
/// the walk was never painted. It walks the **current** parents, which is
/// right for a node still under the parents it was painted under. The moves
/// see to that: a move from one parent to another records the subtree's old
/// rects under the old chain and forgets its painted state first
/// (`record_pixels_left_by_move`), as a removal does, and so does every
/// detach: `remove_child`, `replace_node`'s displaced node,
/// `set_text_content`'s orphans, and what `set_inner_html` and the
/// pseudo-element pruning free (#966). So no node sits under parents it was
/// not painted under while it carries a painted state.
/// `Frame::Painted` places a box by the `position` it was painted with, so a
/// same-frame static↔fixed change clears where the box was (#961).
///
/// Without `painted` the question is the next paint's, and the current state
/// is exactly what that paint clips with.
pub(crate) fn clip_chain_bounds(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    painted: bool,
) -> Option<Rect> {
    clip_chain_bounds_counted(tree, node_id, scale, painted, &mut 0)
}

/// [`clip_chain_bounds`], adding to `steps` one per ancestor it walks.
pub(crate) fn clip_chain_bounds_counted(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    painted: bool,
    steps: &mut u64,
) -> Option<Rect> {
    clip_chain_walk(tree, node_id, scale, painted, false, steps)
}

/// [`clip_chain_bounds`]; with `as_absolute`, the chain an absolute box at
/// `node_id` would have: every clipper below the nearest containing block
/// above `node_id` is skipped.
fn clip_chain_walk(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    painted: bool,
    as_absolute: bool,
    steps: &mut u64,
) -> Option<Rect> {
    let frame = if painted {
        Frame::Painted
    } else {
        Frame::Current
    };
    let style = |node: &Node| -> Option<PaintedStyle> {
        if painted {
            node.painted.as_ref().map(PaintedStyle::then)
        } else {
            Some(PaintedStyle::now(node))
        }
    };
    let node = tree.get(node_id)?;
    let own = style(node)?;
    let mut position = own.position;
    let mut contained_fixed = own.contained_fixed;
    // Skipping clippers until the containing block of an absolute box:
    // `Some(true)` for a fixed box whose containing block is a transformed
    // ancestor (#1372), which only such an ancestor ends.
    let mut escaping: Option<bool> = as_absolute.then_some(false);
    let mut clip: Option<Rect> = None;
    let mut current = crate::RinchDocument::box_tree_parent(&tree.nodes, node_id);
    loop {
        match position {
            PositionValue::Fixed => break,
            PositionValue::Absolute => escaping = Some(contained_fixed),
            _ => {}
        }
        let Some(id) = current else { break };
        *steps += 1;
        let ancestor = tree.get_live(id)?;
        let a = style(ancestor)?;
        // The containing block ends the escape, and its own clip applies: a
        // `position: relative; overflow: hidden` box clips its absolute
        // children (`Collector::span` counts the chain after its clip, too).
        if escaping.is_some_and(|fixed| {
            if fixed {
                a.contains_fixed
            } else {
                a.contains_abs
            }
        }) {
            escaping = None;
        }
        if escaping.is_none() && (a.clips_x || a.clips_y) {
            let size = match frame {
                Frame::Current => ancestor.layout,
                Frame::Painted => ancestor.prev_layout,
            };
            let (w, h) = (size.width as f64 * scale, size.height as f64 * scale);
            if w > 0.0 && h > 0.0 {
                let (x, y, t) = position_and_transform_in(tree, id, scale, frame);
                // #536: this is the module doc's own claim that "the current
                // state is exactly what that paint clips with" — so it has to
                // ask the same (padding-box) shape `clip_shape` does for
                // paint, not the ancestor's plain border box. There is no
                // record of a *painted* border width to ask for the
                // `Frame::Painted` arm, so both frames read the ancestor's
                // current computed style, clamped against *this* frame's own
                // size (`padding_box_insets_for_size`) rather than its current
                // `node.layout` — the same approximation `clip_shape`'s radii
                // already make for every caller.
                let (left, top, right, bottom) =
                    padding_box_insets_for_size(ancestor, size.width, size.height);
                let (left, top, right, bottom) = (
                    left as f64 * scale,
                    top as f64 * scale,
                    right as f64 * scale,
                    bottom as f64 * scale,
                );
                // Per axis (#535), matching `clip_shape`: an axis this
                // ancestor does not clip (`a.clips_x`/`clips_y`, read from its
                // current style either frame, same approximation as the radii
                // above) is left unbounded rather than cut at its edge.
                let (x0, x1) = if a.clips_x {
                    clip::padding_edges(x, w, left, right)
                } else {
                    (x - clip::AXIS_UNBOUNDED, x + clip::AXIS_UNBOUNDED)
                };
                let (y0, y1) = if a.clips_y {
                    clip::padding_edges(y, h, top, bottom)
                } else {
                    (y - clip::AXIS_UNBOUNDED, y + clip::AXIS_UNBOUNDED)
                };
                let r = t.transform_rect_bbox(Rect::new(x0, y0, x1, y1));
                clip = Some(clip.map_or(r, |c| c.intersect(r)));
            }
        }
        // Paint starts at the body: nothing above it clips anything, and
        // nothing above it is ever painted (so has no painted state to ask).
        if id == tree.body_id {
            break;
        }
        position = a.position;
        contained_fixed = a.contained_fixed;
        current = crate::RinchDocument::box_tree_parent(&tree.nodes, id);
    }
    clip
}

/// The style facts [`clip_chain_bounds`] walks on.
#[derive(Clone, Copy)]
struct PaintedStyle {
    /// Per axis (#535) — [`crate::paint::clip_chain_bounds`] needs to know
    /// which axis an ancestor bounded, not merely whether it bounded either.
    clips_x: bool,
    clips_y: bool,
    position: PositionValue,
    contains_abs: bool,
    /// A `position: fixed` box contained by an ancestor (#1372), whose
    /// `position` reads `absolute`.
    contained_fixed: bool,
    contains_fixed: bool,
}

impl PaintedStyle {
    /// What a node was painted with. A [`PaintedState`](crate::node::PaintedState)
    /// is written for a node by every paint that consumes it and, after a
    /// whole-document restyle, for every painted node
    /// ([`NodeTree::consume_paint_dirty`]) — and any other style change
    /// pushes the node, so between two consumptions nothing it records moves.
    fn then(painted: &crate::node::PaintedState) -> Self {
        Self {
            clips_x: painted.clips_x,
            clips_y: painted.clips_y,
            position: painted.position,
            contains_abs: painted.contains_abs,
            contained_fixed: painted.contained_fixed,
            contains_fixed: painted.contains_fixed,
        }
    }

    fn now(node: &Node) -> Self {
        let (clips_x, clips_y) = node.clip_axes();
        Self {
            clips_x,
            clips_y,
            position: node.box_position(),
            contains_abs: node.establishes_abs_containing_block(),
            contained_fixed: node.is_contained_fixed(),
            contains_fixed: node.establishes_fixed_containing_block(),
        }
    }
}

/// The rects the node just measured named, with the node that paints them,
/// into `by_node` when [`compute_damage_attributed`] asks.
fn record_named(
    by_node: Option<&mut Vec<NodeDamage>>,
    tree: &NodeTree,
    named_rects: &RefCell<Vec<Rect>>,
    located: Option<RawNodeId>,
) {
    if let Some(out) = by_node {
        let rects = std::mem::take(&mut *named_rects.borrow_mut());
        if !rects.is_empty() {
            // Text is painted by the box its inline content flows into,
            // which paint starts; a text node itself is never started.
            let node = located
                .and_then(|id| match tree.get(id) {
                    Some(n) if matches!(n.kind, crate::node::NodeKind::Text(_)) => {
                        n.ifc_root.or(n.parent)
                    }
                    _ => Some(id),
                })
                // A change to a box that is no stacking context can
                // change what a negatively z-indexed descendant paints
                // (its clip, its scroll offset, its position), and that
                // descendant is hoisted into an ancestor context's
                // negative layer, painted before the box starts: such a
                // change is not placed by the box's start (#1923 review).
                .filter(|&id| !hoists_negative_z(tree, id));
            out.push(NodeDamage { node, rects });
        }
    }
}

/// The ancestor whose paint covers `node_id` when `node_id` names no rect of
/// its own: a `<select>` for anything inside it (it paints its options), else
/// the nearest ancestor with a non-empty box, now or as it was last painted. `None` when the node is not in
/// the document or has a `display: none` *ancestor* (other than a select's
/// options) — it paints nothing, so there is nothing to repaint. The node's own
/// `display` is not asked: one that has just become `display: none` still has
/// last frame's pixels on screen.
fn boxed_owner(tree: &NodeTree, node_id: RawNodeId) -> Option<RawNodeId> {
    // Connected to the document at all? A removed or not-yet-inserted node
    // keeps whatever layout it last had and must not name its old ancestors.
    let mut cur = Some(node_id);
    let mut connected = false;
    while let Some(id) = cur {
        if id == tree.root_id {
            connected = true;
            break;
        }
        cur = tree.get_live(id).and_then(|n| n.parent);
    }
    if !connected {
        return None;
    }
    // Only an *ancestor* being hidden means "paints nothing": the node itself
    // may have just become `display: none` (a span leaving its line), and what
    // it painted last frame is still on screen.
    let hidden = |n: &Node| {
        n.tag().is_some()
            && matches!(n.computed_style.display, DisplayValue::None)
            && !matches!(n.tag(), Some("option" | "optgroup"))
    };
    let mut cur = tree.get(node_id)?.parent;
    while let Some(id) = cur {
        let n = tree.get_live(id)?;
        if n.tag() == Some("select") {
            return Some(id);
        }
        if hidden(n) {
            return None;
        }
        // A box now, or a box it was painted with: the node's old pixels are
        // inside whichever it had last frame. A paragraph whose only span was
        // just hidden collapses to 0 tall, and asking only about today's box
        // climbed past it to the page and repainted everything.
        let painted_box =
            n.painted.is_some() && n.prev_layout.width > 0.0 && n.prev_layout.height > 0.0;
        if (n.layout.width > 0.0 && n.layout.height > 0.0) || painted_box {
            return Some(id);
        }
        cur = n.parent;
    }
    None
}

/// The box at `(x, y)`, `w` x `h` physical px, grown by the node's own ink
/// ([`own_ink_outsets`], scaled): what the paint prune tests. Free for a node
/// with no shadow and no outline.
#[inline]
fn ink_rect(tree: &NodeTree, node: &Node, x: f64, y: f64, w: f64, h: f64, scale: f64) -> Rect {
    // The box as paint draws it, on the device grid (#2368), as well as where
    // it is laid out.
    let r = pixel_snap::box_reach(x, y, w, h);
    let cs = &node.computed_style;
    if cs.box_shadow.is_empty()
        && cs.text_shadow.is_empty()
        && cs.outline_width <= 0.0
        && cs.filter.is_empty()
        && !cs.text_paint.strokes()
        && node.text_layout.as_ref().is_none_or(|l| {
            !tree.walks_inline_members()
                && !l.shifts_glyphs()
                && l.background_spans.is_empty()
                && l.decoration_spans.is_empty()
                && l.glyph_overflow.is_none()
                && contenteditable::read_only_selection(node).is_empty()
        })
    {
        return r;
    }
    Outsets::from_css(
        ink_outsets_in(node, tree.walks_inline_members(), |id| tree.get_live(id)),
        scale,
    )
    .grow(r)
}

/// The `text-shadow` lists the text of IFC root `node` casts other than
/// `node`'s own: those an inline element on the way down to a text run
/// declared (#1048). Empty for anything that is not an IFC root, and for a
/// root whose every run inherits its list. `get` looks a node up; `enabled` is
/// [`PaintFeatures::inline_text_shadows`](crate::PaintFeatures::inline_text_shadows) — while no inline element has ever cast
/// a list of its own, nothing is walked.
pub(crate) fn member_text_shadows<'a>(
    node: &'a Node,
    enabled: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node> + 'a,
) -> impl Iterator<Item = &'a [crate::computed_style::TextShadowValue]> + 'a {
    let own = node.computed_style.text_shadow.as_slice();
    node.text_layout
        .iter()
        .filter(move |_| enabled)
        .flat_map(|l| l.text_ranges.iter())
        .filter(|r| !r.is_br)
        .filter_map(move |r| get(r.node_id)?.parent.and_then(&get))
        .map(|e| e.computed_style.text_shadow.as_slice())
        .filter(move |list| !list.is_empty() && *list != own)
}

/// [`own_ink_outsets`], grown for an IFC root by the `text-shadow` reach of
/// the inline elements whose text it lays out and paints
/// ([`member_text_shadows`], #1048): a flowed inline owns no box, so its
/// shadow is ink of the root that draws it. Also grown by the reach of a
/// read-only selection highlight the root carries past its box
/// ([`contenteditable::read_only_selection_outsets`], review of #1706).
pub(crate) fn ink_outsets_in<'a>(
    node: &'a Node,
    enabled: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node> + 'a,
) -> [f32; 4] {
    let mut o = own_ink_outsets(&node.computed_style);
    // What the root's inline content draws past its border box: shifted
    // text, inline backgrounds and borders, wavy underlines (#1815, #1817).
    let past = inline_ink_outsets(node, enabled, &get);
    let mut shadow = text_shadow_outsets(&node.computed_style.text_shadow);
    // Its own `-webkit-text-stroke`, and that of the inline elements whose
    // text it draws (#2719), as for their shadows.
    let mut stroke = text_stroke_reach(&node.computed_style.text_paint);
    if enabled && let Some(l) = &node.text_layout {
        stroke = l
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .filter_map(|r| get(r.node_id)?.parent.and_then(&get))
            .map(|e| text_stroke_reach(&e.computed_style.text_paint))
            .fold(stroke, f32::max);
        for side in &mut o {
            *side = side.max(stroke);
        }
    }
    for list in member_text_shadows(node, enabled, get) {
        let m = text_shadow_outsets(list);
        for (side, reach) in o.iter_mut().zip(m) {
            *side = side.max(reach);
        }
        for (side, reach) in shadow.iter_mut().zip(m) {
            *side = side.max(reach);
        }
    }
    if let Some(past) = past {
        // Text drawn past the box casts its shadows, and strokes its
        // outlines, from there.
        for ((side, p), s) in o.iter_mut().zip(past).zip(shadow) {
            if p > 0.0 {
                *side = side.max(p + s.max(stroke));
            }
        }
    }
    if node.text_layout.is_some() {
        let m = contenteditable::read_only_selection_outsets(node);
        for (side, reach) in o.iter_mut().zip(m) {
            *side = side.max(reach);
        }
    }
    o
}

/// How far IFC root `node`'s inline content draws past its border box, in
/// CSS px `[left, top, right, bottom]` — [`text::inline_ink_past_lines`]
/// (shifted text, inline backgrounds and borders, wavy underlines, glyphs
/// past the lines' room: a `nowrap` line wider than the box, ascenders and
/// descenders past a short line box), the same geometry the clip proof reads
/// — or `None` when it draws nothing past its line boxes. A root that clips
/// its overflow draws none of it outside its padding box (the clip is elided
/// only when nothing reaches past it).
fn inline_ink_outsets<'a>(
    node: &Node,
    outlines: bool,
    get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
) -> Option<[f32; 4]> {
    let inline = node.text_layout.as_ref()?;
    if node.clips_overflow() {
        return None;
    }
    let past = text::inline_ink_past_lines(get, inline, 1.0, outlines)?;
    let (ox, oy) = ifc_root_content_origin(node);
    let (w, h) = (node.layout.width as f64, node.layout.height as f64);
    let (ox, oy) = (ox as f64, oy as f64);
    Some([
        (-(ox + past.x0)).max(0.0) as f32,
        (-(oy + past.y0)).max(0.0) as f32,
        (ox + past.x1 - w).max(0.0) as f32,
        (oy + past.y1 - h).max(0.0) as f32,
    ])
}

/// How far a `text-shadow` list carries text past its box, in CSS px:
/// `[left, top, right, bottom]`, one and a half blur radii — three standard
/// deviations — around each offset (#980). Never negative.
fn text_shadow_outsets(list: &[crate::computed_style::TextShadowValue]) -> [f32; 4] {
    let mut o = [0.0_f32; 4];
    for shadow in list {
        let reach = shadow.blur_radius.abs() * text_shadow::REACH_PER_BLUR as f32;
        o[0] = o[0].max(reach - shadow.offset_x);
        o[1] = o[1].max(reach - shadow.offset_y);
        o[2] = o[2].max(reach + shadow.offset_x);
        o[3] = o[3].max(reach + shadow.offset_y);
    }
    o
}

/// How far a node's **own** ink reaches past its border box, in CSS px:
/// `[left, top, right, bottom]`. A `filter` that moves pixels (its
/// `blur()`s and `drop-shadow()`s, three deviations each, #2719). Outset
/// `box-shadow` (the whole blur radius
/// plus spread, around its offset — the same slack `layer_bounds` allows),
/// `outline` (width plus a positive offset) and `text-shadow` (one and a half
/// blur radii — three standard deviations — around its offset, #980). Inset
/// shadows paint inside the box. Never negative.
///
/// A `text-shadow` is measured from the border box, where the text it
/// shadows usually is; it is inherited, so a text node's parent and every IFC
/// root carry it. An inline element that declares its own casts it under its
/// text, which its IFC root draws: [`ink_outsets_in`] adds that to the root's
/// ink, and an inline element's damage falls back to that root. Text that
/// overflows its box casts a shadow past this reach.
pub(crate) fn own_ink_outsets(cs: &crate::computed_style::ComputedStyle) -> [f32; 4] {
    let mut o = text_shadow_outsets(&cs.text_shadow);
    // A `filter` that moves pixels spreads everything the box draws (#2719).
    if !cs.filter.is_empty() {
        for (side, reach) in o.iter_mut().zip(filter::list_outsets(&cs.filter)) {
            *side = side.max(reach);
        }
    }
    for shadow in &cs.box_shadow {
        if shadow.inset {
            continue;
        }
        let reach = shadow.blur_radius.abs() + shadow.spread_radius.abs();
        o[0] = o[0].max(reach - shadow.offset_x);
        o[1] = o[1].max(reach - shadow.offset_y);
        o[2] = o[2].max(reach + shadow.offset_x);
        o[3] = o[3].max(reach + shadow.offset_y);
    }
    if cs.outline_width > 0.0 {
        let reach = cs.outline_width + cs.outline_offset.max(0.0);
        for side in &mut o {
            *side = side.max(reach);
        }
    }
    let stroke = text_stroke_reach(&cs.text_paint);
    for side in &mut o {
        *side = side.max(stroke);
    }
    o
}

/// How far a `-webkit-text-stroke` reaches past its glyphs' outlines, in CSS
/// px (#2719): a mitred corner's tip, at Skia's limit of 4, is up to twice
/// the stroke's width out. Measured, like a `text-shadow`, from the border
/// box the text is usually inside; `0` with no stroke.
pub(crate) fn text_stroke_reach(paint: &crate::computed_style::TextPaintValue) -> f32 {
    if paint.strokes() {
        2.0 * paint.stroke_width
    } else {
        0.0
    }
}

/// The band `(top, bottom)` a straight text decoration of `size` device px
/// covers around the centre line `y`, drawn through `transform`: whole
/// device rows where `transform` only translates (#2373). For tests.
#[doc(hidden)]
pub fn decoration_band(y: f64, size: f64, transform: Affine) -> (f64, f64) {
    text::decoration_rows(y, size, transform)
}

/// The rect `node_id`'s pixels are in from the last paint, in physical pixels
/// — `None` when it has not been painted since it was created (or removed), or
/// was painted with an empty box.
///
/// Its position is the painted-frame sum up its box-tree chain
/// (`Frame::Painted`), so it is right whether the node or an ancestor moved
/// since, and under a transform that changed since; it is grown by the ink the
/// node was painted with. The removal path records it for every node of a
/// removed subtree; [`compute_dirty_region`] adds it for every dirty node.
pub fn previous_painted_rect(tree: &NodeTree, node_id: RawNodeId, scale: f64) -> Option<Rect> {
    painted_rect_with(tree, node_id, scale, Outsets::ZERO)
}

/// [`previous_painted_rect`], additionally grown by `extra` (physical px).
fn painted_rect_with(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    extra: Outsets,
) -> Option<Rect> {
    let node = tree.get(node_id)?;
    let painted = node.painted.as_ref()?;
    let pw = node.prev_layout.width as f64 * scale;
    let ph = node.prev_layout.height as f64 * scale;
    if pw <= 0.0 || ph <= 0.0 {
        return None;
    }
    let (px, py, pt) = position_and_transform_in(tree, node_id, scale, Frame::Painted);
    let ink = Outsets::from_css(painted.ink, scale).max(extra);
    Some(pt.transform_rect_bbox(ink.grow(pixel_snap::box_reach(px, py, pw, ph))))
}

/// How far past a border box something reaches, per side, in physical pixels.
/// Never negative.
#[derive(Clone, Copy)]
struct Outsets {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Outsets {
    const ZERO: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    fn from_css(o: [f32; 4], scale: f64) -> Self {
        Self {
            left: o[0] as f64 * scale,
            top: o[1] as f64 * scale,
            right: o[2] as f64 * scale,
            bottom: o[3] as f64 * scale,
        }
    }

    fn max(self, o: Self) -> Self {
        Self {
            left: self.left.max(o.left).max(0.0),
            top: self.top.max(o.top).max(0.0),
            right: self.right.max(o.right).max(0.0),
            bottom: self.bottom.max(o.bottom).max(0.0),
        }
    }

    fn grow(self, r: Rect) -> Rect {
        Rect::new(
            r.x0 - self.left,
            r.y0 - self.top,
            r.x1 + self.right,
            r.y1 + self.bottom,
        )
    }
}

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

/// Pixel data for a render surface, keyed by surface ID. `Clone` shares the
/// pixels (an `Arc`); it does not copy them.
#[derive(Clone)]
pub struct SurfacePixelData {
    /// RGBA8 pixel data. Shared with the surface's own buffer, so handing a
    /// frame to paint copies nothing — a paint with no new frame used to clone
    /// the whole frame just to have it on hand (#361).
    pub data: std::sync::Arc<Vec<u8>>,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Every pixel's alpha is 255 — the producer's promise, checked where the
    /// frame was submitted (`SurfaceWriter::submit_frame`, on the submitting
    /// thread). An opaque frame is drawn with no premultiply, and onto whole
    /// pixels (any positive scale, unrotated) as a straight row copy (#361).
    /// `false` promises nothing.
    pub opaque: bool,
}

thread_local! {
    /// Viewport names that have active surface frames this paint cycle.
    /// When set, only these viewports get holes punched in backgrounds.
    /// When empty, ALL viewports get holes (GPU compositor default).
    static ACTIVE_VIEWPORTS: RefCell<Option<HashSet<String>>> = const { RefCell::new(None) };

    /// Dirty region for incremental painting. When set, paint_node can
    /// skip subtrees entirely outside this rect (in physical pixels).
    static DIRTY_REGION: RefCell<Option<Vec<Rect>>> = const { RefCell::new(None) };

    /// Surface pixel data for inline painting, keyed by surface ID.
    /// Set before paint_document() and cleared after.
    static SURFACE_PIXELS: RefCell<Option<HashMap<usize, SurfacePixelData>>> = const { RefCell::new(None) };

    /// Surface pixel data for inline painting, keyed by **viewport name** —
    /// the software backend's video frames (issue #358).
    ///
    /// `SURFACE_PIXELS` is keyed by the `usize` surface id a `RenderSurface`
    /// component stamps into `data-render-surface`; a video viewport carries no
    /// such id, only the `data-viewport` name its player was created with, so
    /// the two registries cannot share a key space. Set before
    /// `paint_document()` and cleared after, like `SURFACE_PIXELS`.
    static VIEWPORT_PIXELS: RefCell<Option<HashMap<String, SurfacePixelData>>> = const { RefCell::new(None) };
    /// The viewports whose frames this paint may split out of the scene
    /// (#1865, video on the GPU window), by `data-viewport` name: the id the
    /// split slice is keyed by.
    static VIEWPORT_SPLIT_IDS: RefCell<Option<HashMap<String, usize>>> = const { RefCell::new(None) };
    /// The `GameViewport`s this paint may split out of the scene as base
    /// layers (#1866, the GPU window), by `data-viewport` name.
    static BASE_VIEWPORTS: RefCell<Option<HashMap<String, BaseViewport>>> = const { RefCell::new(None) };
    /// A base viewport in [`BASE_VIEWPORTS`] was cleared in the scene this
    /// paint instead (its split refused): see [`take_base_refused`].
    static BASE_REFUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Every punching viewport is a base layer with no game of its own: the
    /// embed overlay, whose host draws the game (#1866).
    static BASES_WITHOUT_GAME: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// GPU frames for inline painting, keyed by surface ID (#1768): a texture
    /// registered with the renderer that will render this scene, drawn as an
    /// image in place of the surface's CPU pixels. Set before
    /// `paint_document()` and cleared after, like `SURFACE_PIXELS`.
    static SURFACE_GPU_IMAGES: RefCell<Option<HashMap<usize, peniko::ImageData>>> = const { RefCell::new(None) };

    /// Host-owned GPU textures for a `data-host-texture` element, by the name
    /// the host registered them under (#2082, the embed API): an image
    /// registered with the renderer that will render this scene, drawn in
    /// the element's content box. Set before `paint_document()` and cleared
    /// after, like `SURFACE_GPU_IMAGES`.
    static HOST_TEXTURE_IMAGES: RefCell<Option<HashMap<String, peniko::ImageData>>> = const { RefCell::new(None) };
    /// [`HOST_TEXTURE_IMAGES`] holds an image: only then does paint look for
    /// `data-host-texture` (an attribute lookup per element otherwise).
    static HOST_TEXTURES_ON: Cell<bool> = const { Cell::new(false) };

    /// The render target for this paint cycle. Nothing outside it can be
    /// seen, so nothing outside it is drawn — see [`intersects_dirty_region`]
    /// for the cull and card K43 for what it is worth.
    ///
    /// Set by `paint_document` and **cleared by it**, like `SURFACE_PIXELS`:
    /// `paint_subtree` paints into a pixmap of its own and has no window, so a
    /// value left behind here would cull against the wrong target.
    static VIEWPORT: Cell<Option<Viewport>> = const { Cell::new(None) };

    /// The clips the painter has open right now, as cull rects: one entry per
    /// `push_clip` or `push_layer` the painter has not yet popped, each holding
    /// the running intersection of every clip beneath it and itself, in the
    /// physical pixels paint works in (`None` = nothing clips yet). Written
    /// only by [`ClipTrackingPainter`], which is what makes it the painter's
    /// own clip stack rather than a second account of it (#910).
    static CLIP_CULL: RefCell<Vec<Option<Rect>>> = const { RefCell::new(Vec::new()) };

    /// The layers the painter has open right now, bottom first, exactly as
    /// [`ClipTrackingPainter`] forwarded them — so a `position: fixed` entry can
    /// take every clip it escapes off the painter and put each back after it
    /// (#549). Kept beside [`CLIP_CULL`] and by the same wrapper, for the same
    /// reason: it is the painter's own stack, not a second account of it.
    static OPEN_LAYERS: RefCell<Vec<OpenLayer>> = const { RefCell::new(Vec::new()) };

    /// How many of [`OPEN_LAYERS`] a `position: fixed` box painted now does
    /// **not** escape: the layers open when paint entered the nearest ancestor
    /// that contains such a box (a `transform`, a `filter`, a `mask-image`) —
    /// or `0`, the viewport, when there is none. See [`FixedFloor`].
    static FIXED_FLOOR: Cell<usize> = const { Cell::new(0) };

    /// The box whose `overflow` clip the next `push_clip` is, set by
    /// [`push_box_clip`] for the length of that one push, so that
    /// [`ClipTrackingPainter`] can tag the layer it records on
    /// [`OPEN_LAYERS`] (#2815). `None` for every other clip.
    static CLIP_OWNER: Cell<Option<RawNodeId>> = const { Cell::new(None) };
}

/// Push the `overflow` clip of the box `owner` (its bracket, or a link of a
/// hoisted entry's clip chain), tagged with the box on [`OPEN_LAYERS`]: an
/// absolute entry whose containing block is above the stacking context
/// being painted escapes exactly the clips of its containing block's
/// descendants, and tells them apart by their owner ([`LiftedClips`], #2815).
fn push_box_clip(
    painter: &mut dyn Painter,
    owner: RawNodeId,
    transform: Affine,
    shape: &PaintShape,
) {
    CLIP_OWNER.with(|o| o.set(Some(owner)));
    painter.push_clip(Fill::NonZero, transform, shape);
    CLIP_OWNER.with(|o| o.set(None));
}

/// One layer a painter has open: what [`ClipTrackingPainter`] was asked to
/// push, kept so that it can be pushed again (#549).
#[derive(Clone)]
enum OpenLayer {
    Clip {
        fill: Fill,
        transform: Affine,
        shape: PaintShape,
        /// The box whose `overflow` clip this is ([`push_box_clip`]).
        owner: Option<RawNodeId>,
    },
    Layer {
        blend: BlendMode,
        opacity: f32,
        transform: Affine,
        bounds: PaintShape,
    },
    Isolated {
        opacity: f32,
        transform: Affine,
        bounds: PaintShape,
    },
    /// A layer on a painter that lifts clips in place
    /// ([`Painter::lift_clips`]): nothing is ever pushed again there, so only
    /// whether it is a clip is kept, and no shape is copied on every push.
    Kept {
        clip: bool,
        /// The box whose `overflow` clip this is ([`push_box_clip`]).
        owner: Option<RawNodeId>,
    },
}

impl OpenLayer {
    fn is_clip(&self) -> bool {
        matches!(
            self,
            OpenLayer::Clip { .. } | OpenLayer::Kept { clip: true, .. }
        )
    }

    /// The box whose `overflow` clip this layer is, if it is one
    /// ([`push_box_clip`]).
    fn owner(&self) -> Option<RawNodeId> {
        match self {
            OpenLayer::Clip { owner, .. } | OpenLayer::Kept { owner, .. } => *owner,
            _ => None,
        }
    }

    fn push(&self, painter: &mut dyn Painter) {
        match self {
            OpenLayer::Clip {
                fill,
                transform,
                shape,
                owner,
            } => {
                CLIP_OWNER.with(|o| o.set(*owner));
                painter.push_clip(*fill, *transform, shape);
                CLIP_OWNER.with(|o| o.set(None));
            }
            OpenLayer::Layer {
                blend,
                opacity,
                transform,
                bounds,
            } => painter.push_layer(*blend, *opacity, *transform, bounds),
            OpenLayer::Isolated {
                opacity,
                transform,
                bounds,
            } => painter.push_isolated_layer(*opacity, *transform, bounds),
            OpenLayer::Kept { .. } => {
                debug_assert!(
                    false,
                    "a layer of a painter that lifts in place is pushed again"
                )
            }
        }
    }
}

/// Whether `node` contains a `position: fixed` descendant's paint, so that
/// the clips open around it apply to such a descendant (#549): it is the
/// containing block of a fixed descendant ([`clips_fixed_descendants`]), or a
/// `mask-image` cuts everything under it to its border box. Every other clip
/// between a fixed box and the viewport is escaped.
pub fn contains_fixed_descendants(node: &Node) -> bool {
    node.computed_style.display != DisplayValue::Contents
        && (clips_fixed_descendants(node) || !node.computed_style.mask_image.is_empty())
}

/// Whether `node`'s own `overflow` clip applies to a `position: fixed`
/// descendant (#549): it is that descendant's containing block
/// ([`Node::establishes_fixed_containing_block`]: a `transform`, a `filter`,
/// `contain: paint`, …). Such a descendant reads `absolute`
/// ([`Node::box_position`], #1372) and is clipped as an absolute box is, so
/// no lift ever reaches one; the floor this sets keeps that true for any
/// that would. A `mask-image` is not a containing block (Chrome 155 places a
/// fixed box under one against the viewport and draws it over the masked
/// box's border, outside its padding box): the mask cuts the fixed box to the
/// border box, and the box's own `overflow` is escaped like any other.
pub fn clips_fixed_descendants(node: &Node) -> bool {
    node.establishes_fixed_containing_block()
}

/// Whether a `position: fixed` box under `id` escapes the clips above `id`
/// (#549): one that no box between the two contains
/// ([`contains_fixed_descendants`]). Memoised per node in the tree's hit cache,
/// so the subtree is walked once per generation however many probes or paints
/// ask. Hit testing asks it of a stacking context a probe is clipped away from;
/// paint asks it of a group layer opened under a clip such a box escapes.
pub fn holds_escaping_fixed(tree: &NodeTree, id: crate::node::RawNodeId) -> bool {
    if let Some(e) = tree.hit_cache.escaping_fixed(id) {
        return e;
    }
    let escapes = tree.get_live(id).is_some_and(|node| {
        node.children.iter().any(|&c| {
            tree.get_live(c).is_some_and(|child| {
                child.computed_style.display != DisplayValue::None
                    && (child.box_position() == PositionValue::Fixed
                        || (!contains_fixed_descendants(child) && holds_escaping_fixed(tree, c)))
            })
        })
    });
    tree.hit_cache.store_escaping_fixed(id, escapes);
    escapes
}

/// [`holds_escaping_fixed`], counting only a fixed box that can draw a
/// pixel: one at `opacity: 0` (a closed `Popover`) or a `visibility: hidden`
/// leaf draws none, and paint neither lifts a clip for it
/// ([`fixed_box_draws_nothing`]) nor sinks a group layer under the clips
/// for it ([`GroupLayer`]). The two must agree, or a group is split for a box
/// that draws nothing. Memoised beside the hit tester's bit.
fn holds_painted_escaping_fixed(tree: &NodeTree, id: RawNodeId) -> bool {
    if let Some(e) = tree.hit_cache.escaping_fixed_paints(id) {
        return e;
    }
    let escapes = tree.get_live(id).is_some_and(|node| {
        node.children.iter().any(|&c| {
            tree.get_live(c).is_some_and(|child| {
                child.computed_style.display != DisplayValue::None
                    && if child.box_position() == PositionValue::Fixed {
                        !fixed_box_draws_nothing(child)
                    } else {
                        !contains_fixed_descendants(child) && holds_painted_escaping_fixed(tree, c)
                    }
            })
        })
    });
    tree.hit_cache.store_escaping_fixed_paints(id, escapes);
    escapes
}

/// Whether an absolutely positioned box under `id` has its containing block
/// above `id` (#2815): no box between the two establishes one for it, so it
/// escapes the clips paint opens around `id` that belong to that block's
/// descendants (`LiftedClips::lift_absolute`). A fixed box contained by a
/// transformed ancestor counts as such a box when no fixed containing block
/// is between. Memoised per node in the tree's hit cache, like
/// [`holds_escaping_fixed`]. Hit testing asks it of a stacking context a
/// probe is clipped away from, as it asks [`holds_escaping_fixed`].
pub fn holds_escaping_absolute(tree: &NodeTree, id: RawNodeId) -> bool {
    if let Some(e) = tree.hit_cache.escaping_absolute(id) {
        return e;
    }
    fn walk(tree: &NodeTree, id: RawNodeId, abs_open: bool, fixed_open: bool) -> bool {
        let Some(node) = tree.get_live(id) else {
            return false;
        };
        node.children.iter().any(|&c| {
            let Some(child) = tree.get_live(c) else {
                return false;
            };
            if child.computed_style.display == DisplayValue::None {
                return false;
            }
            if child.box_position() == PositionValue::Absolute
                && if child.is_contained_fixed() {
                    fixed_open
                } else {
                    abs_open
                }
            {
                return true;
            }
            let abs_open = abs_open && !child.establishes_abs_containing_block();
            let fixed_open = fixed_open && !child.establishes_fixed_containing_block();
            (abs_open || fixed_open) && walk(tree, c, abs_open, fixed_open)
        })
    }
    let escapes = tree.get_live(id).is_some_and(|node| {
        walk(
            tree,
            id,
            !node.establishes_abs_containing_block(),
            !node.establishes_fixed_containing_block(),
        )
    });
    tree.hit_cache.store_escaping_absolute(id, escapes);
    escapes
}

/// Whether a `position: fixed` box draws nothing whatever its position: it is
/// fully transparent, or hidden with no children that could be shown. Read
/// off its own style only, so it is as cheap as the walks that ask it.
fn fixed_box_draws_nothing(node: &Node) -> bool {
    node.computed_style.opacity <= 0.0
        || (node.children.is_empty()
            && matches!(
                node.computed_style.visibility,
                VisibilityValue::Hidden | VisibilityValue::Collapse
            ))
}

/// Sets [`FIXED_FLOOR`] at the layers open now, for as long as it lives: a
/// fixed box painted meanwhile keeps every clip already open (#549). Also
/// taken around a nested paint into a raster of its own (a filter's, a
/// backdrop's), whose layers go on [`OPEN_LAYERS`] above the outer painter's:
/// a lift there must not reach the outer painter's. Taken for
/// a box [`contains_fixed_descendants`] answers for: by
/// [`paint_children_with_stacking`] for a transformed or filtered box, after
/// the box's own clip bracket is pushed, because it is the containing block
/// and its own `overflow` clips the fixed box too; and by [`paint_node`] for a
/// masked one, before it, because a mask is not (the bracket is lifted as
/// before, #545).
pub(super) struct FixedFloor(usize);

impl FixedFloor {
    pub(super) fn here() -> Self {
        let depth = OPEN_LAYERS.with(|l| l.borrow().len());
        FixedFloor(FIXED_FLOOR.with(|f| f.replace(depth)))
    }
}

impl Drop for FixedFloor {
    fn drop(&mut self) {
        FIXED_FLOOR.with(|f| f.set(self.0));
    }
}

/// The clips a `position: fixed` entry escapes, taken off the painter for the
/// length of the entry (#549): every clip from the lowest one above
/// [`FIXED_FLOOR`] to the top of the stack. The layers among them that are not
/// clips — an ancestor stacking context's `opacity` group — stay: they do
/// apply to a fixed descendant, and the fixed box is composited into the
/// group, as CSS does. [`Self::restore`] puts the clips back.
///
/// Where the painter can ([`Painter::lift_clips`], the software painter), the
/// clips are lifted in place: it draws with the clip in force below them, and
/// nothing is popped, pushed or rasterised again, so the lift costs the same
/// whatever the clips are (a rounded one's mask on the software painter cost
/// its area on every push, #2057). Meanwhile the floor is the top of the
/// stack, so a fixed box inside this one lifts only what was opened since.
///
/// Elsewhere (Vello) everything from that lowest clip up is popped, and the
/// layers among them that are not clips pushed again, in order. A non-clip
/// layer is then normally *below* every clip this pops, because the stacking
/// context that opened it sank it under them when it held a fixed box that
/// draws ([`GroupLayer`]); so the group stays whole. Only a layer opened some
/// other way can sit above a lifted clip, and that one is popped and
/// re-pushed: everything drawn into it before the fixed box, the fixed box,
/// and everything after it are then three groups composited one after the
/// other.
enum LiftedClips {
    InPlace {
        _floor: FixedFloor,
    },
    Popped {
        popped: Vec<OpenLayer>,
        repushed: usize,
    },
}

impl LiftedClips {
    // Out of line: a fixed entry is rare, and the sequence walk it sits in is
    // hot.
    #[inline(never)]
    fn lift(painter: &mut dyn Painter) -> Self {
        let floor = FIXED_FLOOR.with(Cell::get);
        let first = OPEN_LAYERS.with(|l| {
            l.borrow()
                .get(floor..)
                .and_then(|above| above.iter().position(OpenLayer::is_clip))
                .map(|first| floor + first)
        });
        let Some(first) = first else {
            return LiftedClips::Popped {
                popped: Vec::new(),
                repushed: 0,
            };
        };
        Self::lift_from(painter, first)
    }

    /// The clips a `position: absolute` entry whose containing block `cb`
    /// is above the stacking context being painted escapes (#2815): the
    /// run of clips on top of the stack, above [`FIXED_FLOOR`], that are
    /// the `overflow` clips of `cb`'s descendants ([`push_box_clip`]'s
    /// owner tag). The run stops at the first clip that is not one — `cb`'s
    /// own, an ancestor's, a mask's — and the clips below it stay on even
    /// where one of them is escapable too: a lift takes a suffix of the
    /// stack. The layers among the run that are not clips stay, as for a
    /// fixed entry. `None` when there is nothing to lift.
    #[inline(never)]
    fn lift_absolute(painter: &mut dyn Painter, tree: &NodeTree, cb: RawNodeId) -> Option<Self> {
        let floor = FIXED_FLOOR.with(Cell::get);
        let first = OPEN_LAYERS.with(|l| {
            let l = l.borrow();
            let mut first = None;
            for (i, layer) in l.iter().enumerate().skip(floor).rev() {
                if !layer.is_clip() {
                    continue;
                }
                if layer
                    .owner()
                    .is_some_and(|owner| is_strict_descendant(tree, owner, cb))
                {
                    first = Some(i);
                } else {
                    break;
                }
            }
            first
        })?;
        Some(Self::lift_from(painter, first))
    }

    /// Lift every clip from the layer at `first` to the top of the stack.
    fn lift_from(painter: &mut dyn Painter, first: usize) -> Self {
        let len = OPEN_LAYERS.with(|l| l.borrow().len());
        if painter.lift_clips(len - first) {
            return LiftedClips::InPlace {
                _floor: FixedFloor::here(),
            };
        }
        let popped: Vec<OpenLayer> = OPEN_LAYERS.with(|l| l.borrow()[first..].to_vec());
        for _ in &popped {
            painter.pop_layer();
        }
        let mut repushed = 0;
        for layer in popped.iter().filter(|l| !l.is_clip()) {
            layer.push(painter);
            repushed += 1;
        }
        LiftedClips::Popped { popped, repushed }
    }

    #[inline(never)]
    fn restore(self, painter: &mut dyn Painter) {
        match self {
            LiftedClips::InPlace { _floor } => {
                drop(_floor);
                painter.restore_lifted_clips();
            }
            LiftedClips::Popped { popped, repushed } => {
                for _ in 0..repushed {
                    painter.pop_layer();
                }
                for layer in &popped {
                    layer.push(painter);
                }
            }
        }
    }
}

/// Whether lifting an absolute entry's clips in place would keep clips on
/// around a `position: fixed` box inside it that it escapes (#2815). A lift
/// in place raises [`FIXED_FLOOR`] to the top of the stack for its length
/// (a nested lift cannot reach under one), so a fixed descendant painted in
/// the absolute entry's own sequence would keep every clip still on below
/// the lifted run — its containing block's ancestors' clips, which the
/// absolute box keeps and a fixed box escapes. Only when there is such a
/// clip and such a box; the absolute entry is then left clipped as before
/// #2815 rather than the fixed box clipped wrongly where it was not.
fn absolute_lift_would_trap_a_fixed_box(
    tree: &NodeTree,
    painter: &dyn Painter,
    node_id: RawNodeId,
) -> bool {
    painter.lifts_clips()
        && tree
            .get(node_id)
            .is_some_and(|n| n.creates_stacking_context())
        && holds_painted_escaping_fixed(tree, node_id)
}

/// Whether paint has a clip open now, above [`FIXED_FLOOR`], that an
/// absolute box inside the stacking context `root` escapes when its
/// containing block is above `root` (#2815): the `overflow` clip of a
/// descendant of the nearest ancestor of `root` that contains fixed boxes
/// (or of the body) — the highest such a block can be, so the answer is
/// never `false` where one escapes. Asked by the off-window cull before it
/// prunes a context holding such a box (`layer_bounds`).
pub(super) fn open_clips_an_absolute_escapes(tree: &NodeTree, root: RawNodeId) -> bool {
    let mut cb = tree.body_id;
    let mut at = tree.get(root).and_then(|n| n.parent);
    while let Some(id) = at {
        let Some(n) = tree.get(id) else {
            break;
        };
        if id == tree.body_id || n.establishes_fixed_containing_block() {
            cb = id;
            break;
        }
        at = n.parent;
    }
    let floor = FIXED_FLOOR.with(Cell::get);
    OPEN_LAYERS.with(|l| {
        l.borrow().iter().skip(floor).any(|layer| {
            layer.is_clip()
                && layer
                    .owner()
                    .is_some_and(|owner| is_strict_descendant(tree, owner, cb))
        })
    })
}

/// Whether the box `child`, an entry of the stacking context `root`'s
/// sequence, escapes the `overflow` clip of `clipper`, a box above it (#2815):
/// `child` is absolutely positioned (or a fixed box contained by a
/// transformed ancestor, #1372), its containing block is above `root`, and
/// `clipper` is that block's descendant. Paint lifts such a clip around the
/// entry (`LiftedClips::lift_absolute`); hit testing asks this of the
/// outermost clip a probe is outside of, and enters the entry unclipped when
/// it answers `true`. A `position: fixed` box escapes every clip and is not
/// asked.
pub fn absolute_escapes_clip(
    tree: &NodeTree,
    root: RawNodeId,
    child: &Node,
    clipper: RawNodeId,
) -> bool {
    absolute_containing_block_above(tree, root, child)
        .is_some_and(|cb| is_strict_descendant(tree, clipper, cb))
}

/// Whether `node` is a strict descendant of `ancestor` in the element tree.
fn is_strict_descendant(tree: &NodeTree, node: RawNodeId, ancestor: RawNodeId) -> bool {
    let mut at = tree.get(node).and_then(|n| n.parent);
    while let Some(id) = at {
        if id == ancestor {
            return true;
        }
        at = tree.get(id).and_then(|n| n.parent);
    }
    false
}

/// The containing block of the `position: absolute` box `child`, an entry of
/// `root`'s sequence, when it is **above** `root` (#2815): the clips between
/// the two — `root`'s own bracket, and the chains of the stacking contexts
/// `root` was hoisted through — do not apply to the box, and paint lifts
/// them ([`LiftedClips::lift_absolute`]). `None` when the containing block is
/// `root` or inside it, where the entry's own chain (`Collector::span`,
/// truncated there) is exactly what clips it; and for any box that is not
/// absolute. A fixed box contained by a transformed ancestor reads
/// `absolute` (#1372) and is asked of its fixed containing block. With no
/// containing block at all (the initial one, #204) the body stands in: its
/// clip, and every clip above it, stay on.
///
/// An element with a `clip-path` between the box and its containing block
/// stands in for the block (Chrome 158, #2815's review): the clips above it
/// still apply to the box, so only its descendants' are escaped, and a
/// `clip-path` at `root` or inside it means nothing is lifted. (rinch paints
/// no clip path itself.) A `mask-image` needs no rule here: its border-box
/// clip is on the paint stack untagged, and the lift stops at it.
fn absolute_containing_block_above(
    tree: &NodeTree,
    root: RawNodeId,
    child: &Node,
) -> Option<RawNodeId> {
    if child.box_position() != PositionValue::Absolute || root == tree.body_id {
        return None;
    }
    let contained_fixed = child.is_contained_fixed();
    let contains = |n: &Node| {
        (n.computed_style.clip_path && n.computed_style.display != DisplayValue::Contents)
            || if contained_fixed {
                n.establishes_fixed_containing_block()
            } else {
                n.establishes_abs_containing_block()
            }
    };
    let mut passed_root = false;
    let mut at = child.parent;
    while let Some(id) = at {
        let n = tree.get(id)?;
        if id == root {
            if contains(n) {
                return None;
            }
            passed_root = true;
        } else if contains(n) || id == tree.body_id {
            return passed_root.then_some(id);
        }
        at = n.parent;
    }
    None
}

/// A stacking context's `opacity` layer, opened **under** the clips a
/// `position: fixed` descendant of the context escapes rather than over them
/// (#549).
///
/// Paint opens the context's clip ancestors first and the context's layer
/// inside them, and [`LiftedClips`] cannot take a clip off the painter
/// without first popping every layer above it. Popping the group layer
/// composites it: the context's content then reaches the screen as separate
/// groups — before the fixed box, the fixed box, after it — and wherever two of
/// them overlap the `opacity` is applied twice (#2057's review: `(113,63,163)`
/// where Chrome draws `(128,128,228)`, nowhere near the fixed box).
///
/// So when the context holds a fixed box that can draw
/// ([`holds_painted_escaping_fixed`]) and the clips such a box escapes are on
/// top of the stack, the context takes those clips off, pushes its layer and
/// puts the same clips back on top of it. The context's own content is still
/// clipped by them, the fixed entry's lift now pops only clips, and the group
/// is composited once, the fixed box in it. A clip's coverage scales what it
/// clips, and compositing a group is linear in its content's coverage for every
/// blend mode, so clipping inside the group or outside it is the same picture;
/// what can move is the anti-aliased edge of a clip that was split into two
/// clip layers on Vello, a quantisation difference only.
///
/// A context with no such clip open, or none that draws, opens its layer the
/// ordinary way, and pays one length check. So does every context on a
/// painter that lifts clips in place ([`Painter::lift_clips`], the software
/// painter): the fixed box's lift leaves the group open there, and sinking it
/// would only rasterise the clips again (#2057's cost).
struct GroupLayer {
    sunk: Vec<OpenLayer>,
}

impl GroupLayer {
    #[allow(clippy::too_many_arguments)]
    fn push(
        tree: &NodeTree,
        node_id: RawNodeId,
        node: &Node,
        painter: &mut dyn Painter,
        opacity: f32,
        transform: Affine,
        bounds: &PaintShape,
    ) -> Self {
        // A painter that lifts clips in place keeps the group where it is:
        // the fixed box's lift leaves it open ([`LiftedClips`]).
        let first = escaped_clips_on_top().filter(|_| !painter.lifts_clips());
        let sunk: Vec<OpenLayer> = match first {
            Some(first)
                if (!contains_fixed_descendants(node)
                    && holds_painted_escaping_fixed(tree, node_id))
                    || holds_escaping_absolute(tree, node_id) =>
            {
                OPEN_LAYERS.with(|l| l.borrow()[first..].to_vec())
            }
            _ => Vec::new(),
        };
        for _ in &sunk {
            painter.pop_layer();
        }
        painter.push_layer(BlendMode::Normal, opacity, transform, bounds);
        for clip in &sunk {
            clip.push(painter);
        }
        GroupLayer { sunk }
    }

    fn pop(self, painter: &mut dyn Painter) {
        for _ in &self.sunk {
            painter.pop_layer();
        }
        painter.pop_layer();
        for clip in &self.sunk {
            clip.push(painter);
        }
    }
}

/// Where the run of clips a `position: fixed` box painted now would escape
/// starts, when it is on top of the painter's stack: the clips above
/// [`FIXED_FLOOR`] and above every non-clip layer. `None` when there is none.
fn escaped_clips_on_top() -> Option<usize> {
    let floor = FIXED_FLOOR.with(Cell::get);
    OPEN_LAYERS.with(|l| {
        let l = l.borrow();
        let above = l.get(floor..)?;
        let first = above
            .iter()
            .rposition(|layer| !layer.is_clip())
            .map_or(0, |i| i + 1);
        (first < above.len()).then_some(floor + first)
    })
}

/// The rect nothing drawn right now can reach past: the intersection of every
/// clip the painter has open, grown by [`INK_MARGIN_CSS_PX`]. `None` while no
/// clip is open.
fn open_clip_cull() -> Option<Rect> {
    CLIP_CULL.with(|c| c.borrow().last().copied().flatten())
}

/// The rect, in the paint's device pixels, that anything drawn right now can
/// be seen in: the render target (grown by the ink margin) intersected with
/// every open clip and with the bounds of a partial repaint's damage. `None`
/// when none is known (`paint_subtree`, no clip, no damage).
pub(super) fn visible_paint_rect() -> Option<Rect> {
    let target = VIEWPORT.with(|v| v.get().map(|vp| vp.cull));
    let visible = match (target, open_clip_cull()) {
        (Some(a), Some(b)) => Some(a.intersect(b)),
        (a, b) => a.or(b),
    };
    // A partial repaint's damage clip is pushed outside `paint_document`'s
    // `ClipTrackingPainter`, so `CLIP_CULL` never sees it; its rects are here.
    let damage = DIRTY_REGION.with(|v| {
        v.borrow()
            .as_ref()
            .and_then(|rects| rects.iter().copied().reduce(|a, b| a.union(b)))
    });
    match (visible, damage) {
        (Some(a), Some(b)) => Some(a.intersect(b)),
        (a, b) => a.or(b),
    }
}

thread_local! {
    /// Set while text is drawn into a surface of its own rather than the
    /// paint's device (a blurred `text-shadow`'s mask, `draw_masked`): the
    /// rect, in that surface's pixels, a line must reach to be drawn.
    static TEXT_CULL_SPACE: std::cell::Cell<Option<Rect>> = const { std::cell::Cell::new(None) };
    /// Testing hook: draw every line of a text, as before #2314.
    static TEXT_LINE_CULL_OFF: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The rect, in the device pixels text is being drawn in, that a line of text
/// must reach with its ink to be drawn (`text::draw_text`, #2314): the
/// render target grown by the ink margin, the clips the painter has open and
/// a partial repaint's damage ([`visible_paint_rect`]). `None` — draw every
/// line — outside `paint_document` (a `paint_subtree`, the shell's tooltip),
/// where none of those describe the surface being drawn into.
pub(super) fn text_line_cull_rect() -> Option<Rect> {
    if TEXT_LINE_CULL_OFF.with(std::cell::Cell::get) {
        return None;
    }
    if let Some(space) = TEXT_CULL_SPACE.with(std::cell::Cell::get) {
        return Some(space);
    }
    VIEWPORT.with(std::cell::Cell::get)?;
    visible_paint_rect()
}

/// Run `f`, which draws text into a surface of its own, with lines culled
/// against `space`, that surface's own extent in its pixels.
#[cfg(feature = "software-renderer")]
pub(super) fn with_text_cull_space<R>(space: Rect, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Rect>);
    impl Drop for Restore {
        fn drop(&mut self) {
            TEXT_CULL_SPACE.with(|s| s.set(self.0));
        }
    }
    let _restore = Restore(TEXT_CULL_SPACE.with(|s| s.replace(Some(space))));
    f()
}

/// Draw every line of every text on this thread, whatever can be seen of it
/// (`false`), or skip the lines whose ink cannot be seen (`true`, the
/// default; #2314). Returns the previous setting. For the pixel oracle.
#[doc(hidden)]
pub fn set_text_line_cull(on: bool) -> bool {
    !TEXT_LINE_CULL_OFF.with(|c| c.replace(!on))
}

/// A [`Painter`] that forwards everything and keeps [`CLIP_CULL`] in step with
/// the clips it forwards (#910).
///
/// The dirty-region and window culls say what nothing can be *seen* outside;
/// this one says what nothing can be *drawn* outside — a scroller's rows past
/// its clip are on the window and inside a dirty rect, and are clipped away
/// all the same. Mirroring the painter's own stack, rather than pushing a cull
/// rect at the call sites that open a bracket, is what makes it exact by
/// construction: a hoisted entry's clip chain, the #545 lift of a stacking
/// root's bracket around a `position: fixed` entry (a `pop_layer` and a
/// `push_clip` of the same shape), and a bracket card K43 elided are all
/// whatever the painter was actually told, with no site to forget.
///
/// A layer pushes an unchanged copy of the entry beneath it: `pop_layer` pops
/// a clip and a layer alike, and a layer's bounds are no clip on the software
/// path. The shape's transformed **bounding box** stands for the shape — never
/// smaller than what it clips to — grown by the ink margin, for the same
/// reason the window's cull rect is: a box's layout rect is not the last word
/// on where it puts ink, and a shadow cast back into a scroller's viewport by
/// a row just past its edge is inside the clip.
struct ClipTrackingPainter<'a> {
    inner: &'a mut dyn Painter,
    ink_margin: f64,
    /// `inner` lifts clips in place ([`Painter::lifts_clips`]), so
    /// [`OPEN_LAYERS`] keeps [`OpenLayer::Kept`] for it.
    lifts: bool,
}

impl<'a> ClipTrackingPainter<'a> {
    fn new(inner: &'a mut dyn Painter, ink_margin: f64) -> Self {
        let lifts = inner.lifts_clips();
        ClipTrackingPainter {
            inner,
            ink_margin,
            lifts,
        }
    }
}

impl ClipTrackingPainter<'_> {
    /// Run `f` with `painter` wrapped, on a clip-cull stack of its own. The
    /// stack of an enclosing paint, if any, is set aside and put back.
    ///
    /// The paint's blurred `text-shadow` bookkeeping runs with it
    /// ([`text_shadow::begin_paint`]), and the masks it rasterised are counted
    /// on `perf` (`text_shadow_masks_rasterised`).
    fn run<R>(
        painter: &mut dyn Painter,
        scale: f64,
        perf: &crate::perf::PerfCounters,
        f: impl FnOnce(&mut dyn Painter) -> R,
    ) -> R {
        text_shadow::begin_paint();
        let saved = CLIP_CULL.with(|c| std::mem::take(&mut *c.borrow_mut()));
        let saved_layers = OPEN_LAYERS.with(|l| std::mem::take(&mut *l.borrow_mut()));
        let saved_floor = FIXED_FLOOR.with(|f| f.replace(0));
        let mut tracking = ClipTrackingPainter::new(painter, INK_MARGIN_CSS_PX * scale);
        let out = f(&mut tracking);
        CLIP_CULL.with(|c| *c.borrow_mut() = saved);
        OPEN_LAYERS.with(|l| *l.borrow_mut() = saved_layers);
        FIXED_FLOOR.with(|f| f.set(saved_floor));
        perf.add(
            crate::perf::Counter::TextShadowMasksRasterised,
            text_shadow::end_paint(),
        );
        out
    }
}

impl Painter for ClipTrackingPainter<'_> {
    fn reset(&mut self) {
        CLIP_CULL.with(|c| c.borrow_mut().clear());
        OPEN_LAYERS.with(|l| l.borrow_mut().clear());
        FIXED_FLOOR.with(|f| f.set(0));
        self.inner.reset();
    }
    fn fill(&mut self, fill: Fill, transform: Affine, brush: &Brush, shape: &PaintShape) {
        self.inner.fill(fill, transform, brush, shape);
    }
    fn set_coarse_curves(&mut self, coarse: bool) {
        self.inner.set_coarse_curves(coarse);
    }
    fn fill_color(
        &mut self,
        fill: Fill,
        transform: Affine,
        color: AlphaColor<Srgb>,
        shape: &PaintShape,
    ) {
        self.inner.fill_color(fill, transform, color, shape);
    }
    fn stroke(
        &mut self,
        stroke: &peniko::kurbo::Stroke,
        transform: Affine,
        brush: &Brush,
        shape: &PaintShape,
    ) {
        self.inner.stroke(stroke, transform, brush, shape);
    }
    fn stroke_color(
        &mut self,
        stroke: &peniko::kurbo::Stroke,
        transform: Affine,
        color: AlphaColor<Srgb>,
        shape: &PaintShape,
    ) {
        self.inner.stroke_color(stroke, transform, color, shape);
    }
    fn draw_glyphs(
        &mut self,
        font: &peniko::FontData,
        font_size: f32,
        transform: Affine,
        synthesis: painter::GlyphSynthesis,
        brush: &Brush,
        hint: bool,
        normalized_coords: &[i16],
        glyphs: &[painter::PaintGlyph],
    ) {
        self.inner.draw_glyphs(
            font,
            font_size,
            transform,
            synthesis,
            brush,
            hint,
            normalized_coords,
            glyphs,
        );
    }
    fn draw_image(&mut self, image: &painter::PaintImage<'_>, transform: Affine) {
        self.inner.draw_image(image, transform);
    }
    fn draw_gpu_image(&mut self, image: &peniko::ImageData, transform: Affine) {
        self.inner.draw_gpu_image(image, transform);
    }
    fn draw_raster(&mut self, image: &painter::RasterImage, x: i32, y: i32, opacity: f32) {
        self.inner.draw_raster(image, x, y, opacity);
    }
    fn fill_repeating(
        &mut self,
        fill: Fill,
        transform: Affine,
        tile: &painter::RepeatTile<'_>,
        shape: &PaintShape,
    ) {
        self.inner.fill_repeating(fill, transform, tile, shape);
    }
    fn draw_alpha_mask(
        &mut self,
        mask: &[u8],
        width: u32,
        height: u32,
        color: AlphaColor<Srgb>,
        transform: Affine,
    ) {
        self.inner
            .draw_alpha_mask(mask, width, height, color, transform);
    }
    fn erase(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        self.inner.erase(fill, transform, shape);
    }
    fn push_clip(&mut self, fill: Fill, transform: Affine, shape: &PaintShape) {
        let bounds = transform
            .transform_rect_bbox(shape.bounding_box())
            .inflate(self.ink_margin, self.ink_margin);
        CLIP_CULL.with(|c| {
            let mut c = c.borrow_mut();
            let next = match c.last().copied().flatten() {
                Some(open) => open.intersect(bounds),
                None => bounds,
            };
            c.push(Some(next));
        });
        let owner = CLIP_OWNER.with(|o| o.take());
        let kept = if self.lifts {
            OpenLayer::Kept { clip: true, owner }
        } else {
            OpenLayer::Clip {
                fill,
                transform,
                shape: shape.clone(),
                owner,
            }
        };
        OPEN_LAYERS.with(|l| l.borrow_mut().push(kept));
        self.inner.push_clip(fill, transform, shape);
    }
    fn push_layer(
        &mut self,
        blend: BlendMode,
        opacity: f32,
        transform: Affine,
        bounds: &PaintShape,
    ) {
        CLIP_CULL.with(|c| {
            let mut c = c.borrow_mut();
            let open = c.last().copied().flatten();
            c.push(open);
        });
        let kept = if self.lifts {
            OpenLayer::Kept {
                clip: false,
                owner: None,
            }
        } else {
            OpenLayer::Layer {
                blend,
                opacity,
                transform,
                bounds: bounds.clone(),
            }
        };
        OPEN_LAYERS.with(|l| l.borrow_mut().push(kept));
        self.inner.push_layer(blend, opacity, transform, bounds);
    }
    fn push_isolated_layer(&mut self, opacity: f32, transform: Affine, bounds: &PaintShape) {
        CLIP_CULL.with(|c| {
            let mut c = c.borrow_mut();
            let open = c.last().copied().flatten();
            c.push(open);
        });
        let kept = if self.lifts {
            OpenLayer::Kept {
                clip: false,
                owner: None,
            }
        } else {
            OpenLayer::Isolated {
                opacity,
                transform,
                bounds: bounds.clone(),
            }
        };
        OPEN_LAYERS.with(|l| l.borrow_mut().push(kept));
        self.inner.push_isolated_layer(opacity, transform, bounds);
    }
    fn pop_layer(&mut self) {
        CLIP_CULL.with(|c| {
            c.borrow_mut().pop();
        });
        OPEN_LAYERS.with(|l| {
            l.borrow_mut().pop();
        });
        self.inner.pop_layer();
    }
    fn lifts_clips(&self) -> bool {
        self.lifts
    }
    fn lift_clips(&mut self, n: usize) -> bool {
        if !self.lifts || !self.inner.lift_clips(n) {
            return false;
        }
        // What can be seen while the clips are lifted is what the layers
        // below them let through. `OPEN_LAYERS` keeps them (they are still
        // open, and come back); the cull gets an entry of its own, which every
        // push meanwhile intersects with and `restore_lifted_clips` pops. When
        // the cull stack does not reach below them (a filter's raster starts
        // its own, #2719), no clip culls: the side to err on.
        CLIP_CULL.with(|c| {
            let mut c = c.borrow_mut();
            let below = c.len().checked_sub(n + 1).and_then(|i| c[i]);
            c.push(below);
        });
        true
    }
    fn restore_lifted_clips(&mut self) {
        CLIP_CULL.with(|c| {
            c.borrow_mut().pop();
        });
        self.inner.restore_lifted_clips();
    }
    fn split_surface(&mut self, split: &painter::SurfaceSplit) -> painter::SplitVerdict {
        self.inner.split_surface(split)
    }
    fn note_node_start(&mut self, node: RawNodeId) {
        self.inner.note_node_start(node)
    }
}

/// The render target, and the rect outside which paint emits nothing.
///
/// Two rects rather than one because the two questions want different answers.
/// `target` is the window exactly, and a clip that contains it is removing only
/// discarded pixels. `cull` is `target` grown by [`INK_MARGIN_CSS_PX`], because
/// a node's layout box is not its ink: a `box-shadow`, an `outline`, or a text
/// run that overflows its own box all reach past the rect being tested, and
/// none of them are in it. Deriving both once, here, is what keeps the margin
/// out of the comparison sites — where it was a bare physical-pixel constant
/// that shrank to a third of its intended size on a 3x display.
#[derive(Clone, Copy)]
struct Viewport {
    target: Rect,
    cull: Rect,
}

/// How far past the window a box may be and still paint ink inside it, in
/// **CSS** pixels — the units the thing it protects is authored in.
///
/// The framework's own largest shadow (`--rinch-shadow-xl`) reaches
/// `36 + 28 - 7 = 57` CSS px past its box, and `paint_box_shadow` stops
/// shorter than that again (`blur * 0.5 + spread`), so this clears it with
/// room. It is not a bound on what an *application* can author: a
/// `box-shadow: 0 0 200px` on a box 100px below the fold will be culled and
/// its shadow lost. Computing each node's true ink extent instead — which
/// `layer_bounds` knows how to do — costs more per frame than the cull saves,
/// which is why this is a margin and not a measurement.
const INK_MARGIN_CSS_PX: f64 = 64.0;

/// Set the active viewport names for hole-punching during this paint cycle.
///
/// Only viewports in this set will have holes cut in ancestor backgrounds.
/// Call with `None` to revert to the default (all viewports get holes).
pub fn set_active_viewports(names: Option<HashSet<String>>) {
    ACTIVE_VIEWPORTS.with(|v| *v.borrow_mut() = names);
}

/// The insets of `node`'s content box from its border box — border plus
/// padding on each side, `(left, top, right, bottom)` in unscaled CSS px. A
/// percentage padding counts as zero here.
pub fn content_box_insets(node: &Node) -> (f32, f32, f32, f32) {
    let (bl, bt, br, bb) = padding_box_insets(node);
    let cs = &node.computed_style;
    (
        bl + cs.padding_left.to_px().max(0.0),
        bt + cs.padding_top.to_px().max(0.0),
        br + cs.padding_right.to_px().max(0.0),
        bb + cs.padding_bottom.to_px().max(0.0),
    )
}

/// [`content_box_insets`] as layout resolved them: the border and padding
/// Taffy gave `node`, a percentage padding included (#2311 review). Falls back
/// to the computed style for a node with no Taffy layout.
pub fn content_box_insets_in(tree: &NodeTree, node: &Node) -> (f32, f32, f32, f32) {
    if let Some(l) = tree.taffy.node_layout(node) {
        return (
            l.border.left + l.padding.left,
            l.border.top + l.padding.top,
            l.border.right + l.padding.right,
            l.border.bottom + l.padding.bottom,
        );
    }
    content_box_insets(node)
}

/// Draw a `RenderSurface` element's frame — its GPU image or its CPU pixels,
/// whichever this paint was handed — into its content box, `contain`-fitted,
/// clipped to the inner (content-edge) radius (#1768). The border box is
/// `x, y, w, h` (scaled) with `radii`; the background, border and outline are
/// the element's, painted around it by the caller as for any element.
#[allow(clippy::too_many_arguments)]
fn paint_surface_frame(
    painter: &mut dyn Painter,
    node: &Node,
    scale: f64,
    (x, y, w, h): (f64, f64, f64, f64),
    ink: Rect,
    radii: BorderRadii,
    node_transform: Affine,
) {
    let Some(surface_id) = node
        .attributes()
        .get("data-render-surface")
        .and_then(|id| id.parse::<usize>().ok())
    else {
        return;
    };
    let (l, t, r, b) = content_box_insets(node);
    let (l, t, r, b) = (
        l as f64 * scale,
        t as f64 * scale,
        r as f64 * scale,
        b as f64 * scale,
    );
    let content = Rect::new(x + l, y + t, (x + w - r).max(x + l), (y + h - b).max(y + t));
    if content.width() <= 0.0 || content.height() <= 0.0 {
        return;
    }
    let inner = radii.inner(t, r, b, l);
    let rounded = !inner.is_square();
    let fit = crate::computed_style::ObjectFitValue::Contain;
    let gpu = SURFACE_GPU_IMAGES.with(|g| {
        g.borrow()
            .as_ref()
            .and_then(|m| m.get(&surface_id).cloned())
    });
    // A GPU frame is offered to the split-layer path first (#1865): a painter
    // that takes it draws nothing here, the compositor does.
    if let Some(image) = &gpu
        && let Some((image_transform, clip_to_content)) = image::fit_image(
            image.width as f64,
            image.height as f64,
            content,
            fit,
            node_transform,
        )
        && painter.split_surface(&painter::SurfaceSplit {
            surface_id,
            content,
            node_transform,
            inner: rounded.then(|| inner.shape(content)),
            clip_to_content,
            image_transform,
            extents: (image.width, image.height),
            straight_alpha: false,
            ink,
            base: None,
        }) == painter::SplitVerdict::Split
    {
        return;
    }
    if rounded {
        painter.push_clip(Fill::NonZero, node_transform, &inner.shape(content));
    }
    if let Some(image) = gpu {
        image::paint_gpu_image(painter, &image, content, fit, node_transform);
    } else {
        // Over the borrowed buffer: a live frame source must not be cloned
        // into a `DecodedImage` first, a whole frame of memcpy per frame.
        SURFACE_PIXELS.with(|sp| {
            let guard = sp.borrow();
            if let Some(pixels) = guard.as_ref().and_then(|m| m.get(&surface_id))
                && pixels.width > 0
                && pixels.height > 0
                && !pixels.data.is_empty()
            {
                image::paint_frame_data(
                    painter,
                    &pixels.data,
                    &pixels.data,
                    pixels.width,
                    pixels.height,
                    pixels.opaque,
                    content,
                    scale,
                    fit,
                    node_transform,
                );
            }
        });
    }
    if rounded {
        painter.pop_layer();
    }
}

/// Draw a `data-host-texture` element's texture (#2082) into its content
/// box, fitted by its `object-fit` (`fill`, the initial value, as for a
/// `<canvas>` or `<video>`), clipped to the inner (content-edge) radius. The
/// border box is `x, y, w, h` (scaled) with `radii`; the background, border
/// and outline are the element's, painted around it by the caller. A name
/// with no texture this paint draws nothing, so the background shows.
fn paint_host_texture(
    painter: &mut dyn Painter,
    node: &Node,
    scale: f64,
    (x, y, w, h): (f64, f64, f64, f64),
    radii: BorderRadii,
    node_transform: Affine,
) {
    let Some(name) = node.attributes().get("data-host-texture") else {
        return;
    };
    let Some(image) =
        HOST_TEXTURE_IMAGES.with(|g| g.borrow().as_ref().and_then(|m| m.get(name).cloned()))
    else {
        return;
    };
    let (l, t, r, b) = content_box_insets(node);
    let (l, t, r, b) = (
        l as f64 * scale,
        t as f64 * scale,
        r as f64 * scale,
        b as f64 * scale,
    );
    let content = Rect::new(x + l, y + t, (x + w - r).max(x + l), (y + h - b).max(y + t));
    if content.width() <= 0.0 || content.height() <= 0.0 {
        return;
    }
    let inner = radii.inner(t, r, b, l);
    let rounded = !inner.is_square();
    if rounded {
        painter.push_clip(Fill::NonZero, node_transform, &inner.shape(content));
    }
    image::paint_gpu_image(
        painter,
        &image,
        content,
        node.computed_style.object_fit,
        node_transform,
    );
    if rounded {
        painter.pop_layer();
    }
}

/// Hand this paint the host-owned GPU textures (#2082) that
/// `data-host-texture` elements draw, by name. Each image must be registered
/// with the renderer that renders the scene
/// (`vello::Renderer::register_texture`); only the Vello painter draws them.
/// `None` clears.
pub fn set_host_texture_images(images: Option<HashMap<String, peniko::ImageData>>) {
    HOST_TEXTURES_ON.with(|on| on.set(images.as_ref().is_some_and(|m| !m.is_empty())));
    HOST_TEXTURE_IMAGES.with(|v| *v.borrow_mut() = images);
}

/// The viewports whose frames the next paints may split out of the scene
/// (#1865): `data-viewport` name to the id their slice is keyed by. `None`
/// (the default, and every host but the desktop GPU window) splits none.
pub fn set_viewport_split_ids(ids: Option<HashMap<String, usize>>) {
    VIEWPORT_SPLIT_IDS.with(|v| *v.borrow_mut() = ids);
}

/// A `GameViewport`'s frame as the GPU window composites it under the UI
/// (#1866): offered to the painter as a base layer
/// ([`painter::BaseSplit`]) where paint reaches the viewport.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BaseViewport {
    /// The id the split slice is keyed by.
    pub surface_id: usize,
    /// The frame's size in texels.
    pub extents: (u32, u32),
    /// A CPU frame: fitted `contain` in the box over black (#354). A GPU
    /// texture is stretched over the box (`fill`), as the layer was.
    pub letterbox: bool,
}

/// Hand this paint the `GameViewport`s it may split as base layers (#1866),
/// by `data-viewport` name. A viewport that is in the map and whose split is
/// refused is cleared in the scene instead, and [`take_base_refused`] says
/// so. `None` clears.
pub fn set_base_viewports(viewports: Option<HashMap<String, BaseViewport>>) {
    BASE_VIEWPORTS.with(|v| *v.borrow_mut() = viewports);
}

/// Offer every punching `data-viewport` to the painter as a base layer with
/// no game of its own (#1866): the embed overlay, whose texture the host
/// composites over its game, is then transparent exactly inside each
/// viewport's box, cut by the split compositor rather than erased in the
/// scene. Its slices are keyed by `BASE_WITHOUT_GAME_IDS` plus the node id.
pub fn set_bases_without_game(on: bool) {
    BASES_WITHOUT_GAME.with(|b| b.set(on));
}

/// The ids [`set_bases_without_game`]'s slices are keyed by start here: the
/// viewport's node id is added. Far from any surface id.
pub const BASE_WITHOUT_GAME_IDS: usize = usize::MAX / 2;

/// Whether a base viewport's split was refused since the last call (and
/// its box cleared in the scene instead): the GPU window then composites
/// that frame with the game layers under the UI (#1866).
pub fn take_base_refused() -> bool {
    BASE_REFUSED.with(|r| r.replace(false))
}

/// Watch `nodes` (or stop, with `on` false) on the next paints: each time
/// paint starts one, it tells the painter (`Painter::note_node_start`), which
/// places it against the surfaces split so far (#1865 S4,
/// `VelloPainter::node_starts`).
pub fn set_paint_order_watch(tree: &NodeTree, nodes: &[RawNodeId], on: bool) {
    crate::visibility::set_paint_watching(on && !nodes.is_empty());
    for &id in nodes {
        if let Some(node) = tree.get(id) {
            node.paint_watch.set(on);
        }
    }
}

/// Whether this paint has anything to split: a GPU surface frame, or a video
/// viewport it may split. A frame with neither is not opened for slicing
/// (#1899 review: a frame opened for slicing copies every clip's shape).
pub fn has_surface_gpu_images() -> bool {
    SURFACE_GPU_IMAGES.with(|g| g.borrow().as_ref().is_some_and(|m| !m.is_empty()))
        || VIEWPORT_SPLIT_IDS.with(|v| v.borrow().as_ref().is_some_and(|m| !m.is_empty()))
        || BASE_VIEWPORTS.with(|v| v.borrow().as_ref().is_some_and(|m| !m.is_empty()))
}

/// Hand this paint the `RenderSurface` GPU frames to draw in the scene, keyed
/// by surface ID (#1768). Each image must be registered with the renderer that
/// renders the scene (`vello::Renderer::register_texture`); only the Vello
/// painter draws them. A surface with an image here draws it in place of its
/// CPU pixels. `None` clears.
pub fn set_surface_gpu_images(images: Option<HashMap<usize, peniko::ImageData>>) {
    SURFACE_GPU_IMAGES.with(|v| *v.borrow_mut() = images);
}

/// Set surface pixel data for inline painting during the current paint cycle.
///
/// Call with `Some(map)` before `paint_document()` and `None` after.
/// When set, `paint_node()` will draw surface pixels inline at the
/// element's position, like `<img>` elements.
pub fn set_surface_pixels(pixels: Option<HashMap<usize, SurfacePixelData>>) {
    SURFACE_PIXELS.with(|v| *v.borrow_mut() = pixels);
}

/// Set viewport frame data for inline painting during the current paint cycle,
/// keyed by `data-viewport` name.
///
/// This is the **software** backend's path for video (issue #358) and
/// `GameViewport` (issue #361). A `data-viewport` node with an entry here paints
/// its frame inline, during paint, at its own z-order — so anything drawn above
/// it (a drawer, a modal, a dropdown, a game's HUD) covers it by ordinary paint
/// order. A node with no entry — or one that says it is not ready
/// ([`viewport_ready`], issue #348) — falls through to normal element painting, which
/// is what leaves the GPU compositor path untouched: that backend never sets
/// this map, so every `data-viewport` node there still paints as a plain
/// element and gets its hole punched.
///
/// A node that also punches a hole ([`set_active_viewports`]) paints its frame
/// straight into that hole; one that does not paints an opaque black backdrop
/// under it first — the letterbox a browser paints for `<video>`.
///
/// Call with `Some(map)` before `paint_document()` and `None` after.
pub fn set_viewport_pixels(pixels: Option<HashMap<String, SurfacePixelData>>) {
    VIEWPORT_PIXELS.with(|v| *v.borrow_mut() = pixels);
}

/// Whether a **usable** inline frame is available for the viewport named
/// `name`.
///
/// The dimensions are validated here, exactly as the `data-render-surface` arm
/// validates its own before taking the inline path. An entry whose pixels
/// cannot be drawn — zero-sized, or a buffer shorter than `width * height * 4`
/// (`submit_frame` only `debug_assert!`s that, so a release build can deliver
/// one) — must leave the node on the ordinary element path and its `#000`
/// placeholder background, rather than take the inline arm and paint a bare
/// black box with no frame inside it.
fn has_viewport_pixels(name: &str) -> bool {
    VIEWPORT_PIXELS.with(|v| {
        v.borrow()
            .as_ref()
            .and_then(|map| map.get(name))
            .is_some_and(|pixels| viewport_frame_bytes(pixels).is_some())
    })
}

/// The byte length a frame must have to be drawable, or `None` if it is not.
fn viewport_frame_bytes(pixels: &SurfacePixelData) -> Option<usize> {
    if pixels.width == 0 || pixels.height == 0 {
        return None;
    }
    let needed = pixels.width as usize * pixels.height as usize * 4;
    (pixels.data.len() >= needed).then_some(needed)
}

/// Set the dirty region for incremental painting.
///
/// When set, `paint_node` will skip subtrees whose bounds are entirely
/// outside this rect, avoiding expensive glyph rasterization and path
/// operations for unchanged content. Set to `None` for full repaint.
pub fn set_dirty_region(region: Option<Rect>) {
    DIRTY_REGION.with(|v| *v.borrow_mut() = region.map(|r| vec![r]));
}

/// [`set_dirty_region`] for several rects: a node is painted when it touches
/// any of them. `None` means a full repaint; an empty slice culls everything.
pub fn set_dirty_rects(rects: Option<&[Rect]>) {
    DIRTY_REGION.with(|v| *v.borrow_mut() = rects.map(<[Rect]>::to_vec));
}

/// The part of the device that anything drawn right now can show on: the
/// render target, the clips the painter has open and the damage, intersected.
/// `None` when none of them bounds it (a `paint_subtree` with no clip open).
/// What a blurred `text-shadow` crops its mask to (#980).
#[cfg(feature = "software-renderer")]
pub(super) fn visible_device_rect() -> Option<Rect> {
    let mut r = VIEWPORT.with(|v| v.get().map(|vp| vp.target));
    let mut meet = |b: Rect| r = Some(r.map_or(b, |a| a.intersect(b)));
    if let Some(c) = open_clip_cull() {
        meet(c);
    }
    let damage = DIRTY_REGION.with(|v| {
        v.borrow().as_ref().map(|rects| {
            rects.iter().fold(Rect::ZERO, |acc: Rect, d| {
                if acc.area() == 0.0 { *d } else { acc.union(*d) }
            })
        })
    });
    if let Some(d) = damage {
        meet(d);
    }
    r
}

/// Whether `rect` (shape space, placed on the device by `transform`) can put
/// anything on screen this paint: [`intersects_dirty_region`] for its device
/// bounding box. What an image must pass to count in `image_draws` (#2769).
pub(super) fn can_show(transform: Affine, rect: Rect) -> bool {
    let d = transform.transform_rect_bbox(rect);
    d.width() > 0.0
        && d.height() > 0.0
        && intersects_dirty_region(d.x0, d.y0, d.width(), d.height())
}

/// Check whether a node rect can put anything on screen this paint: it must
/// touch the dirty region (always, on a full repaint), the window's cull rect,
/// and the cull rect of the clips the painter has open ([`CLIP_CULL`], #910).
fn intersects_dirty_region(x: f64, y: f64, w: f64, h: f64) -> bool {
    if !intersects_dirty_region_unclipped(x, y, w, h) {
        return false;
    }
    // …and against every clip the painter has open (#910). A scroller's rows
    // below its viewport are on the window and, often, inside the dirty rect —
    // and are clipped away all the same, so drawing them is work with no
    // output. See [`ClipTrackingPainter`].
    open_clip_cull()
        .is_none_or(|clip| x < clip.x1 && x + w > clip.x0 && y < clip.y1 && y + h > clip.y0)
}

/// [`intersects_dirty_region`] without the open clips: the bounds of a
/// partial repaint's damage and the render target only. Asked of a
/// `position: fixed` entry before the clips it escapes are popped (#549).
fn intersects_dirty_region_unclipped(x: f64, y: f64, w: f64, h: f64) -> bool {
    let inside_dirty = DIRTY_REGION.with(|v| {
        let guard = v.borrow();
        match guard.as_ref() {
            None => true, // No dirty region → full repaint, paint everything
            Some(rects) => rects
                .iter()
                .any(|dr| x < dr.x1 && x + w > dr.x0 && y < dr.y1 && y + h > dr.y0),
        }
    });
    if !inside_dirty {
        return false;
    }

    // …and the same test against the render target, which is a dirty region
    // that is always there. A node that falls entirely off the window cannot
    // be seen however clean the frame is, and on the GPU path it is not free
    // to emit: vello culls invisible paths in its coarse stage, but it has
    // already flattened every one of them on the way there.
    //
    // The library screen is the case that motivated this. Its scroller holds
    // all 25 songs whether or not they are on screen, and it carries three
    // bottom sheets parked below the fold, so a frame mid-fling was handing
    // vello 793 glyphs to draw about 240 of, 82 text runs for 28, and 41 clip
    // layers for 21. On the moto g stylus 5G (Adreno 619, 1080x2460) that
    // costs 1.4ms of a 17.8ms frame — measured by waiting on vello's own
    // submission before any swapchain image is involved, which is card K42's
    // technique and the only one that has not lied about this pipeline yet.
    // See card K43.
    //
    // The rect this tests against is deliberately larger than the window; see
    // [`INK_MARGIN_CSS_PX`] for how much larger and why a box's layout rect is
    // not the last word on where it puts ink.
    VIEWPORT.with(|v| match v.get() {
        None => true,
        Some(vp) => x < vp.cull.x1 && x + w > vp.cull.x0 && y < vp.cull.y1 && y + h > vp.cull.y0,
    })
}

/// A node's origin in the space its *own* box is laid out in — the accumulated
/// parent-chain offset, before any composed CSS transform is applied.
///
/// This is [`compute_absolute_position_and_transform`] with the affine dropped,
/// and it exists for the two callers that want exactly that: layout's
/// out-of-flow correction (#204), which writes a **parent-relative** delta back
/// into `LayoutResult` and so must stay in untransformed layout space, and
/// anything else reasoning about where Taffy put a box rather than where paint
/// draws it.
///
/// **It is not a screen rect.** For "where is this box on screen" — the answer
/// a click, a drag or a dirty region needs — use [`painted_border_box`], which
/// applies the transform this function discards.
pub fn compute_absolute_position(tree: &NodeTree, node_id: RawNodeId, scale: f64) -> (f64, f64) {
    let (x, y, _) = compute_absolute_position_and_transform(tree, node_id, scale);
    (x, y)
}

/// The offset from a node's summed layout origin to the origin it is *painted*
/// at, for a box an IFC positions.
///
/// An atomic inline ([`crate::DisplayMode::is_atomic_inline`]) laid out by an
/// inline formatting context stores its
/// `layout.x`/`layout.y` relative to the IFC root's **content** box, while a
/// parent-chain sum like [`compute_absolute_position`] adds up **border**-box
/// origins. Paint bridges the two: it hands `paint_inline_layout` the root's
/// content-box origin, so the box lands one padding+border in from where the
/// sum alone puts it. Anything mapping a screen point back into such a box —
/// hit testing, caret placement — has to add the same offset or it is looking
/// at the box's old address.
///
/// Returns `(0.0, 0.0)` for every box the IFC does not position, which is all
/// of them outside a text flow — and for a box an **anonymous** IFC root
/// positions, whose content-box origin *is* its layout origin (#319).
pub fn ifc_content_box_offset(tree: &NodeTree, node: &Node) -> (f32, f32) {
    if !node.display_mode.is_atomic_inline() {
        return (0.0, 0.0);
    }
    let Some(root) = node.ifc_root.and_then(|id| tree.get_live(id)) else {
        return (0.0, 0.0);
    };
    ifc_root_content_origin(root)
}

/// Where an IFC root starts drawing its inline content, relative to its
/// border-box origin: one padding+border in — the content-box origin — in
/// unscaled CSS px.
///
/// Every site that positions or bounds what `paint_inline_layout` draws reads
/// this one definition rather than re-summing padding and border by hand:
/// paint's IFC arm, the selection-highlight block, `layer_bounds`' two inline
/// arms, and [`ifc_content_box_offset`] (the child-side bridge that stacking,
/// hit testing and caret placement go through). Hand-rolled copies of this sum
/// are exactly how paint and its geometry consumers drift apart (#466).
///
/// For an **anonymous block box** the answer is `(0, 0)` by construction:
/// `crate::computed_style::ComputedStyle::for_anonymous_box` carries no box
/// model (#319), so its laid-out and painted geometry coincide — the parent's
/// padding is applied once, by Taffy, when it places the anonymous box inside
/// the parent's content box, and never again here.
pub fn ifc_root_content_origin(root: &Node) -> (f32, f32) {
    let cs = &root.computed_style;
    (
        cs.padding_left.to_px() + cs.border_left_width.to_px(),
        cs.padding_top.to_px() + cs.border_top_width.to_px(),
    )
}

/// Whether `id`'s in-flow run is painted in CSS 2.1 Appendix E phases —
/// every block background, then the floats, then every line's content —
/// because one of its children reaches into what an earlier one paints
/// (#2276). Hit testing asks it to probe such a run in the reverse order.
#[inline]
pub fn run_paints_in_phases(tree: &NodeTree, node: &Node) -> bool {
    phases::splits(tree, node)
}

/// Whether `node` is a float that floats (a flex or grid item's `float` is
/// ignored): painted whole, after the block backgrounds of its run and
/// before its lines (#2276).
pub fn is_float_box(node: &Node) -> bool {
    phases::is_float(node)
}

/// A box whose IFC has a live inline layout is drawn **by that IFC and by
/// nothing else** — not by a tree-order walk, not by a stacking sequence
/// (#365).
///
/// This replaced a positional predicate that had two independent ways to miss:
///
/// ```text
/// skip_ifc_children && kind != PaintKind::StackingContext && child.ifc_root == Some(node_id)
/// ```
///
/// The third term can never match for a subtree hoisted to an *ancestor* — the
/// box's `ifc_root` names its own IFC, not the node being painted — and the
/// second excluded any inline-level box that is itself a stacking context,
/// even as a direct child of the node doing the painting. Either miss drew the
/// box twice: once by `paint_inline_layout` at the IFC root's **content**
/// origin, once by the stacking sequence at its **border-box** origin, exactly
/// one padding+border apart. `position: relative` alone is enough to reach it
/// (it makes an inline-block `is_positioned_z_auto`), so
/// `<button style="position: relative">` inside a padded paragraph — the
/// ordinary tooltip-anchor idiom — reproduced it.
///
/// `text_layout.is_some()` is load-bearing, not a nicety: an IFC root that is
/// virtualized (`estimated_height`) or has no cached layout draws nothing at
/// all, and skipping its children there would make them **vanish** rather than
/// double. That is what the old `skip_ifc_children` flag was standing in for,
/// positionally and only at the sites that happened to pass it.
///
/// **A relative inline element is the exception that is not skipped**
/// (#2819): it is no box, its entry is where its runs are drawn
/// ([`paints_in_own_entry`], `paint_layered_span`), and its IFC root leaves
/// them out of its own paint. `paint_sequence_entry` asks this predicate
/// first and that one inside it.
///
/// **Known divergence.** The IFC's draw is the survivor, so an inline-level
/// box paints in *inline order* rather than at its `z-index` — visible for
/// something like `<button style="position: relative; z-index: -1">` inside
/// text. Preserving z-order instead means making the hoisted entry the
/// survivor and having `paint_inline_layout` skip boxes that
/// `paints_at_stacking_root`, which needs the offset correction below to be
/// exactly right first. Tracked separately; the simple rule is correct about
/// *where* and *how many*, which is what was broken.
///
/// **#513 is fixed, and this predicate is no longer asked about that shape.**
/// It used to be the second half of the defect: an inline element holding a
/// block was marked and detached, this predicate answered `true` for it, and
/// `paint_children_with_stacking` skipped it and never descended — so the block
/// and everything after it rendered nowhere. A `display: inline` element holding
/// an in-flow block-level box is now **split** around it
/// ([`crate::node::Node::is_split_inline`]), which takes it out of
/// `box_tree_children` entirely: paint reaches its pieces through the anonymous
/// block boxes that lay each run out, and the block directly from the container.
/// This function is never called with such an element, because paint never sees
/// one as a child.
///
/// **What #513's fix does NOT model is fragment identity.** CSS 2.1 §9.2.1.1
/// splits the inline box into one fragment per side of the block, each a real
/// inline box with its own background, border and padding; rinch gives the
/// *geometry* of those fragments and keeps no box for the element itself. So do
/// not read "block-in-inline splitting landed" as "rinch has inline fragments" —
/// it does not, and anything that needs per-fragment boxes is unbuilt.
///
/// **#591 is fixed too, and this predicate was never the reason.** An
/// **out-of-flow** child of an inline element is not split around (CSS 2.1
/// §9.4.2), so the element is still detached whole and this predicate still
/// skips it in the tree-order walk — but the child is *positioned*, so it was
/// never reached through that walk in the first place: the stacking collector
/// descends through the inline (it consults no `ifc_root`) and hoists the box
/// to its stacking root, and `paint_children_with_stacking` paints the entry
/// because the child's own `ifc_root` is `None`. It vanished because it was
/// `0x0` — its Taffy node left the tree with the inline's. It is now a **unit
/// of its host** (`Node::hoisted_out_of_flow_to`, `collect_run_units`): a
/// box-tree child of the block container, so the host's Taffy list, paint
/// sequence, hit-test sequence and — the consumer this predicate's skip used
/// to hide it from — `layer_bounds` all see it directly, and the inline is never
/// descended through to find it. If such a box vanishes now, look at the unit
/// collection and the Taffy edge it produces, not here.
pub fn drawn_by_its_ifc(tree: &NodeTree, child: &Node) -> bool {
    child
        .ifc_root
        .and_then(|r| tree.get(r))
        .is_some_and(|r| r.text_layout.is_some())
}

/// Compose a node's CSS transform onto `parent_transform`, applied about the
/// node's transform-origin. Percentage-based translate values are resolved
/// against the node's layout box (so they resolve to 0 on a collapsed axis).
/// Returns `parent_transform` unchanged for identity transforms.
///
/// `x`/`y` are the node's absolute position in physical pixels. This is the
/// single source of truth for transform composition — the paint arms, the
/// dirty-region cull test, dirty-region tracking, and hit testing must all
/// agree on it (#142, #143, #199).
///
/// The result is covariant in `scale`: composing at `(s·x, s·y, s)` equals
/// `S · compose(x, y, 1) · S⁻¹` for `S = scale(s)`, which is what lets hit
/// testing pass `scale = 1.0` and work in layout pixels (#202).
pub fn compose_node_transform(
    node: &Node,
    x: f64,
    y: f64,
    scale: f64,
    parent_transform: Affine,
) -> Affine {
    // A non-atomic inline element is not transformable (#1080): its
    // `transform` moves nothing, so its descendants paint untransformed.
    if !node.has_applied_transform() {
        return parent_transform;
    }
    let tf = &node.computed_style.transform;
    let cs = &node.computed_style;
    let origin = (
        cs.transform_origin_x.resolve(node.layout.width),
        cs.transform_origin_y.resolve(node.layout.height),
    );
    compose_transform_parts(
        tf,
        origin,
        (node.layout.width, node.layout.height),
        cs.backface_visibility_hidden,
        x,
        y,
        scale,
        parent_transform,
    )
}

/// The arithmetic of [`compose_node_transform`], over explicit inputs: the
/// transform, its origin resolved in CSS px, and the box it resolves a
/// percentage translate against. The painted frame
/// ([`Frame::Painted`]) composes the transform a node was *painted* with this
/// way, from [`crate::node::PaintedState`].
///
/// A transform that turns the element's back to the viewer under
/// `backface_hidden` (`backface-visibility: hidden`, #997) composes to the zero
/// matrix, the path `scale(0)` and a plane behind the viewer already take: the
/// element and its subtree are neither drawn nor hit, a `position: fixed`
/// descendant included: the transformed element is its containing block, so
/// it paints under this transform (#1372).
#[allow(clippy::too_many_arguments)]
pub(crate) fn compose_transform_parts(
    tf: &crate::computed_style::TransformValue,
    origin: (f32, f32),
    size: (f32, f32),
    backface_hidden: bool,
    x: f64,
    y: f64,
    scale: f64,
    parent_transform: Affine,
) -> Affine {
    if backface_hidden && tf.back_facing {
        return parent_transform * Affine::new([0.0; 6]);
    }
    let mut m = tf.matrix;
    // A percentage translate resolves against the element's own border box —
    // but *in the frame its position in the function list establishes*, so its
    // contribution is a linear form in the box's width and height, not a pair
    // of pixel offsets added to the end of the composed matrix (#212).
    // `TransformValue` carries the four coefficients; this is where the box
    // they multiply finally arrives.
    let (w, h) = (size.0 as f64, size.1 as f64);
    m[4] += tf.pct_translate_w[0] * w + tf.pct_translate_h[0] * h;
    m[5] += tf.pct_translate_w[1] * w + tf.pct_translate_h[1] * h;
    // The translate components are *lengths*: `m[4]`/`m[5]` come from the
    // stylesheet in CSS px and the percentage part resolves against the CSS-px
    // layout box, so both need converting to the physical-pixel space this
    // function composes in (its `x`/`y` inputs and the origin below already
    // are). The linear part (a, b, c, d) is a pure ratio — unit-invariant —
    // and must NOT be scaled (#202).
    m[4] *= scale;
    m[5] *= scale;
    let cx = x + origin.0 as f64 * scale;
    let cy = y + origin.1 as f64 * scale;
    parent_transform * Affine::translate((cx, cy)) * Affine::new(m) * Affine::translate((-cx, -cy))
}

/// [`compose_node_transform`], plus the one case paint never asks it about.
///
/// A `display: contents` node generates no box, so `paint_node`'s zero-size
/// branch hands `parent_transform` straight down to the children rather than
/// composing anything for it — a transform declared on such a node has no box
/// to apply about and is simply not drawn. Hit testing makes the same exception
/// (`local_point`, `crates/rinch/src/app/hit_testing/walk.rs`); a forward walk that
/// composed it anyway would place the node's descendants somewhere paint never
/// puts them.
fn compose_transform_step(
    node: &Node,
    x: f64,
    y: f64,
    scale: f64,
    parent_transform: Affine,
    frame: Frame,
) -> Affine {
    let layout = frame.layout(node);
    if node.computed_style.display == DisplayValue::Contents
        && (layout.width == 0.0 || layout.height == 0.0)
    {
        return parent_transform;
    }
    match frame.painted(node) {
        Some(painted) => match &painted.transform {
            Some(t) => compose_transform_parts(
                &t.value,
                t.origin,
                (layout.width, layout.height),
                t.backface_hidden,
                x,
                y,
                scale,
                parent_transform,
            ),
            None => parent_transform,
        },
        None => compose_node_transform(node, x, y, scale, parent_transform),
    }
}

/// Which state of the tree a position is asked about.
///
/// [`Frame::Current`] is the tree as laid out now — what the next paint draws.
/// [`Frame::Painted`] is the tree as the **last paint drew it**: each node's
/// `prev_layout` and [`crate::node::PaintedState`] where it has one, and its
/// current values where it has not been painted (a node created since, or an
/// anonymous box the last IFC pass minted, whose descendants were painted under
/// a box that no longer exists — the current one is the best answer there).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Frame {
    Current,
    Painted,
}

impl Frame {
    fn painted(self, node: &Node) -> Option<&crate::node::PaintedState> {
        match self {
            Frame::Current => None,
            Frame::Painted => node.painted.as_ref(),
        }
    }

    fn layout(self, node: &Node) -> crate::node::LayoutResult {
        if self.painted(node).is_some() {
            node.prev_layout
        } else {
            node.layout
        }
    }

    /// The `position` the node was placed with in this frame: as painted, for
    /// a painted node in [`Frame::Painted`] — a box that went static → fixed
    /// this frame was painted in flow, not hoisted (#961).
    fn position(self, node: &Node) -> PositionValue {
        match self.painted(node) {
            Some(p) => p.position,
            None => node.box_position(),
        }
    }

    fn is_identity(self, node: &Node) -> bool {
        match self.painted(node) {
            Some(p) => p.transform.is_none(),
            None => !node.has_applied_transform(),
        }
    }
}

/// The transform every hoisted `position: fixed` box paints under.
///
/// `paint_document` enters at the body with zero offsets and the identity
/// transform, so the body's own composed transform is viewport space — which is
/// what `hit_test_node` re-seeds `vx`/`vy` from.
///
/// A fixed box is hoisted only to its nearest ancestor stacking context (#545),
/// which need not be the body, so `paint_children_with_stacking` asks for this
/// explicitly for a fixed entry rather than handing on the collecting root's
/// transform. Same value as before for the common case, and the reason it is a
/// function rather than an argument: the entry has to end up in the same space
/// [`compute_absolute_position_and_transform`] reports it in, whichever root
/// happens to own it.
fn body_paint_transform(tree: &NodeTree, scale: f64) -> Affine {
    body_transform_in(tree, scale, Frame::Current)
}

fn body_transform_in(tree: &NodeTree, scale: f64, frame: Frame) -> Affine {
    let Some(body) = tree.get(tree.body_id) else {
        return Affine::IDENTITY;
    };
    // Through the same origin step the chain below uses, so the body's
    // transform is composed about the same point either way in.
    let (bx, by) = painted_origin_step(tree, body, 0.0, 0.0, scale, frame);
    compose_transform_step(body, bx, by, scale, Affine::IDENTITY, frame)
}

/// One step of the descent: the node's own painted origin, given the origin its
/// parent resolves children against.
///
/// Kept as one function so the transformed and untransformed paths below cannot
/// drift: both add the layout offset and the IFC content-box offset, and both
/// hand children a scroll-adjusted origin.
///
/// `hit_test_node` additionally exempts a `position: fixed` box from the IFC
/// offset. That exemption is not repeated here because it cannot fire: Stylo
/// blockifies an out-of-flow box, so a fixed one is never an atomic inline
/// ([`crate::DisplayMode::is_atomic_inline`]) and [`ifc_content_box_offset`] already answers
/// `(0, 0)` for it. `a_fixed_inline_block_keeps_its_viewport_origin` pins the
/// outcome, so if that ever stops being true the exemption gets added here
/// rather than discovered in the wild.
fn painted_origin_step(
    tree: &NodeTree,
    node: &Node,
    off_x: f64,
    off_y: f64,
    scale: f64,
    frame: Frame,
) -> (f64, f64) {
    let (dx, dy) = ifc_content_box_offset(tree, node);
    let layout = frame.layout(node);
    (
        off_x + (layout.x + dx) as f64 * scale,
        off_y + (layout.y + dy) as f64 * scale,
    )
}

/// Compute a node's absolute position in physical pixels together with the
/// composed CSS transform affecting it (its own and its ancestors'), mirroring
/// paint's own descent so that anything asking "where does this node end up"
/// gets the answer paint acts on (#143, #203).
///
/// The mirror is the whole contract, so each of paint's four adjustments is
/// made here too:
///
/// - the chain stops at a `position: fixed` node, whose box is viewport-relative
///   because `stacking::Collector` gives its entry zeroed offsets — **and
///   resumes from the body's own transform**, which is what paint hands a fixed
///   entry whichever stacking context it was hoisted to (#545);
/// - a `display: contents` node contributes no transform (see
///   `compose_transform_step`);
/// - an inline-block an IFC positions gets [`ifc_content_box_offset`] added,
///   because its `layout.x`/`layout.y` are relative to the IFC root's content
///   box while the chain sums border-box origins;
/// - children resolve against a scroll-adjusted origin.
///
/// The chain also stops at the body, which is where `paint_document` enters:
/// nothing above it is painted, so nothing above it may displace or transform
/// what is.
///
/// `scale` is the DPI scale factor the result is expressed in.
/// [`compose_node_transform`] is covariant in it (#202), so a caller working in
/// layout pixels — hit testing, click bounds — passes `1.0` and gets paint's
/// transform expressed in layout pixels.
///
/// The common untransformed case takes an allocation-free fast path and returns
/// `Affine::IDENTITY`.
///
/// `node_id` is the caller's, so it is looked up **checked** (#723): an id that
/// names no live node — a vacant slot, or a slot reused since the id was taken
/// (a stale generation) — answers `(0.0, 0.0, Affine::IDENTITY)`, never the
/// position of whatever node holds the slot now. The ancestor steps are the
/// tree's own links and stay unchecked.
pub fn compute_absolute_position_and_transform(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
) -> (f64, f64, Affine) {
    if tree.get(node_id).is_none() {
        return (0.0, 0.0, Affine::IDENTITY);
    }
    position_and_transform_in(tree, node_id, scale, Frame::Current)
}

/// [`compute_absolute_position_and_transform`] in either [`Frame`].
fn position_and_transform_in(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    frame: Frame,
) -> (f64, f64, Affine) {
    // First pass: does anything on the chain transform (cheap pointer walk)?
    let mut any_transform = false;
    let mut hoisted_fixed = false;
    let mut current = Some(node_id);
    while let Some(id) = current {
        let Some(node) = tree.get_live(id) else { break };
        any_transform |= !frame.is_identity(node);
        if frame.position(node) == PositionValue::Fixed {
            hoisted_fixed = true;
            break;
        }
        if id == tree.body_id {
            break;
        }
        current = crate::RinchDocument::box_tree_parent(&tree.nodes, id);
    }
    // A hoisted fixed box drops its ancestors' transforms but not the body's.
    if hoisted_fixed && let Some(body) = tree.get(tree.body_id) {
        any_transform |= !frame.is_identity(body);
    }

    if !any_transform {
        // Same sum, bottom-up: the offsets do not depend on the direction of
        // travel, only the transform composition does.
        let (mut x, mut y) = (0.0_f64, 0.0_f64);
        let mut current = Some(node_id);
        while let Some(id) = current {
            let Some(node) = tree.get_live(id) else { break };
            let (nx, ny) = painted_origin_step(tree, node, x, y, scale, frame);
            x = nx;
            y = ny;
            if frame.position(node) == PositionValue::Fixed || id == tree.body_id {
                break;
            }
            // The **box** tree (#566): a run's member is positioned by the
            // anonymous box that lays it out, so the box's own offset is part
            // of this sum. Stepping to `parent` here lands every run after the
            // first at its container's origin.
            let up = crate::RinchDocument::box_tree_parent(&tree.nodes, id);
            if let Some(parent) = up.and_then(|pid| tree.get_live(pid)) {
                x -= parent.scroll_offset.0 * scale;
                y -= parent.scroll_offset.1 * scale;
            }
            current = up;
        }
        return (x, y, Affine::IDENTITY);
    }

    // Transformed chain: collect node → root, then walk root → node
    // accumulating offsets and composing affines top-down — the same order
    // paint_node applies them.
    let mut chain: Vec<RawNodeId> = Vec::new();
    let mut current = Some(node_id);
    while let Some(id) = current {
        let Some(node) = tree.get_live(id) else { break };
        chain.push(id);
        if frame.position(node) == PositionValue::Fixed || id == tree.body_id {
            break;
        }
        current = crate::RinchDocument::box_tree_parent(&tree.nodes, id);
    }

    let mut off_x = 0.0_f64;
    let mut off_y = 0.0_f64;
    // Seed with the body's transform for a hoisted fixed box — unless the body
    // *is* that box, in which case the loop below composes it and seeding here
    // would apply it twice.
    let mut transform = if hoisted_fixed && chain.last() != Some(&tree.body_id) {
        body_transform_in(tree, scale, frame)
    } else {
        Affine::IDENTITY
    };
    let (mut x, mut y) = (0.0_f64, 0.0_f64);
    for &id in chain.iter().rev() {
        let Some(node) = tree.get_live(id) else { break };
        let (nx, ny) = painted_origin_step(tree, node, off_x, off_y, scale, frame);
        x = nx;
        y = ny;
        transform = compose_transform_step(node, x, y, scale, transform, frame);
        // Children resolve against this node's scroll-adjusted origin.
        off_x = x - node.scroll_offset.0 * scale;
        off_y = y - node.scroll_offset.1 * scale;
    }
    (x, y, transform)
}

/// The axis-aligned box a node is *painted* in — the desktop answer to
/// `getBoundingClientRect()`.
///
/// This is [`compute_absolute_position_and_transform`] with the node's own size
/// pushed through the composed transform. A rotated box has no axis-aligned
/// answer, so this is its bounding box; for the translate and scale that every
/// real transformed layout uses it is exact, and it is the same approximation
/// the browser makes.
///
/// A flowed inline element (`<span>`, `<a>`), whose layout is a `0x0` ghost,
/// answers the union of its line fragments, as `getBoundingClientRect()`
/// does: `out_of_flow::inline_element_painted_rect` (#2257).
///
/// `scale` is the DPI scale factor the result is expressed in — pass `1.0` to
/// work in layout pixels.
pub fn painted_border_box(tree: &NodeTree, node_id: RawNodeId, scale: f64) -> Rect {
    // A flowed inline element owns no box (its layout is a 0x0 ghost): the
    // union of its line fragments, as `getBoundingClientRect()` answers
    // (#2257, #1779).
    if tree
        .get(node_id)
        .is_some_and(|n| n.is_flowed_inline_element())
        && let Some((x, y, w, h)) =
            crate::out_of_flow::inline_element_painted_rect(tree, node_id, scale)
    {
        return Rect::new(x, y, x + w, y + h);
    }
    let (x, y, transform) = compute_absolute_position_and_transform(tree, node_id, scale);
    let (w, h) = tree.get(node_id).map_or((0.0, 0.0), |node| {
        (
            node.layout.width as f64 * scale,
            node.layout.height as f64 * scale,
        )
    });
    transform.transform_rect_bbox(Rect::new(x, y, x + w, y + h))
}

/// Map a viewport point **into** a node's own painted space, expressed relative
/// to the node's border-box origin.
///
/// The inverse direction of [`painted_border_box`], and the one every
/// screen-point-to-content question needs: which character was clicked, where
/// inside a render surface the pointer is, how far along a scrollbar track a
/// press landed. Subtracting a painted AABB's origin is **not** a substitute —
/// under `transform: scale(2)` a point 40px right of the box's painted left
/// edge is 20px into the box's own space, not 40.
///
/// Returns `None` when the composed transform is not invertible (`scale(0)`, a
/// degenerate matrix): such a subtree paints to zero area, so no screen point
/// corresponds to anything inside it. `hit_test`'s `local_point` takes the same
/// exit for the same reason.
///
/// Also `None` when `node_id` names no live node (a vacant slot or a stale
/// generation, #723).
///
/// `scale` is the DPI scale factor `px`/`py` are expressed in — pass `1.0` to
/// work in layout pixels.
pub fn point_in_painted_box(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    px: f64,
    py: f64,
) -> Option<(f64, f64)> {
    tree.get(node_id)?;
    let (x, y, transform) = position_and_transform_in(tree, node_id, scale, Frame::Current);
    if transform == Affine::IDENTITY {
        return Some((px - x, py - y));
    }
    let det = transform.determinant();
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let p = transform.inverse() * Point::new(px, py);
    if !p.x.is_finite() || !p.y.is_finite() {
        return None;
    }
    Some((p.x - x, p.y - y))
}

/// Map a point given relative to a node's border-box origin, in the node's own
/// painted space, **out** to viewport coordinates.
///
/// The forward direction of [`point_in_painted_box`], for the callers that
/// produce a position inside a box and need to place something at it in window
/// space — the caret, the IME candidate rectangle, a probe point for a
/// subsequent hit test.
///
/// `scale` is the DPI scale factor `lx`/`ly` are expressed in and the result is
/// returned in — pass `1.0` to work in layout pixels.
pub fn point_from_painted_box(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    lx: f64,
    ly: f64,
) -> (f64, f64) {
    let (x, y, transform) = compute_absolute_position_and_transform(tree, node_id, scale);
    let p = transform * Point::new(x + lx, y + ly);
    (p.x, p.y)
}

/// The rect `(x, y, w, h)` in `node_id`'s border box, carried like
/// [`point_from_painted_box`] into window space: the bounding box of its four
/// transformed corners, so a `scale()` stretches it and a `rotate()` or skew
/// gives the box that holds what is painted there (#1136).
pub fn rect_from_painted_box(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    rect: (f64, f64, f64, f64),
) -> (f64, f64, f64, f64) {
    let (x, y, transform) = compute_absolute_position_and_transform(tree, node_id, scale);
    let (lx, ly, w, h) = rect;
    let corners = [(lx, ly), (lx + w, ly), (lx, ly + h), (lx + w, ly + h)]
        .map(|(cx, cy)| transform * Point::new(x + cx, y + cy));
    let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
    let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in corners {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    (x0, y0, x1 - x0, y1 - y0)
}

/// Clear the punching `data-viewport` node `node_id`'s border box (`rect`,
/// rounded by its own `border-radius`) to transparent: the base-layer rule of
/// #1866. Everything painted so far under the box — ancestor backgrounds,
/// earlier siblings, the window base — is erased; what paints after it
/// (the viewport's own border and children, later siblings, popups) draws
/// over the compositor's layer as usual.
///
/// It is drawn where the node is painted, so it goes through the node's own
/// clip chain and transform, and its damage is the node's own painted box.
/// It replaced the holes cut into the backgrounds of *clipping* ancestors
/// (`find_viewport_rects`, #974), which a non-clipping ancestor's background
/// covered, and which were cut at the untransformed rect outside every clip
/// (#1386).
///
/// `composited` is whether the frame is a compositor layer under the UI (a
/// GPU window, an embed host) rather than drawn into the scene right after
/// this (the software window's inline arm), for the transform warning.
#[allow(clippy::too_many_arguments)]
fn clear_viewport_box(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    rect: Rect,
    node_transform: Affine,
    composited: bool,
) {
    #[cfg(debug_assertions)]
    warn_where_the_viewport_cannot_be_the_base(tree, node_id, node, node_transform, composited);
    #[cfg(not(debug_assertions))]
    let _ = (tree, node_id, composited);
    painter.erase(
        Fill::NonZero,
        node_transform,
        &border_radii(node, scale).shape(rect),
    );
}

/// Offer the `GameViewport` `node` (border box `rect`) to the painter as a
/// base layer (#1866) when [`BASE_VIEWPORTS`] names it: true when the painter
/// took it out of the scene. A refusal is recorded for [`take_base_refused`].
#[allow(clippy::too_many_arguments)]
fn offer_base_split(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    rect: Rect,
    radii: BorderRadii,
    node_transform: Affine,
) -> bool {
    let named = node
        .attributes()
        .get("data-viewport")
        .and_then(|name| BASE_VIEWPORTS.with(|v| v.borrow().as_ref()?.get(name).copied()));
    let Some(base) = named.or_else(|| {
        BASES_WITHOUT_GAME
            .with(|b| b.get())
            .then_some(BaseViewport {
                surface_id: BASE_WITHOUT_GAME_IDS + crate::node_slab::slot_of(node_id),
                // No texture: the compositor draws no image, only the clear.
                extents: (1, 1),
                letterbox: false,
            })
    }) else {
        return false;
    };
    let (fw, fh) = base.extents;
    let fit = if base.letterbox {
        crate::computed_style::ObjectFitValue::Contain
    } else {
        crate::computed_style::ObjectFitValue::Fill
    };
    let clear = radii.shape(rect);
    let fitted = (fw > 0 && fh > 0)
        .then(|| image::fit_image(fw as f64, fh as f64, rect, fit, node_transform))
        .flatten();
    let taken = fitted.is_some_and(|(image_transform, clip_to_content)| {
        let (x, y, w, h) = (rect.x0, rect.y0, rect.width(), rect.height());
        painter.split_surface(&painter::SurfaceSplit {
            surface_id: base.surface_id,
            content: rect,
            node_transform,
            inner: (!radii.is_square()).then(|| clear.clone()),
            clip_to_content,
            image_transform,
            extents: base.extents,
            // Composited as the layer path did: texels as they are.
            straight_alpha: false,
            ink: node_transform.transform_rect_bbox(ink_rect(tree, node, x, y, w, h, scale)),
            base: Some(painter::BaseSplit {
                clear,
                black_backdrop: base.letterbox,
            }),
        }) == painter::SplitVerdict::Split
    });
    if !taken {
        BASE_REFUSED.with(|r| r.set(true));
    }
    taken
}

/// Draw the inline frame [`set_viewport_pixels`] holds for the `data-viewport`
/// node `node`, `object-fit: contain` in its border box `rect`, clipped to its
/// own rounded shape when `rounded`. Nothing when the map has no drawable
/// frame for it (the GPU window's `GameViewport`, whose frame is a layer).
fn paint_viewport_frame(
    painter: &mut dyn Painter,
    node: &Node,
    scale: f64,
    rect: Rect,
    rounded: bool,
    node_transform: Affine,
) {
    VIEWPORT_PIXELS.with(|vp| {
        let guard = vp.borrow();
        // `viewport_frame_bytes` re-derives the exact slice length the
        // painter needs, because a buffer longer than `w * h * 4` would be
        // rejected outright.
        let Some((pixels, bytes)) = guard
            .as_ref()
            .and_then(|map| map.get(node.attributes().get("data-viewport")?))
            .and_then(|pixels| Some((pixels, viewport_frame_bytes(pixels)?)))
        else {
            return;
        };
        if rounded {
            painter.push_clip(
                Fill::NonZero,
                node_transform,
                &border_radii(node, scale).shape(rect),
            );
        }
        image::paint_frame_data(
            painter,
            &pixels.data[..bytes],
            &pixels.data,
            pixels.width,
            pixels.height,
            pixels.opaque,
            rect,
            scale,
            crate::computed_style::ObjectFitValue::Contain,
            node_transform,
        );
        if rounded {
            painter.pop_layer();
        }
    });
}

/// What [`warn_where_the_viewport_cannot_be_the_base`] has said on this thread.
#[cfg(debug_assertions)]
#[derive(Default)]
struct ViewportWarnings {
    /// `(viewport name, problem)` pairs already warned about.
    warned: HashSet<(String, &'static str)>,
    /// The messages since the last [`take_viewport_warnings`].
    log: Vec<String>,
}

#[cfg(debug_assertions)]
thread_local! {
    static VIEWPORT_WARNINGS: RefCell<ViewportWarnings> = RefCell::new(ViewportWarnings::default());
}

/// The base-layer warnings (#1866) logged on this thread since the last
/// call, oldest first. Always empty in a release build, which neither looks
/// nor logs. A test hook, not a stable API.
#[doc(hidden)]
pub fn take_viewport_warnings() -> Vec<String> {
    #[cfg(debug_assertions)]
    {
        VIEWPORT_WARNINGS.with(|w| std::mem::take(&mut w.borrow_mut().log))
    }
    #[cfg(not(debug_assertions))]
    {
        Vec::new()
    }
}

/// `div#id.class1.class2`, for naming an element in a warning.
#[cfg(debug_assertions)]
fn describe_element(node: &Node) -> String {
    let mut s = node.tag().unwrap_or("node").to_string();
    if let Some(id) = node.attributes().get("id") {
        s.push('#');
        s.push_str(id);
    }
    if let Some(class) = node.attributes().get("class") {
        for c in class.split_whitespace() {
            s.push('.');
            s.push_str(c);
        }
    }
    s
}

/// The effect `node` paints over its subtree, if any, as `(what, why it
/// breaks the rule)`: `opacity` below 1, `mask-image` and a `filter` that
/// moves pixels (#2719), which paint the subtree as a group composited over
/// what is beneath it, and the colour `filter` functions paint approximates
/// (`brightness`, `grayscale`), which paint an overlay over the box after its
/// content. rinch parses no `mix-blend-mode`.
#[cfg(debug_assertions)]
fn group_effect(node: &Node) -> Option<(String, &'static str)> {
    const GROUP: &str = "which paints its subtree as a group. The viewport clears its box \
                         only inside that group, and the group is then composited over what is \
                         beneath it, so content behind the viewport shows through over the game";
    let cs = &node.computed_style;
    if cs.opacity < 1.0 {
        Some((format!("`opacity: {}`", cs.opacity), GROUP))
    } else if !cs.mask_image.is_empty() {
        Some(("`mask-image`".to_string(), GROUP))
    } else if cs.has_raster_filter() {
        Some((
            "a `filter` with `blur()` or `drop-shadow()`".to_string(),
            "which rinch draws, with its subtree, into an offscreen raster that is then \
             composited over what is beneath it: the viewport is cleared inside the raster \
             only, so content behind the viewport shows through over the game, and a GPU \
             frame inside it is not in the raster",
        ))
    } else if cs.filter_grayscale > 0.0 {
        Some((
            format!("`filter: grayscale({})`", cs.filter_grayscale),
            "which rinch paints as grey laid over the box after its content, so the game is \
             covered by grey (opaque at `grayscale(1)`) rather than shown",
        ))
    } else if cs.filter_brightness != 1.0 {
        Some((
            format!("`filter: brightness({})`", cs.filter_brightness),
            "which rinch paints as black or white laid over the box after its content, so the \
             game is darkened or washed out",
        ))
    } else {
        None
    }
}

/// Debug builds: say once per viewport where #1866's rule cannot hold exactly.
///
/// - **A group effect** on the viewport or an ancestor ([`group_effect`]):
///   the clear erases only the group's own pixels, and the group is then
///   composited *over* what is beneath it, so that shows through.
/// - **A transform other than a translation** on the viewport or an
///   ancestor, when the frame is a compositor layer: the clear turns or
///   scales with the element while the layer is composited axis-aligned at
///   the viewport's box. (A software window draws the frame in the scene,
///   under the same transform, so there it holds.)
#[cfg(debug_assertions)]
fn warn_where_the_viewport_cannot_be_the_base(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    node_transform: Affine,
    composited: bool,
) {
    let name = node.attributes().get("data-viewport").unwrap_or_default();
    let seen = |kind: &'static str| {
        VIEWPORT_WARNINGS.with(|w| w.borrow().warned.contains(&(name.to_string(), kind)))
    };
    let ancestors = || {
        std::iter::successors(Some((node_id, node)), |(_, n)| {
            let p = n.parent?;
            Some((p, tree.get_live(p)?))
        })
    };
    let mut warnings: Vec<(&'static str, String)> = Vec::new();
    if !seen("group")
        && let Some((id, (effect, why))) =
            ancestors().find_map(|(id, n)| Some((id, group_effect(n)?)))
    {
        let who = if id == node_id {
            "the viewport itself has".to_string()
        } else {
            format!(
                "its ancestor `{}` has",
                describe_element(tree.get(id).unwrap_or(node))
            )
        };
        warnings.push((
            "group",
            format!(
                "[rinch] GameViewport \"{name}\": {who} {effect}, {why}. Move the viewport out \
                 of that element, or put the effect on its other children instead (#1866)."
            ),
        ));
    }
    let m = node_transform.as_coeffs();
    let linear = (m[0] - 1.0).abs() > 1e-9
        || m[1].abs() > 1e-9
        || m[2].abs() > 1e-9
        || (m[3] - 1.0).abs() > 1e-9;
    if composited && linear && !seen("transform") {
        let offender = ancestors()
            .map(|(_, n)| n)
            .find(|n| {
                n.has_applied_transform() && {
                    let [a, b, c, d, ..] = n.computed_style.transform.matrix;
                    (a - 1.0).abs() > 1e-9
                        || b.abs() > 1e-9
                        || c.abs() > 1e-9
                        || (d - 1.0).abs() > 1e-9
                }
            })
            .unwrap_or(node);
        warnings.push((
            "transform",
            format!(
                "[rinch] GameViewport \"{name}\": `{}` has a `transform` other than a \
                 translation (a rotation, scale or skew). The viewport's cleared box is \
                 rotated, scaled or skewed with it, but the game's layer is composited \
                 axis-aligned at the viewport's layout size, so the two do not line up. Keep transforms on the viewport and its ancestors to \
                 translations (#1866).",
                describe_element(offender)
            ),
        ));
    }
    for (kind, message) in warnings {
        tracing::warn!("{message}");
        VIEWPORT_WARNINGS.with(|w| {
            let mut w = w.borrow_mut();
            w.warned.insert((name.to_string(), kind));
            w.log.push(message);
        });
    }
}

/// Whether the `data-viewport` node `node`, named `viewport_name`, clears its
/// box for a compositor layer this paint ([`clear_viewport_box`], #1866).
fn viewport_punches(node: &Node, viewport_name: &str) -> bool {
    // If ACTIVE_VIEWPORTS is set, only cut holes for viewports with active frames
    let active = ACTIVE_VIEWPORTS.with(|v| {
        let guard = v.borrow();
        match guard.as_ref() {
            None => true, // No filter set — all viewports get holes (GPU default)
            Some(set) => set.contains(viewport_name),
        }
    });
    // A hole is only worth cutting if something will fill it. A viewport
    // that declares itself not ready — rinch-video before its first decoded
    // frame, or after a `PlaybackState::Error` — keeps its ancestors'
    // backgrounds intact; otherwise a video that never loads is see-through
    // to the desktop on a transparent window (issue #186).
    //
    // The attribute is an opt-OUT: a node that does not carry it punches
    // unconditionally, which is what `GameViewport` wants — the game owns
    // its hole from the first frame and stamps nothing. A node that does
    // carry it must say `"true"` to punch, so a mis-stamped value fails to
    // the safe side (an opaque placeholder, never a see-through window).
    active && viewport_ready(node)
}

/// Whether a `data-viewport` node says its content is there to show: it
/// carries no `data-viewport-ready`, or carries exactly `"true"`.
///
/// One rule for both things a viewport draws. A node that is not ready cuts no
/// hole (#186) and shows no frame (#348), so it paints as the plain element it
/// is, its own `background` included. The shell asks the same question before
/// it hands the GPU compositor a layer.
pub fn viewport_ready(node: &Node) -> bool {
    node.attributes()
        .get("data-viewport-ready")
        .is_none_or(|v| v == "true")
}

/// Add the inline-ink walks' (span, line) visits made on this thread since
/// the last fold — by this paint, and by the damage computed for it — to
/// `tree`'s `inline_span_line_visits` counter.
pub(crate) fn fold_span_line_visits(tree: &NodeTree) {
    tree.perf.add(
        crate::perf::Counter::InlineSpanLineVisits,
        text::take_span_line_visits(),
    );
    tree.perf.add(
        crate::perf::Counter::TextLinesCulled,
        text::take_text_lines_culled(),
    );
}

thread_local! {
    /// Scroll containers whose bars the stacking-context sequence being
    /// painted draws itself, after their last contained entry (#1717): their
    /// own `paint_node` skips them. A stack, since sequences nest; each
    /// sequence pushes its [`crate::stacking::PaintOrder::bars`] and truncates
    /// on the way out.
    static DEFERRED_BARS: RefCell<Vec<RawNodeId>> = const { RefCell::new(Vec::new()) };

    /// A [`paint_subtree`] is running. Its scene is appended at the drag's
    /// offset, which is fractional, so the device pixels
    /// [`PaintOrder::grouped_by_clip`](crate::stacking::PaintOrder::grouped_by_clip)
    /// would judge are not the ones it lands on: clips meeting on a whole pixel
    /// here can share one there. A ghost keeps the true sequence.
    static SNAPSHOT_PAINT: Cell<bool> = const { Cell::new(false) };
    /// The root of the [`paint_subtree`] being painted, if any.
    static SNAPSHOT_ROOT: Cell<Option<RawNodeId>> = const { Cell::new(None) };
}

/// Whether paint skips `node` and its whole subtree as `visibility: hidden`
/// with nothing visible below it (#2137,
/// [`crate::visibility::subtree_shows_nothing`]).
///
/// Every visual paint emits is gated on the visibility of the element it
/// belongs to — a box's background, border, shadows, outline, scrollbars,
/// `filter` overlay, form value, render-surface frame and viewport clear on
/// its own; an IFC's glyphs, decorations and inline boxes on their text node's
/// parent (`TextMask`); an SVG shape on the shape's own — so a subtree with no
/// visible element in it draws nothing. Before this, the walk entered every
/// node of a closed `Drawer` or `Popover` to draw nothing, ran every IFC in it
/// through the text mask, and pushed an empty group layer for each translucent
/// box in it. The stacking collector skips the same subtrees, so nothing in
/// them is hoisted into a sequence to be entered from there either.
///
/// Not while a paint-order watch is on (#1865 S4): it reports each watched
/// node paint starts, so paint and the collector both walk for that paint,
/// and a watched hidden node — in flow or hoisted — is started where it was.
#[inline]
fn skips_hidden_subtree(tree: &NodeTree, node: &Node) -> bool {
    crate::visibility::subtree_shows_nothing(tree, node)
}

/// Whether the sequence being painted draws `node_id`'s bars itself.
fn bars_deferred(node_id: RawNodeId) -> bool {
    DEFERRED_BARS.with(|d| d.borrow().contains(&node_id))
}

/// Marks a [`paint_subtree`] for the length of its paint.
struct SnapshotPaintScope;

impl SnapshotPaintScope {
    fn enter(root: RawNodeId) -> Self {
        SNAPSHOT_PAINT.set(true);
        SNAPSHOT_ROOT.set(Some(root));
        PAINTED_HIGHLIGHTS.with(|h| h.borrow_mut().clear());
        Self
    }
}

impl Drop for SnapshotPaintScope {
    fn drop(&mut self) {
        SNAPSHOT_PAINT.set(false);
        SNAPSHOT_ROOT.set(None);
    }
}

/// Whether the entry of `span`, a relative inline element, is painted by
/// the paint under way (#2819): always in a document paint; in a
/// [`paint_subtree`] only when the stacking context whose sequence holds it
/// is the snapshot's root or inside it. A drag ghost of a plain box holding
/// such a span has no sequence to draw it, so its IFC root draws it.
pub(super) fn layered_entry_is_painted(tree: &NodeTree, span: &Node) -> bool {
    let Some(snapshot) = SNAPSHOT_ROOT.get() else {
        return true;
    };
    let mut cur = span.parent;
    while let Some(id) = cur {
        let Some(n) = tree.get_live(id) else {
            return true;
        };
        if id == snapshot {
            return id == tree.body_id || n.creates_stacking_context();
        }
        if id == tree.body_id || n.creates_stacking_context() {
            return true;
        }
        cur = n.parent;
    }
    true
}

/// Pushes a sequence's deferred scrollers and takes them back off on drop.
struct DeferredBarsScope(usize);

impl DeferredBarsScope {
    fn enter(bars: &[crate::stacking::DeferredBars]) -> Self {
        DEFERRED_BARS.with(|d| {
            let mut d = d.borrow_mut();
            let len = d.len();
            d.extend(bars.iter().map(|b| b.node_id));
            Self(len)
        })
    }
}

impl Drop for DeferredBarsScope {
    fn drop(&mut self) {
        DEFERRED_BARS.with(|d| d.borrow_mut().truncate(self.0));
    }
}

/// Draw `node_id`'s overlay scrollbars, its border box at device-space
/// `(x, y)` under `transform`.
///
/// Both axes, from one set of metrics (#178): thickness 6, margin 2, minimum
/// thumb 20, 40% black, fully rounded — the numbers the vertical bar has
/// always used, so the two read as one feature.
///
/// The geometry itself lives in `paint::scrollbar`, shared with the desktop
/// input path, because the two used to derive it separately and had drifted
/// apart (#400): a drag did not move the thumb the distance the pointer
/// moved. Anything about *where* a bar is belongs there; what is left here is
/// how it is drawn.
///
/// Called from the container's own `paint_node`, or — when the container's
/// positioned descendants are hoisted past it — from the stacking-context
/// sequence after the last of them (#1717).
fn paint_scrollbars(
    tree: &NodeTree,
    node_id: RawNodeId,
    painter: &mut dyn Painter,
    scale: f64,
    x: f64,
    y: f64,
    node_transform: Affine,
) {
    let Some(node) = tree.get(node_id) else {
        return;
    };
    let w = node.layout.width as f64 * scale;
    let h = node.layout.height as f64 * scale;
    let bars = scrollbar::scrollbars(tree, node_id, scale);
    let thickness = bars.thickness;
    let margin = bars.margin;

    // The thumb's colour follows `scrollbar-color` (or
    // `--rinch-scrollbar-color`), or the container's own palette when that
    // says `auto` (#416, #3512). `scrollbar-width: none` reaches here as
    // "no bars", so nothing below runs for it.
    let mut fill_rounded = |rect: Rect, colour: AlphaColor<Srgb>| {
        let shape = RoundedRect::from_rect(rect, thickness * 0.5);
        painter.fill(
            Fill::NonZero,
            node_transform,
            &Brush::Solid(colour),
            &shape.into(),
        );
    };

    if let Some(track) = bars.vertical {
        let scrollbar_x = x + w - thickness - margin;
        // A track is only painted when asked for: rinch's bar is an
        // overlay, and a track under it would change the look of
        // every existing app.
        if let Some(track_color) = bars.track_color {
            fill_rounded(
                Rect::new(
                    scrollbar_x,
                    y + track.track_start,
                    scrollbar_x + thickness,
                    y + track.track_start + track.track_len,
                ),
                track_color,
            );
        }
        let thumb_y = y + track.thumb_start(node.scroll_offset.1 * scale);
        fill_rounded(
            Rect::new(
                scrollbar_x,
                thumb_y,
                scrollbar_x + thickness,
                thumb_y + track.thumb_len,
            ),
            bars.thumb_color,
        );
    }

    if let Some(track) = bars.horizontal {
        let scrollbar_y = y + h - thickness - margin;
        if let Some(track_color) = bars.track_color {
            fill_rounded(
                Rect::new(
                    x + track.track_start,
                    scrollbar_y,
                    x + track.track_start + track.track_len,
                    scrollbar_y + thickness,
                ),
                track_color,
            );
        }
        let thumb_x = x + track.thumb_start(node.scroll_offset.0 * scale);
        fill_rounded(
            Rect::new(
                thumb_x,
                scrollbar_y,
                thumb_x + track.thumb_len,
                scrollbar_y + thickness,
            ),
            bars.thumb_color,
        );
    }
}

/// Paint one entry of a stacking-context sequence: switch the clip chain to
/// the entry's, lift the clips a `position: fixed` entry escapes, cull, and
/// descend.
#[allow(clippy::too_many_arguments)]
fn paint_sequence_entry(
    tree: &NodeTree,
    root: RawNodeId,
    order: &crate::stacking::PaintOrder,
    entry: &crate::stacking::PaintEntry,
    open: &mut ClipSpan,
    painter: &mut dyn Painter,
    scale: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    node_transform: Affine,
    phase: Phase,
) {
    let child = tree.get(entry.node_id);
    if let Some(child) = child
        && drawn_by_its_ifc(tree, child)
    {
        // A `position: relative` inline element, or a static one that is a
        // stacking context (#2869), is drawn here, in its place
        // among the positioned boxes, not with its IFC's lines (#2819).
        if paints_in_own_entry(child) {
            switch_clip_chain(order, entry.clips, open, painter, node_transform);
            paint_layered_span(
                tree,
                entry.node_id,
                painter,
                scale,
                entry.offset_x,
                entry.offset_y,
                font_cx,
                layout_cx,
                node_transform,
            );
        }
        return;
    }
    // A highlight is drawn with the content it highlights (#2666).
    if let Some(child) = child
        && hold_highlight(tree, root, entry, child, scale, node_transform)
    {
        return;
    }
    // An entry whose subtree provably draws nothing (a closed menu sized to
    // nothing) is skipped before its clip chain is switched to. The cull below
    // can only be asked once the chain is open, and a fixed entry's chain is
    // empty: switching to it closed every clip the entries around it share,
    // and the next entry opened them all again. The walk is clip-independent
    // and capped (`MAX_VISITS`): an entry that paints nothing paints nothing
    // under any clip. In Pimble at 4K this is 58K of a 523K-tile frame.
    // Asked only when the switch would close a clip that is open: an entry
    // under the same chain costs nothing to enter, and the walk is not free
    // over a long paragraph.
    if let Some(child) = child
        && entry.clips != *open
        && {
            let open_chain = order.clips_for_span(*open);
            shared_clip_prefix(open_chain, order.clips_for_span(entry.clips)) < open_chain.len()
        }
        && layer_bounds::paints_nothing_at_all(
            tree,
            entry.node_id,
            scale,
            entry.offset_x + child.layout.x as f64 * scale,
            entry.offset_y + child.layout.y as f64 * scale,
        )
    {
        return;
    }
    switch_clip_chain(order, entry.clips, open, painter, node_transform);

    // A `position: fixed` entry is hoisted no further than this root
    // (#545), but its containing block is the viewport, not this root: no clip
    // between the two applies to it — neither the bracket `paint_node` opened
    // around this sequence (#545) nor the chains and brackets of every
    // stacking context this root was itself hoisted through (#549). Take them
    // all off the painter for the length of the entry and put the very same
    // layers back after it ([`LiftedClips`]); what stays is everything open
    // when paint entered a box that *does* contain a fixed descendant
    // ([`FIXED_FLOOR`]). And paint it under the body's transform, which is the
    // space its `layout` coordinates and
    // `compute_absolute_position_and_transform` both already use.
    //
    // `open` is necessarily `EMPTY` here — a fixed entry's own chain is
    // empty (`Collector::span`), so the switch above has just popped
    // whatever the previous entry left open.
    // One whose containing block is a transformed ancestor (`box_position`
    // reads `absolute`, #1372) is painted in this root's bracket and
    // transform, as an absolute entry is.
    let escapes_root = child.is_some_and(|c| c.box_position() == PositionValue::Fixed);
    let (entry_transform, lifted) = if escapes_root {
        debug_assert!(
            open.is_empty(),
            "a fixed entry's clip chain is empty, so nothing may be open over the root's bracket"
        );
        let body_transform = body_paint_transform(tree, scale);
        // Culled before the lift, which on a painter that pops the clips it
        // lifts (Vello's route) re-pushes every one, and which cost a closed
        // `Popover` (`opacity: 0`) under a few rounded scrollers a quarter of
        // the frame on the software painter before it lifted in place
        // (#2057's review). The cull ignores the clips the lift would take
        // off, which is the side it may err on.
        if child.is_some_and(fixed_box_draws_nothing)
            || fixed_entry_is_outside(tree, entry, scale, body_transform)
        {
            return;
        }
        (body_transform, Some(LiftedClips::lift(painter)))
    } else if let Some(cb) = child
        .and_then(|c| absolute_containing_block_above(tree, root, c))
        .filter(|_| !absolute_lift_would_trap_a_fixed_box(tree, painter, entry.node_id))
    {
        // An absolute entry whose containing block is above this root
        // escapes the clips between the two (#2815): this root's bracket and
        // the chains it was hoisted past, as far down as its containing
        // block's descendants' clips go. Lifted before the cull below, which
        // then reads what the entry paints under.
        (
            node_transform,
            LiftedClips::lift_absolute(painter, tree, cb),
        )
    } else {
        (node_transform, None)
    };

    // Asked here, after the entry's chain is pushed (and an absolute
    // entry's escaped clips lifted), so the cull it reads is the one the
    // entry would paint under (#910). A lifted fixed entry is never asked —
    // the helper answers `false` for one. A stacking-context entry is
    // (#1719): a list whose rows are stacking contexts entered every row to
    // cull it on arrival.
    if !escapes_root
        && paints_nothing_without_visit(
            tree,
            entry.node_id,
            scale,
            entry.offset_x,
            entry.offset_y,
            entry_transform,
        )
    {
        if let Some(lifted) = lifted {
            lifted.restore(painter);
        }
        return;
    }

    phases::request(phase);
    paint_node(
        tree,
        entry.node_id,
        painter,
        scale,
        entry.offset_x,
        entry.offset_y,
        font_cx,
        layout_cx,
        entry_transform,
    );

    if let Some(lifted) = lifted {
        lifted.restore(painter);
    }
}

/// Paint `span_id`, a `position: relative` inline element or a static one
/// that is a stacking context ([`paints_in_own_entry`], #2869), as its entry
/// of a stacking sequence (#2819), through its `filter` when it has one:
/// its IFC root's backgrounds, borders, text, decorations and atomic inlines
/// that belong to it ([`InlineScope::Span`]), then, when it is a stacking
/// context itself (a `z-index`, an `opacity`), the entries of its own
/// sequence — the layered spans inside it.
///
/// `offset_x`/`offset_y` is the entry's: the span's parent's origin, which is
/// the IFC root's scrolled border-box origin, since a flowed inline element's
/// `layout` is zeroed and the walk from the root to it adds nothing else.
#[allow(clippy::too_many_arguments)]
fn paint_layered_span(
    tree: &NodeTree,
    span_id: RawNodeId,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    transform: Affine,
) {
    let Some(span) = tree.get(span_id) else {
        return;
    };
    let Some(root_id) = span.ifc_root else {
        return;
    };
    drawn_text::ensure_drawn_somewhere(tree, root_id);
    let Some(root) = tree.get_live(root_id) else {
        return;
    };
    let Some(inline_layout) = root.text_layout.as_ref() else {
        return;
    };
    if span.computed_style.opacity <= 0.0 || skips_hidden_subtree(tree, span) {
        return;
    }
    let (off_x, off_y) = ifc_root_content_origin(root);
    let content_x = offset_x + off_x as f64 * scale;
    let content_y = offset_y + off_y as f64 * scale;
    // A `filter` (#2869): all of the span, every line's fragment, drawn
    // through one offscreen raster the list is applied to, which paints the
    // span again through here.
    #[cfg(feature = "filter-raster")]
    if !span.computed_style.filter.is_empty()
        && !span.computed_style.filter.iter().all(|f| f.is_identity())
        && !filter::is_filtering(span_id)
        && let Some(extent) = text::layered_span_extent(
            |id| tree.get(id),
            inline_layout,
            span_id,
            span.computed_style.font_size as f64,
            scale,
            tree.paint_features.inline_outlines,
        )
    {
        filter::paint_filtered_span(
            tree,
            span_id,
            &span.computed_style.filter,
            span.computed_style.opacity,
            painter,
            scale,
            transform,
            extent + peniko::kurbo::Vec2::new(content_x, content_y),
            &mut |p| {
                paint_layered_span(
                    tree, span_id, p, scale, offset_x, offset_y, font_cx, layout_cx, transform,
                )
            },
        );
        return;
    }
    // `opacity` makes the span a stacking context, composited as one group.
    // Its extent is its lines', which no box records: the layer is unbounded,
    // as a box whose extent is unknown gets.
    let opacity = filter::own_opacity(span_id, span.computed_style.opacity);
    let group = (opacity < 1.0).then(|| {
        GroupLayer::push(
            tree,
            span_id,
            span,
            painter,
            opacity,
            transform,
            &PaintShape::from(layer_bounds::UNBOUNDED),
        )
    });
    let root_hidden = matches!(
        root.computed_style.visibility,
        VisibilityValue::Hidden | VisibilityValue::Collapse
    );
    // The root drew its highlights (the read-only selection, the editor's
    // held boxes) before this entry, so the span's background now covers
    // them: drawn again over it, clipped to it, and under the span's text,
    // as Chrome draws a selection over a relative span's background.
    let mut under_text = |painter: &mut dyn Painter,
                          font_cx: &mut parley::FontContext,
                          layout_cx: &mut parley::LayoutContext<Brush>| {
        let Some(path) = layered_background_path(tree, inline_layout, scale, root.id, span_id)
        else {
            return;
        };
        let replay: Vec<HeldHighlight> = PAINTED_HIGHLIGHTS.with(|h| {
            h.borrow()
                .iter()
                .filter(|e| e.owner == root.id)
                .copied()
                .collect()
        });
        let selected = !root_hidden && !read_only_selection(root).is_empty();
        if replay.is_empty() && !selected {
            return;
        }
        let clip_transform = transform * Affine::translate((content_x, content_y));
        painter.push_clip(Fill::NonZero, clip_transform, &PaintShape::BezPath(path));
        if selected {
            paint_text_selection_highlight(root, painter, scale, content_x, content_y, transform);
        }
        for e in replay {
            paint_node(
                tree,
                e.overlay,
                painter,
                e.scale,
                e.offset_x,
                e.offset_y,
                font_cx,
                layout_cx,
                e.transform,
            );
        }
        painter.pop_layer();
    };
    paint_inline_layout(
        tree,
        painter,
        scale,
        content_x,
        content_y,
        inline_layout,
        font_cx,
        layout_cx,
        root.computed_style.text_shadow.as_slice(),
        transform,
        root,
        root_hidden,
        Some(&mut under_text),
        Some(span_id),
    );
    if span.creates_stacking_context() {
        paint_children_with_stacking(
            tree, span_id, painter, scale, offset_x, offset_y, font_cx, layout_cx, transform,
        );
    }
    if let Some(group) = group {
        group.pop(painter);
    }
}

/// A highlight box held back from its place in a stacking sequence until the
/// box whose content it highlights is painted (#2666,
/// [`rinch_core::dom::DomContent::set_highlight_owner`]): what
/// [`paint_sequence_entry`] would have drawn it with.
#[derive(Clone, Copy)]
struct HeldHighlight {
    /// The stacking context whose sequence it was held from, which paints it
    /// at the end of that sequence if its owner never took it.
    root: RawNodeId,
    owner: RawNodeId,
    overlay: RawNodeId,
    offset_x: f64,
    offset_y: f64,
    scale: f64,
    transform: Affine,
}

thread_local! {
    /// The highlights held by the sequences being painted, in the order they
    /// were met. Almost always empty: one entry per editor selection rect.
    static HELD_HIGHLIGHTS: RefCell<Vec<HeldHighlight>> = const { RefCell::new(Vec::new()) };
    /// The highlights painted this frame, kept so that a relative inline
    /// element's entry, painted after its IFC root, draws them again over its
    /// own background (#2819). Cleared with [`HELD_HIGHLIGHTS`].
    static PAINTED_HIGHLIGHTS: RefCell<Vec<HeldHighlight>> = const { RefCell::new(Vec::new()) };
}

/// Hold `child`, an entry of `root`'s sequence, for its highlight owner to
/// paint, if it has one that will: a live node the editor has not collapsed
/// (a collapsed block draws nothing, #2624). A `position: fixed` box is
/// painted in its place. `true` when held.
///
/// The owner is an id stored from outside the walk, so it is looked up with
/// its generation checked: an owner freed since (a block an edit replaced)
/// names nothing, and the box is painted in its place, never held for
/// whichever node took the slot (review of #2670).
fn hold_highlight(
    tree: &NodeTree,
    root: RawNodeId,
    entry: &crate::stacking::PaintEntry,
    child: &Node,
    scale: f64,
    transform: Affine,
) -> bool {
    let Some(owner) = child.highlight_owner() else {
        return false;
    };
    if child.box_position() == PositionValue::Fixed
        || tree.get(owner).is_none_or(|o| o.estimated_height.is_some())
    {
        return false;
    }
    HELD_HIGHLIGHTS.with(|h| {
        h.borrow_mut().push(HeldHighlight {
            root,
            owner,
            overlay: entry.node_id,
            offset_x: entry.offset_x,
            offset_y: entry.offset_y,
            scale,
            transform,
        })
    });
    true
}

/// Paint the highlights held for `pick`, taken out of the list first (paint
/// is reentrant: a highlight's own paint walks its subtree).
fn paint_held(
    tree: &NodeTree,
    pick: impl Fn(&HeldHighlight) -> bool,
    painter: &mut dyn Painter,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    let taken: Vec<HeldHighlight> = HELD_HIGHLIGHTS.with(|h| {
        let mut held = h.borrow_mut();
        if held.is_empty() {
            return Vec::new();
        }
        let mut taken = Vec::new();
        held.retain_mut(|e| {
            if pick(e) {
                taken.push(*e);
                false
            } else {
                true
            }
        });
        taken
    });
    if !taken.is_empty() {
        PAINTED_HIGHLIGHTS.with(|p| p.borrow_mut().extend_from_slice(&taken));
    }
    for e in taken {
        paint_node(
            tree,
            e.overlay,
            painter,
            e.scale,
            e.offset_x,
            e.offset_y,
            font_cx,
            layout_cx,
            e.transform,
        );
    }
}

/// Paint the highlights held for `owner`'s content: called after its
/// backgrounds (an IFC root's inline ones too) and before its text.
pub(super) fn paint_held_highlights(
    tree: &NodeTree,
    owner: RawNodeId,
    painter: &mut dyn Painter,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    paint_held(tree, |e| e.owner == owner, painter, font_cx, layout_cx);
}

/// Paint what `root`'s sequence held and no owner painted (an owner culled,
/// or painted before the highlight was met): at the end of the sequence.
fn flush_held_highlights(
    tree: &NodeTree,
    root: RawNodeId,
    painter: &mut dyn Painter,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    paint_held(tree, |e| e.root == root, painter, font_cx, layout_cx);
}

/// Whether nothing a `position: fixed` entry paints reaches the dirty region
/// or the render target: [`paints_nothing_without_visit`] for the one entry
/// it answers `false` for, asked before [`LiftedClips::lift`] and so against
/// the region alone — not the clips the lift is about to pop, which the
/// fixed box escapes.
fn fixed_entry_is_outside(
    tree: &NodeTree,
    entry: &crate::stacking::PaintEntry,
    scale: f64,
    body_transform: Affine,
) -> bool {
    let Some(node) = tree.get(entry.node_id) else {
        return false;
    };
    let x = entry.offset_x + node.layout.x as f64 * scale;
    let y = entry.offset_y + node.layout.y as f64 * scale;
    let node_transform = compose_node_transform(node, x, y, scale, body_transform);
    subtree_is_entirely_outside(tree, entry.node_id, scale, x, y, node_transform, |r| {
        intersects_dirty_region_unclipped(r.x0, r.y0, r.width(), r.height())
    })
}

/// Make `span` the clip chain open on `painter`, `open` being the one open now.
///
/// Keep the outer clips the two chains share open and change only what
/// differs. Popping and pushing the whole chain for every entry pushed
/// hundreds of window-sized clip layers a frame in an app with many positioned
/// boxes under a few full-size clipping ancestors, which overflowed vello's
/// tile buffer: the frame was dropped, and a transparent window went blank as
/// soon as a resize made a fresh texture.
fn switch_clip_chain(
    order: &crate::stacking::PaintOrder,
    span: ClipSpan,
    open: &mut ClipSpan,
    painter: &mut dyn Painter,
    node_transform: Affine,
) {
    if span == *open {
        return;
    }
    let open_chain = order.clips_for_span(*open);
    let new_chain = order.clips_for_span(span);
    let shared = shared_clip_prefix(open_chain, new_chain);
    for _ in shared..open_chain.len() {
        painter.pop_layer();
    }
    *open = span;
    for clip in &new_chain[shared..] {
        let shape: PaintShape = clip.radii.shape(clip.rect);
        push_box_clip(painter, clip.owner, node_transform, &shape);
    }
}

/// Whether a `0x0` box's clip hides everything [`paint_node`] would draw
/// under it (#1696): the box clips on both axes (a zero-area clip), and no
/// descendant painted in its walk escapes that clip.
///
/// Only a stacking context paints positioned descendants in its own walk; any
/// other box's are hoisted to an outer sequence and painted there (clipped by
/// this box through their clip chain when it contains them). Inside a stacking
/// context a `position: fixed` descendant escapes the clip (#545), and an
/// absolute one does when this box is not its containing block.
fn zero_clip_hides_subtree(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    if node.clip_axes() != (true, true) {
        return false;
    }
    if !node.creates_stacking_context() {
        return true;
    }
    if node.establishes_abs_containing_block() {
        !subtree_has_fixed(tree, node_id)
    } else {
        !subtree_has_escaping_absolute(tree, node_id)
    }
}

/// Whether anything under `node_id` that is rendered is `position: fixed`.
fn subtree_has_fixed(tree: &NodeTree, node_id: RawNodeId) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    node.children.iter().any(|&c| {
        tree.get_live(c).is_some_and(|child| {
            child.computed_style.display != DisplayValue::None
                && (child.box_position() == PositionValue::Fixed || subtree_has_fixed(tree, c))
        })
    })
}

/// Whether a box laid out `0x0` has descendants [`paint_node`] must walk
/// (#1696): an element with children whose own arm would paint them. The
/// arms that draw an element's content themselves and never visit its
/// children — an `<svg>` (its shapes are drawn by `paint_svg`; an HTML child
/// of one is not rendered) and an `<img>` (a replaced element) — are left out,
/// as is a node with no children, which has nothing to paint at zero area. A
/// `data-render-surface` is walked: without a frame its arm paints it as an
/// ordinary element, children included, and a `0x0` surface draws no frame.
fn zero_box_paints_children(node: &Node) -> bool {
    !node.children.is_empty()
        && matches!(&node.kind, NodeKind::Element(el) if el.tag != "svg" && el.tag != "img")
}

/// Whether the ordinary (non-stacking-context) box `node_id`, entered at
/// `offset` under `parent_transform`, would paint nothing at all — decided
/// without a [`paint_node`] visit (#910).
///
/// This is [`paint_node`]'s own cull, asked one level up: a box outside every
/// cull ([`intersects_dirty_region`]) draws nothing of its own, and a box that
/// clips then returns, while one that does not recurses into its box-tree
/// children, skipping those its IFC draws and those painted at a stacking root.
/// So the answer is `true` exactly when paint would have walked the subtree and
/// drawn nothing: the box clips, or every child it would descend into is itself
/// such a subtree. A stacking context outside the cull is answered by the
/// walk [`paint_node`] would make, [`subtree_is_entirely_outside`] (#1719). What
/// it asks nothing about, it answers `false` for, and [`paint_node`] decides as
/// it always has — `position: fixed` or `sticky`, `display: contents`, a box
/// degenerate in either axis.
///
/// The point is the count, not the test: a 500-row scroller showing 20 rows
/// used to enter `paint_node` for every row, each to be culled on arrival. The
/// loop still meets each row; it no longer composes a transform, walks a
/// sticky chain or reads a dozen style fields to dismiss it.
#[allow(clippy::too_many_arguments)]
fn paints_nothing_within(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    parent_transform: Affine,
    budget: &mut u32,
) -> bool {
    // Bounded on purpose; past it, visit and let paint decide. Every level
    // that *is* visited asks this again of its own children, so a subtree
    // outside the cull whose content reaches back in late in DOM order is
    // re-walked once per level of nesting above it. A depth cap of 32 let that
    // grow with the nesting: 2000 `column-reverse` rows under 30 overflowing
    // wrappers painted in 0.30 ms against 0.13 ms with no cull (review of
    // #957, release, best of 5). A cap of 3 bounded it, and defeated the cull
    // for every row deeper than that — a `Tree` row is `li > content > chevron
    // > svg > path`, so each one scrolled out of view was entered, and each
    // open folder around it (#1719). The bound is a count of nodes instead
    // ([`PAINTS_NOTHING_BUDGET`] per question, shared by the whole recursion):
    // a row prunes whole whatever its depth, and an open folder whose subtree
    // is larger than the budget is entered, to ask the same of its rows.
    if *budget == 0 {
        return false;
    }
    *budget -= 1;
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    let cs = &node.computed_style;
    if cs.display == DisplayValue::None {
        return true;
    }
    // A hidden subtree with nothing visible in it draws nothing anywhere,
    // whatever is positioned in it (#2137).
    if skips_hidden_subtree(tree, node) {
        return true;
    }
    // A collapsed block of a virtualized editor (`estimated_height`) is
    // painted by nothing: `paint_node` returns on it before drawing anything
    // or entering its children, so it is answered here, not visited — a long
    // document's collapsed blocks were each entered once per frame.
    if node.estimated_height.is_some() {
        return true;
    }
    if matches!(
        node.box_position(),
        PositionValue::Fixed | PositionValue::Sticky
    ) {
        return false;
    }
    // A `filter` that moves pixels spreads its whole subtree's ink, which
    // nothing here measures: [`paint_node`]'s raster decides (#2719).
    if !cs.filter.is_empty() && cs.has_raster_filter() {
        return false;
    }
    let layout = &node.layout;
    if layout.width == 0.0 || layout.height == 0.0 {
        return zero_box_paints_nothing_within(
            tree,
            node_id,
            node,
            scale,
            offset_x,
            offset_y,
            parent_transform,
            budget,
        );
    }
    let x = offset_x + layout.x as f64 * scale;
    let y = offset_y + layout.y as f64 * scale;
    let w = layout.width as f64 * scale;
    let h = layout.height as f64 * scale;
    let node_transform = compose_node_transform(node, x, y, scale, parent_transform);
    let ink = ink_rect(tree, node, x, y, w, h, scale);
    let inside = if node_transform == Affine::IDENTITY {
        intersects_dirty_region(ink.x0, ink.y0, ink.width(), ink.height())
    } else {
        let bbox = node_transform.transform_rect_bbox(ink);
        intersects_dirty_region(bbox.x0, bbox.y0, bbox.width(), bbox.height())
    };
    if inside {
        return false;
    }
    // A stacking context outside every cull is [`paint_node`]'s own prune,
    // asked one level up (#1719): with no children it draws nothing, and with
    // some it draws nothing exactly when [`subtree_is_entirely_outside`] says
    // so — the walk that knows what escapes it (a hoisted `position: fixed`
    // descendant, an absolute past a clip). The same call, on the same cull,
    // so the answer is the one the visit would have reached; what it saves is
    // the visit. A list whose rows are stacking contexts (`position:
    // relative; z-index: 0`) entered every row, on screen or not.
    if node.creates_stacking_context() {
        return node.children.is_empty()
            || subtree_is_entirely_outside(tree, node_id, scale, x, y, node_transform, |r| {
                intersects_dirty_region(r.x0, r.y0, r.width(), r.height())
            });
    }
    // Both axes, not `clips_overflow()`'s OR (#535): a box open on one axis
    // lets a child paint past it on exactly that axis, so a box clipping only
    // one cannot be assumed to confine its children the way a fully clipping
    // one can — fall through to the recursive check instead of this shortcut.
    // `clip_axes()` (not the two single-axis predicates) is the shared guard
    // run once instead of twice.
    let (clip_x, clip_y) = node.clip_axes();
    if clip_x && clip_y {
        return true;
    }
    let child_x = x - node.scroll_offset.0 * scale;
    let child_y = y - node.scroll_offset.1 * scale;
    crate::RinchDocument::box_tree_children(&tree.nodes, node_id)
        .iter()
        .all(|&child_id| {
            let Some(child) = tree.get_live(child_id) else {
                return true;
            };
            paints_at_stacking_root(child)
                || drawn_by_its_ifc(tree, child)
                || paints_nothing_within(
                    tree,
                    child_id,
                    scale,
                    child_x,
                    child_y,
                    node_transform,
                    budget,
                )
        })
}

/// Nodes [`paints_nothing_without_visit`] may look at to answer one question
/// before it gives up and lets [`paint_node`] decide (#1719).
///
/// The budget is per question, and a level that is visited asks again of its
/// children, so a single-child chain of depth D outside the cull costs about
/// (D − 128) × 128 rect tests where the old depth cap of 3 cost about D × 4.
/// Measured (review of #1720, release, full frame): an 800-deep chain outside
/// a 300px clip painted in 3.9 ms against 1.3 ms with the depth cap, while its
/// visit count fell (800 → 676). Bounded, and only that pathological shape
/// pays it; a list's rows and a tree's folders are a few dozen nodes each.
const PAINTS_NOTHING_BUDGET: u32 = 128;

/// See [`paints_nothing_within`]; this is it with a fresh budget of
/// [`PAINTS_NOTHING_BUDGET`] nodes.
fn paints_nothing_without_visit(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    parent_transform: Affine,
) -> bool {
    let mut budget = PAINTS_NOTHING_BUDGET;
    paints_nothing_within(
        tree,
        node_id,
        scale,
        offset_x,
        offset_y,
        parent_transform,
        &mut budget,
    )
}

/// [`paints_nothing_within`] for a box with no area, mirroring
/// [`paint_node`]'s zero-size arm (#1719).
///
/// A `display: contents` element generates no box: paint walks its children
/// in the parent's space under the parent's transform, so it paints nothing
/// exactly when none of them does. `rsx!` wraps every `for`, `if` and reactive
/// text in one, and answering `false` for it made every row holding one — and
/// every ancestor of that row — be entered, on screen or not.
///
/// Any other box degenerate in both axes with nothing to walk (an empty
/// element, an `<svg>`'s shapes, which its own arm draws) returns from
/// [`paint_node`] having drawn nothing, so it answers `true`: an icon's `0x0`
/// `<path>` defeated the cull for the row around it. A box degenerate in one
/// axis, or one whose children paint outside it (#142, #1696), is entered.
#[allow(clippy::too_many_arguments)]
fn zero_box_paints_nothing_within(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    parent_transform: Affine,
    budget: &mut u32,
) -> bool {
    if node.computed_style.display == DisplayValue::Contents {
        return crate::RinchDocument::box_tree_children(&tree.nodes, node_id)
            .iter()
            .all(|&child_id| {
                let Some(child) = tree.get_live(child_id) else {
                    return true;
                };
                paints_at_stacking_root(child)
                    || drawn_by_its_ifc(tree, child)
                    || paints_nothing_within(
                        tree,
                        child_id,
                        scale,
                        offset_x,
                        offset_y,
                        parent_transform,
                        budget,
                    )
            });
    }
    let layout = &node.layout;
    !((layout.width == 0.0) != (layout.height == 0.0) || zero_box_paints_children(node))
}

/// A `position: sticky` box's painted `y`: kept at least its `top` below
/// the nearest scroll container's scrolled top. Any other box's `y`.
fn sticky_y(tree: &NodeTree, node: &Node, y: f64, offset_y: f64, scale: f64) -> f64 {
    if node.computed_style.position != PositionValue::Sticky {
        return y;
    }
    // Find the nearest scroll ancestor's scroll offset
    let mut scroll_y = 0.0_f64;
    let mut ancestor_id = node.parent;
    while let Some(aid) = ancestor_id {
        if let Some(ancestor) = tree.get(aid) {
            let ov = ancestor.computed_style.overflow_y;
            // A `display: contents` ancestor is no scroll container (#1038).
            if ancestor.computed_style.display != DisplayValue::Contents
                && matches!(
                    ov,
                    OverflowValue::Auto | OverflowValue::Scroll | OverflowValue::Hidden
                )
            {
                scroll_y = ancestor.scroll_offset.1 * scale;
                break;
            }
            ancestor_id = ancestor.parent;
        } else {
            break;
        }
    }

    // Apply sticky top constraint: element should not scroll above `top` offset from container
    let sticky_top = node.computed_style.top.to_px() as f64 * scale;
    y.max(offset_y + scroll_y + sticky_top)
}

/// Paint a node and its subtree, under its `mask-image` when it has one
/// (#1798, #2099): the subtree is drawn into a layer, clipped to the border
/// box (`mask-clip: border-box`), and a `destination-in` layer holding the
/// mask's layers (gradients and images, each sized, positioned and tiled by
/// its `mask-size`/`-position`/`-repeat`/`-origin`, added together) keeps it
/// only where the mask is opaque. A masked box is a
/// stacking context, so everything it paints — hoisted descendants included —
/// is inside the layer.
#[allow(clippy::too_many_arguments)]
fn paint_node(
    tree: &NodeTree,
    node_id: RawNodeId,
    painter: &mut dyn Painter,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    parent_transform: Affine,
) {
    // The Appendix E phase this box is drawn in: the one its run asked for,
    // or the whole box (#2276, [`phases`]). Taken before any return, so a
    // request never outlives the call it was made for.
    let _phase = phases::enter();
    let Some(node) = tree.get(node_id) else {
        return;
    };
    // A backdrop being painted stops at its element (#2719).
    if tree.paint_features.backdrop_filters && backdrop::stop_here(node_id) {
        return;
    }
    // Paint's own callers ask this one level up, without a visit
    // ([`paints_nothing_within`]); this catches the ones that enter a node
    // directly (the body, a lifted `position: fixed` entry, an IFC's atomic
    // inline, a snapshot).
    if skips_hidden_subtree(tree, node) {
        tree.perf.bump(crate::perf::Counter::PaintNodesVisited);
        return;
    }
    // A `filter` that moves pixels (#2719): the box and its stacking context
    // through an offscreen raster, which paints it again through here.
    // A backdrop root, while there is a `backdrop-filter` anywhere: a
    // backdrop inside it is painted again from here (#2719).
    let _backdrop_root = (tree.paint_features.backdrop_filters
        && node.computed_style.display != DisplayValue::Contents
        && backdrop::is_root(node))
    .then(|| backdrop::RootGuard::push(node_id, offset_x, offset_y, parent_transform));
    #[cfg(feature = "filter-raster")]
    if !node.computed_style.filter.is_empty()
        && node.computed_style.has_raster_filter()
        && node.computed_style.display != DisplayValue::Contents
        && !filter::is_filtering(node_id)
        && !(tree.paint_features.backdrop_filters && backdrop::is_bare(node_id))
    {
        filter::paint_filtered(
            tree,
            node_id,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            parent_transform,
        );
        return;
    }
    let mask = &node.computed_style.mask_image;
    if mask.is_empty()
        || node.computed_style.display == DisplayValue::Contents
        || (tree.paint_features.backdrop_filters && backdrop::is_bare(node_id))
    {
        paint_node_unmasked(
            tree,
            node_id,
            painter,
            scale,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            parent_transform,
        );
        return;
    }
    paint_masked(
        tree,
        node_id,
        node,
        painter,
        scale,
        offset_x,
        offset_y,
        font_cx,
        layout_cx,
        parent_transform,
        mask,
    );
}

/// The part of a device-space rect that can show this paint: inside the
/// bounds of the damage, the open clips and the window's cull rect. `None`
/// when that is everything (no damage region, no clip, no window).
fn visible_part(r: Rect) -> Option<Rect> {
    let mut v = r;
    let mut cut = false;
    DIRTY_REGION.with(|d| {
        if let Some(rects) = d.borrow().as_ref()
            && let Some(u) = rects.iter().copied().reduce(|a, b| a.union(b))
        {
            v = v.intersect(u);
            cut = true;
        }
    });
    if let Some(clip) = open_clip_cull() {
        v = v.intersect(clip);
        cut = true;
    }
    VIEWPORT.with(|vp| {
        if let Some(vp) = vp.get() {
            v = v.intersect(vp.cull);
            cut = true;
        }
    });
    cut.then_some(v)
}

/// The `font-synthesis-weight` a text leaf is drawn with: its parent
/// element's (#2296).
fn parent_weight_synthesis(tree: &NodeTree, node: &Node) -> bool {
    node.parent
        .and_then(|p| tree.get_live(p))
        .is_none_or(|p| p.computed_style.font_synthesis_weight)
}

/// Ask for `node_id` to be painted again next frame when the minify budget
/// refused one of its pictures since `refused` was read (#2456).
fn defer_if_refused(tree: &NodeTree, node_id: RawNodeId, refused: u64) {
    if crate::image_minify::refusals() != refused {
        tree.damage.minify_deferred.borrow_mut().push(node_id);
    }
}

#[cfg(test)]
mod tests {
    use crate::RinchDocument;
    use peniko::kurbo::Affine;
    use rinch_core::dom::{DomContent, DomTree};

    // The correctness criterion for every test here: `painted_border_box`
    // returns the box the node is *painted* in. So the expected rects are
    // hand-computed from the CSS — from the padding, the transform, the
    // hoisting rule — never from another geometry helper, or the test would
    // just re-derive whatever bug is in one.
    //
    // Each test also asserts the *wrong* answer explicitly: the box the
    // unhardened walk produced. A positive assertion alone survives most of
    // these regressions, because the two boxes overlap.

    fn child_of(doc: &mut RinchDocument, parent: rinch_core::dom::NodeId, style: &str) -> u64 {
        let el = doc.create_element("div");
        doc.set_attribute(el, "style", style);
        doc.append_child(parent, el);
        el.0
    }

    /// #1237 (review of #1868): a `nowrap` line aligned within its box is
    /// given the box's width as its alignment width, and a line wider than
    /// the box overflows it. What the paragraph draws past its lines — a
    /// span raised by `vertical-align`, a wavy underline — reaches as far as
    /// the line's content, so the root's damage ink covers it (it was 0 and
    /// 0.5px to the right, against ~69px of overflow).
    #[test]
    fn an_overflowing_aligned_lines_ink_reaches_its_content() {
        use parley::fontique::{Blob, FontInfoOverride};
        const FACE: &[u8] = include_bytes!("../../assets/fonts/Inter-Regular.ttf");
        for span in ["vertical-align:20px", "text-decoration:underline wavy"] {
            let mut doc = RinchDocument::new();
            doc.font_cx.collection.register_fonts(
                Blob::new(std::sync::Arc::new(FACE)),
                Some(FontInfoOverride {
                    family_name: Some("ProbeFace"),
                    ..Default::default()
                }),
            );
            let body = doc.body();
            let c = child_of(
                &mut doc,
                body,
                "width:50px;white-space:nowrap;text-align:right;font:16px/16px ProbeFace",
            );
            let c = rinch_core::dom::NodeId(c);
            doc.set_inner_html(c, &format!("aaaaaaaaaa<span style=\"{span}\">bbb</span>"));
            doc.resolve_layout(800.0, 600.0);
            let node = doc.tree.get(c.0).unwrap();
            let il = node.text_layout.as_ref().unwrap();
            let line = il.layout.get(0).unwrap();
            let m = line.metrics();
            let content_right = m.inline_min_coord + m.offset + m.advance;
            assert!(
                content_right > 100.0,
                "{span}: precondition, the line overflows"
            );
            let ink = super::ink_outsets_in(node, true, |id| doc.tree.get(id));
            assert!(
                ink[2] >= content_right - 50.0 - 0.01,
                "{span}: right ink {} short of the content's {}",
                ink[2],
                content_right - 50.0
            );
        }
    }

    /// The plain parent-chain sum: layout offsets minus ancestor scroll, with
    /// no transform and no IFC content-box offset. This is what every walk in
    /// the codebase used to do, and it is the box the assertions below must
    /// *not* return.
    fn untransformed_origin(doc: &RinchDocument, node_id: crate::node::RawNodeId) -> (f32, f32) {
        let (mut x, mut y) = (0.0_f32, 0.0_f32);
        let mut cur = Some(node_id);
        while let Some(id) = cur {
            let Some(n) = doc.tree.get(id) else { break };
            x += n.layout.x;
            y += n.layout.y;
            if let Some(p) = n.parent.and_then(|pid| doc.tree.get_live(pid)) {
                x -= p.scroll_offset.0 as f32;
                y -= p.scroll_offset.1 as f32;
            }
            cur = n.parent;
        }
        (x, y)
    }

    /// A plain translated ancestor: the painted box is the layout box shifted
    /// by the ancestor's translate. This is the case `Drag::percent()` gets
    /// wrong on a slider inside a centred modal (#203).
    #[test]
    fn an_ancestor_translate_moves_the_painted_box() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let panel = child_of(
            &mut doc,
            body,
            "position: relative; width: 400px; height: 300px; \
             transform: translate(-50px, -30px)",
        );
        let track = child_of(
            &mut doc,
            rinch_core::dom::NodeId(panel),
            "position: absolute; left: 100px; top: 60px; width: 200px; height: 20px",
        );
        doc.resolve_layout(800.0, 600.0);

        // Layout box (100,60)-(300,80); translate(-50,-30) paints it at
        // (50,30)-(250,50).
        let r = super::painted_border_box(&doc.tree, track, 1.0);
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (50.0, 30.0, 250.0, 50.0));
        assert_eq!(
            untransformed_origin(&doc, track),
            (100.0, 60.0),
            "the untransformed sum is the box this must NOT report"
        );
    }

    /// A `scale()` ancestor changes the painted *size*, not just the origin —
    /// which is why an AABB helper cannot just offset the layout box.
    #[test]
    fn an_ancestor_scale_resizes_the_painted_box() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        // transform-origin at the top-left keeps the arithmetic hand-checkable.
        let zoom = child_of(
            &mut doc,
            body,
            "position: relative; width: 400px; height: 300px; \
             transform: scale(2); transform-origin: 0 0",
        );
        let track = child_of(
            &mut doc,
            rinch_core::dom::NodeId(zoom),
            "position: absolute; left: 40px; top: 25px; width: 100px; height: 10px",
        );
        doc.resolve_layout(800.0, 600.0);

        // Layout box (40,25)-(140,35), doubled about (0,0): (80,50)-(280,70).
        let r = super::painted_border_box(&doc.tree, track, 1.0);
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (80.0, 50.0, 280.0, 70.0));
        assert_eq!(
            (r.width(), r.height()),
            (200.0, 20.0),
            "a scaled box is painted at twice its layout size"
        );
    }

    /// Gap 1. A `display: contents` node generates no box, so `paint_node`'s
    /// zero-size branch passes the parent transform straight to the children —
    /// a transform declared on it is never applied. The forward walk used to
    /// compose it anyway and moved the child somewhere paint does not draw it.
    #[test]
    fn a_display_contents_ancestor_contributes_no_transform() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let container = child_of(
            &mut doc,
            body,
            "position: relative; width: 400px; height: 300px; padding: 30px 20px",
        );
        let ghost = child_of(
            &mut doc,
            rinch_core::dom::NodeId(container),
            "display: contents; transform: translate(50px, 20px)",
        );
        let child = child_of(
            &mut doc,
            rinch_core::dom::NodeId(ghost),
            "width: 80px; height: 40px",
        );
        doc.resolve_layout(800.0, 600.0);

        // The transform is really declared — otherwise this test proves nothing.
        assert!(
            !doc.tree
                .get(ghost)
                .unwrap()
                .computed_style
                .transform
                .is_identity,
            "the display:contents node must actually carry a transform"
        );

        // The child is flattened into the container's content box: (20,30),
        // and nothing translates it.
        let (_, _, t) = super::compute_absolute_position_and_transform(&doc.tree, child, 1.0);
        assert_eq!(t, Affine::IDENTITY, "no transform reaches the child");
        let r = super::painted_border_box(&doc.tree, child, 1.0);
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (20.0, 30.0, 100.0, 70.0));
        assert_ne!(
            (r.x0, r.y0),
            (70.0, 50.0),
            "the display:contents translate must not displace the child"
        );
    }

    /// Gap 2. A `position: fixed` box under a transformed ancestor is
    /// contained by it (#1372), so this walk composes every transform down to
    /// it — the ancestor's and the body's — as paint does. Hit testing agrees
    /// (`body_transform_applies_to_a_hoisted_fixed_descendant`). Chrome 151,
    /// `body { margin: 0; transform: translate(40px, 30px) }`: the box is
    /// `290,190,100,40`. (Before #1372 a fixed box dropped every ancestor
    /// transform but the body's, and this walk had to seed the body's: it
    /// started from the identity, and disagreed with paint.)
    #[test]
    fn a_hoisted_fixed_box_paints_under_the_body_transform() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        doc.set_attribute(body, "style", "transform: translate(40px, 30px)");
        let outer = child_of(
            &mut doc,
            body,
            "position: relative; width: 400px; height: 300px; \
             transform: translate(200px, 100px)",
        );
        let fixed = child_of(
            &mut doc,
            rinch_core::dom::NodeId(outer),
            "position: fixed; left: 50px; top: 60px; width: 100px; height: 40px; z-index: 5",
        );
        doc.resolve_layout(800.0, 600.0);

        let r = super::painted_border_box(&doc.tree, fixed, 1.0);
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (290.0, 190.0, 390.0, 230.0));
    }

    /// Gap 3. An inline-block an IFC positions stores `layout.x`/`layout.y`
    /// relative to the IFC root's *content* box, while the parent chain sums
    /// border-box origins. Paint bridges the two by handing
    /// `paint_inline_layout` the content-box origin, so a walk that omits
    /// `ifc_content_box_offset` reports the box one padding+border up-left of
    /// where it is drawn.
    #[test]
    fn an_inline_block_is_placed_against_its_ifc_content_box() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let container = doc.create_element("div");
        doc.set_attribute(
            container,
            "style",
            "width: 400px; padding: 20px; border: 4px solid black; font-size: 16px",
        );
        doc.append_child(body, container);
        let before = doc.create_text("Click the ");
        doc.append_child(container, before);
        let button = doc.create_element("button"); // inline-block by default
        doc.set_attribute(button, "style", "width: 60px; height: 24px");
        doc.append_child(container, button);
        let label = doc.create_text("OK");
        doc.append_child(button, label);
        doc.resolve_layout(800.0, 600.0);

        assert!(
            doc.tree.get(container.0).unwrap().text_layout.is_some(),
            "the container must be the IFC root"
        );
        // The button's own layout.x/y are Parley's, relative to the content
        // box; the chain sum lands on the border-box origin. The painted origin
        // is that sum plus padding (20) + border (4) on each axis.
        let (sum_x, sum_y) = untransformed_origin(&doc, button.0);
        let r = super::painted_border_box(&doc.tree, button.0, 1.0);
        assert_eq!(
            (r.x0 as f32, r.y0 as f32),
            (sum_x + 24.0, sum_y + 24.0),
            "the inline-block paints inside the IFC root's padding and border"
        );
        assert_ne!(
            (r.x0 as f32, r.y0 as f32),
            (sum_x, sum_y),
            "the plain border-box sum is one padding+border off"
        );
    }

    /// Gaps 2 and 3 meeting. A hoisted `position: fixed` box is painted by
    /// `paint_node` from the body's sequence at a zero offset, never by
    /// `paint_inline_layout`, so no IFC content-box offset may reach it even
    /// when it is written inline in a padded text flow. `hit_test_node` spends
    /// an explicit branch on this; the walk here does not need one, because
    /// Stylo blockifies an out-of-flow box and `ifc_content_box_offset` then
    /// answers `(0, 0)` on its own — which the assertion below states, so that
    /// a Stylo change removing that blockification fails here instead of
    /// silently displacing every fixed overlay written inside a paragraph.
    #[test]
    fn a_fixed_inline_block_keeps_its_viewport_origin() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let container = doc.create_element("div");
        doc.set_attribute(
            container,
            "style",
            "width: 400px; padding: 20px; border: 4px solid black; font-size: 16px",
        );
        doc.append_child(body, container);
        let before = doc.create_text("Overlay: ");
        doc.append_child(container, before);
        // Two `<button>`s, inline-block by tag, in the same IFC. The in-flow one
        // is the control: it must take the 24px offset, or the fixed one taking
        // none proves nothing about the exemption.
        let inflow = doc.create_element("button");
        doc.set_attribute(inflow, "style", "width: 60px; height: 24px");
        doc.append_child(container, inflow);
        let overlay = doc.create_element("button");
        doc.set_attribute(
            overlay,
            "style",
            "position: fixed; left: 30px; top: 40px; width: 60px; height: 24px",
        );
        doc.append_child(container, overlay);
        doc.resolve_layout(800.0, 600.0);

        let control = doc.tree.get(inflow.0).unwrap();
        assert_eq!(
            super::ifc_content_box_offset(&doc.tree, control),
            (24.0, 24.0),
            "the control really is an inline-block this IFC displaces"
        );
        let (cx, _) = untransformed_origin(&doc, inflow.0);
        assert_eq!(
            super::painted_border_box(&doc.tree, inflow.0, 1.0).x0 as f32,
            cx + 24.0,
            "the in-flow inline-block paints inside the padding and border"
        );

        // Why the fixed one takes none: `<button>` is inline-block by tag, but
        // out-of-flow blockifies it, so `ifc_content_box_offset` already
        // answers zero and the walk needs no branch of its own.
        let n = doc.tree.get(overlay.0).unwrap();
        assert_eq!(
            super::ifc_content_box_offset(&doc.tree, n),
            (0.0, 0.0),
            "an out-of-flow box takes no IFC content-box offset"
        );

        let r = super::painted_border_box(&doc.tree, overlay.0, 1.0);
        assert_eq!((r.x0, r.y0, r.x1, r.y1), (30.0, 40.0, 90.0, 64.0));
        assert_ne!(
            (r.x0, r.y0),
            (54.0, 64.0),
            "the IFC root's padding+border must not displace a hoisted fixed box"
        );
    }

    /// The consumer this walk already had. `compute_dirty_region` narrows a
    /// software repaint to the changed nodes' rects, so a rect computed
    /// somewhere other than where the node paints leaves part of the real draw
    /// outside the region and unpainted — a defect that shows on a cold full
    /// repaint and not on a partial one, which is the shape #369 describes.
    ///
    /// The oracle is `painted_border_box` because that is now the same walk
    /// `paint_node` follows; the assertion is containment, which is the
    /// property the region has to have.
    #[test]
    fn the_dirty_region_covers_where_an_inline_block_paints() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let container = doc.create_element("div");
        doc.set_attribute(
            container,
            "style",
            "width: 400px; padding: 40px; border: 6px solid black; font-size: 16px",
        );
        doc.append_child(body, container);
        let before = doc.create_text("Press ");
        doc.append_child(container, before);
        let button = doc.create_element("button");
        doc.set_attribute(button, "style", "width: 60px; height: 24px");
        doc.append_child(container, button);
        doc.resolve_layout(800.0, 600.0);

        doc.tree.damage.paint_dirty_nodes.clear();
        doc.tree.damage.paint_dirty_nodes.push(button.0);
        let region =
            super::compute_dirty_region(&doc.tree, 1.0, 800.0, 600.0).expect("a dirty node");
        let painted = super::painted_border_box(&doc.tree, button.0, 1.0);

        // The 46px content-box offset is real, so the two candidate rects are
        // disjoint enough for containment to be a meaningful test.
        let (sum_x, sum_y) = untransformed_origin(&doc, button.0);
        assert_eq!(
            (painted.x0 as f32, painted.y0 as f32),
            (sum_x + 46.0, sum_y + 46.0)
        );

        assert!(
            region.x0 <= painted.x0
                && region.y0 <= painted.y0
                && region.x1 >= painted.x1
                && region.y1 >= painted.y1,
            "the dirty region {region:?} must cover the painted box {painted:?}"
        );
        // And the box it would have covered instead does not reach the draw:
        // 46px of offset against a 4px anti-aliasing margin.
        assert!(
            (sum_x as f64) + 60.0 + 4.0 < painted.x1,
            "the un-offset rect stops short of the painted box's right edge"
        );
    }

    /// The inverse direction, and why it is a separate helper. Under `scale(2)`
    /// a point 120 painted pixels right of the box's painted left edge is 60
    /// pixels into the box; subtracting the painted AABB's origin would answer
    /// 120 and pick the wrong character, the wrong scrollbar position, the wrong
    /// pixel of a render surface.
    #[test]
    fn a_point_maps_into_a_scaled_box_divided_not_merely_offset() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let zoom = child_of(
            &mut doc,
            body,
            "position: relative; width: 400px; height: 300px; \
             transform: scale(2); transform-origin: 0 0",
        );
        let field = child_of(
            &mut doc,
            rinch_core::dom::NodeId(zoom),
            "position: absolute; left: 30px; top: 20px; width: 200px; height: 40px",
        );
        doc.resolve_layout(800.0, 600.0);

        // Layout origin (30,20) → painted (60,40).
        let r = super::painted_border_box(&doc.tree, field, 1.0);
        assert_eq!((r.x0, r.y0), (60.0, 40.0));

        let local = super::point_in_painted_box(&doc.tree, field, 1.0, 180.0, 100.0)
            .expect("an invertible transform");
        assert_eq!(local, (60.0, 30.0), "(180-60)/2 and (100-40)/2");
        assert_ne!(
            local,
            (120.0, 60.0),
            "subtracting the painted origin without dividing is the wrong answer"
        );

        // And back out again.
        assert_eq!(
            super::point_from_painted_box(&doc.tree, field, 1.0, 60.0, 30.0),
            (180.0, 100.0),
            "the forward map is the inverse of the backward one"
        );
    }

    /// A `scale(0)` subtree paints to zero area, so no screen point corresponds
    /// to anything inside it — the same exit `hit_test`'s `local_point` takes.
    #[test]
    fn a_degenerate_transform_has_no_local_point() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let collapsed = child_of(
            &mut doc,
            body,
            "position: relative; width: 200px; height: 100px; transform: scale(0)",
        );
        let inner = child_of(
            &mut doc,
            rinch_core::dom::NodeId(collapsed),
            "width: 50px; height: 20px",
        );
        doc.resolve_layout(800.0, 600.0);

        assert_eq!(
            super::point_in_painted_box(&doc.tree, inner, 1.0, 10.0, 10.0),
            None
        );
    }

    /// A `position: fixed` box maps points against its viewport box, not against
    /// one displaced by a scrolled ancestor — the exception seven of the walks
    /// this PR converted never had.
    #[test]
    fn a_fixed_box_maps_points_against_its_viewport_origin() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let page = child_of(
            &mut doc,
            body,
            "position: absolute; left: 0; top: 0; width: 400px; height: 300px; overflow: auto",
        );
        child_of(
            &mut doc,
            rinch_core::dom::NodeId(page),
            "width: 100%; height: 2000px",
        );
        let overlay = child_of(
            &mut doc,
            rinch_core::dom::NodeId(page),
            "position: fixed; left: 40px; top: 60px; width: 120px; height: 50px",
        );
        doc.resolve_layout(800.0, 600.0);
        doc.tree.nodes[page].scroll_offset.1 = 150.0;

        assert_eq!(
            super::point_in_painted_box(&doc.tree, overlay, 1.0, 100.0, 80.0),
            Some((60.0, 20.0)),
            "measured from the viewport box (40,60)"
        );
        assert_ne!(
            super::point_in_painted_box(&doc.tree, overlay, 1.0, 100.0, 80.0),
            Some((60.0, 170.0)),
            "the page's scroll must not be added back in"
        );
    }

    /// #536 review finding: `clip_chain_bounds` (#909's damage clip chain)
    /// used to compute a clipping ancestor's rect from its plain border box,
    /// while `clip_shape` (paint's own bracket) clips to the padding box —
    /// one function left reading `ancestor.layout` raw after the rest of the
    /// module moved. CLAUDE.md's #909 section claims the current chain "is
    /// exactly what the next paint clips with"; this is the fixture that
    /// claim rests on.
    ///
    /// The container is the issue's own repro geometry (a 100x100
    /// `box-sizing: border-box` box, `border: 10px solid`, `overflow:
    /// hidden`, with a 300x300 overflowing child) so the expected rect is the
    /// same `10..90` square #536's pixel oracle pins by colour.
    ///
    /// Mutant this kills: reverting the `padding_box_insets_for_size` inset
    /// in `clip_chain_bounds_counted` back to the plain border-box rect
    /// (`Rect::new(x, y, x + w, y + h)`, #536's pre-fix shape) makes this
    /// fail — `clip_now(child)` would answer `0..100`, not `10..90`.
    #[test]
    fn clip_chain_bounds_agrees_with_clip_shape_on_a_bordered_ancestor() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let container = child_of(
            &mut doc,
            body,
            "box-sizing: border-box; width: 100px; height: 100px; \
             border: 10px solid blue; overflow: hidden",
        );
        let child = child_of(
            &mut doc,
            rinch_core::dom::NodeId(container),
            "width: 300px; height: 300px; background: red",
        );
        doc.resolve_layout(800.0, 600.0);

        let container_node = doc.tree.get(container).unwrap();
        let (expected_rect, _radii) =
            super::clip_shape(container_node, 1.0, 0.0, 0.0).expect("container clips");
        assert_eq!(
            expected_rect,
            peniko::kurbo::Rect::new(10.0, 10.0, 90.0, 90.0),
            "sanity: the padding box of a 100x100 border box with a 10px border"
        );

        let chain = super::clip_chain_bounds(&doc.tree, child, 1.0, false)
            .expect("child has a clipping ancestor");
        assert_eq!(
            chain, expected_rect,
            "the damage chain's clip for `child` must be exactly the clip \
             `paint_node` opens for `container` — the padding box, not the \
             border box `container.layout` alone would give"
        );
    }

    /// #535 review: `clip_chain_bounds` (#909's damage clip chain) must be
    /// per-axis too — an ancestor clipping only x (open y) bounds the chain's
    /// x but leaves y effectively unbounded, matching `clip_shape`. No
    /// existing #535 fixture exercised this function with an asymmetric clip,
    /// so `a.clips_x`/`a.clips_y` could have regressed to one both-axes rect
    /// with nothing in the suite noticing.
    ///
    /// Mutant this kills: collapsing the per-axis `a.clips_x`/`a.clips_y`
    /// branches in `clip_chain_bounds_counted` back to one rect taken from
    /// both insets unconditionally makes this fail — the y side comes back
    /// `0..100` instead of unbounded.
    #[test]
    fn clip_chain_bounds_is_per_axis() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        doc.set_attribute(body, "style", "overflow: visible;");
        let container = child_of(
            &mut doc,
            body,
            "width: 100px; height: 100px; overflow-x: clip; overflow-y: visible;",
        );
        let child = child_of(
            &mut doc,
            rinch_core::dom::NodeId(container),
            "width: 300px; height: 300px; background: red",
        );
        doc.resolve_layout(800.0, 600.0);

        let chain = super::clip_chain_bounds(&doc.tree, child, 1.0, false)
            .expect("child has a clipping ancestor");
        assert_eq!(
            (chain.x0, chain.x1),
            (0.0, 100.0),
            "x is clipped: {chain:?}"
        );
        assert!(
            chain.y0 < -1.0e6 && chain.y1 > 1.0e6,
            "y must be effectively unbounded, not cut at the box's edge: {chain:?}"
        );
    }

    /// The asymmetric half of the fixture above: a left/right (or top/bottom)
    /// swap in `padding_box_insets`/`padding_box_insets_for_size` survives a
    /// uniform-border fixture (left == right there), so this one uses four
    /// different widths and checks each edge lands at its own side's width,
    /// not its mirror's.
    #[test]
    fn clip_chain_bounds_respects_asymmetric_border_widths() {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let container = child_of(
            &mut doc,
            body,
            // border-box: the 100x100 includes the borders.
            "box-sizing: border-box; width: 100px; height: 100px; overflow: hidden; \
             border-left-width: 2px; border-top-width: 4px; \
             border-right-width: 6px; border-bottom-width: 8px; border-style: solid;",
        );
        let child = child_of(
            &mut doc,
            rinch_core::dom::NodeId(container),
            "width: 300px; height: 300px; background: red",
        );
        doc.resolve_layout(800.0, 600.0);

        let chain = super::clip_chain_bounds(&doc.tree, child, 1.0, false)
            .expect("child has a clipping ancestor");
        assert_eq!(
            chain,
            peniko::kurbo::Rect::new(2.0, 4.0, 94.0, 92.0),
            "left=2 (not 6), top=4 (not 8), right=100-6=94, bottom=100-8=92"
        );
    }
}
