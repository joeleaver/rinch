//! An element's own box: what it draws under its children, and the layers
//! it opens for them.

use super::*;

/// What [`open_element`] leaves open for the children and for
/// [`element_content::close_element`].
pub(super) struct OpenElement {
    /// The opacity group, popped last.
    pub(super) group: Option<GroupLayer>,
    /// Whether a clip was pushed for the children (a clip that provably
    /// removes nothing is not).
    pub(super) pushes_clip: bool,
    /// Not `visibility: hidden` or `collapse`.
    pub(super) visible: bool,
    /// The box's corner radii.
    pub(super) radii: BorderRadii,
    /// The box on whole device pixels.
    pub(super) rect: Rect,
}

/// [`paint_node_unmasked`]'s element arm.
///
/// **Keep this a spine** (#3177): the paint recursion passes through it once
/// per level of the tree, and holds its frame while the levels below are
/// drawn, so it keeps only what is live across that call. What the box draws
/// before its children is [`open_element`]; its text, [`element_content::paint_own_text`];
/// what it draws and pops after them, [`element_content::close_element`].
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_element(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    phase: Phase,
    b: &NodeBox,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    let open = open_element(
        tree, node_id, node, painter, scale, phase, b, font_cx, layout_cx,
    );
    // Then its text and its children, the children at the box's scroll offset.
    let visible = open.visible;
    let scroll_x = node.scroll_offset.0 * scale;
    let scroll_y = node.scroll_offset.1 * scale;
    paint_children_with_stacking(
        tree,
        node_id,
        painter,
        scale,
        b.x - scroll_x,
        b.y - scroll_y,
        font_cx,
        layout_cx,
        b.node_transform,
        Some(&mut |painter, font_cx, layout_cx| {
            element_content::paint_own_text(
                tree, node_id, node, painter, scale, phase, b, visible, font_cx, layout_cx,
            )
        }),
    );
    element_content::close_element(tree, node_id, node, painter, scale, phase, b, open);
}

/// What the element draws before its children: its opacity group and
/// backdrop, shadows, background, borders, outline and replaced content, and
/// the clip it pushes for its children.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
fn open_element(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    phase: Phase,
    b: &NodeBox,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) -> OpenElement {
    let NodeBox {
        x,
        y,
        w,
        h,
        sx,
        sy,
        sw,
        sh,
        device_box,
        node_transform,
        ..
    } = *b;
    let rect = device_box;
    // A table's own background, border and shadows are its table
    // box's, which its captions are outside (#2394): the bands they
    // take above and below are left out. (Its outline goes round
    // the captions, as in Chrome.)
    let (by, bh) = match crate::table_layout::caption_bands(tree, node) {
        Some((top, bottom)) => {
            let (top, bottom) = (top as f64 * scale, bottom as f64 * scale);
            let (y0, y1) = clip::padding_edges(y, h, top, bottom);
            (y0, y1 - y0)
        }
        None => (sy, sh),
    };
    let box_rect = Rect::new(sx, by, sx + sw, by + bh);
    let visible = !matches!(
        node.computed_style.visibility,
        VisibilityValue::Hidden | VisibilityValue::Collapse
    );

    // Get border-radius from computed style, each axis resolved
    // against its own side and the corners fitted to the box (#977).
    // `clip::border_radii` is the one definition, so the clip shape
    // and the background it clips cannot round differently.
    let radii = border_radii(node, scale);
    let rounded = !radii.is_square();

    // Get opacity from computed style and push layer if needed
    // The layer's bounds are the union of what the subtree
    // actually paints, not this element's border box —
    // [`opacity_layer_bounds`]. tiny-skia ignores the shape; Vello
    // clips every command in the layer to it, and a stacking context
    // does not clip its descendants, so a box shadow or an overflowing
    // child used to be drawn by one painter and thrown away by the
    // other (card K36).
    // Left out while a filter's raster composited at it is drawn
    // (#2719).
    //
    // Opened under the clips a fixed descendant escapes, when it holds
    // one ([`GroupLayer`], #549).
    let opacity = filter::own_opacity(node_id, node.computed_style.opacity);
    let group = (opacity < 1.0).then(|| {
        let bounds = opacity_layer_shape(tree, node_id, scale, x, y);
        GroupLayer::push(
            tree,
            node_id,
            node,
            painter,
            opacity,
            node_transform,
            &bounds,
        )
    });

    // A `backdrop-filter` (#2719): what is behind, filtered, under
    // everything the box paints and inside its opacity, clipped to
    // its border box. Not for the backdrop root being painted again
    // for another backdrop, whose own backdrop is not in its image.
    #[cfg(feature = "filter-raster")]
    if visible
        && tree.paint_features.backdrop_filters
        && !node.computed_style.backdrop_filter.is_empty()
        && node.computed_style.has_backdrop_effect()
        && !backdrop::is_bare(node_id)
    {
        backdrop::draw(
            tree,
            node_id,
            painter,
            scale,
            rect,
            &radii.shape(rect),
            node_transform,
            font_cx,
            layout_cx,
        );
    }

    // Handle overflow clipping. (The scrollbar
    // overlays at the bottom ask a different question — is this a
    // *scroll* container, `Node::scrolls_y`/`scrolls_x` — than the clip
    // bracket does.)
    // The clip shape comes from `clip::clip_shape` so that everything
    // that needs to know where this box clips asks one function:
    // `layer_bounds` and the dirty-region prune today, a hoisted
    // entry's clip chain in #324's second stage.
    let clip = clip_shape(node, scale, x, y);

    // Whether the background below is going to write a pixel at all.
    //
    // Usually it is not, because the colour is fully transparent, which
    // is the case for most elements on most pages. `background-color`'s
    // initial value is `transparent`, and Stylo hands that back as a
    // real colour
    // rather than as an absence, so `from_stylo` turns it into
    // `BackgroundValue::Color(rgba(0, 0, 0, 0))` — a value this code
    // then dutifully filled. A `SourceOver` fill at alpha 0 writes no
    // pixel, so every one of those was a rasterisation of the element's
    // whole box for no output at all, and it cost in proportion to the
    // box: on the moto g stylus 5G a full-screen one measured 11–12ms,
    // and a single frame of the library screen spent about 70ms on
    // eight of them. See card K24.
    //
    // The skip is here, in paint, and deliberately not in `from_stylo`:
    // `transition/diff.rs` interpolates a `background-color` transition
    // only when both ends are `Color`, so collapsing transparent to
    // `None` in the computed style would silently stop
    // `transparent → red` from animating. Paint is the layer that gets
    // to decide something is not worth drawing; the style has to keep
    // the colour it was given.
    let paints_a_background = visible
        && (!node.computed_style.background_layers.is_empty()
            || match &node.computed_style.background {
                BackgroundValue::None => false,
                BackgroundValue::Color(c) => c.components[3] > 0.0,
                _ => true,
            });

    // **Two ways a clip layer can be certain to clip nothing, and
    // neither of them is free to push.**
    //
    // Vello implements every clip as a blend-stack layer: for each
    // 16x16 tile the clip's bounding box touches, the fine stage saves
    // the tile's pixels on the way in and blends them back on the way
    // out, whatever is drawn between. That is two extra passes over
    // the clipped area, paid whether or not the clip removes a single
    // pixel. The software painter pays a comparable price for the same
    // reason. So a clip that provably removes nothing is worth not
    // pushing, and on this app's library screen 39 of the 41 clips in
    // a frame were exactly that.
    //
    // The first case is a clip that contains the whole render target.
    // It can only remove pixels that are outside the window and are
    // discarded anyway. On the library screen that is the app shell's
    // own root, `overflow: hidden` over the full 1080x2460 — 1.2ms of
    // a 17.8ms frame on the moto g stylus 5G, for a layer whose entire
    // effect was to copy the screen out and copy it back.
    //
    // The second case is a box nothing inside reaches past; see
    // [`clip_cuts_nothing`], which is `layer_bounds`' own walk asked to
    // stop one intersection short. Every row title on that screen is
    // one: `overflow: hidden` with `text-overflow: ellipsis`, where the
    // ellipsis cut draws nothing past the box (`painted_width`, #1100),
    // so the clip has nothing left to cut. Eighteen of those, plus the
    // chips and the search field, were 2.8ms.
    //
    // It is that walk and not a local one because the local one was
    // wrong: it measured an IFC root's text from the border-box origin
    // while paint draws it at the content origin, so a padded box
    // elided a clip that its own text was entirely outside — 268 ink
    // pixels past the clip on the measured fixture. `layer_bounds`
    // mirrors paint node for node and already had that right, along
    // with a visit budget, `MAX_DEPTH`, and the not-knowing states.
    //
    // Together with the off-window cull in
    // [`intersects_dirty_region`] this takes the frame from 17.8ms of
    // GPU to 12.0ms. See card K43 for the full per-class table.
    //
    // The shape goes to `None` and the pop at the bottom follows the
    // push. (Whether the box clips at all used to gate the viewport
    // hole-punch walk too, so it had to survive the elision; a
    // `GameViewport` now clears its own box, #1866.)
    //
    // **Both cases require a square clip, and that is not a detail.**
    // A rounded clip removes the corners *of its own box*, so "nothing
    // inside reaches past the box" does not mean "nothing is cut" — the
    // clip shape is smaller than the box it was derived from. The
    // commit this came from tested `radius` in the first case only,
    // where it reads as being about the bounding box, and left the
    // second uncovered: a `border-radius: 40px; overflow: hidden` box
    // with a child exactly its own size had its corners stop being cut.
    // Caught by stage A's `a_rounded_clip_cuts_its_corners`, which did
    // not exist when this was written, so the guard is now on the whole
    // suppression rather than on one arm of it.
    let mut useless = false;
    // #536: the clip's own rect is the **padding** box, which can be
    // smaller than `rect` (the border box) once a border has width.
    // `covers_target` and `clip_cuts_nothing` both ask what the clip
    // itself would cut, so they take `clip`'s rect — never `rect` —
    // or a box covering the viewport right up to its own border
    // (common: an app-shell root at the window size) could still
    // decide "nothing to clip" from the larger border box while its
    // smaller padding-box clip was the one actually in question.
    if !rounded && let Some((clip_rect, _)) = clip {
        // A rotated or skewed clip is not its own bounding box, so
        // only an axis-aligned one may be tested this way.
        let m = node_transform.as_coeffs();
        let axis_aligned = m[1].abs() < 1e-9 && m[2].abs() < 1e-9;
        let bbox = node_transform.transform_rect_bbox(clip_rect);
        let covers_target = axis_aligned
            && VIEWPORT.with(|v| match v.get() {
                None => false,
                Some(vp) => {
                    bbox.x0 <= vp.target.x0 + 0.5
                        && bbox.y0 <= vp.target.y0 + 0.5
                        && bbox.x1 >= vp.target.x1 - 0.5
                        && bbox.y1 >= vp.target.y1 - 0.5
                }
            });
        if covers_target || clip_cuts_nothing(tree, node_id, scale, x, y, clip_rect) {
            useless = true;
        }
    }
    let clip = if useless { None } else { clip };
    let pushes_clip = clip.is_some();

    // A `GameViewport` whose frame is a compositor layer under the UI
    // is the base layer (#1866): it clears its box when paint reaches
    // it, over its own background and inset shadow and under its
    // border, so nothing painted before it shows there. Only while it
    // is visible: a `visibility: hidden` viewport (one in a closed
    // `Drawer`) is its own visual, and clears nothing (#854's paint
    // half; the old hole was cut regardless).
    let clears_for_viewport = node
        .attributes()
        .get("data-viewport")
        .is_some_and(|name| viewport_punches(node, name));

    // A native range draws its track for a background and its thumb for
    // content (#3774).
    let native_range = visible
        .then(|| super::super::range_control::NativeRange::of(tree, node, scale, (sx, sy, sw, sh)))
        .flatten();

    // Only paint this element's own visuals if visible
    // (children may override with visibility: visible)
    //
    // The background, border and shadows are Appendix E step 4, drawn
    // in a split run's backgrounds pass; the outline and the replaced
    // or form content after them belong to its content pass (#2276).
    if visible && phase.draws_box() {
        // Render box-shadow from computed style
        if !node.computed_style.box_shadow.is_empty() {
            paint_box_shadow(
                painter,
                &node.computed_style.box_shadow,
                sx,
                by,
                sw,
                bh,
                scale,
                node,
                node_transform,
            );
        }

        // A row's and row group's backgrounds, which have no box of
        // their own to paint on (`table_layout`).
        if let Some(cell) = &node.table_cell {
            for color in cell.under.iter().flatten() {
                if color.components[3] > 0.0 {
                    painter.fill_color(Fill::NonZero, node_transform, *color, &radii.shape(rect));
                }
            }
        }

        // Get background from computed style (solid color or gradient).
        if let Some(range) = &native_range {
            range.paint_track(painter, scale, node_transform);
        } else if paints_a_background {
            let refused = crate::image_minify::refusals();
            // `background-clip: text` (#2719): the element's text
            // and its in-flow descendants', where paint draws them.
            let mut text_mask = |p: &mut dyn Painter| {
                text_clip::draw_subtree_text_mask(tree, node, p, scale, x, y, node_transform)
            };
            background::paint_background(
                painter,
                tree,
                &node.computed_style,
                scale,
                box_rect,
                Fill::NonZero,
                &radii.shape(box_rect),
                node_transform,
                Some(&mut text_mask),
            );
            defer_if_refused(tree, node_id, refused);
        }

        // Inset shadows: above the background, below the border
        // (css-backgrounds-3 §7.1; #974).
        if !node.computed_style.box_shadow.is_empty() {
            borders::paint_inset_box_shadow(
                painter,
                &node.computed_style.box_shadow,
                sx,
                by,
                sw,
                bh,
                scale,
                radii,
                node,
                node_transform,
                &tree.perf,
            );
        }

        // The base-layer clear (#1866): over everything painted so far
        // in this box, the viewport's own background and inset shadow
        // included, which are beneath the game too.
        // On the GPU window the viewport is offered to the split path
        // first, as a base layer (#1866): taken, the compositor puts
        // the game under the UI and replaces what is beneath it
        // inside the box, and nothing is cleared here. Refused, the box is cleared in the scene and the
        // runtime composites this frame's game as a layer.
        let base_split = clears_for_viewport
            && offer_base_split(
                tree,
                node_id,
                node,
                painter,
                scale,
                rect,
                radii,
                node_transform,
            );
        if clears_for_viewport && !base_split {
            clear_viewport_box(
                tree,
                node_id,
                node,
                painter,
                scale,
                rect,
                node_transform,
                !has_viewport_pixels(node.attributes().get("data-viewport").unwrap_or("")),
            );
            // The software window's frame (#361), drawn over the
            // erase in the border box, as the GPU window's layer is
            // composited there; the border and children below then
            // draw over it on both (review of #1883, D2). The
            // letterbox is the erase: see-through on a transparent
            // window. Nothing on the GPU window, which has no inline
            // frame for a `GameViewport`.
            paint_viewport_frame(
                painter,
                node,
                scale,
                rect,
                !radii.is_square(),
                node_transform,
            );
        }

        // Render borders per-side with style support
        if native_range.is_none() {
            paint_borders(painter, node, scale, sx, by, sw, bh, radii, node_transform);
        }
    }
    if visible && phase.draws_content() {
        if let Some(range) = &native_range {
            range.paint_thumb(
                painter,
                scale,
                node_transform,
                clip_shape(node, scale, x, y),
            );
        }
        // Render outline (drawn outside the box model). A table's
        // goes round its captions too, as in Chrome.
        paint_outline(painter, node, scale, sx, sy, sw, sh, radii, node_transform);

        // A `RenderSurface`'s frame is its content, as an `<img>`'s
        // picture is (#1768): in the content box, over the background
        // and inside the border, rounded by the inner radius.
        if node.attributes().contains_key("data-render-surface") {
            // The box's ink, where the window draws it: what the paint
            // cull tests, so a split's runtime damages the surface's
            // region before any frame paints it (#1899 review).
            let ink = node_transform.transform_rect_bbox(ink_rect(tree, node, x, y, w, h, scale));
            paint_surface_frame(
                painter,
                node,
                scale,
                (sx, sy, sw, sh),
                ink,
                radii,
                node_transform,
            );
        }

        // A host-owned GPU texture (#2082) is the element's content
        // the same way, sized by the element's own box.
        if HOST_TEXTURES_ON.with(Cell::get) && node.attributes().contains_key("data-host-texture") {
            paint_host_texture(
                painter,
                node,
                scale,
                (sx, sy, sw, sh),
                radii,
                node_transform,
            );
        }

        // An input element's value (a range has no text)
        if matches!(node.tag(), Some("input" | "textarea"))
            && !crate::form_control::step::is_range_input(node)
        {
            let value =
                crate::form_control::control_value(&tree.nodes, node_id).unwrap_or_default();
            let scroll = crate::form_control::field_scroll(tree, font_cx, layout_cx, node_id);
            super::super::field_value::paint_input_value(
                node,
                &value,
                tree,
                painter,
                scale,
                (x, y, w, h),
                font_cx,
                layout_cx,
                node_transform,
                scroll,
            );
        } else if node.tag() == Some("select") {
            // The closed control's label + arrow. Options are display:none
            // (they don't lay out); the selected label is painted here.
            select::paint_select_value(
                tree,
                node_id,
                painter,
                scale,
                x,
                y,
                w,
                h,
                font_cx,
                layout_cx,
                node_transform,
            );
        }
    }

    // A `position: fixed` entry of this root's sequence lifts this
    // bracket and puts the same layer back (#545, #549), read off the
    // stack `ClipTrackingPainter` mirrors.
    let root_clip: Option<PaintShape> =
        clip.map(|(clip_rect, clip_radii)| clip_radii.shape(clip_rect));
    if let Some(shape) = &root_clip {
        push_box_clip(painter, node_id, node_transform, shape);
    }
    OpenElement {
        group,
        pushes_clip,
        visible,
        radii,
        rect,
    }
}
