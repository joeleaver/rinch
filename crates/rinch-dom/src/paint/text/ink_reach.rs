//! How far an IFC's inline ink (backgrounds, outlines, wavy underlines) reaches
//! past its lines, and the (span, line) visits those walks count.

use peniko::kurbo::Rect;

use super::backgrounds::inline_background_rects;
use super::decorations::{THICKNESS, wavy_wave};
use super::outlines::inline_outline_fragments;
use crate::node::Node;

thread_local! {
    /// (span, line) pairs the inline-ink walks looked at
    /// ([`inline_background_rects`], [`inline_ink_past_lines`]), folded into
    /// a tree's `inline_span_line_visits` counter by [`take_span_line_visits`].
    static SPAN_LINE_VISITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// The boxes an element holds that its fragments read, line by line, in
    /// the same walks ([`span_box_rects`](super::backgrounds::span_box_rects),
    /// #3850), folded into a tree's `inline_held_box_visits` counter by
    /// [`take_held_box_visits`].
    static HELD_BOX_VISITS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The (span, line) pairs the inline-ink walks looked at on this thread since
/// the last call, which it resets.
pub(crate) fn take_span_line_visits() -> u64 {
    SPAN_LINE_VISITS.with(|v| v.replace(0))
}

pub(super) fn note_span_line_visits(n: usize) {
    if n > 0 {
        SPAN_LINE_VISITS.with(|v| v.set(v.get() + n as u64));
    }
}

/// The held boxes the inline-ink walks read on this thread since the last
/// call, which it resets.
pub(crate) fn take_held_box_visits() -> u64 {
    HELD_BOX_VISITS.with(|v| v.replace(0))
}

pub(super) fn note_held_box_visits(n: usize) {
    if n > 0 {
        HELD_BOX_VISITS.with(|v| v.set(v.get() + n as u64));
    }
}

/// The indices of the lines (whose text ranges are `ranges`, in order) that a
/// span over bytes `start..end` is on: those whose range overlaps it, and
/// with `edges`, also those that merely touch it at either end — where its
/// edge boxes, which take no byte, can sit (#1426). A binary search, so a
/// span costs the lines it is on and not every line of the paragraph (#1837
/// review: one text edit in a paragraph of 500 pills took 500 ms).
pub(super) fn lines_of_span(
    ranges: &[std::ops::Range<usize>],
    start: usize,
    end: usize,
    edges: bool,
) -> std::ops::Range<usize> {
    let first = if edges {
        ranges.partition_point(|r| r.end < start)
    } else {
        ranges.partition_point(|r| r.end <= start)
    };
    let past = first
        + ranges[first..].partition_point(|r| if edges { r.start <= end } else { r.start < end });
    first..past
}

/// A line's horizontal reach, in CSS px from the content origin: its line box
/// (`inline_min_coord..inline_max_coord`) and its content where that is
/// placed (from `offset`, `advance` wide). The two differ for a line wider
/// than its box — the alignment width a paragraph that does not wrap is
/// given is the box's (#1237, review of #1868), and an unbreakable word
/// overflows a wrapping one — and for a right-to-left line offset left by
/// its trailing white space.
pub(in crate::paint) fn line_reach(m: &parley::layout::LineMetrics) -> (f64, f64) {
    let start = (m.inline_min_coord + m.offset) as f64;
    (
        (m.inline_min_coord as f64).min(start),
        (m.inline_max_coord as f64).max(start + m.advance as f64),
    )
}

/// What an IFC root draws past its line boxes, in device px relative to its
/// content origin, or `None` when it draws nothing there: the lines holding
/// text `vertical-align` moved (#724), as far as their content reaches (a
/// `nowrap` line can overflow its box, #1237; the moved text is inside its
/// line, which grows to hold it, #1357), text moved off its line by a relative
/// inline element's offset (#1425), the inline elements' backgrounds and
/// borders ([`inline_background_rects`], which reach past the line by their
/// padding and border and move with their text), and wavy underlines
/// ([`paint_wavy_decorations`](super::decorations::paint_wavy_decorations)),
/// and the glyphs of unshifted lines where they reach past the lines' room
/// ([`crate::node::InlineLayout::glyph_overflow_of`]: a `nowrap` line past its
/// box, #1632, and ascenders and descenders past a line box shorter than the
/// font's content area, #1724).
///
/// The clip proof (`layer_bounds`, #1762, #1817) unions this with the line
/// boxes, and the damage ink of the root (`paint::ink_outsets_in`, #1815)
/// grows its box by it, so both measure the geometry paint draws with. Like
/// the line boxes, a moved line is its whole line box moved by the offset,
/// and glyphs are measured by their fonts' ascent and descent, not their
/// outlines. `get` looks a node up.
pub(crate) fn inline_ink_past_lines<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node> + Copy,
    inline_layout: &crate::node::InlineLayout,
    scale: f64,
    outlines: bool,
) -> Option<Rect> {
    // The outlines round inline fragments (#2973), each fragment grown by
    // its owner's offset and width: looked for only once an inline element
    // has had an outline (`outlines`, `PaintFeatures::inline_outlines`).
    let outline_ink: Option<Rect> = outlines
        .then(|| {
            let mut ink: Option<Rect> = None;
            for (owner, rects) in
                inline_outline_fragments(get, inline_layout, scale, None, |_| true)
            {
                let Some(cs) = get(owner).map(|n| &n.computed_style) else {
                    continue;
                };
                let reach = ((cs.outline_offset + cs.outline_width) as f64 * scale).max(0.0);
                for r in rects {
                    let r = r.inflate(reach, reach);
                    ink = Some(ink.map_or(r, |i| i.union(r)));
                }
            }
            ink
        })
        .flatten();
    if !inline_layout.shifts_glyphs()
        && inline_layout.background_spans.is_empty()
        && inline_layout.decoration_spans.is_empty()
        && inline_layout.glyph_overflow.is_none()
    {
        return outline_ink;
    }
    let layout = &inline_layout.layout;
    let mut ink: Option<Rect> = outline_ink;
    let mut add = |r: Rect| ink = Some(ink.map_or(r, |i| i.union(r)));
    if let Some([x0, y0, x1, y1]) = inline_layout.glyph_overflow {
        let (mut x0, mut x1) = (x0 as f64, x1 as f64);
        if inline_layout.ellipsis.is_some() {
            // What a `text-overflow: ellipsis` cut hides is not drawn
            // ([`crate::node::InlineLayout::painted_width`]).
            let w = inline_layout.max_width as f64;
            (x0, x1) = (x0.max(0.0), x1.min(w));
        }
        add(Rect::new(
            x0 * scale,
            y0 as f64 * scale,
            x1 * scale,
            y1 as f64 * scale,
        ));
    }
    let ranges: Vec<std::ops::Range<usize>> =
        if !inline_layout.shifts_glyphs() && inline_layout.decoration_spans.is_empty() {
            Vec::new()
        } else {
            layout.lines().map(|l| l.text_range()).collect()
        };

    // A line holding text `vertical-align` moved (#724): the text is inside
    // it, which grows to hold it (#1357), but a `nowrap` line can overflow
    // its box (#1237), so the line counts as far as its content reaches.
    for span in &inline_layout.vertical_align_spans {
        let on = lines_of_span(&ranges, span.start, span.end, false);
        note_span_line_visits(on.len());
        for line in on.filter_map(|i| layout.get(i)) {
            let m = line.metrics();
            let top = m.block_min_coord.min(m.content_block_min_coord) as f64;
            let bottom = m.block_max_coord.max(m.content_block_max_coord) as f64;
            let (x0, x1) = line_reach(m);
            add(Rect::new(
                x0 * scale,
                top * scale,
                x1 * scale,
                bottom * scale,
            ));
        }
    }

    // A relative inline element's text (#1425): each of its lines' boxes
    // moved by its offset. Nested spans compose,
    // so the offset is the one its first byte is drawn at.
    for span in &inline_layout.relative_spans {
        if span.end <= span.start {
            continue;
        }
        let (dx, dy) = inline_layout.relative_offset_at(span.start);
        let (dx, dy) = (dx as f64, dy as f64);
        let on = lines_of_span(&ranges, span.start, span.end, false);
        note_span_line_visits(on.len());
        for line in on.filter_map(|i| layout.get(i)) {
            let m = line.metrics();
            let top = m.block_min_coord.min(m.content_block_min_coord) as f64;
            let bottom = m.block_max_coord.max(m.content_block_max_coord) as f64;
            let (x0, x1) = line_reach(m);
            add(Rect::new(
                (x0 + dx) * scale,
                (top + dy) * scale,
                (x1 + dx) * scale,
                (bottom + dy) * scale,
            ));
        }
    }

    if !inline_layout.background_spans.is_empty() {
        inline_background_rects(get, inline_layout, scale, None, |frag| add(frag.rect));
    }

    for span in &inline_layout.decoration_spans {
        let on = lines_of_span(&ranges, span.start, span.end, false);
        note_span_line_visits(on.len());
        for line in on.filter_map(|i| layout.get(i)) {
            // The wave runs under the span's clusters, which are on the
            // line: its extent is the line's, plus the stroke's half width.
            let m = line.metrics();
            let (x0, x1) = line_reach(m);
            let (mid, amp) = wavy_wave(&line, scale);
            // Where `paint_wavy_decorations` moves it (#1425).
            let (mdx, mdy) =
                inline_layout.relative_offset_at(span.start.max(line.text_range().start));
            let (mdx, mid) = (mdx as f64 * scale, mid + mdy as f64 * scale);
            let reach = amp + THICKNESS * scale / 2.0;
            let half = THICKNESS * scale / 2.0;
            add(Rect::new(
                x0 * scale - half + mdx,
                mid - reach,
                x1 * scale + half + mdx,
                mid + reach,
            ));
        }
    }
    ink
}
