//! Visual lines: the line a caret is on, its byte range, its line box and
//! edges, and where a caret goes on another line.

use super::caret::line_boundary_caret;
use super::*;

/// The byte range of the **visual line** a caret at `byte_offset` with
/// `affinity` is drawn on, as its Home and End want it (#1107): `start` is the
/// line's first byte; `end` is its wrap point on a soft-wrapped line (after
/// any hanging whitespace — the same position as the next line's start, which
/// End draws upstream, #301), the byte **before** the break on a line a hard
/// break ends, and the text's end on the last line. `None` for an empty
/// layout.
///
/// The line is the one Parley draws the caret on, in the layout's own space —
/// no hit test and no window geometry — so it answers the same for a caret
/// scrolled out of view, clipped, or transformed. An `Upstream` caret at a
/// soft wrap point is drawn on the upper line; a caret after a hard break on
/// the far line whatever its affinity; a caret right before an inline box
/// (an image, which has no bytes) that ends a line on that line (#1118
/// review).
pub fn visual_line_range(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<std::ops::Range<usize>> {
    // The line the caret is DRAWN on (Parley's own `Cursor`, which puts an
    // upstream caret at a soft wrap on the upper line and a caret after a hard
    // break on the far one), not the line whose byte range holds the caret
    // byte: an inline box has no bytes, so a caret right before an image that
    // ends a line is drawn on that line while its byte starts the next one.
    let line = layout
        .lines()
        .nth(caret_line_index(layout, byte_offset, affinity)?)?;
    Some(line_edge_range(layout, &line))
}

/// The line box `(top, height)` of the visual line a caret at `byte_offset`
/// with `affinity` is drawn on, in the layout's own space: the line Parley
/// draws that caret on (as [`visual_line_range`] finds it), from its top to
/// its bottom (`crate::ifc::line_top`) — the whole line, its leading
/// included, so every position on one line answers the same box. `None` for
/// an empty layout.
pub fn line_box_for_offset(
    layout: &parley::layout::Layout<Brush>,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<(f32, f32)> {
    let line = layout
        .lines()
        .nth(caret_line_index(layout, byte_offset, affinity)?)?;
    Some((
        crate::ifc::line_top(&line),
        crate::ifc::line_bottom(&line) - crate::ifc::line_top(&line),
    ))
}

/// [`visual_line_range`] in the text-bearing element `node_id`'s layout.
pub fn visual_line_range_for_node(
    doc: &crate::dom_impl::RinchDocument,
    node_id: u64,
    byte_offset: usize,
    affinity: CaretAffinity,
) -> Option<std::ops::Range<usize>> {
    // Its glyphs, shaped again if they were evicted.
    crate::text_residency::ensure_shaped(&doc.tree, node_id);
    let node = doc.tree.nodes.get(node_id)?;
    if let Some(ref inline_layout) = node.text_layout {
        return visual_line_range(&inline_layout.layout, byte_offset, affinity);
    }
    if let Some(ref layout) = node.cached_text_parley {
        return visual_line_range(layout, byte_offset, affinity);
    }
    None
}

/// Which visual line [`visual_line_edges`] is asked about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineOf {
    /// The line Parley draws a caret at this byte with this affinity on (the
    /// line [`visual_line_range`] finds).
    Caret(usize, CaretAffinity),
    /// The line holding the inline box with this id: where a caret drawn
    /// against that box's edge is (#1116). An inline box has no bytes, so a
    /// caret beside an image is drawn from the image's box, which can be on
    /// another line than the one the byte query picks.
    InlineBox(u64),
}

/// A visual line's edges, as Home and End want them (#1116).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VisualLineEdges {
    /// The line's bytes, as [`visual_line_range`] gives them.
    pub range: std::ops::Range<usize>,
    /// The inline box that is the line's first item, if one is.
    pub first_box: Option<u64>,
    /// The inline box that is the line's last item, if one is.
    pub last_box: Option<u64>,
    /// No glyph run on the line is right-to-left. Items are in visual order,
    /// so `first_box` and `last_box` are the line's logical edges only then.
    pub ltr: bool,
}

/// The edges of the visual line `at` names: its bytes, and the inline boxes
/// that are its first and last items. An inline box (an image) has no bytes,
/// so the line's edge byte is the byte of both sides of a box there, and of
/// a box at that byte on the neighbouring line: the items say which side of
/// the box the line's edge is (#1116). `None` for an empty layout, or a box
/// the layout does not hold.
pub fn visual_line_edges(
    layout: &parley::layout::Layout<Brush>,
    at: LineOf,
) -> Option<VisualLineEdges> {
    use parley::layout::PositionedLayoutItem;
    let line = layout.lines().nth(line_index_of(layout, at)?)?;
    let as_box = |item: PositionedLayoutItem<'_, Brush>| match item {
        PositionedLayoutItem::InlineBox(b) if !crate::ifc::is_edge_box(b.id) => Some(b.id),
        _ => None,
    };
    // An edge box (#1426) is an inline element's padding, not an item
    // a caret is placed against: the edge is the first or last other item.
    let real = |item: &PositionedLayoutItem<'_, Brush>| !matches!(item, PositionedLayoutItem::InlineBox(b) if crate::ifc::is_edge_box(b.id));
    let ltr = line.items().all(|it| match it {
        PositionedLayoutItem::GlyphRun(g) => !g.run().is_rtl(),
        PositionedLayoutItem::InlineBox(_) => true,
    });
    Some(VisualLineEdges {
        range: line_edge_range(layout, &line),
        first_box: line.items().find(real).and_then(as_box),
        last_box: line.items().filter(real).last().and_then(as_box),
        ltr,
    })
}

/// [`visual_line_edges`] in the text-bearing element `node_id`'s layout.
pub fn visual_line_edges_for_node(
    doc: &crate::dom_impl::RinchDocument,
    node_id: u64,
    at: LineOf,
) -> Option<VisualLineEdges> {
    // Its glyphs, shaped again if they were evicted.
    crate::text_residency::ensure_shaped(&doc.tree, node_id);
    let node = doc.tree.nodes.get(node_id)?;
    if let Some(ref inline_layout) = node.text_layout {
        return visual_line_edges(&inline_layout.layout, at);
    }
    if let Some(ref layout) = node.cached_text_parley {
        return visual_line_edges(layout, at);
    }
    None
}

/// Where a caret at layout-local `x` on line `line_index` goes, as a press
/// at `x` on that line would place it, but with the line given by index
/// rather than by a y coordinate — line boxes can overlap (an image on a
/// baseline, a 72px span in 24px lines, a `line-height` smaller than the
/// font), so a y in one line's box can name another (#1121): the caret byte
/// (Parley's `Cursor::from_point` rule for the cluster under or nearest
/// `x`, snapped to a grapheme boundary of `text` as
/// [`grapheme_offset_from_position`] snaps it) and, when `x` is over an
/// inline box on the line (or past a line that ends in one), that box and
/// whether `x` is on its right half, as [`inline_box_at_point`] answers.
/// `None` for a line the layout does not have, or one with neither text
/// nor a box.
pub fn caret_on_line(
    layout: &parley::layout::Layout<Brush>,
    text: &str,
    line_index: usize,
    x: f32,
) -> Option<(usize, Option<(u64, bool)>)> {
    use parley::layout::{BreakReason, PositionedLayoutItem};
    let line = layout.get(line_index)?;
    // Each run's visual left edge (its first glyph run's offset; a run is
    // split into several glyph runs by style), and the inline box under `x`.
    let mut runs = Vec::new();
    let mut inline_box = None;
    let mut last_box: Option<(u64, f32, bool)> = None;
    for item in line.items() {
        match item {
            PositionedLayoutItem::GlyphRun(g) => {
                last_box = None;
                let run = *g.run();
                if runs
                    .last()
                    .is_none_or(|(_, r): &(f32, parley::layout::Run<'_, Brush>)| {
                        r.index() != run.index()
                    })
                {
                    runs.push((g.offset(), run));
                }
            }
            PositionedLayoutItem::InlineBox(b) => {
                if crate::ifc::is_edge_box(b.id) {
                    continue;
                }
                if inline_box.is_none() && (b.x..b.x + b.width).contains(&x) {
                    inline_box = Some((b.id, x >= b.x + b.width / 2.0));
                }
                last_box = Some((b.id, b.x + b.width, b.is_rtl()));
            }
        }
    }
    // Past the right end of a right-to-left box is before it, as
    // `inline_box_at_point` answers.
    if inline_box.is_none()
        && let Some((id, end, false)) = last_box
        && x >= end
    {
        inline_box = Some((id, true));
    }
    // The cluster, as `Cluster::from_point` picks it once it has the line.
    let mut byte = None;
    let last_run = runs.len().saturating_sub(1);
    'runs: for (i, (start, run)) in runs.iter().enumerate() {
        let is_last_run = i == last_run;
        if x > start + run.advance() && !is_last_run {
            continue;
        }
        let last_cluster = run.cluster_range().len().saturating_sub(1);
        let mut edge = *start;
        for (v, cluster) in run.visual_clusters().enumerate() {
            let advance = cluster.advance();
            if x > edge + advance && !(is_last_run && v == last_cluster) {
                edge += advance;
                continue;
            }
            let leading = x <= edge + advance * 0.5;
            let range = cluster.text_range();
            let side = if leading {
                parley::layout::ClusterSide::Left
            } else {
                parley::layout::ClusterSide::Right
            };
            // `Cursor::from_point`'s side rule, with its line edges: the
            // outer half of a cluster at the line's end whose direction is
            // not the paragraph's is the line's logical start or end (#2950).
            byte = Some(
                if let Some((at, _)) = parley::editing::line_edge_hit(&cluster, side) {
                    at
                } else if cluster.is_rtl() {
                    if leading { range.end } else { range.start }
                } else if leading || cluster.is_line_break() == Some(BreakReason::Explicit) {
                    range.start
                } else {
                    range.end
                },
            );
            break 'runs;
        }
    }
    let byte = match byte {
        Some(b) => snap_to_grapheme_boundary(layout, text, b, x),
        None => {
            inline_box?;
            line.text_range().start
        }
    };
    Some((byte, inline_box))
}

/// A line's bytes as [`visual_line_range`] gives them: up to the hard break
/// that ends it, if one does.
fn line_edge_range(
    layout: &parley::layout::Layout<Brush>,
    line: &parley::layout::Line<'_, Brush>,
) -> std::ops::Range<usize> {
    use parley::layout::{BreakReason, Cluster};
    let range = line.text_range();
    let mut end = range.end;
    if line.break_reason() == BreakReason::Explicit
        && end > range.start
        && let Some(cluster) = Cluster::from_byte_index(layout, end - 1)
        && cluster.is_hard_line_break()
    {
        end = cluster.text_range().start;
    }
    range.start..end.max(range.start)
}

/// The index of the line `at` names (see [`LineOf`]): the line Parley draws
/// that caret on, or the line holding that inline box.
pub fn line_index_of(layout: &parley::layout::Layout<Brush>, at: LineOf) -> Option<usize> {
    use parley::layout::PositionedLayoutItem;
    match at {
        LineOf::Caret(byte, affinity) => caret_line_index(layout, byte, affinity),
        LineOf::InlineBox(id) => layout.lines().position(|l| {
            l.items()
                .any(|it| matches!(it, PositionedLayoutItem::InlineBox(b) if b.id == id))
        }),
    }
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
