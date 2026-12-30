//! The damage a frame's paint-dirty nodes name: the public entry points
//! ([`compute_dirty_region`], [`compute_damage`] and its variants), the rects a
//! measured node names and the node that paints them, and where a node was
//! last painted ([`previous_painted_rect`]). The walk itself is
//! [`compute_damage_impl`], in `damage_walk.rs`.

use super::*;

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
/// it, wherever the subtree reaches. So does a new `opacity`, `filter` or mask,
/// which composites the subtree anew. A `fixed` box in it, and an absolute one
/// that the clips in or around it may not cut, is named at its own place under
/// its own clips instead (`recomposited::add_groups`).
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

/// The rects the node just measured named, with the node that paints them,
/// into `by_node` when [`compute_damage_attributed`] asks.
#[inline]
pub(super) fn record_named(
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
pub(super) fn boxed_owner(tree: &NodeTree, node_id: RawNodeId) -> Option<RawNodeId> {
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
pub(super) fn painted_rect_with(
    tree: &NodeTree,
    node_id: RawNodeId,
    scale: f64,
    extra: Outsets,
) -> Option<Rect> {
    let node = tree.get(node_id)?;
    let painted = node.painted.as_ref()?;
    let pw = node.prev_layout.width as f64 * scale;
    let ph = node.prev_layout.height as f64 * scale;
    // A box of no area draws nothing of its own but its text, past it, and a
    // native range its thumb.
    let past_no_area = painted.lines_past_box || node.tag() == Some("input") && !painted.hidden;
    if (pw <= 0.0 || ph <= 0.0) && !(past_no_area && painted.ink != [0.0; 4]) {
        return None;
    }
    let (px, py, pt) = position_and_transform_in(tree, node_id, scale, Frame::Painted);
    let ink = Outsets::from_css(painted.ink, scale).max(extra);
    Some(pt.transform_rect_bbox(ink.grow(pixel_snap::box_reach(px, py, pw, ph))))
}

/// How far past a border box something reaches, per side, in physical pixels.
/// Never negative.
#[derive(Clone, Copy)]
pub(super) struct Outsets {
    pub(super) left: f64,
    pub(super) top: f64,
    pub(super) right: f64,
    pub(super) bottom: f64,
}

impl Outsets {
    pub(super) const ZERO: Self = Self {
        left: 0.0,
        top: 0.0,
        right: 0.0,
        bottom: 0.0,
    };

    pub(super) fn is_zero(&self) -> bool {
        [self.left, self.top, self.right, self.bottom] == [0.0; 4]
    }

    pub(super) fn from_css(o: [f32; 4], scale: f64) -> Self {
        Self {
            left: o[0] as f64 * scale,
            top: o[1] as f64 * scale,
            right: o[2] as f64 * scale,
            bottom: o[3] as f64 * scale,
        }
    }

    pub(super) fn max(self, o: Self) -> Self {
        Self {
            left: self.left.max(o.left).max(0.0),
            top: self.top.max(o.top).max(0.0),
            right: self.right.max(o.right).max(0.0),
            bottom: self.bottom.max(o.bottom).max(0.0),
        }
    }

    pub(super) fn grow(self, r: Rect) -> Rect {
        Rect::new(
            r.x0 - self.left,
            r.y0 - self.top,
            r.x1 + self.right,
            r.y1 + self.bottom,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support::{child_of, untransformed_origin};
    use crate::RinchDocument;
    use rinch_core::dom::{DomContent, DomTree};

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
}
