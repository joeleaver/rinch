//! Where a caret stands: its line, its x beside a line boundary or an inline
//! box, and the box an editor draws it as.

use super::*;

/// The caret a text editor draws at `byte_offset` with `affinity`, as `(x,
/// top, height)` in the node's text coordinates: at
/// [`caret_position_for_offset_with_affinity`]'s x, over the content area of
/// the text beside it ([`caret_extent_for_offset_layout`]), moved as that
/// text's glyphs are. Where no text is beside it, the caret's line top, as
/// tall as [`glyph_bounds_for_offset`] there.
pub fn caret_box_for_offset_with_affinity(
    doc: &crate::dom_impl::RinchDocument,
    node_id: u64,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<(f32, f32, f32)> {
    let (x, y) = caret_position_for_offset_with_affinity(doc, node_id, byte_offset, affinity)?;
    let node = doc.tree.nodes.get(node_id)?;
    let extent = match (&node.text_layout, &node.cached_text_parley) {
        // Moved as the glyphs it is measured from are (#1425): the text
        // before the caret, which a relative span may hold when the text
        // after it is not in it, or the reverse.
        (Some(inline), _) => caret_extent_and_source(&inline.layout, byte_offset, affinity)
            .map(|(top, h, source)| (top + inline.glyph_offset_at(source).1, h)),
        (None, Some(layout)) => caret_extent_for_offset_layout(layout, byte_offset, affinity),
        (None, None) => node.children.iter().find_map(|&child| {
            let layout = doc
                .tree
                .nodes
                .get_live(child)?
                .cached_text_parley
                .as_ref()?;
            Some(caret_extent_for_offset_layout(
                layout,
                byte_offset,
                affinity,
            ))
        })?,
    };
    Some(match extent {
        Some((top, height)) => (x, top, height),
        None => {
            let height =
                glyph_bounds_for_offset(doc, node_id, byte_offset).map_or(18.0, |g| g.height);
            (x, y, height)
        }
    })
}

/// The index of the line Parley draws a caret at `byte_offset` with
/// `affinity` on (see [`visual_line_range`]). `None` for an empty layout.
pub(super) fn caret_line_index(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<usize> {
    use parley::layout::Affinity as A;
    let last = layout.lines().len().checked_sub(1)?;
    // The line of the cluster `Cursor::geometry` draws the caret from — the
    // same choice, made the same way — read as an index. Not by the caret's
    // y: line boxes can overlap and need not even start in order (an image
    // on a baseline reaches past the next line's top; a 72px span in 24px
    // lines makes a box that starts above the line before it), so no rule
    // on `block_min_coord` names the line every time (#1121).
    if let Some((cluster, _)) = line_boundary_caret(layout, byte_offset, affinity) {
        return Some(cluster.path().line_index().min(last));
    }
    let affinity = match affinity {
        CaretAffinity::Downstream => A::Downstream,
        CaretAffinity::Upstream => A::Upstream,
    };
    let cursor = Cursor::from_byte_index(layout, byte_offset, affinity);
    // The cursor's own affinity: at the text's end and at 0 Parley forces one.
    let affinity = cursor.affinity();
    let cluster = match cursor.visual_clusters(layout) {
        [Some(left), Some(right)] => {
            if left.is_end_of_line() && left.is_soft_line_break() {
                if left.is_rtl() && affinity == A::Downstream
                    || !left.is_rtl() && affinity == A::Upstream
                {
                    left
                } else {
                    right
                }
            } else if left.is_end_of_line() {
                right
            } else {
                left
            }
        }
        [Some(left), None] if left.is_hard_line_break() => return Some(last),
        [Some(left), _] => left,
        [_, Some(right)] => right,
        _ => return Some(last),
    };
    Some(cluster.path().line_index().min(last))
}

/// [`caret_position_for_offset_layout`] for a caret with `affinity` at a soft
/// wrap (#301): Parley's own `Cursor` affinity, whose geometry puts an
/// `Upstream` caret at a soft line break at the end of the upper line.
pub fn caret_position_for_offset_layout_with_affinity(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> (f32, f32) {
    // The top of the line it is drawn on ([`crate::ifc::line_top`]). parley
    // 0.12's `Cursor::geometry` tops a caret at the line's content area,
    // which holds the strut — the block's own font, however small the text
    // at the caret — so a 16px run in a 32px block put it 8px above its line.
    let top = caret_line_index(layout, byte_offset, affinity)
        .and_then(|i| layout.get(i))
        .map(|line| crate::ifc::line_top(&line));
    if let Some(x) = line_boundary_caret(layout, byte_offset, affinity).and_then(boundary_x) {
        return (x, top.unwrap_or(0.0));
    }
    let affinity = match affinity {
        CaretAffinity::Downstream => Affinity::Downstream,
        CaretAffinity::Upstream => Affinity::Upstream,
    };
    let cursor = Cursor::from_byte_index(layout, byte_offset, affinity);
    let geom = crate::float_wrap::caret_box(layout, &cursor);
    (geom.x0 as f32, top.unwrap_or(geom.y0 as f32))
}

/// The vertical extent of the caret a text editor draws at `byte_offset`
/// with `affinity`, as `(top, height)` in `layout`'s coordinates: the content
/// area of the text it stands beside (`crate::ifc::span_content_box`: its
/// font's rounded ascent above the baseline its run was placed on, to its
/// rounded descent below), as Chrome draws a caret. On the caret's line
/// that is the text before it, as Chrome draws a caret at the end of a text
/// node, else the text after it (a line's start). On a line holding only a
/// hard break (an empty line of preformatted text) it is the break's font
/// around the line's baseline. `None` when the line holds no text at all
/// (an inline box alone on it).
pub fn caret_extent_for_offset_layout(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<(f32, f32)> {
    caret_extent_and_source(layout, byte_offset, affinity).map(|(top, h, _)| (top, h))
}

/// [`caret_extent_for_offset_layout`], with the layout byte of the text the
/// extent is measured from: what moves the caret with that text's glyphs (a
/// relative span, #1425).
pub(super) fn caret_extent_and_source(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<(f32, f32, usize)> {
    let index = caret_line_index(layout, byte_offset, affinity)?;
    let line = layout.get(index)?;
    // Only a cluster on the caret's own line: at a wrap, the text before
    // the caret is on the line above.
    let on_line =
        |byte: usize| cluster_holding(layout, byte).filter(|c| c.path().line_index() == index);
    let text = |byte: usize| on_line(byte).filter(|c| !c.is_hard_line_break());
    if let Some(cluster) = byte_offset
        .checked_sub(1)
        .and_then(text)
        .or_else(|| text(byte_offset))
    {
        let start = cluster.text_range().start;
        let (top, bottom) = crate::ifc::span_content_box(layout, &line, start)?;
        return Some((top, bottom - top, start));
    }
    // An empty line: the break's font around the line's baseline, as the
    // lines of text around it have theirs.
    let brk = on_line(byte_offset)?;
    let run = brk.run();
    let m = run.font_metrics();
    let baseline = line.metrics().baseline;
    let (ascent, descent) = (m.ascent.round(), m.descent.round());
    Some((baseline - ascent, ascent + descent, brk.text_range().start))
}

/// The caret's x at `byte` with `affinity`, as
/// [`caret_position_for_offset_layout_with_affinity`] draws it: Parley's
/// `Cursor` geometry, but for a caret at a line boundary
/// ([`line_boundary_caret`]) the edge of the cluster on its side.
pub(super) fn caret_x(
    layout: &parley::layout::Layout<Brush>,
    byte: usize,
    affinity: Affinity,
) -> f32 {
    let ours = match affinity {
        Affinity::Downstream => CaretAffinity::Downstream,
        Affinity::Upstream => CaretAffinity::Upstream,
    };
    line_boundary_caret(layout, byte, ours)
        .and_then(boundary_x)
        .unwrap_or_else(|| {
            crate::float_wrap::caret_box(layout, &Cursor::from_byte_index(layout, byte, affinity))
                .x0 as f32
        })
}

/// The cluster holding `byte`, found line by line. Parley's own lookup
/// (`Cluster::from_byte_index`) binary-searches the lines by their byte
/// ranges, which a line holding nothing but an inline box (an image alone
/// on its line) leaves out of order, and its `Cursor` takes the line's end
/// from its last *item*, which an inline box at the line's edge (an image,
/// a padded element's edge box) is.
pub(super) fn cluster_holding(
    layout: &parley::layout::Layout<Brush>,
    byte: usize,
) -> Option<parley::layout::Cluster<'_, Brush>> {
    layout
        .lines()
        .filter(|line| line.text_range().contains(&byte))
        .flat_map(|line| line.runs().collect::<Vec<_>>())
        .find(|run| run.text_range().contains(&byte))?
        .clusters()
        .find(|c| c.text_range().contains(&byte))
}

/// The cluster a caret at `byte` is drawn against when `byte` is where one
/// line of left-to-right text ends and the next begins, and whether on its
/// trailing edge: the end of the upper line (`Upstream`, the last cluster
/// before `byte`'s trailing edge) or the start of the lower one
/// (`Downstream`, the leading edge of the cluster at `byte`). After a hard
/// break both are the lower line's start, which Parley already answers
/// (`None`), as it does anywhere that is not a line boundary.
///
/// An inline box has no bytes, so at a line boundary next to one Parley's
/// caret took the wrong line (#1711, #1903): beside a line that ends with a
/// padded element's closing edge box, the downstream caret at the next
/// line's first character was drawn at that line's end, because the line's
/// last item is the box and not the cluster before `byte`; and before an
/// image alone on its line, the upstream caret at the end of the text
/// before it was drawn at the start of the text after it.
pub(super) fn line_boundary_caret(
    layout: &parley::layout::Layout<Brush>,
    byte: usize,
    affinity: CaretAffinity,
) -> Option<(parley::layout::Cluster<'_, Brush>, bool)> {
    let at = cluster_holding(layout, byte)?;
    let before = cluster_holding(layout, byte.checked_sub(1)?)?;
    if before.path().line_index() == at.path().line_index()
        || before.is_rtl()
        || at.is_rtl()
        || before.is_hard_line_break()
    {
        return None;
    }
    Some(match affinity {
        CaretAffinity::Upstream => (before, true),
        CaretAffinity::Downstream => (at, false),
    })
}

/// The x of [`line_boundary_caret`]'s answer: the cluster's left edge
/// (left-to-right text only), past its advance on its trailing edge.
pub(super) fn boundary_x(
    (cluster, trailing): (parley::layout::Cluster<'_, Brush>, bool),
) -> Option<f32> {
    let x = crate::float_wrap::cluster_x(&cluster)?;
    Some(if trailing { x + cluster.advance() } else { x })
}

/// The caret beside the inline box `box_id` in `layout`, as `(x, y, height)`
/// layout-local: on the box's left edge, or its right edge when `after`, at the
/// top of the box's line and one line high — the line box a text caret on that
/// line is drawn in ([`glyph_bounds_for_offset_layout`]). `None` when no line
/// holds the box.
///
/// An inline box occupies no bytes of the layout's text, so no byte offset can
/// say which side of it a caret is on (#1104). "After" is the box's logical
/// end: its right edge in left-to-right text, its left edge in a
/// right-to-left run (#1835): the side the box's own resolved bidi level
/// (`PositionedInlineBox::is_rtl`, the level its line was reordered by) puts
/// what follows it on, so the caret and the drawn box cannot disagree (#2542).
pub fn inline_box_caret(
    layout: &parley::layout::Layout<Brush>,
    box_id: u64,
    after: bool,
) -> Option<(f32, f32, f32)> {
    for line in layout.lines() {
        for item in line.items() {
            if let parley::layout::PositionedLayoutItem::InlineBox(b) = item
                && b.id == box_id
            {
                let right = after != b.is_rtl();
                let x = if right { b.x + b.width } else { b.x };
                return Some((
                    x,
                    crate::ifc::line_top(&line),
                    crate::ifc::line_bottom(&line) - crate::ifc::line_top(&line),
                ));
            }
        }
    }
    None
}
