//! From a layout-local point to the text under it: the byte, grapheme,
//! glyph cluster or inline box.

use super::*;

/// Find the byte offset closest to the given (x, y) position.
///
/// This is the inverse of `caret_position_for_offset_layout`. It finds which
/// character position is closest to the given screen coordinates.
///
/// # Arguments
/// * `layout` - The Parley text layout
/// * `x` - The horizontal coordinate
/// * `y` - The vertical coordinate
///
/// # Returns
/// The byte offset of the character closest to the position
pub fn byte_offset_from_position(layout: &parley::layout::Layout<Brush>, x: f32, y: f32) -> usize {
    Cursor::from_point(layout, x, y).index()
}

/// [`byte_offset_from_position`] for a caret: the answer is a grapheme
/// boundary of `text`, the text `layout` was built from (#1684). Parley
/// splits a glyph that draws several characters — an emoji ZWJ sequence, a
/// flag, a keycap, `❤️` — into one caret stop per character, so a click on the
/// glyph's middle would put the caret inside the cluster; it goes to whichever
/// of the cluster's two edges is nearer `x` instead.
pub fn grapheme_offset_from_position(
    layout: &parley::layout::Layout<Brush>,
    text: &str,
    x: f32,
    y: f32,
) -> usize {
    let offset = byte_offset_from_position(layout, x, y);
    snap_to_grapheme_boundary(layout, text, offset, x)
}

/// `offset` if it is a grapheme boundary of `text`, else whichever edge of
/// the cluster around it has its caret nearer `x` in `layout` (#1684).
pub fn snap_to_grapheme_boundary(
    layout: &parley::layout::Layout<Brush>,
    text: &str,
    offset: usize,
    x: f32,
) -> usize {
    if offset > text.len() || rinch_words::is_grapheme_boundary(text, offset) {
        return offset;
    }
    let before = rinch_words::prev_grapheme_boundary(text, offset);
    let after = rinch_words::next_grapheme_boundary(text, offset);
    let (bx, _) = caret_position_for_offset_layout(layout, before);
    let (ax, _) =
        caret_position_for_offset_layout_with_affinity(layout, after, CaretAffinity::Upstream);
    if (x - bx).abs() <= (x - ax).abs() {
        before
    } else {
        after
    }
}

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
