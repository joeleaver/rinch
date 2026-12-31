//! An element's own text, drawn between its box and its children, and
//! what it draws and pops after its children.

use super::element::OpenElement;
use super::*;

/// The element's own lines, when it is an IFC root, and the highlights
/// under them. Its block children are drawn after this, by
/// [`super::element::paint_element`].
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_own_text(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    phase: Phase,
    b: &NodeBox,
    visible: bool,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
) {
    let NodeBox {
        x,
        y,
        w,
        h,
        node_transform,
        ..
    } = *b;
    // The highlights of this box's content, painted over its
    // backgrounds — an IFC root's inline backgrounds too — and under
    // its text, as Chrome paints a selection (#2666): the read-only
    // text selection (`user-select: text`), and the boxes held for it
    // (`set_highlight_owner`, the editor's selection wash).
    //
    // The read-only one highlights this box's own text, so it goes
    // with it (#829), and is moved by the box's scroll offset as that
    // text is (#1707).
    // Its glyphs, shaped again if they were evicted: drawn below,
    // and read by the selection highlight. Residency keeps what
    // paint draws (`drawn_text`).
    if node.text_layout.is_some() {
        let ink = ink_rect(tree, node, x, y, w, h, scale);
        drawn_text::ensure_drawn(tree, node_id, node, ink, scale, node_transform);
    }
    let mut under_text = |painter: &mut dyn Painter,
                          font_cx: &mut parley::FontContext,
                          layout_cx: &mut parley::LayoutContext<Brush>| {
        if visible && node.text_layout.is_some() {
            let (off_x, off_y) = ifc_root_content_origin(node);
            paint_text_selection_highlight(
                node,
                painter,
                scale,
                x + off_x as f64 * scale - node.scroll_offset.0 * scale,
                y + off_y as f64 * scale - node.scroll_offset.1 * scale,
                node_transform,
            );
        }
        paint_held_highlights(tree, node_id, painter, font_cx, layout_cx);
    };

    // Check if this is an IFC root with a cached inline layout
    if let Some(inline_layout) = &node.text_layout {
        // Paint inline content at the content-box origin (inside padding+border),
        // accounting for scroll offset.
        let (off_x, off_y) = ifc_root_content_origin(node);
        let scroll_x = node.scroll_offset.0 * scale;
        let scroll_y = node.scroll_offset.1 * scale;
        let content_x = x + off_x as f64 * scale - scroll_x;
        let content_y = y + off_y as f64 * scale - scroll_y;
        let ifc_text_shadows = node.computed_style.text_shadow.as_slice();
        // The lines are Appendix E step 7: a split run's content pass
        // (#2276).
        if phase.draws_content() {
            paint_inline_layout(
                tree,
                painter,
                scale,
                content_x,
                content_y,
                inline_layout,
                font_cx,
                layout_cx,
                ifc_text_shadows,
                node_transform,
                node,
                // The root's own visibility answers only for text no
                // range maps to; each text run follows its own element
                // (#829).
                !visible,
                Some(&mut under_text),
                None,
            );
        }
    } else {
        if phase.draws_content() {
            under_text(painter, font_cx, layout_cx);
        }
    }
}

/// What the element draws after its children: its scrollbars and its
/// `filter` washes. Then it pops the clip and the opacity group
/// `element::open_element` opened.
#[inline(never)]
#[allow(clippy::too_many_arguments)]
pub(super) fn close_element(
    tree: &NodeTree,
    node_id: RawNodeId,
    node: &Node,
    painter: &mut dyn Painter,
    scale: f64,
    phase: Phase,
    b: &NodeBox,
    open: OpenElement,
) {
    let NodeBox {
        x,
        y,
        node_transform,
        ..
    } = *b;
    let OpenElement {
        group,
        pushes_clip,
        visible,
        radii,
        rect,
    } = open;
    // Follows the *push*, not `clips` — a clip elided above as
    // provably removing nothing was never pushed, and popping it would
    // take a layer off the stack that belongs to somebody else.
    if pushes_clip {
        painter.pop_layer();
    }

    // Paint scrollbar overlays for scroll containers — unless the
    // stacking context this box is drawn in draws them later, over the
    // box's own hoisted positioned descendants (#1717).
    //
    // Gated up front on `scrolls_y`/`scrolls_x`, so a node that scrolls
    // on neither axis — almost every node — pays a few enum checks and
    // nothing else.
    //
    // A scrollbar is the container's own visual, so a hidden container
    // draws none (#829) — hit testing already offers none to press.
    // Past the element of a backdrop being painted, nothing is drawn
    // (#2719).
    let past_backdrop = tree.paint_features.backdrop_filters && backdrop::stopped();
    if visible
        && phase.draws_content()
        && !past_backdrop
        && (node.scrolls_y() || node.scrolls_x())
        && !bars_deferred(node_id)
    {
        paint_scrollbars(tree, node_id, painter, scale, x, y, node_transform);
    }

    // Apply CSS filter approximations (after content is painted, before opacity pop)
    let cs = &tree.get(node_id).unwrap().computed_style;
    // Gated on the box's own visibility (#829): the approximation is an
    // overlay over this box's border box, so a hidden box would still
    // darken or grey whatever is behind it. (The real `filter` would
    // apply to a `visibility: visible` descendant; the overlay cannot
    // express that either way.)
    //
    // A list that moves pixels is drawn exactly by its raster
    // instead, colour functions included (#2719).
    let has_filter = visible
        && !past_backdrop
        && (cs.filter_brightness != 1.0 || cs.filter_grayscale > 0.0)
        && !cs.has_raster_filter();

    if has_filter {
        // Brightness: overlay black (darken) or white (brighten) with calculated alpha
        if cs.filter_brightness != 1.0 {
            let brightness = cs.filter_brightness;
            if brightness < 1.0 {
                // Darken: overlay black with alpha = 1.0 - brightness.
                // Hand the painter the float and let it do the single
                // 8-bit quantisation, by rounding — `x as u8` truncated,
                // biasing every filtered element one level light (#260).
                let dark = AlphaColor::<Srgb>::BLACK.with_alpha((1.0 - brightness).clamp(0.0, 1.0));
                painter.fill_color(Fill::NonZero, node_transform, dark, &radii.shape(rect));
            } else if brightness > 1.0 {
                // Brighten: overlay white with alpha proportional to
                // excess brightness. Same rounding note as above.
                let light =
                    AlphaColor::<Srgb>::WHITE.with_alpha((brightness - 1.0).clamp(0.0, 1.0));
                painter.fill_color(Fill::NonZero, node_transform, light, &radii.shape(rect));
            }
        }

        // Grayscale approximation: desaturation effect
        if cs.filter_grayscale > 0.0 {
            let grayscale = cs.filter_grayscale.clamp(0.0, 1.0);
            // Push a saturation layer: gray rect with Saturation blend at grayscale alpha
            painter.push_layer(
                BlendMode::Saturation,
                grayscale,
                node_transform,
                &rect.into(),
            );
            // Fill with neutral gray
            let gray = AlphaColor::<Srgb>::from_rgba8(128, 128, 128, 255);
            painter.fill_color(Fill::NonZero, node_transform, gray, &radii.shape(rect));
            painter.pop_layer();
        }
    }

    if let Some(group) = group {
        group.pop(painter);
    }
}
