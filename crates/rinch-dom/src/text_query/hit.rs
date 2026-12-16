//! Hit testing a laid-out IFC: the inline box, glyph cluster and layered span
//! under a point, and a text leaf's text.

use super::*;

/// The inline box under layout-local `(x, y)`, as `(box id, after)`: `after`
/// when the point is on the box's right half. `None` when the point is on no
/// inline box — over text, beside a line's end, or above or below the text.
///
/// Parley's own hit test ([`byte_offset_from_position`]) steps over an inline
/// box to the byte of what follows it, which is the byte of both of the box's
/// sides; this is what tells them apart (#1104). A point on the line past the
/// right end of a line whose last item is a box is after that box, as
/// [`caret_on_line`] answers it (#1599: a press right of a line-final image
/// landed before it). Left-to-right only.
pub fn inline_box_at_point(
    layout: &parley::layout::Layout<Brush>,
    x: f32,
    y: f32,
) -> Option<(u64, bool)> {
    use parley::layout::PositionedLayoutItem;
    for line in layout.lines() {
        if !(crate::ifc::line_top(&line)..crate::ifc::line_bottom(&line)).contains(&y) {
            continue;
        }
        let mut last = None;
        for item in line.items() {
            match item {
                PositionedLayoutItem::InlineBox(b) if crate::ifc::is_edge_box(b.id) => {}
                PositionedLayoutItem::InlineBox(b) => {
                    if (b.x..b.x + b.width).contains(&x) {
                        return Some((b.id, x >= b.x + b.width / 2.0));
                    }
                    last = Some((b.id, b.x + b.width, b.is_rtl()));
                }
                PositionedLayoutItem::GlyphRun(_) => last = None,
            }
        }
        // Past the right end of a right-to-left box is before it.
        return last.and_then(|(id, end, rtl)| (x >= end && !rtl).then_some((id, true)));
    }
    None
}

/// The byte range of the glyph cluster **under** layout-local `(x, y)` — the
/// character the pointer is over — or `None` when no glyph is under it: beside
/// the end of a line, above or below the text, in an inline box.
///
/// Not [`byte_offset_from_position`], which answers the nearest *caret*
/// boundary: over the right half of a word's last letter that is the position
/// after the letter, which says nothing about the letter itself. Link hover and
/// link activation ask about the letter.
pub fn cluster_range_at_point(
    layout: &parley::layout::Layout<Brush>,
    x: f32,
    y: f32,
) -> Option<std::ops::Range<usize>> {
    // `from_point_exact` clamps `y` to the first and last lines.
    if !(0.0..layout.height()).contains(&y) {
        return None;
    }
    parley::layout::Cluster::from_point_exact(layout, x, y).map(|(c, _)| c.text_range())
}

/// [`cluster_range_at_point`], only where the point is on the glyphs
/// themselves: between its run's ascent and descent around the line's
/// baseline, not in the line's leading above or below them. An inline
/// element's box is its content area in Chrome too (a click in a tall line's
/// leading is the block's, not the link's, Chrome 156).
pub fn glyph_cluster_at_point(
    layout: &parley::layout::Layout<Brush>,
    x: f32,
    y: f32,
) -> Option<std::ops::Range<usize>> {
    if !(0.0..layout.height()).contains(&y) {
        return None;
    }
    let (cluster, _) = parley::layout::Cluster::from_point_exact(layout, x, y)?;
    let baseline = cluster.line().metrics().baseline;
    let run = cluster.run();
    let m = run.font_metrics();
    (y >= baseline - m.ascent && y <= baseline + m.descent).then(|| cluster.text_range())
}

/// Where layout-local point `(x, y)` over `inline`'s **drawn** text is in
/// its lines (#2404): the text of a `position: relative` inline element is
/// drawn at its offset (#1425), and the lines hold it unmoved, so a point on
/// a moved fragment — a span's clusters on one line, its line's top to
/// bottom, moved by the span's offset — is moved back by that offset before
/// a lookup. The innermost (narrowest) span whose fragment holds the point
/// answers; a span's offset is that of every span around its text,
/// itself included. `(x, y)` unchanged when no moved fragment holds it, and
/// whenever nothing in the IFC is relatively positioned.
pub fn unmoved_point(inline: &crate::node::InlineLayout, x: f32, y: f32) -> (f32, f32) {
    if inline.relative_spans.is_empty() {
        return (x, y);
    }
    let mut best: Option<(usize, (f32, f32))> = None;
    for s in &inline.relative_spans {
        let len = s.end - s.start;
        if len == 0 || best.is_some_and(|(l, _)| l <= len) {
            continue;
        }
        let (dx, dy) = inline
            .relative_spans
            .iter()
            .filter(|t| t.start <= s.start && s.end <= t.end)
            .fold((0.0, 0.0), |(a, b), t| (a + t.dx, b + t.dy));
        let holds = selection_rects_impl(&inline.layout, s.start, s.end, None)
            .into_iter()
            .any(|(rx, ry, w, h)| {
                (rx + dx..rx + dx + w).contains(&x) && (ry + dy..ry + dy + h).contains(&y)
            });
        if holds {
            best = Some((len, (dx, dy)));
        }
    }
    best.map_or((x, y), |(_, (dx, dy))| (x - dx, y - dy))
}

/// What of `span` — a `position: relative` inline element that paints in its
/// own entry of a stacking sequence (#2819, `paint::paints_in_own_entry`) —
/// point `(x, y)` may be over, in the space of that entry's
/// `offset_x`/`offset_y` (its IFC root's scrolled border-box origin, as paint
/// reads it): `Some(true)` over its drawn text, `Some(false)` when it holds
/// no text (only atomic inlines, [`layered_span_boxes`]), `None` when the
/// point is off its text, or `span` is no such element. Its text is its byte
/// range's selection rects, one per line piece, moved by its offset and
/// those of the relative spans around it, as [`unmoved_point`] reads a
/// fragment. Hit testing asks this at the span's place in the sequence, so a
/// span painted over a box is tapped over it too.
pub fn layered_span_at(
    tree: &crate::node::NodeTree,
    span: &crate::node::Node,
    offset_x: f32,
    offset_y: f32,
    x: f32,
    y: f32,
) -> Option<bool> {
    if !crate::paint::paints_in_own_entry(span) {
        return None;
    }
    let root = span.ifc_root.and_then(|r| tree.get_live(r))?;
    let inline = root.text_layout.as_ref()?;
    let range = inline
        .relative_spans
        .iter()
        .chain(&inline.relative_spans_resting)
        .find(|s| s.owner == span.id)?;
    if range.start == range.end {
        return Some(false);
    }
    let (ox, oy) = crate::paint::ifc_root_content_origin(root);
    let (dx, dy) = inline.relative_offset_at(range.start);
    let (lx, ly) = (x - offset_x - ox - dx, y - offset_y - oy - dy);
    selection_rects_impl(&inline.layout, range.start, range.end, None)
        .into_iter()
        .any(|(rx, ry, w, h)| (rx..rx + w).contains(&lx) && (ry..ry + h).contains(&ly))
        .then_some(true)
}

/// The atomic inlines (`inline-block`s, images) that `span`'s entry paints
/// (#2819): those of its IFC whose innermost layered span is `span`, in
/// line order. Hit testing tries them over the span's text, as paint draws
/// them over it. Empty for anything but a span that
/// `paint::paints_in_own_entry`.
pub fn layered_span_boxes(
    tree: &crate::node::NodeTree,
    span: &crate::node::Node,
) -> Vec<crate::node::RawNodeId> {
    if !crate::paint::paints_in_own_entry(span) {
        return Vec::new();
    }
    let Some(root) = span.ifc_root.and_then(|r| tree.get_live(r)) else {
        return Vec::new();
    };
    let Some(inline) = root.text_layout.as_ref() else {
        return Vec::new();
    };
    let Some(spans) = crate::paint::LayeredSpans::of(tree, inline) else {
        return Vec::new();
    };
    inline
        .child_positions
        .iter()
        .map(|&(id, _)| id)
        .filter(|&id| spans.owner_of(tree, root.id, id) == Some(span.id))
        .collect()
}

/// The text a **text leaf** (a flex or grid container's own text, laid out
/// on its own as `cached_text_parley`, in no IFC root) was shaped from: its
/// text node's text with its white space processed by its element's
/// `white-space`. Offsets into the leaf's layout are offsets into this text,
/// as an IFC root's are into its `text_content`. `None` for a node that is no
/// laid-out leaf, and for a leaf of white space only, which is laid out as
/// nothing (#1760). The text and `white-space` are read live, so between a
/// restyle of `white-space` and the next layout they can be newer than the
/// layout; ask after layout, as every caller does.
pub fn text_leaf_text(tree: &crate::node::NodeTree, node_id: u64) -> Option<String> {
    let measure = leaf_measure(tree, node_id)?;
    Some(
        crate::ifc::LeafText::of(measure.content, measure.white_space)
            .text
            .into_owned(),
    )
}

/// Whether `node_id` is a text leaf with text, as [`text_leaf_text`] answers,
/// without building its text.
pub fn is_text_leaf(tree: &crate::node::NodeTree, node_id: u64) -> bool {
    leaf_measure(tree, node_id).is_some()
}

/// The measure of laid-out text leaf `node_id` that is not all white space.
pub(super) fn leaf_measure(
    tree: &crate::node::NodeTree,
    node_id: u64,
) -> Option<crate::node::TextMeasure<'_>> {
    let node = tree.get(node_id)?;
    if node.text_layout.is_some() {
        return None;
    }
    node.cached_text_parley.as_ref()?;
    let Some(&crate::node::NodeContext::Text(text)) = tree
        .taffy
        .get_node_context(tree.taffy.taffy_of_node(node.id)?)
    else {
        return None;
    };
    let measure = crate::node::TextMeasure::of(&tree.nodes, text)?;
    let blank = measure
        .content
        .bytes()
        .all(|b| matches!(b, b' ' | b'\t' | b'\n' | b'\r'));
    (!blank).then_some(measure)
}

/// [`grapheme_offset_from_position`] over an IFC root's lines, at the text
/// drawn under the point ([`unmoved_point`], #2404).
pub fn grapheme_offset_in_inline(inline: &crate::node::InlineLayout, x: f32, y: f32) -> usize {
    let (x, y) = unmoved_point(inline, x, y);
    grapheme_offset_from_position(&inline.layout, &inline.text_content, x, y)
}

/// [`cluster_range_at_point`] over an IFC root's lines, at the text drawn
/// under the point ([`unmoved_point`], #2404).
pub fn cluster_range_in_inline(
    inline: &crate::node::InlineLayout,
    x: f32,
    y: f32,
) -> Option<std::ops::Range<usize>> {
    let (x, y) = unmoved_point(inline, x, y);
    cluster_range_at_point(&inline.layout, x, y)
}

/// [`glyph_cluster_at_point`] over an IFC root's lines, at the text drawn
/// under the point ([`unmoved_point`], #2404).
pub fn glyph_cluster_in_inline(
    inline: &crate::node::InlineLayout,
    x: f32,
    y: f32,
) -> Option<std::ops::Range<usize>> {
    let (x, y) = unmoved_point(inline, x, y);
    let found = glyph_cluster_at_point(&inline.layout, x, y)?;
    // The spaces a line removes at its end are no text a point is over
    // (#2607): Chrome 157 hits the block there, past the inline element's
    // fragment.
    if crate::ifc::collapsible_space_at(inline, found.start)
        && let Some(cluster) = parley::layout::Cluster::from_byte_index(&inline.layout, found.start)
        && crate::ifc::LineContent::of(&cluster.line(), inline)
            .hung
            .is_some_and(|(h0, h1)| (h0 as f32..h1 as f32).contains(&x))
    {
        return None;
    }
    Some(found)
}

/// [`inline_box_at_point`] over an IFC root's lines, each box where it is
/// drawn: moved by the relative inline elements around it (#2346, #2404),
/// on its line moved with it. `get` looks a node up.
pub fn inline_box_in_inline<'a>(
    inline: &crate::node::InlineLayout,
    x: f32,
    y: f32,
    get: impl Fn(u64) -> Option<&'a crate::node::Node>,
) -> Option<(u64, bool)> {
    if inline.relative_spans.is_empty() {
        return inline_box_at_point(&inline.layout, x, y);
    }
    for line in inline.layout.lines() {
        let (top, bottom) = (crate::ifc::line_top(&line), crate::ifc::line_bottom(&line));
        for item in line.items() {
            if let parley::layout::PositionedLayoutItem::InlineBox(b) = item
                && !crate::ifc::is_edge_box(b.id)
            {
                let (dx, dy) = inline.inline_box_relative_offset(b.id, &get);
                if (b.x + dx..b.x + dx + b.width).contains(&x)
                    && (top + dy..bottom + dy).contains(&y)
                {
                    return Some((b.id, x - dx >= b.x + b.width / 2.0));
                }
            }
        }
    }
    None
}
