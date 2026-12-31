//! Which inline element of an IFC holds a point, and how far an inline box's
//! padding and border reach.

use super::backgrounds::{FragmentLines, boxes_held, inline_border_widths, span_fragment_rects};
use super::ink_reach::{line_reach, lines_of_span};
use super::is_hidden;
use super::layered::touches;
use crate::node::Node;

/// The inline element of `inline_layout`'s lines whose box holds the point
/// `(x, y)`, in CSS px relative to the IFC root's content origin (the space
/// its glyphs are looked up in): the border box of one of its fragments,
/// where `inline_background_rects` draws it, its padding and border
/// included and its margin not. Chrome 157's `elementFromPoint` answers the
/// element over its padding and border, where no glyph is (#2618).
///
/// The elements asked are those whose box reaches past their glyphs: one
/// with a background or a border (each recorded span, as styled now) or a
/// padding; not a hidden one, which paint draws no box for. Of those that
/// hold the point the last in document order answers, as the last painted
/// is the first hit: a nested element before the one around it.
///
/// `get` looks a node up. Read from the lines as they stand and the styles
/// as they are, so it keeps nothing to go stale. Every pointer move off a
/// glyph asks it (#2648), so it measures only the elements on the lines
/// near the point, unless one is moved off its line.
pub fn inline_element_at<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    x: f32,
    y: f32,
) -> Option<crate::node::RawNodeId> {
    inline_element_at_where(get, inline_layout, x, y, |_| true)
}

/// A rectangle, in CSS px relative to the IFC root's content origin, that
/// holds every fragment [`inline_element_at`] can find in `inline_layout`:
/// each line's content area and line box, grown by the largest padding and
/// border above and below of its inline elements, as wide as the line's
/// reach, moved as far as any relative inline element is. `None` when no
/// inline element has a box (a padding, a border or a background).
///
/// An inline element's padding reaches past its block's box where its line
/// is near the box's edge, and is hit there in Chrome 157 (#2647): hit
/// testing grows an IFC root's extent by this, so the walk reaches the root
/// for a point outside its box.
pub fn inline_box_reach<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
) -> Option<[f32; 4]> {
    let mut any = !inline_layout.background_spans.is_empty();
    let (mut above, mut below) = (0.0f64, 0.0f64);
    for &(id, _) in &inline_layout.child_positions {
        let Some(node) = get(id) else { continue };
        if !(node.is_element() && node.display_mode == crate::node::DisplayMode::Inline)
            || is_hidden(node)
        {
            continue;
        }
        let cs = &node.computed_style;
        let [bt, br, bb, bl] = inline_border_widths(cs);
        let (pt, pb) = (
            cs.padding_top.to_px() as f64,
            cs.padding_bottom.to_px() as f64,
        );
        let (pl, pr) = (cs.padding_left.to_px(), cs.padding_right.to_px());
        any |= pt > 0.0 || pb > 0.0 || pl > 0.0 || pr > 0.0 || bt + br + bb + bl > 0.0;
        above = above.max(pt + bt);
        below = below.max(pb + bb);
    }
    if !any {
        return None;
    }
    let mut r: Option<[f64; 4]> = None;
    // The line metrics, which an evicted layout keeps (`text_residency`):
    // hit testing's extent walk asks this of every root it meets.
    for m in &inline_layout.layout.lines_metrics() {
        let baseline = m.baseline as f64;
        let top = (baseline - crate::ifc::line_ascent(m) as f64).min(m.block_min_coord as f64);
        let bottom = (baseline + crate::ifc::line_descent(m) as f64).max(m.block_max_coord as f64);
        let (x0, x1) = line_reach(m);
        let l = [x0, top - above, x1, bottom + below];
        r = Some(r.map_or(l, |r| {
            [
                r[0].min(l[0]),
                r[1].min(l[1]),
                r[2].max(l[2]),
                r[3].max(l[3]),
            ]
        }));
    }
    let r = r?;
    // Nested relative elements compose (`relative_offset_at`): the sum of
    // each direction's offsets bounds them.
    let d = inline_layout.relative_reach();
    Some([r[0] + d[0], r[1] + d[1], r[2] + d[2], r[3] + d[3]].map(|v| v as f32))
}

/// [`inline_element_at`], of the elements `accept` takes: the last in
/// document order whose box holds the point and that `accept` answers
/// `true` for. A pointer event passes over an element that takes none
/// (`pointer-events: none`) to the one around it **whose box holds the
/// point** (Chrome 157, #2647), not to the one around it wherever the point
/// is.
pub fn inline_element_at_where<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    x: f32,
    y: f32,
    accept: impl Fn(&Node) -> bool,
) -> Option<crate::node::RawNodeId> {
    element_box_at(get, inline_layout, None, x, y, accept)
}

/// [`inline_element_at_where`] of the elements whose bytes touch `window`
/// alone (all of them for `None`).
pub(crate) fn element_box_at<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    window: Option<(usize, usize)>,
    x: f32,
    y: f32,
    accept: impl Fn(&Node) -> bool,
) -> Option<crate::node::RawNodeId> {
    use std::collections::HashSet;
    let mut spans = boxed_spans(&get, inline_layout, window);
    if spans.is_empty() {
        return None;
    }

    let (x, y) = (x as f64, y as f64);
    // The lines a fragment holding the point can be on (#2648): a fragment
    // is its line's content area grown by its element's padding and border
    // (`span_fragment_rects`), so only a line whose content area grown by
    // the largest of those reaches `y`. Not when an element is moved off
    // its line's content area, by `vertical-align` or `position: relative`.
    let near = if inline_layout.vertical_align_spans.is_empty()
        && inline_layout.relative_spans.is_empty()
    {
        let (mut above, mut below) = (0.0f64, 0.0f64);
        for span in &spans {
            let [bt, _, bb, _] =
                get(span.owner).map_or([0.0; 4], |o| inline_border_widths(&o.computed_style));
            above = above.max(span.padding_top as f64 + bt);
            below = below.max(span.padding_bottom as f64 + bb);
        }
        let mut near = 0..0;
        for (i, line) in inline_layout.layout.lines().enumerate() {
            let m = line.metrics();
            let baseline = m.baseline as f64;
            let top = baseline - crate::ifc::line_ascent(m) as f64 - above;
            let bottom = baseline + crate::ifc::line_descent(m) as f64 + below;
            if (top..bottom).contains(&y) {
                if near.is_empty() {
                    near = i..i + 1;
                } else {
                    near.end = i + 1;
                }
            }
        }
        if near.is_empty() {
            return None;
        }
        near
    } else {
        0..usize::MAX
    };

    let lines = FragmentLines::of_lines(inline_layout, near.clone());
    // The bytes of those lines: an element whose bytes end before them or
    // start after them has no fragment on them, its edge boxes included
    // (each stands at one of its ends).
    let near_bytes = lines
        .ranges
        .get(near.start)
        .zip(
            lines
                .ranges
                .get(near.end.min(lines.ranges.len()).saturating_sub(1)),
        )
        .map(|(first, last)| first.start..last.end);
    spans.retain(|span| {
        if let Some(b) = &near_bytes
            && (span.end < b.start || span.start > b.end)
        {
            return false;
        }
        let on = lines_of_span(&lines.ranges, span.start, span.end, true);
        on.start < near.end && near.start < on.end
    });
    let held = boxes_held(&get, &spans, &lines);
    let mut over: HashSet<crate::node::RawNodeId> = HashSet::new();
    for span in &spans {
        let boxes = held.get(&span.owner).map_or(&[][..], Vec::as_slice);
        let on = lines_of_span(&lines.ranges, span.start, span.end, true);
        let on = on.start.max(near.start)..on.end.min(near.end);
        let mut holds = false;
        span_fragment_rects(
            &get,
            inline_layout,
            &lines,
            boxes,
            get(span.owner),
            span,
            on,
            |r, _, _| holds |= (r.x0..r.x1).contains(&x) && (r.y0..r.y1).contains(&y),
        );
        if holds {
            over.insert(span.owner);
        }
    }
    // The last in document order: the elements are met in it, each before
    // what it holds.
    inline_layout
        .child_positions
        .iter()
        .rev()
        .map(|&(id, _)| id)
        .find(|id| over.contains(id) && get(*id).is_some_and(&accept))
}

/// The border box of every fragment of the elements [`element_box_at`] finds
/// in `window` that `accept` takes, in CSS px relative to the IFC root's
/// content origin.
pub(crate) fn element_box_rects<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    window: Option<(usize, usize)>,
    accept: impl Fn(&Node) -> bool,
) -> Vec<peniko::kurbo::Rect> {
    let mut spans = boxed_spans(&get, inline_layout, window);
    spans.retain(|s| get(s.owner).is_some_and(&accept));
    let mut rects = Vec::new();
    if spans.is_empty() {
        return rects;
    }
    let lines = FragmentLines::of_lines(inline_layout, 0..usize::MAX);
    let held = boxes_held(&get, &spans, &lines);
    for span in &spans {
        span_fragment_rects(
            &get,
            inline_layout,
            &lines,
            held.get(&span.owner).map_or(&[][..], Vec::as_slice),
            get(span.owner),
            span,
            lines_of_span(&lines.ranges, span.start, span.end, true),
            |r, _, _| rects.push(r),
        );
    }
    rects
}

/// The inline elements of `inline_layout` whose bytes touch `window` and that
/// have a box to find, each with its bytes and its padding: a recorded
/// background or border, or a padding alone. Not a hidden one.
fn boxed_spans<'a>(
    get: &impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    window: Option<(usize, usize)>,
) -> Vec<crate::node::InlineBackgroundSpan> {
    // An element's box, as it is styled now: its recorded span, or for an
    // element with a padding and neither a background nor a border, one of
    // no colour.
    let span_of = |owner: &Node, start: usize, end: usize| {
        crate::ifc::inline_background_span(owner, start, end).or_else(|| {
            let cs = &owner.computed_style;
            let padded = [
                cs.padding_left,
                cs.padding_right,
                cs.padding_top,
                cs.padding_bottom,
            ]
            .iter()
            .any(|p| p.to_px() > 0.0);
            padded.then(|| crate::node::InlineBackgroundSpan {
                owner: owner.id,
                start,
                end,
                color: peniko::Color::TRANSPARENT,
                padding_left: cs.padding_left.to_px(),
                padding_right: cs.padding_right.to_px(),
                padding_top: cs.padding_top.to_px(),
                padding_bottom: cs.padding_bottom.to_px(),
                border_radius: 0.0,
            })
        })
    };
    let mut spans: Vec<crate::node::InlineBackgroundSpan> = Vec::new();
    let mut recorded: Vec<crate::node::RawNodeId> = inline_layout
        .background_spans
        .iter()
        .filter(|s| touches(window, s.start, s.end))
        .map(|s| s.owner)
        .collect();
    recorded.sort_unstable();
    for s in &inline_layout.background_spans {
        if !touches(window, s.start, s.end) {
            continue;
        }
        if let Some(owner) = get(s.owner).filter(|o| !is_hidden(o))
            && let Some(span) = span_of(owner, s.start, s.end)
        {
            spans.push(span);
        }
    }
    // The elements with no recorded span, from the text they hold: the
    // inline elements above each text node, its bytes joined to theirs.
    // Only those with a box to find. An element's text is one run of the
    // ranges, each of which it is above, so the ones met on the last
    // range's walk (`open`) are the only ones a range can extend; nothing
    // is hashed (#2648: a pointer move off the glyphs of a paragraph of a
    // thousand padded links hashed each link twice).
    let mut open: Vec<(crate::node::RawNodeId, usize)> = Vec::new();
    let mut still_open: Vec<(crate::node::RawNodeId, usize)> = Vec::new();
    // In byte order, so those outside the window are not looked at.
    let ranges = &inline_layout.text_ranges;
    let ranges = match window {
        Some((from, to)) => {
            let first = ranges.partition_point(|r| r.flat_end < from);
            &ranges[first..first + ranges[first..].partition_point(|r| r.flat_start <= to)]
        }
        None => &ranges[..],
    };
    for range in ranges.iter().filter(|r| !r.is_br) {
        still_open.clear();
        let mut at = get(range.node_id).and_then(|n| n.parent);
        while let Some(node) = at.and_then(get) {
            if !(node.is_element() && node.display_mode == crate::node::DisplayMode::Inline) {
                if node.is_element()
                    && node.inline_flow_role() == crate::node::InlineFlowRole::Contents
                {
                    at = node.parent;
                    continue;
                }
                break;
            }
            if let Some(&(id, i)) = open.iter().find(|(id, _)| *id == node.id) {
                let e = &mut spans[i];
                e.start = e.start.min(range.flat_start);
                e.end = e.end.max(range.flat_end);
                still_open.push((id, i));
            } else if !is_hidden(node)
                && recorded.binary_search(&node.id).is_err()
                && let Some(span) = span_of(node, range.flat_start, range.flat_end)
            {
                still_open.push((node.id, spans.len()));
                spans.push(span);
            }
            at = node.parent;
        }
        std::mem::swap(&mut open, &mut still_open);
    }
    // The elements around an atomic inline (#2647): one holding only an
    // image has no text to be met by above, and its box is around the
    // image (#2597). Each is its bytes joined to the image's position, or a
    // new span there. Looked up through an index of the spans by owner,
    // built only when the paragraph holds an atomic inline.
    let mut by_owner: Option<Vec<(crate::node::RawNodeId, usize)>> = None;
    for b in inline_layout.layout.inline_boxes() {
        if b.kind != parley::InlineBoxKind::InFlow || !touches(window, b.index, b.index) {
            continue;
        }
        // An edge box (#1426) is its own inline element's: it has text, or
        // has nothing to be found by.
        let Some(atomic) = get(b.id)
            .filter(|n| !(n.is_element() && n.display_mode == crate::node::DisplayMode::Inline))
        else {
            continue;
        };
        let index = by_owner.get_or_insert_with(|| {
            let mut v: Vec<_> = spans
                .iter()
                .enumerate()
                .map(|(i, s)| (s.owner, i))
                .collect();
            v.sort_unstable();
            v
        });
        let mut at = atomic.parent;
        while let Some(node) = at.and_then(get) {
            if !(node.is_element() && node.display_mode == crate::node::DisplayMode::Inline) {
                if node.is_element()
                    && node.inline_flow_role() == crate::node::InlineFlowRole::Contents
                {
                    at = node.parent;
                    continue;
                }
                break;
            }
            match index.binary_search_by_key(&node.id, |&(id, _)| id) {
                Ok(k) => {
                    let e = &mut spans[index[k].1];
                    e.start = e.start.min(b.index);
                    e.end = e.end.max(b.index);
                }
                Err(k) => {
                    if !is_hidden(node)
                        && recorded.binary_search(&node.id).is_err()
                        && let Some(span) = span_of(node, b.index, b.index)
                    {
                        index.insert(k, (node.id, spans.len()));
                        spans.push(span);
                    }
                }
            }
            at = node.parent;
        }
    }
    spans
}
