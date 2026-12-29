//! Selection rectangles over a layout or an IFC root's lines, bidi pieces
//! and inline boxes included.

use super::caret::caret_x;
use super::*;

mod images;
pub(crate) use images::{ImageRows, selected_image_stretch};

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
    selection_rects_impl(layout, a, b, Boxes::Text(&|_| false), &|_| None)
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
    selection_rects_impl(layout, a, b, Boxes::Text(&|_| false), &|_| content_area)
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
    selection_rects_impl(layout, a, b, Boxes::Selected(selected), &|_| content_area)
}

/// [`selection_rects_for_layout`] over a text control's value, each rect
/// with its line's index in `layout`: a control places each line on its own
/// (`form_control::DeviceLines`), and a rect's line is not where it stands
/// (#3842).
pub(crate) fn field_selection_rects(
    layout: &parley::layout::Layout<Brush>,
    a: usize,
    b: usize,
) -> Vec<(usize, (f32, f32, f32, f32))> {
    selection_rects_by_line(layout, a, b, Boxes::Text(&|_| false), &|_| None)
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
/// where its text is drawn by the relative inline elements around it (#1425).
/// Of its inline boxes only an `<img>` in the range is highlighted
/// (`Boxes::Text`, #3839):
/// the range is cut at every relative span's edge inside it and each part is
/// moved by the offset its first byte is drawn at. The same rects as
/// [`selection_rects_for_layout`] when nothing in the IFC is relatively
/// positioned.
pub fn selection_rects_for_inline(
    inline: &crate::node::InlineLayout,
    a: usize,
    b: usize,
) -> Vec<(f32, f32, f32, f32)> {
    let image = |id: u64| images::is_image(inline, id);
    inline_rects(inline, a, b, &image)
}

/// [`selection_rects_for_inline`] with its `<img>`s left out: the wash
/// painted under the text. Each image's stretch is painted over the image,
/// by the image ([`selected_image_stretch`], #3853), as Chrome 159 paints it.
pub(crate) fn text_selection_rects_for_inline(
    inline: &crate::node::InlineLayout,
    a: usize,
    b: usize,
) -> Vec<(f32, f32, f32, f32)> {
    inline_rects(inline, a, b, &|_| false)
}

/// [`selection_rects_for_inline`], highlighting the atomic inlines `kept`
/// names.
fn inline_rects(
    inline: &crate::node::InlineLayout,
    a: usize,
    b: usize,
    kept: &dyn Fn(u64) -> bool,
) -> Vec<(f32, f32, f32, f32)> {
    let (a, b) = (a.min(b), a.max(b));
    let primary = |byte| inline.content_area_at(byte);
    let boxes = Boxes::Text(kept);
    if inline.relative_spans.is_empty() {
        return selection_rects_impl(&inline.layout, a, b, boxes, &primary);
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
            selection_rects_impl(&inline.layout, w[0], w[1], boxes, &primary)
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
        return selection_rects_impl(&inline.layout, a, b, Boxes::Selected(selected), &primary);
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
            selection_rects_impl(&inline.layout, w[0], w[1], Boxes::Selected(&mine), &primary)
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
/// holding a selected box and no selected byte is highlighted over the box,
/// each selected box the line box tall. An element's padding, border and
/// margin between the text are left out (`Boxes::Selected`, #3839).
/// Left-to-right lines as below; a line holding a right-to-left run is
/// walked in visual order with the boxes `selected` names.
pub fn selection_rects_with_boxes(
    layout: &parley::layout::Layout<Brush>,
    a: usize,
    b: usize,
    selected: &[u64],
) -> Vec<(f32, f32, f32, f32)> {
    selection_rects_impl(layout, a, b, Boxes::Selected(selected), &|_| None)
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

/// What a line's highlight does with the inline boxes its range passes
/// over: an element's edge boxes (its padding, border and margin,
/// [`crate::ifc::is_edge_box`]) and its atomic inlines.
#[derive(Clone, Copy)]
pub(crate) enum Boxes<'a> {
    /// Covered as the text around them is: a range's drawn extent, which
    /// hit testing over a span's text reads (`text_query::inline`).
    Covered,
    /// A selection's highlight (#3839): it leaves out every edge box and
    /// atomic inline between its text, except the atomic inlines `kept`
    /// says are highlighted (an `<img>`), each the line box tall. Chrome 159
    /// at `font: 20px/30px Inter`, `aaa<span style="padding: 0 10px">yyy
    /// </span>bbb` all selected: `aaa` 0..34, `yyy` 44..77, `bbb` 87..124,
    /// nothing over the padding; nothing over an empty 10px inline-block, an
    /// `<svg>`, a `<canvas>`, an `<input>` or a `<button>`; a 10px `<img>`
    /// 34..44, the line box tall.
    Text(&'a dyn Fn(u64) -> bool),
    /// The editor's selection (#1120): the atomic inlines named here are
    /// selected and highlighted, the line box tall, and the rest are not;
    /// edge boxes are left out, as in [`Boxes::Text`] (Chrome 159 leaves the
    /// padding out in a `contenteditable` too).
    Selected(&'a [u64]),
}

impl Boxes<'_> {
    /// Whether the line's inline box `id` at text index `index` is
    /// highlighted in the range `start..end`, `None` when it is covered
    /// as the text around it is ([`Boxes::Covered`]).
    fn highlights(&self, id: u64, index: usize, start: usize, end: usize) -> Option<bool> {
        match self {
            Boxes::Covered => None,
            _ if crate::ifc::is_edge_box(id) => Some(false),
            Boxes::Text(kept) => Some((start..end).contains(&index) && kept(id)),
            Boxes::Selected(s) => Some(s.contains(&id)),
        }
    }
}

pub(super) fn selection_rects_impl(
    layout: &parley::layout::Layout<Brush>,
    a: usize,
    b: usize,
    boxes_rule: Boxes<'_>,
    primary: &dyn Fn(usize) -> Option<(f32, f32)>,
) -> Vec<(f32, f32, f32, f32)> {
    selection_rects_by_line(layout, a, b, boxes_rule, primary)
        .into_iter()
        .map(|(_, rect)| rect)
        .collect()
}

/// [`selection_rects_impl`] with each rect's line: its index in `layout`.
/// A text control reads the line from here rather than from where a rect
/// stands (#3842: at a `line-height` much smaller than the font, a rect's
/// midpoint can fall in the line above).
fn selection_rects_by_line(
    layout: &parley::layout::Layout<Brush>,
    a: usize,
    b: usize,
    boxes_rule: Boxes<'_>,
    primary: &dyn Fn(usize) -> Option<(f32, f32)>,
) -> Vec<(usize, (f32, f32, f32, f32))> {
    let (a, b) = if a <= b { (a, b) } else { (b, a) };
    let selected = match boxes_rule {
        Boxes::Selected(s) => Some(s),
        _ => None,
    };
    let mut rects = Vec::new();
    let mut lines = layout.lines().enumerate().peekable();
    while let Some((line_index, line)) = lines.next() {
        let range = line.text_range();
        let start = a.max(range.start);
        let end = b.min(range.end);
        // The line's inline boxes, read unless the range covers them as
        // text (#1120, #3839).
        let boxes = match boxes_rule {
            Boxes::Covered => Vec::new(),
            _ => line_inline_boxes(layout, &line),
        };
        let is_selected = |id: u64| selected.is_some_and(|s| s.contains(&id));
        let holds_selected_box = boxes.iter().any(|bx| is_selected(bx.0));
        if start >= end && !holds_selected_box {
            continue;
        }
        let (top, bottom) = line_rows(&line, lines.peek().map(|(_, next)| next));
        let extents = crate::ifc::line_text_extents(&line, primary);
        let mut line_rects = Vec::new();
        let mut push = |l: f32, r: f32| line_pieces(&extents, l, r, top, bottom, &mut line_rects);
        // A line holding a right-to-left run is walked in visual order: a
        // logical range there is as many pieces as it has contiguous visual
        // stretches, and its logical end can stand left of its start (#1114).
        // A line with none — every line of left-to-right text — keeps the one
        // start-to-end rect below and pays one pass over its runs.
        if line.runs().any(|run| run.is_rtl()) {
            let highlights = |id: u64, index: usize| boxes_rule.highlights(id, index, start, end);
            bidi_line_pieces(layout, &line, start, end, highlights, &mut push);
        } else {
            let (left, right) = if start >= end {
                // Only selected boxes on this line (an image selected alone,
                // or one that starts or ends a wrapped line): their span.
                let mut span = (f32::INFINITY, f32::NEG_INFINITY);
                for bx in boxes.iter().filter(|bx| is_selected(bx.0)) {
                    span = (span.0.min(bx.2), span.1.max(bx.3));
                }
                span
            } else {
                text_span(layout, &line, start, end, selected, &boxes)
            };
            // What the span holds that is not highlighted is left out, and
            // what is highlighted with no text in it is a stretch of its own
            // (#3839).
            let mut cuts: Vec<(f32, f32, bool)> = boxes
                .iter()
                .filter_map(|&(id, index, x0, x1)| {
                    let on = boxes_rule.highlights(id, index, start, end)?;
                    (x0 < right && x1 > left && x1 > x0).then_some((x0, x1, on))
                })
                .collect();
            if cuts.is_empty() {
                push(left, right);
            } else {
                cuts.sort_by(|p, q| p.0.total_cmp(&q.0));
                let mut x = left;
                for (x0, x1, on) in cuts {
                    let x0 = x0.max(x);
                    if x0 > x {
                        push(x, x0);
                    }
                    let x1 = x1.min(right);
                    if on && x1 > x0 {
                        push(x0, x1);
                    }
                    x = x.max(x1);
                }
                if right > x {
                    push(x, right);
                }
            }
        }
        rects.extend(
            join_line_rects(line_rects)
                .into_iter()
                .map(|r| (line_index, r)),
        );
    }
    rects
}

/// The rows `(top, bottom)` a selection over `line` covers, layout-local,
/// whose next line is `next`: its line box, ending where the next line's
/// begins.
pub(super) fn line_rows(
    line: &parley::layout::Line<'_, Brush>,
    next: Option<&parley::layout::Line<'_, Brush>>,
) -> (f32, f32) {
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
    // The bottom is where the next line's box begins (#1024). Parley
    // quantizes each line's coords on its own — the top is the line's
    // rounded `y`, the bottom the rounded ascent, descent and leading added
    // to it — so at a fractional line-height two neighbours overlap by a
    // pixel or leave one between them, and a translucent highlight drew a
    // darker (or an empty) row there. Chrome's highlights are contiguous
    // (16px x 1.65: `0-26, 26-53, 53-79, 79-106`, which this reproduces).
    // Not under negative leading, where the rect is the content area and
    // overlapping the neighbours is what Chrome paints; and the last line
    // keeps its own bottom. The next line's *box*, not its text: where
    // that line's text stands out above it (a 40px span in `20px/30px`),
    // the next line's highlight reaches up over this one, and this one
    // still ends at its own box's bottom (#3842; Chrome 159 paints both
    // over the 10 rows they share, a text piece and an `<img>`'s alike).
    let top = metrics.block_min_coord;
    let bottom = match next {
        Some(next)
            if metrics.line_height
                >= crate::ifc::line_ascent(metrics) + crate::ifc::line_descent(metrics) =>
        {
            next.metrics().block_min_coord
        }
        _ => metrics.block_max_coord,
    };
    (top, bottom)
}

/// The left and right of the text of `start..end` (`start < end`) on
/// `line`, left to right: from the caret before `start` to the caret at
/// `end`, a soft wrap's trailing edge or past a hard break, moved past an
/// edge box or an unselected box at `start`, and grown over every box
/// `selected` names (#1120).
fn text_span(
    layout: &parley::layout::Layout<Brush>,
    line: &parley::layout::Line<'_, Brush>,
    start: usize,
    end: usize,
    selected: Option<&[u64]>,
    boxes: &[(u64, usize, f32, f32)],
) -> (f32, f32) {
    let range = line.text_range();
    let metrics = line.metrics();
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
        before_break + (crate::ifc::line_ascent(metrics) + crate::ifc::line_descent(metrics)) * 0.25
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
    if let Some(selected) = selected {
        // The byte carets stand before every box at their byte, so the
        // range is moved past an unselected box at the start byte (the
        // selection starts after it) and grown to the right edge of every
        // selected box (one at the end byte is after the end caret; a
        // selected box is never left of the start caret, which stands
        // before every box at the start byte). An unselected box
        // at the end byte is already outside: the end caret stands before
        // it (measured at a paragraph's end, whose line's range ends at
        // the box).
        for &(id, index, _, br) in boxes {
            if selected.contains(&id) {
                right = right.max(br);
            } else if index == start {
                left = left.max(br);
            }
        }
    }
    (left, right)
}

/// A line's highlight rects with neighbours that meet and are of one height
/// joined: the stretches cut around its inline boxes (#3839) are one rect
/// where nothing between them was left out.
fn join_line_rects(rects: Vec<(f32, f32, f32, f32)>) -> Vec<(f32, f32, f32, f32)> {
    const EPS: f32 = 0.01;
    let mut out: Vec<(f32, f32, f32, f32)> = Vec::with_capacity(rects.len());
    for r in rects {
        match out.last_mut() {
            Some(last) if (last.0 + last.2 - r.0).abs() < EPS && last.1 == r.1 && last.3 == r.3 => {
                last.2 = r.0 + r.2 - last.0;
            }
            _ => out.push(r),
        }
    }
    out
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
/// no text (an `<img>` or a box the editor selected) is the line box; what
/// lies between two pieces of text in one call goes with the text before it
/// (a selection's caller cuts its inline boxes out first, [`Boxes`]). At
/// least 1px wide, as a collapsed piece is drawn.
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
/// rule). An inline box is as `highlights(id, index)` says
/// ([`Boxes::highlights`]): highlighted, a piece of its own; not, a gap
/// (#3839); `None`, an atomic inline is selected when its index is in the
/// range and an edge box is neither selected nor a gap; a cluster with no advance (a bidi control, a zero-width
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
    highlights: impl Fn(u64, usize) -> Option<bool>,
    emit: &mut impl FnMut(f32, f32),
) {
    let mut pieces: Vec<(f32, f32)> = Vec::new();
    let mut open: Option<(f32, f32)> = None;
    for item in line.items() {
        let glyph_run = match item {
            parley::layout::PositionedLayoutItem::GlyphRun(g) => g,
            parley::layout::PositionedLayoutItem::InlineBox(bx) => {
                let Some(index) = layout
                    .inline_boxes()
                    .find(|ib| ib.id == bx.id)
                    .map(|ib| ib.index)
                else {
                    continue;
                };
                let (x0, x1) = (bx.x, bx.x + bx.width);
                match highlights(bx.id, index) {
                    // Covered: an inline element's padding (#1426) is neither
                    // selected nor a gap, so a piece open across it runs on
                    // to the next selected cluster, and an atomic inline in
                    // the range runs the piece over it.
                    None if crate::ifc::is_edge_box(bx.id) => {}
                    None if (a..b).contains(&index) => {
                        open = Some(match open {
                            Some((l, _)) => (l, x1),
                            None => (x0, x1),
                        });
                    }
                    // Highlighted: a piece of its own, the line box tall.
                    Some(true) => {
                        pieces.extend(open.take());
                        pieces.push((x0, x1));
                    }
                    // Not highlighted: a gap (#3839).
                    _ => pieces.extend(open.take()),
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
