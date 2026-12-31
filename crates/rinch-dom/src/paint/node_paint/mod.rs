//! [`paint_node_unmasked`]: one node's paint, the step the paint recursion
//! takes once per level of the tree.
//!
//! **The functions on that path keep only what is live across the call into
//! the level below** (#3177). Each level holds their frames for as long as
//! its subtree is drawn, so a local in them costs its size once per level: a
//! chain of 140 nested boxes overflowed a test thread's 2 MiB stack in a
//! debug build when this was one 1,280-line function with an 8,800-byte
//! frame. The arms and branches are out of line, in the files beside this.

mod degenerate;
mod element;
mod element_content;
mod masked;
mod text_leaf;
mod viewport;

use super::*;

pub(super) use masked::paint_masked;
use text_leaf::paint_text_leaf;

/// A node's box on the device, worked out once for every arm.
#[derive(Clone, Copy)]
pub(super) struct NodeBox {
    /// The unsnapped border box: children, text and the transform origin
    /// are placed from it.
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
    /// The box on whole device pixels, and its edges (#2368).
    pub(super) device_box: Rect,
    pub(super) sx: f64,
    pub(super) sy: f64,
    pub(super) sw: f64,
    pub(super) sh: f64,
    /// The node's transform composed onto its parent's.
    pub(super) node_transform: Affine,
    /// The box grown by its own ink (`box-shadow`, `outline`, `text-shadow`).
    pub(super) ink: Rect,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_node_unmasked(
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
    tree.perf.bump(crate::perf::Counter::PaintNodesVisited);
    let Some(node) = tree.get(node_id) else {
        return;
    };
    // Which of the box's own visuals this visit draws (#2276).
    let phase = phases::current();
    if node.paint_watch.get() {
        painter.note_node_start(node_id);
    }

    // Skip elements that generate no box at all.
    //
    // **`display: none` is tested here because nothing else was testing it**
    // (#543). The comment that used to sit on this block claimed it did while
    // the code below checked only the tag, and the sole `DisplayValue::None`
    // test anywhere under `paint/` was in `layer_bounds.rs`. It was harmless for
    // as long as a hidden box was laid out `0x0` and so drew nothing — which is
    // what Taffy gives every hidden node that is *in* the Taffy tree. It stopped
    // being harmless once one was taken out of it: `mark_inline_descendants`
    // detaches a hidden child of an IFC root, Taffy keeps serving a detached
    // node its last computed layout, and `read_layout_results` wrote that stale
    // box back onto the node — which this function then drew. A closed menu that
    // stayed on screen indefinitely.
    //
    // **That is repaired where the box is written** (`read_layout_results`
    // zeroes a hidden subtree), and that repair, not this one, is what fixes the
    // reported bug — measured: with the zeroing in place and this test removed,
    // every producer-level fixture still passes. This test is for the *class*,
    // and the two are independent: zeroing keeps boxes honest for every reader,
    // hit testing included, which paint cannot help with; the test here makes
    // paint correct for any node that computes `none` however its box arose.
    // Its only witness is a checker test that corrupts `layout` by hand
    // (`display_none_ghost_tests::painted::paint_refuses_a_hidden_node_that_still_carries_a_box`),
    // which says so in its own doc — do not read it as a producer pin.
    //
    // `Contents` must NOT be skipped: a `display: contents` element generates no
    // box of its own but its children must still be drawn, and returning here
    // would take the whole subtree with it.
    if node.computed_style.display == crate::computed_style::values::DisplayValue::None {
        return;
    }
    if let NodeKind::Element(ref el) = node.kind
        && matches!(
            el.tag.as_str(),
            "style" | "script" | "head" | "meta" | "link"
        )
    {
        return;
    }

    // Skip collapsed blocks (virtualized contenteditable) — they have
    // estimated heights for layout but no Parley text layout for painting.
    if node.estimated_height.is_some() {
        return;
    }

    // Nothing inside `opacity: 0` can be seen, so nothing inside it is drawn.
    //
    // This is not an approximation. `opacity < 1` makes a node a stacking
    // context (`Node::creates_stacking_context`), so its whole subtree is
    // composited through the one group layer this node opens, and that layer is
    // composited back with `SourceOver` at alpha 0 — which writes no pixel,
    // whatever was painted into it. Every draw between the `push_layer` and the
    // `pop_layer` is therefore work with no output.
    //
    // Skipping the group rather than painting it is worth a great deal more
    // than it looks, because of what the group *cost* in the software painter
    // when this was written: `TinySkiaPainter::push_layer` allocated a second
    // pixmap the size of the whole surface and `pop_layer` composited all of it
    // back. (The painter now pools its layer pixmaps and composites only the
    // part anything was drawn into, which removes most of that cost, but every
    // draw inside the group is still work with no output.) The idiom this
    // was found in is the always-mounted bottom sheet — a full-screen scrim
    // that fades in, parked at `opacity: 0` until a chip is tapped. On the
    // moto g stylus 5G, at 1080×2460, one such scrim cost about 48ms a frame
    // while being invisible: a 10MB pixmap allocation, an 18ms full-screen fill
    // into it, and a 28ms full-screen composite back out. The app carries three
    // of those sheets on its library screen, so roughly 145ms of every 290ms
    // frame was spent drawing three things that were not there. See card K24.
    //
    // The cut is on paint only. Hit-testing and layout do not come through
    // here, and CSS keeps an `opacity: 0` element in the box tree and reachable
    // by the pointer — which is exactly what a sheet parked at zero relies on.
    //
    // `display: contents` is the one exception, and it is the same exception
    // the zero-size branch below already makes: it generates no box, so there
    // is no group for opacity to composite and no layer is pushed for it — its
    // children paint into the grandparent at full strength, before this change
    // and after it.
    if node.computed_style.opacity <= 0.0 && node.computed_style.display != DisplayValue::Contents {
        return;
    }
    let layout = &node.layout;

    // Skip zero-size elements (display: none produces 0x0 layout).
    // display:contents nodes also have 0x0 layout (no box), but their children
    // still need to be painted — recurse into children then return.
    // Also skip elements with either dimension zero — they have no fillable area
    // for backgrounds/borders, and attempting to paint them produces degenerate
    // zero-area rects that trigger warnings in renderers like tiny-skia.
    // A native range of no area still draws its thumb, as in Chrome, so it
    // takes the path of a box with one.
    if (layout.width == 0.0 || layout.height == 0.0) && !is_native_range(node) {
        degenerate::paint_degenerate_box(
            tree,
            node_id,
            node,
            painter,
            scale,
            phase,
            offset_x,
            offset_y,
            font_cx,
            layout_cx,
            parent_transform,
        );
        return;
    }

    let b = node_box(tree, node, scale, offset_x, offset_y, parent_transform);
    if skips_outside_dirty(tree, node_id, node, painter, scale, &b, font_cx, layout_cx) {
        return;
    }

    match &node.kind {
        // Replaced content is line content (Appendix E step 7).
        NodeKind::Element(el) if el.tag == "svg" && !phase.draws_content() => {}
        NodeKind::Element(el) if el.tag == "img" && !phase.draws_content() => {}
        NodeKind::Element(el) if el.tag == "svg" => {
            paint_svg(
                tree,
                node,
                painter,
                scale,
                b.sx,
                b.sy,
                b.sw,
                b.sh,
                b.node_transform,
            );
        }
        NodeKind::Element(el) if el.tag == "img" => {
            img_element::paint_img(
                tree,
                node_id,
                node,
                painter,
                scale,
                (b.sx, b.sy, b.sw, b.sh),
                font_cx,
                layout_cx,
                b.node_transform,
            );
        }
        // Inline painting for a `data-viewport` node whose frame arrives by
        // name — the software backend's video path (issue #358).
        //
        // Sibling of the `data-render-surface` arm below and for the same
        // reason: a frame drawn *here*, during paint, sits at the node's own
        // z-order, so a drawer or a modal painted after it covers it by
        // ordinary paint order. The software backend used to blit video onto
        // the finished pixel buffer instead, clipped only by its
        // overflow-clipping ancestors, which destroyed every overlay above it.
        //
        // The guard is the map first: with no entry for this name
        // the node falls through to normal element painting, which is what
        // leaves the whole GPU compositor path untouched — that backend never
        // sets `VIEWPORT_PIXELS` for a `GameViewport`. A software `GameViewport`
        // (issue #361) does not take this arm either: it punches, and the element
        // arm draws its frame over the erase of its box, under its border and
        // children (#1866).
        //
        // And a node that says it is not ready (#348) falls through the same
        // way, frame in the map or not: a video that errored mid-stream keeps
        // its last buffer, and its node's placeholder is what it shows — which
        // is what the GPU backend shows too, where the layer is not handed to
        // the compositor.
        NodeKind::Element(_)
            if viewport_ready(node)
                && node.attributes().get("data-viewport").is_some_and(|name| {
                    has_viewport_pixels(name) && !viewport_punches(node, name)
                }) =>
        {
            viewport::paint_viewport_element(tree, node_id, node, painter, scale, phase, &b);
        }
        // Inline painting for render surfaces — draws pixels at the element's
        // position like <img>, participating in normal stacking and clipping.
        NodeKind::Element(_) => {
            element::paint_element(
                tree, node_id, node, painter, scale, phase, &b, font_cx, layout_cx,
            );
        }
        NodeKind::Text(_) if !phase.draws_content() => {}
        NodeKind::Text(text_data) => paint_text_leaf(
            tree,
            node,
            text_data,
            painter,
            scale,
            b.x,
            b.y,
            font_cx,
            layout_cx,
            parent_transform,
        ),
        _ => {} // Document, Comment -- invisible
    }
}

/// The node's box: its position, its device-pixel box, its transform and its
/// ink.
#[inline(never)]
fn node_box(
    tree: &NodeTree,
    node: &Node,
    scale: f64,
    offset_x: f64,
    offset_y: f64,
    parent_transform: Affine,
) -> NodeBox {
    let layout = &node.layout;
    // Absolute position of this node
    let x = offset_x + layout.x as f64 * scale;
    let y = offset_y + layout.y as f64 * scale;
    let w = layout.width as f64 * scale;
    let h = layout.height as f64 * scale;

    // Sticky position adjustment
    let y = sticky_y(tree, node, y, offset_y, scale);

    // What the box draws for itself is drawn on whole device pixels (#2368,
    // `pixel_snap`): its background, borders, shadows, outline and replaced
    // content, from `device_box`. `x`/`y` stay unsnapped for everything placed
    // *from* the box — its children, its text, its transform origin — since
    // Chrome snaps each box from its own accumulated position.
    let device_box = pixel_snap::snapped_box(x, y, w, h);
    let (sx, sy, sw, sh) = (
        device_box.x0,
        device_box.y0,
        device_box.width(),
        device_box.height(),
    );

    // Compose this node's CSS transform (about its transform-origin) onto
    // the parent transform. Shared by every paint arm below and by the cull
    // test — a transformed node renders at its visual position, not its
    // layout rect (#143).
    let node_transform = compose_node_transform(node, x, y, scale, parent_transform);

    // Dirty region optimization: skip drawing for nodes entirely outside
    // the dirty region. If overflow is clipped or node is a leaf, skip the
    // entire subtree. Otherwise skip only this node's drawing but still
    // recurse into children (they may have absolute positioning inside the
    // dirty region).
    //
    // Cull against the transformed bounding box; untransformed nodes keep
    // the plain AABB test (#143).
    //
    // The rect is the box grown by the node's own ink — `box-shadow`,
    // `outline`, `text-shadow` — so damage over a shadow's bleed and not its
    // box repaints the shadow there, where it used to be cleared and left
    // blank (#889 item 1).
    let ink = ink_rect(tree, node, x, y, w, h, scale);
    NodeBox {
        x,
        y,
        w,
        h,
        device_box,
        sx,
        sy,
        sw,
        sh,
        node_transform,
        ink,
    }
}

/// What the dirty-region cull ([`outside_dirty`]) leaves to draw of a node.
enum Cull {
    /// The node is drawn as usual.
    Draw,
    /// Nothing: the node and everything it paints are outside the damage.
    Skip,
    /// Its children alone: the node is outside the damage, and they may
    /// reach back in.
    ChildrenOnly,
}

/// The dirty-region cull: what is left to draw of a node, given the damage.
///
/// Out of line, and it only decides (#3554): [`skips_outside_dirty`] draws
/// the children, so this function's locals are not held on every level of
/// a subtree outside the damage.
#[inline(never)]
fn outside_dirty(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    scale: f64,
    b: &NodeBox,
) -> Cull {
    let NodeBox {
        x,
        y,
        ink,
        node_transform,
        ..
    } = *b;
    let node_outside_dirty = if node_transform == Affine::IDENTITY {
        !intersects_dirty_region(ink.x0, ink.y0, ink.width(), ink.height())
    } else {
        let bbox = node_transform.transform_rect_bbox(ink);
        !intersects_dirty_region(bbox.x0, bbox.y0, bbox.width(), bbox.height())
    };
    // **A box outside says nothing about a box that is not in its coordinate
    // space.** A `position: fixed` descendant is hoisted to its nearest
    // stacking-context ancestor and painted there with *zeroed* offsets, in
    // viewport space — so when that ancestor both clips and is outside, the
    // `return` below discards a box that is on screen. Measured: an
    // `overflow: hidden; z-index: 3` box at `top: 3000px` holding a fixed box
    // at `(300, 100)` paints 6400 green pixels without this guard and none
    // with it.
    //
    // This is the fifth instance of the shape #547 named three times over —
    // *a walk that stops early may not claim anything about what it did not
    // visit* — and it is here rather than filed because it changed character.
    // It was reachable only through a dirty region, where the pruned root has
    // to fall outside the damaged rect; card K43's off-window cull gives
    // `intersects_dirty_region` a second, always-present region, which makes it
    // fire on every full repaint.
    //
    // `creates_stacking_context` is the exact gate and not an approximation:
    // a fixed box hoists to the nearest stacking context, so a node that is not
    // one can never own such an entry, and anything hoisted *past* this node is
    // painted by an ancestor that this prune does not touch. The other arm —
    // skip-draw-and-recurse — needs no guard, because it already paints the
    // stacking sequence, hoisted entries and all. A childless node owns nothing
    // either way.
    //
    // Declining the shortcut means painting the node in full rather than taking
    // the cheaper skip-draw path, because that path pushes no clip: its
    // non-hoisted children would then paint *unclipped*, which trades a rare
    // missing box for a rare escaping one.
    //
    // **So the box is the wrong thing to ask, and #562 is what that cost.**
    // Declining for every stacking context meant an `opacity < 1` one parked
    // below the fold allocated, filled and composited a whole-surface pixmap
    // every frame — 26.7ms against 0.8ms on three full-screen `opacity: 0.5`
    // sheets at 1080x2460, most of this cull's own win handed back.
    //
    // The question is not "is this node a stacking context" but **"can anything
    // in this subtree paint on screen"**, and `layer_bounds` already answers
    // that for the two other callers that need it. So a stacking context is
    // pruned on a *definite* subtree extent that misses the target, and painted
    // in full on every not-knowing — a `position: fixed` descendant (which is
    // #561's case, and makes the extent escape by construction), a sticky one,
    // the visit budget, `MAX_DEPTH`. That is a bounded subtree walk in place of
    // a 10MB pixmap.
    //
    // **The narrowing #562 originally proposed — decline only for a stacking
    // context that also clips — is not lossless, and the difference is not one
    // a pixel count catches.** It hands the non-clipping ones to the
    // skip-draw-and-recurse arm, which sits before every `push_layer` here, so
    // the sheet's on-screen fixed descendant still painted and came back at
    // `[0, 200, 0, 255]` instead of `[0, 100, 0, 128]` — unfaded, with all 1017
    // tests in the crate green.
    let may_own_hoisted_entries = !node.children.is_empty() && node.creates_stacking_context();
    if node_outside_dirty && may_own_hoisted_entries {
        // The walk is only ever asked about a subtree paint is otherwise about
        // to draw in full, so on a `true` it replaces that paint rather than
        // adding to it. On a `false` it is an addition, not an alternative —
        // the subtree is painted anyway and the walk was overhead — which is
        // bounded by `MAX_VISITS` and measured at the adverse shape in that
        // constant's own doc. A `false` otherwise leaves this node exactly where
        // #561 left it.
        if subtree_is_entirely_outside(tree, node_id, scale, x, y, node_transform, |r| {
            intersects_dirty_region(r.x0, r.y0, r.width(), r.height())
        }) {
            return Cull::Skip;
        }
    } else if node_outside_dirty {
        // Both axes, not `clips_overflow()`'s OR (#535): a box clipping on
        // only one axis still lets a child paint past it on the open one, so
        // this node's own box missing the dirty region does not mean its
        // children do too — fall through to the recurse below instead of
        // returning. `clip_axes()` runs the shared display/contents guards
        // once rather than the two single-axis predicates running them twice.
        let (node_clips_x, node_clips_y) = node.clip_axes();
        if node_clips_x && node_clips_y {
            return Cull::Skip;
        }
        // Drawn with the lines, by the node itself.
        if atomics_paint(tree, node, scale, x, y, node_transform) {
            return Cull::Draw;
        }
        if node.children.is_empty() {
            return Cull::Skip;
        }
        return Cull::ChildrenOnly;
    }
    Cull::Draw
}

/// The dirty-region cull: `true` when the node is outside the damage and
/// nothing more is to be drawn for it. When its children may reach back in
/// ([`Cull::ChildrenOnly`]), they are drawn here and the node's own drawing
/// is skipped. On the paint recursion's path for each level outside the
/// damage, so it holds only what the children's call needs (#3554).
///
/// The children are drawn at their own origin, as everywhere paint enters them:
/// a container's children are laid out against its *scrolled* content
/// origin, so passing the unscrolled one would place the whole subtree
/// `scroll_offset` too far down and right. That was #408 — a latent
/// trap rather than a live bug, because a node only carries a scroll
/// offset if it scrolls and a node that scrolls answers
/// `clips_overflow`, so the both-axes guard in [`outside_dirty`] — before
/// #535 — always returned first. Both halves of that argument read the same
/// predicate, except in one place since #591 PR 1: a non-atomic inline
/// element never clips, while the scroll-container walks
/// (`find_scroll_container_at_point`, `clamp_scroll_offsets`,
/// the scrollbar geometry) read `overflow` against `Scroll | Auto`
/// directly, so a `<span style="overflow: auto">` can carry a scroll
/// offset and not clip. Its box is `0x0`, so no ink is at stake — and
/// correctness here should not depend on a guard above it at all.
///
/// **This branch is reachable by a partially-clipping node since
/// #535** (that guard only excludes both-axes-clipping), and unlike the
/// fully-unclipping case above, such
/// a node's children genuinely need a bracket on the clipping axis —
/// dropping it entirely, as the pre-#535 "skip-drawing branch returns
/// before the clip push" shape did, would let a child overflow straight
/// through the axis that *does* clip. So this pushes the same
/// `clip_shape` the normal drawing path would, skipping only the
/// background/border/etc paint that `node_outside_dirty` makes
/// pointless — never the clip itself.
#[allow(clippy::too_many_arguments)]
fn skips_outside_dirty(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    b: &NodeBox,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) -> bool {
    match outside_dirty(tree, node_id, node, scale, b) {
        Cull::Draw => return false,
        Cull::Skip => return true,
        Cull::ChildrenOnly => {}
    }
    let clipped = push_children_clip(painter, node_id, node, scale, b);
    paint_children_with_stacking(
        tree,
        node_id,
        painter,
        scale,
        b.x - node.scroll_offset.0 * scale,
        b.y - node.scroll_offset.1 * scale,
        font_cx,
        layout_cx,
        b.node_transform,
    );
    if clipped {
        painter.pop_layer();
    }
    true
}

/// [`skips_outside_dirty`]'s clip for the children: the one the node's own `overflow` asks
/// for, pushed when it has one (`true`). Out of line, so its shape is not
/// held while the children are drawn.
#[inline(never)]
fn push_children_clip(
    painter: &mut dyn Painter,
    node_id: RawNodeId,
    node: &Node,
    scale: f64,
    b: &NodeBox,
) -> bool {
    let Some((clip_rect, clip_radii)) = clip_shape(node, scale, b.x, b.y) else {
        return false;
    };
    push_box_clip(
        painter,
        node_id,
        b.node_transform,
        &clip_radii.shape(clip_rect),
    );
    true
}
