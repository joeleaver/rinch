//! Where an inline formatting context places what it draws: the content-box
//! offset of an IFC root, and which boxes are drawn by their IFC rather than
//! by the box walk.

use super::*;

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
    ifc_content_box_offset_in(node, |id| tree.get_live(id))
}

/// [`ifc_content_box_offset`], the IFC root looked up by `get`.
pub(crate) fn ifc_content_box_offset_in<'a>(
    node: &Node,
    get: impl FnOnce(RawNodeId) -> Option<&'a Node>,
) -> (f32, f32) {
    if !node.display_mode.is_atomic_inline() {
        return (0.0, 0.0);
    }
    node.ifc_root
        .and_then(get)
        .map_or((0.0, 0.0), ifc_root_content_origin)
}

/// The offset `node` was last painted with: what [`ifc_content_box_offset`]
/// answered for that paint, which today's tree cannot say. The box may be on
/// no line now, or its paragraph's padding another (#3956).
/// `None` for a box not painted yet.
pub(crate) fn painted_content_box_offset(tree: &NodeTree, node: &Node) -> Option<(f32, f32)> {
    node.painted.as_ref()?;
    let origins = &tree.damage.painted_content_origins;
    if origins.is_empty() {
        return Some((0.0, 0.0));
    }
    Some(origins.get(&node.id).copied().unwrap_or_default())
}

/// Whether the content origin `node` is placed from has moved since it was
/// last painted: it is drawn elsewhere, with the same `layout`.
pub(crate) fn content_origin_moved(tree: &NodeTree, node: &Node) -> bool {
    painted_content_box_offset(tree, node)
        .is_some_and(|painted| painted != ifc_content_box_offset(tree, node))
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
/// **Two kinds are drawn in their own entry instead**, their IFC root
/// leaving them out: an inline element that is a layer (#2819: positioned, or
/// a stacking context), which is no box, so
/// its entry is where its runs are drawn ([`paints_in_own_entry`],
/// `paint_layered_span`), and a `position: relative` atomic inline (#3956),
/// a box entered at its entry with the root's content origin added
/// (`text::atomic_paints_in_own_entry`). `paint_sequence_entry` asks this
/// predicate first and those inside it.
///
/// **Known divergence.** For any other atomic inline the IFC's draw is the
/// survivor, so a static one that is a stacking context (an `opacity`, a
/// `transform`) and a `sticky` one paint in *inline order*, under the
/// positioned boxes and later blocks' backgrounds that Chrome puts under
/// them.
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
