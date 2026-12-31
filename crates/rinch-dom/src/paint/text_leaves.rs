//! The boxes a node's own text is laid out in, drawn in the node's style: raw
//! text in a flex or grid box (a leaf, an item of its own), and the anonymous
//! box round a run.

use super::*;

/// The boxes of `node`'s own text that draw past its border box, and where, in
/// physical px: its text leaves, and the anonymous boxes round its runs of
/// text. A colour or a `visibility` written to `node` changes how they are
/// drawn and can touch none of them, so `node`'s damage names them. One whose
/// lines, ink or place changed is paint-dirty itself, so the ink read here is
/// the painted one.
pub(super) fn past_box<'a>(
    tree: &'a NodeTree,
    node: &'a Node,
    scale: f64,
) -> impl Iterator<Item = (RawNodeId, Rect)> + 'a {
    let holds_leaves = matches!(
        node.computed_style.display,
        DisplayValue::Flex
            | DisplayValue::InlineFlex
            | DisplayValue::Grid
            | DisplayValue::InlineGrid
    );
    // Under a clip on both axes no text of the box's is drawn past it.
    let clipped = node.clip_axes() == (true, true);
    let children: &[RawNodeId] = if holds_leaves && !clipped {
        &node.children
    } else {
        &[]
    };
    let runs: &[RawNodeId] = if clipped { &[] } else { &node.run_boxes };
    let (sx, sy) = (node.scroll_offset.0 as f32, node.scroll_offset.1 as f32);
    children.iter().chain(runs).filter_map(move |&id| {
        let text = tree.get_live(id)?;
        if text.cached_text_parley.is_none() && text.text_layout.is_none()
            || !(text.is_text() || text.is_anonymous_block_box)
        {
            return None;
        }
        let ink = text.painted.as_ref()?.ink;
        let (at, size) = (&text.layout, &node.layout);
        let (left, top) = (at.x - sx, at.y - sy);
        // A box that holds its text, as scrolled, covers it.
        if left - ink[0] >= 0.0
            && top - ink[1] >= 0.0
            && left + at.width + ink[2] <= size.width
            && top + at.height + ink[3] <= size.height
        {
            return None;
        }
        let (x, y, transform) = compute_absolute_position_and_transform(tree, id, scale);
        // Its size is rounded, and its ink leaves that slack out.
        let drawn = pixel_snap::box_reach(x, y, at.width as f64 * scale, at.height as f64 * scale)
            .inflate(scale, scale);
        let ink = Outsets::from_css(ink, scale);
        Some((id, transform.transform_rect_bbox(ink.grow(drawn))))
    })
}
