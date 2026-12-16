//! Selection rectangles over a layout or an IFC root's lines, bidi pieces
//! and inline boxes included.

use super::caret::caret_x;
use super::*;

/// Selection rectangles `(x, y, width, height)` (layout-local) covering the
/// byte range `[a, b)` in `layout`: one rect per visual piece of the range on
/// each line it spans — one per line for left-to-right text, and on a line
/// holding a right-to-left run one per contiguous visual stretch (#1114).
/// Used to render a text selection's highlight.
pub fn selection_rects_for_layout(
    layout: &parley::layout::Layout<Brush>,
    a: usize,
    b: usize,
) -> Vec<(f32, f32, f32, f32)> {
    selection_rects_impl(layout, a, b, None, &|_| None)
}

/// [`selection_rects_for_layout`] over a text leaf's own layout
/// (`Node::cached_text_parley`, a text node laid out on its own), its text
/// measured by `content_area`: the primary font of the element the text is
/// in ([`leaf_content_area`]), as the caret on it is (#3829). `None` measures
/// each run by its own font.
pub(crate) fn selection_rects_for_leaf(
    layout: &parley::layout::Layout<Brush>,
    a: usize,
    b: usize,
    content_area: Option<(f32, f32)>,
) -> Vec<(f32, f32, f32, f32)> {
    selection_rects_impl(layout, a, b, None, &|_| content_area)
}

/// [`selection_rects_with_boxes`] over a text leaf's own layout, measured as
/// [`selection_rects_for_leaf`] measures it.
pub(crate) fn selection_rects_with_boxes_for_leaf(
    layout: &parley::layout::Layout<Brush>,
    a: usize,
    b: usize,
    selected: &[u64],
    content_area: Option<(f32, f32)>,
) -> Vec<(f32, f32, f32, f32)> {
    selection_rects_impl(layout, a, b, Some(selected), &|_| content_area)
}

/// The content area of the primary font a text leaf's text is in
/// (`ComputedStyle::content_area_px`): its parent element's for a text node,
/// its own for an element. `get` looks a node up.
pub(crate) fn leaf_content_area<'a>(
    node: &crate::node::Node,
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a crate::node::Node>,
) -> Option<(f32, f32)> {
    if node.is_text() {
        get(node.parent?)?.computed_style.content_area_px()
    } else {
        node.computed_style.content_area_px()
    }
}

/// [`selection_rects_for_layout`] over an IFC root's lines, each piece moved
/// where its text is drawn by the relative inline elements around it (#1425):
/// the range is cut at every relative span's edge inside it and each part is
/// moved by the offset its first byte is drawn at. The same rects as
/// [`selection_rects_for_layout`] when nothing in the IFC is relatively
/// positioned.
pub fn selection_rects_for_inline(
    inline: &crate::node::InlineLayout,
    a: usize,
    b: usize,
) -> Vec<(f32, f32, f32, f32)> {
    let (a, b) = (a.min(b), a.max(b));
    let primary = |byte| inline.content_area_at(byte);
    if inline.relative_spans.is_empty() {
        return selection_rects_impl(&inline.layout, a, b, None, &primary);
    }
    let mut cuts: Vec<usize> = inline
        .relative_spans
        .iter()
        .flat_map(|s| [s.start, s.end])
        .filter(|&c| a < c && c < b)
        .collect();
    cuts.push(a);
    cuts.push(b);
    cuts.sort_unstable();
    cuts.dedup();
    let mut out = Vec::new();
    for w in cuts.windows(2) {
        let (dx, dy) = inline.relative_offset_at(w[0]);
        out.extend(
            selection_rects_impl(&inline.layout, w[0], w[1], None, &primary)
                .into_iter()
                .map(|(x, y, width, height)| (x + dx, y + dy, width, height)),
        );
    }
    out
}

/// [`selection_rects_with_boxes`] over an IFC root's lines, moved where the
/// text and boxes are drawn (#1425), as [`selection_rects_for_inline`] moves
/// the text: the range is cut at each relative span's edge, and each part is
/// asked with the selected boxes that are drawn at its offset and stand in
/// it (each box once). `get` looks a node up.
pub fn selection_rects_with_boxes_for_inline<'a>(
    inline: &crate::node::InlineLayout,
    a: usize,
    b: usize,
    selected: &[u64],
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a crate::node::Node> + Copy,
) -> Vec<(f32, f32, f32, f32)> {
    let (a, b) = (a.min(b), a.max(b));
    let primary = |byte| inline.content_area_at(byte);
    if inline.relative_spans.is_empty() {
        return selection_rects_impl(&inline.layout, a, b, Some(selected), &primary);
    }
    let mut cuts: Vec<usize> = inline
        .relative_spans
        .iter()
        .flat_map(|s| [s.start, s.end])
        .filter(|&c| a < c && c < b)
        .collect();
    cuts.push(a);
    cuts.push(b);
    cuts.sort_unstable();
    cuts.dedup();
    // Each selected box: where it stands in the text (an atomic inline's
    // byte; `None` for an edge box) and the offset it is drawn at.
    let at: std::collections::HashMap<u64, usize> = inline.atomic_inlines().collect();
    let boxes: Vec<(u64, Option<usize>, (f32, f32))> = selected
        .iter()
        .map(|&id| {
            (
                id,
                at.get(&id).copied(),
                inline.inline_box_relative_offset(id, get),
            )
        })
        .collect();
    let mut taken = vec![false; boxes.len()];
    let mut out = Vec::new();
    for w in cuts.windows(2) {
        let offset = inline.relative_offset_at(w[0]);
        let mine: Vec<u64> = boxes
            .iter()
            .zip(taken.iter_mut())
            .filter_map(|(&(id, at, o), taken)| {
                let here = o == offset && at.is_none_or(|at| w[0] <= at && at <= w[1]);
                (here && !*taken).then(|| {
                    *taken = true;
                    id
                })
            })
            .collect();
        let (dx, dy) = offset;
        out.extend(
            selection_rects_impl(&inline.layout, w[0], w[1], Some(&mine), &primary)
                .into_iter()
                .map(|(x, y, width, height)| (x + dx, y + dy, width, height)),
        );
    }
    out
}

/// [`selection_rects_for_layout`] for a selection that says which inline
/// boxes it holds (#1120): `selected` names every selected inline box (an
/// image) by its id, and the rest are not selected, whatever their index.
///
/// An inline box occupies no bytes, so `[a, b)` cannot say on which side of a
/// box at `a` or `b` the selection starts or ends, nor whether a box at
/// `a == b` is selected at all. A caller that knows (the rich-text editor's
/// view, from model positions) says so here: a line's highlight then starts
/// past an unselected box at its start byte and ends before an unselected
/// box at its end byte, takes in every selected box on the line, and a line
/// holding a selected box and no selected byte is highlighted over the box.
/// Left-to-right lines as below; a line holding a right-to-left run is
/// walked in visual order with the boxes `selected` names.
pub fn selection_rects_with_boxes(
    layout: &parley::layout::Layout<Brush>,
    a: usize,
    b: usize,
    selected: &[u64],
) -> Vec<(f32, f32, f32, f32)> {
    selection_rects_impl(layout, a, b, Some(selected), &|_| None)
}

/// The inline boxes on `line`, as `(id, index, left, right)`, layout-local.
fn line_inline_boxes(
    layout: &parley::layout::Layout<Brush>,
    line: &parley::layout::Line<'_, Brush>,
) -> Vec<(u64, usize, f32, f32)> {
    line.items()
        .filter_map(|item| match item {
            parley::layout::PositionedLayoutItem::InlineBox(bx) => {
                let index = layout
                    .inline_boxes()
                    .find(|ib| ib.id == bx.id)
                    .map(|ib| ib.index)?;
                Some((bx.id, index, bx.x, bx.x + bx.width))
            }
            _ => None,
        })
        .collect()
}

pub(super) fn selection_rects_impl(
    layout: &parley::layout::Layout<Brush>,
    a: usize,
    b: usize,
    selected: Option<&[u64]>,
    primary: &dyn Fn(usize) -> Option<(f32, f32)>,
) -> Vec<(f32, f32, f32, f32)> {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    let mut rects = Vec::new();
    let mut lines = layout.lines().peekable();
    while let Some(line) = lines.next() {
        let range = line.text_range();
        let start = a.max(range.start);
        let end = b.min(range.end);
        // The line's inline boxes, when the caller says which are selected
        // (#1120); none read otherwise.
        let boxes = match selected {
            Some(_) => line_inline_boxes(layout, &line),
            None => Vec::new(),
        };
        let is_selected = |id: u64| selected.is_some_and(|s| s.contains(&id));
        let holds_selected_box = boxes.iter().any(|bx| is_selected(bx.0));
        if start >= end && !holds_selected_box {
            continue;
        }
        let metrics = line.metrics();
        // The line box, `block_min_coord..block_max_coord` — the box Parley's
        // caret (`Cursor::geometry`) stands in and a browser paints a selection
        // over. `baseline - ascent` is the top plus the half-leading, which put
        // the highlight half a leading below its line and into the next
        // (#1008).
        //
        // Where a piece of text's content area stands out of the line box (a
        // line-height smaller than the font: Parley clamps the leading at 0,
        // so the rect is taller than the line box and overlaps its
        // neighbours, and Chrome paints that too), the piece reaches it:
        // each piece its own, so a line mixing fonts is cut where its text's
        // content area changes (#3826; `line_pieces`). The content area is
        // the primary font's of the element the text is in, not the run's
        // own: Chrome 159 selects a glyph a fallback face drew over its
        // element's font (#3790).
        let top = metrics.block_min_coord;
        // The bottom is where the next line's box begins (#1024). Parley
        // quantizes each line's coords on its own — the top is the line's
        // rounded `y`, the bottom the rounded ascent, descent and leading added
        // to it — so at a fractional line-height two neighbours overlap by a
        // pixel or leave one between them, and a translucent highlight drew a
        // darker (or an empty) row there. Chrome's highlights are contiguous
        // (16px x 1.65: `0-26, 26-53, 53-79, 79-106`, which this reproduces).
        // Not under negative leading, where the rect is the content area and
        // overlapping the neighbours is what Chrome paints; and the last line
        // keeps its own bottom.
        let bottom = match lines.peek() {
            Some(next)
                if metrics.line_height
                    >= crate::ifc::line_ascent(metrics) + crate::ifc::line_descent(metrics) =>
            {
                crate::ifc::line_top_over(next, primary)
            }
            _ => metrics.block_max_coord,
        };
        let extents = crate::ifc::line_text_extents(&line, primary);
        let mut push = |l: f32, r: f32| line_pieces(&extents, l, r, top, bottom, &mut rects);
        // A line holding a right-to-left run is walked in visual order: a
        // logical range there is as many pieces as it has contiguous visual
        // stretches, and its logical end can stand left of its start (#1114).
        // A line with none — every line of left-to-right text — keeps the one
        // start-to-end rect below and pays one pass over its runs.
        if line.runs().any(|run| run.is_rtl()) {
            let box_selected = |id: u64, index: usize| match selected {
                Some(s) => s.contains(&id),
                None => (start..end).contains(&index),
            };
            bidi_line_pieces(layout, &line, start, end, box_selected, &mut push);
            continue;
        }
        if start >= end {
            // Only selected boxes on this line (an image selected alone, or
            // one that starts or ends a wrapped line): their span.
            let l = boxes
                .iter()
                .filter(|bx| is_selected(bx.0))
                .map(|bx| bx.2)
                .fold(f32::INFINITY, f32::min);
            let r = boxes
                .iter()
                .filter(|bx| is_selected(bx.0))
                .map(|bx| bx.3)
                .fold(f32::NEG_INFINITY, f32::max);
            push(l, r);
            continue;
        }
        let left = caret_x(layout, start, Affinity::Downstream);
        // A range that runs to (or past) the line's end ends at the line's
        // trailing edge: an *upstream* caret there. A downstream caret at a
        // soft line break stands at the start of the NEXT line (x = 0), which
        // made every wrapped line's highlight a 1px sliver (#1010).
        //
        // A line ended by a hard break (`<br>`, a preserved `\n`) holds the
        // break in its range, and even the upstream caret after it stands at
        // the next line's start. Such a line is highlighted to the caret
        // before the break plus a newline's width, the rule Parley's own
        // `Selection::geometry` uses (a quarter of ascent + descent) — Chrome
        // 153 paints `abc<br>def` line 0 across `0..32`, "abc" being 28px.
        let right = if end == range.end
            && range.end > range.start
            && line.break_reason() == parley::layout::BreakReason::Explicit
        {
            let before_break = crate::float_wrap::caret_box(
                layout,
                &Cursor::from_byte_index(layout, range.end - 1, Affinity::Downstream),
            )
            .x0 as f32;
            before_break
                + (crate::ifc::line_ascent(metrics) + crate::ifc::line_descent(metrics)) * 0.25
        } else {
            let end_affinity = if end == range.end {
                Affinity::Upstream
            } else {
                Affinity::Downstream
            };
            caret_x(layout, end, end_affinity)
        };
        let (mut left, mut right) = (left, right);
        if selected.is_none() {
            // An element's start padding, border or margin (an edge box) at
            // the start byte is not text: the range starts after it, as
            // Chrome's does (#2654: `Extra<span border-left:3px>&shy;…`'s
            // soft hyphen is x 41.91, not 38.91, in Chrome 157). The start
            // caret stands before every box at its byte.
            let edges = layout
                .inline_boxes()
                .filter(|ib| ib.index == start && crate::ifc::edge_box_owner(ib.id).is_some());
            for edge in edges {
                for item in line.items() {
                    if let parley::layout::PositionedLayoutItem::InlineBox(bx) = item
                        && bx.id == edge.id
                    {
                        left = left.max(bx.x + bx.width);
                    }
                }
            }
        }
        if selected.is_some() {
            // The byte carets stand before every box at their byte, so the
            // range is moved past an unselected box at the start byte (the
            // selection starts after it) and grown to the right edge of every
            // selected box (one at the end byte is after the end caret; a
            // selected box is never left of the start caret, which stands
            // before every box at the start byte). An unselected box
            // at the end byte is already outside: the end caret stands before
            // it (measured at a paragraph's end, whose line's range ends at
            // the box).
            for &(id, index, _, br) in &boxes {
                if is_selected(id) {
                    right = right.max(br);
                } else if index == start {
                    left = left.max(br);
                }
            }
        }
        push(left, right);
    }
    rects
}

/// `(left, right, content area)`: a stretch of a line whose text has one
/// content area, `None` where it holds no text ([`line_pieces`]).
type Stretch = (f32, f32, Option<(f32, f32)>);

/// The highlight of `l..r` on a line whose box is `top..bottom`, pushed onto
/// `rects` as `(x, y, width, height)`: one rect per stretch whose text has
/// one content area, each reaching that area where it stands out of the line
/// box, neighbours of the same height joined (#3826). `extents` is the
/// line's text ([`crate::ifc::line_text_extents`]). Chrome 159, `font:
/// 20px/10px Inter` holding `aaa` then `yyy` in Space Grotesk, the whole
/// text selected: `-7..17` over `aaa` (Inter's 19 + 5 around the baseline,
/// 12 down), `-8..18` over `yyy` (Space Grotesk's 20 + 6). A stretch holding
/// no text (an inline box selected alone) is the line box; what lies between
/// two pieces of text (an inline element's padding, an atomic inline) goes
/// with the text before it (Chrome leaves a gap there, #3839). At least 1px
/// wide, as a collapsed piece is drawn.
fn line_pieces(
    extents: &[(f32, f32, f32, f32)],
    l: f32,
    r: f32,
    top: f32,
    bottom: f32,
    rects: &mut Vec<(f32, f32, f32, f32)>,
) {
    const EPS: f32 = 0.01;
    let mut stretches: Vec<Stretch> = Vec::new();
    let mut start = l;
    let mut area: Option<(f32, f32)> = None;
    for &(x0, x1, t, b) in extents {
        if x1 <= l + EPS || x0 >= r - EPS {
            continue;
        }
        match area {
            None => area = Some((t, b)),
            Some(open) if open != (t, b) => {
                let cut = x0.clamp(start, r);
                stretches.push((start, cut, area));
                (start, area) = (cut, Some((t, b)));
            }
            Some(_) => {}
        }
    }
    stretches.push((start, r, area));
    let mut out: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(stretches.len());
    for (x0, x1, area) in stretches {
        let (t, b) = area.map_or((top, bottom), |(t, b)| (top.min(t), bottom.max(b)));
        match out.last_mut() {
            Some(last) if last.2 == t && last.3 == b => last.1 = x1,
            // A stretch of no width beside another adds nothing.
            Some(_) if x1 <= x0 => {}
            _ => out.push((x0, x1, t, b)),
        }
    }
    rects.extend(
        out.into_iter()
            .map(|(x0, x1, t, b)| (x0, t, (x1 - x0).max(1.0), b - t)),
    );
}

/// The visual pieces `(left, right)` of the byte range `[a, b)` on `line`,
/// left to right: each contiguous stretch of clusters whose first byte is in
/// the range, walked in visual order (Parley's `Selection::geometry_with`
/// rule). An inline box (an image, an `inline-block`) is selected when
/// `box_selected(id, index)` says so (its index in the range, or the
/// caller's own list, #1120); a cluster with no advance (a bidi control, a zero-width
/// space) adds no piece. A selected hard break (`<br>`, a preserved `\n`) that
/// is in no cluster of the line is a newline's width (a quarter of ascent +
/// descent) from the caret before it, joined to the piece it touches — what
/// [`selection_rects_for_layout`] gives it on a left-to-right line. In a
/// right-to-left paragraph the newline is a cluster of the line with no
/// advance, so a selected one shows no width there.
fn bidi_line_pieces(
    layout: &parley::layout::Layout<Brush>,
    line: &parley::layout::Line<'_, Brush>,
    a: usize,
    b: usize,
    box_selected: impl Fn(u64, usize) -> bool,
    emit: &mut impl FnMut(f32, f32),
) {
    let mut pieces: Vec<(f32, f32)> = Vec::new();
    let mut open: Option<(f32, f32)> = None;
    for item in line.items() {
        let glyph_run = match item {
            parley::layout::PositionedLayoutItem::GlyphRun(g) => g,
            parley::layout::PositionedLayoutItem::InlineBox(bx) => {
                // An inline element's padding (#1426) is neither selected nor
                // a gap: a piece open across it runs on to the next selected
                // cluster, and one that ends before it ends there.
                if crate::ifc::is_edge_box(bx.id) {
                    continue;
                }
                let index = layout
                    .inline_boxes()
                    .find(|ib| ib.id == bx.id)
                    .map(|ib| ib.index);
                if index.is_some_and(|i| box_selected(bx.id, i)) {
                    let (x0, x1) = (bx.x, bx.x + bx.width);
                    open = Some(match open {
                        Some((l, _)) => (l, x1),
                        None => (x0, x1),
                    });
                } else if let Some(piece) = open.take() {
                    pieces.push(piece);
                }
                continue;
            }
        };
        let mut x = glyph_run.offset();
        for cluster in glyph_run.run().visual_clusters() {
            let x0 = x;
            x += cluster.advance();
            if cluster.advance() == 0.0 {
                continue;
            }
            if (a..b).contains(&cluster.text_range().start) {
                open = Some(match open {
                    Some((l, _)) => (l, x),
                    None => (x0, x),
                });
            } else if let Some(piece) = open.take() {
                pieces.push(piece);
            }
        }
    }
    pieces.extend(open);
    let range = line.text_range();
    if line.break_reason() == parley::layout::BreakReason::Explicit
        && range.end > range.start
        && (a..b).contains(&(range.end - 1))
    {
        let metrics = line.metrics();
        let nx = crate::float_wrap::caret_box(
            layout,
            &Cursor::from_byte_index(layout, range.end - 1, Affinity::Downstream),
        )
        .x0 as f32;
        let nr = nx + (crate::ifc::line_ascent(metrics) + crate::ifc::line_descent(metrics)) * 0.25;
        match pieces.iter_mut().find(|(l, r)| *l <= nx && nx <= *r) {
            Some(piece) => piece.1 = piece.1.max(nr),
            None => pieces.push((nx, nr)),
        }
    }
    for (l, r) in pieces {
        emit(l, r);
    }
}

// ── IFC ↔ DomCursor conversions ─────────────────────────────────────────
