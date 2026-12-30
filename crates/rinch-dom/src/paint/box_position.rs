//! Where a node is placed and painted: its layout-space origin
//! ([`compute_absolute_position`]), its origin and transform in the current or
//! the last painted tree ([`Frame`]), and the painted border box with the
//! point and rect maps into and out of it.

use super::*;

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
    content_box_insets_laid_out(&tree.taffy, node)
}

/// [`content_box_insets_in`], for a caller that holds only the layout.
pub(crate) fn content_box_insets_laid_out(
    taffy: &crate::node::LayoutTree,
    node: &Node,
) -> (f32, f32, f32, f32) {
    if let Some(l) = taffy.node_layout(node) {
        return (
            l.border.left + l.padding.left,
            l.border.top + l.padding.top,
            l.border.right + l.padding.right,
            l.border.bottom + l.padding.bottom,
        );
    }
    content_box_insets(node)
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

/// Which state of the tree a position is asked about.
///
/// [`Frame::Current`] is the tree as laid out now — what the next paint draws.
/// [`Frame::Painted`] is the tree as the **last paint drew it**: each node's
/// `prev_layout`, [`crate::node::PaintedState`] and content origin
/// (`painted_content_box_offset`) where it has one, and its
/// current values where it has not been painted (a node created since). An
/// anonymous box the last IFC pass minted adds nothing: its children were
/// painted from the box around it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Frame {
    Current,
    Painted,
}

impl Frame {
    pub(super) fn painted(self, node: &Node) -> Option<&crate::node::PaintedState> {
        match self {
            Frame::Current => None,
            Frame::Painted => node.painted.as_ref(),
        }
    }

    pub(super) fn layout(self, node: &Node) -> crate::node::LayoutResult {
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

    /// The box `node`'s offset is relative to in this frame. An out-of-flow box
    /// in an inline element is held by the block around it, until the element
    /// stops being an inline: painted, it is placed from the box that held it.
    /// Asked at every step of a chain, by callers holding the node.
    #[inline]
    pub(super) fn box_parent(self, tree: &NodeTree, node: &Node) -> Option<RawNodeId> {
        if self == Frame::Painted
            && !tree.damage.painted_hosts.is_empty()
            && node.painted.is_some()
            && let Some(&host) = tree.damage.painted_hosts.get(&node.id)
        {
            return host.or(node.run_box).or(node.parent);
        }
        node.box_tree_parent()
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
pub(super) fn body_paint_transform(tree: &NodeTree, scale: f64) -> Affine {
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
///
/// Inlined: it runs once for every box of an ancestor chain.
#[inline(always)]
pub(super) fn painted_origin_step(
    tree: &NodeTree,
    node: &Node,
    off_x: f64,
    off_y: f64,
    scale: f64,
    frame: Frame,
) -> (f64, f64) {
    // An anonymous box minted since the last paint placed nothing in it: its
    // children were painted from the box around it.
    if frame == Frame::Painted && node.is_anonymous_block_box && node.painted.is_none() {
        return (off_x, off_y);
    }
    let (dx, dy) = match frame {
        Frame::Current => None,
        Frame::Painted => painted_content_box_offset(tree, node),
    }
    .unwrap_or_else(|| ifc_content_box_offset(tree, node));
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
pub(super) fn position_and_transform_in(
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
        current = frame.box_parent(tree, node);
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
            let up = frame.box_parent(tree, node);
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
        current = frame.box_parent(tree, node);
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
    rect_through(x, y, transform, rect)
}

/// [`rect_from_painted_box`] for a box whose painted origin `(x, y)` and
/// composed transform are already known (`PositionCache`).
pub(super) fn rect_through(
    x: f64,
    y: f64,
    transform: Affine,
    rect: (f64, f64, f64, f64),
) -> (f64, f64, f64, f64) {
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

#[cfg(test)]
mod tests;
