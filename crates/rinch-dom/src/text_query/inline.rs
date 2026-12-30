//! Queries over an IFC root's lines: drawn points, layered spans, text
//! leaves, and the point queries of [`super::hit`] at the text's drawn place.

use super::selection::{Boxes, selection_rects_impl};
use super::*;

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
        let holds = selection_rects_impl(&inline.layout, s.start, s.end, Boxes::Covered, &|b| {
            inline.content_area_at(b)
        })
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

/// What of `span` — an inline element that paints in its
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
    let rects = layered_span_rects(tree, span, offset_x, offset_y)?;
    if rects.is_empty() {
        return Some(false);
    }
    rects
        .into_iter()
        .any(|(rx, ry, w, h)| (rx..rx + w).contains(&x) && (ry..ry + h).contains(&y))
        .then_some(true)
}

/// The `(x, y, width, height)` rects [`layered_span_at`] finds a point in,
/// in the space of the entry's `offset_x`/`offset_y`: empty for a span that
/// holds no text, `None` when `span` paints in no entry of its own.
pub fn layered_span_rects(
    tree: &crate::node::NodeTree,
    span: &crate::node::Node,
    offset_x: f32,
    offset_y: f32,
) -> Option<Vec<(f32, f32, f32, f32)>> {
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
        return Some(Vec::new());
    }
    let (ox, oy) = crate::paint::ifc_root_content_origin(root);
    let (dx, dy) = inline.relative_offset_at(range.start);
    let (tx, ty) = (offset_x + ox + dx, offset_y + oy + dy);
    let rects = selection_rects_impl(
        &inline.layout,
        range.start,
        range.end,
        Boxes::Covered,
        &|b| inline.content_area_at(b),
    );
    Some(
        rects
            .into_iter()
            .map(|(x, y, w, h)| (x + tx, y + ty, w, h))
            .collect(),
    )
}

/// The atomic inlines (`inline-block`s, images) that `span`'s entry paints
/// with its lines (#2819): those of its IFC whose innermost layered span is
/// `span`, in line order, less the ones with an entry of their own (#3956).
/// Hit testing tries them over the span's text, as paint draws them over it.
/// Of a span that is a stacking context it asks the span's sequence instead,
/// which holds these too. Empty for anything but a span that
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
        .filter(|&id| {
            // The positions hold the text and the inline elements too.
            tree.get_live(id).is_some_and(|n| {
                n.display_mode.is_atomic_inline()
                    && !crate::paint::atomic_paints_in_own_entry(tree, n)
            }) && spans.owner_of(tree, root.id, id) == Some(span.id)
        })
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
fn leaf_measure(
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
/// drawn: moved by the relative inline elements around it (#2346, #2404) with
/// its line, and by its own offset (#3956) without it. A box with an offset
/// of its own is under a point on its own rows; one that offset does not move
/// sideways, on the rest of its line's rows too, as an unmoved box is. A
/// point past the right end of a line whose last item is a box is after it
/// (#1599), as beside an unmoved one. `get` looks a node up.
pub fn inline_box_in_inline<'a>(
    inline: &crate::node::InlineLayout,
    x: f32,
    y: f32,
    get: impl Fn(u64) -> Option<&'a crate::node::Node>,
) -> Option<(u64, bool)> {
    use parley::layout::PositionedLayoutItem;
    if inline.relative_spans.is_empty() {
        return inline_box_at_point(&inline.layout, x, y);
    }
    let mut past = None;
    for line in inline.layout.lines() {
        let rows = crate::ifc::line_top(&line)..crate::ifc::line_bottom(&line);
        let mut last = None;
        for item in line.items() {
            let b = match item {
                PositionedLayoutItem::InlineBox(b) if crate::ifc::is_edge_box(b.id) => continue,
                PositionedLayoutItem::InlineBox(b) => b,
                PositionedLayoutItem::GlyphRun(_) => {
                    last = None;
                    continue;
                }
            };
            let (dx, dy) = inline.inline_box_relative_offset(b.id, &get);
            let own = inline.own_box_offset(b.id).unwrap_or((0.0, 0.0));
            let on_line = rows.contains(&(y - (dy - own.1)));
            let on_rows = (own != (0.0, 0.0) && (b.y..b.y + b.height).contains(&(y - dy)))
                || (own.0 == 0.0 && on_line);
            if on_rows && (b.x..b.x + b.width).contains(&(x - dx)) {
                return Some((b.id, x - dx >= b.x + b.width / 2.0));
            }
            // Past where its line left it, and nearer the drawn box's right
            // edge than its left.
            let end = (b.x + b.width - own.0).max(b.x + b.width / 2.0);
            last = (on_line && x - dx >= end && !b.is_rtl()).then_some((b.id, true));
        }
        past = past.or(last);
    }
    // Not where a moved element's text is drawn past the line's end.
    past.filter(|_| unmoved_point(inline, x, y) == (x, y))
}
