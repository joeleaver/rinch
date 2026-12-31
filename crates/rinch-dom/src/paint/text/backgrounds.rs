//! Inline elements' backgrounds and borders, and the fragment rects they are
//! drawn over, which the clip proof and hit testing read too.

use peniko::kurbo::{Affine, Rect};
use peniko::{Brush, Fill};

use super::ink_reach::{lines_of_span, note_held_box_visits, note_span_line_visits};
use super::is_hidden;
use super::layered::{InlineScope, LayeredSpans, line_bytes, touches};
use super::mask::TextMask;
use super::paint_text::PaintText;
use crate::node::{Node, NodeTree, RawNodeId};
use crate::paint::painter::Painter;

/// Paint the background and border of inline elements (code, mark, etc.).
///
/// The rectangles are [`inline_background_rects`]'s, which the clip proof
/// (`layer_bounds`, #1762) reads too: they reach past the line box by the
/// element's padding and border, so a box whose text fits can still have
/// something to clip. The background covers the border box; the border is
/// drawn in its style by the block border painter, its left and right sides
/// on the fragments that close them (#1426, #2396).
///
/// An element with an image layer (a gradient, a `url()`, #2884) is drawn by
/// the block background painter, fragment by fragment, each fragment the
/// painting area and the positioning area the fragments laid side by side on
/// one line, in line order (`box-decoration-break: slice`, Chrome's default):
/// the second line's fragment continues the gradient where the first's
/// stopped.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_inline_backgrounds(
    tree: &NodeTree,
    painter: &mut dyn Painter,
    scale: f64,
    parent_x: f64,
    parent_y: f64,
    inline_layout: &crate::node::InlineLayout,
    css_transform: Affine,
    text: &PaintText<'_>,
    scope: InlineScope<'_>,
) {
    use peniko::kurbo::RoundedRect;

    let transform = css_transform * Affine::translate((parent_x, parent_y));
    // The widths of the fragments of each element with an image layer, in
    // line order (#2884): where its layer is laid out from. Empty — no walk —
    // when no element has one.
    let mut slices: std::collections::HashMap<RawNodeId, (Vec<f64>, usize)> =
        std::collections::HashMap::new();
    let imaged = |id: RawNodeId| {
        tree.get(id)
            .is_some_and(|o| crate::ifc::has_inline_image(&o.computed_style))
    };
    if inline_layout
        .background_spans
        .iter()
        .any(|s| touches(scope.window(), s.start, s.end) && imaged(s.owner))
    {
        inline_background_rects(
            |id| tree.get(id),
            inline_layout,
            scale,
            scope.window(),
            |frag| {
                if imaged(frag.span.owner) {
                    let widths = &mut slices.entry(frag.span.owner).or_default().0;
                    widths.push(frag.rect.width());
                }
            },
        );
    }
    inline_background_rects(
        |id| tree.get(id),
        inline_layout,
        scale,
        scope.window(),
        |frag| {
            let bg_span = frag.span;
            // A layered span's box, and the boxes inside it, are drawn by
            // its entry (#2819).
            if !scope.shows(tree, bg_span.owner) {
                return;
            }
            let rect = frag.rect;
            // `background-clip: text` (#2719): the element's own text
            // (its byte range, descendants' included) cuts it.
            let clips_text = tree
                .get(bg_span.owner)
                .is_some_and(|o| o.computed_style.background_clip_text.last() == Some(&true));
            let shape_of = |rect: Rect| -> crate::paint::painter::PaintShape {
                if bg_span.border_radius > 0.0 {
                    let r = bg_span.border_radius as f64 * scale;
                    RoundedRect::from_rect(rect, r).into()
                } else {
                    rect.into()
                }
            };
            if let Some((widths, next)) = slices.get_mut(&bg_span.owner)
                && let Some(owner) = tree.get(bg_span.owner)
            {
                // The fragments side by side, this one at its place: the
                // positioning area it takes its piece of the layer from.
                let before: f64 = widths[..(*next).min(widths.len())].iter().sum();
                let total: f64 = widths.iter().sum();
                *next += 1;
                let x0 = rect.x0 - before;
                let area = Rect::new(x0, rect.y0, x0 + total.max(rect.width()), rect.y1);
                let shape = shape_of(rect);
                let only = TextMask::only(bg_span.start, bg_span.end);
                let black = Brush::Solid(peniko::Color::BLACK);
                let mut mask = |p: &mut dyn Painter| {
                    crate::paint::text_clip::draw_text_mask(
                        p,
                        text,
                        transform,
                        scale,
                        &only,
                        &black,
                        inline_layout,
                    )
                };
                crate::paint::background::paint_background(
                    painter,
                    tree,
                    &owner.computed_style,
                    scale,
                    area,
                    Fill::NonZero,
                    &shape,
                    transform,
                    clips_text.then_some(&mut mask as crate::paint::background::TextClip<'_>),
                );
            } else if bg_span.color.components[3] > 0.0 {
                let brush = Brush::Solid(bg_span.color);
                let shape = shape_of(rect);
                if clips_text {
                    let only = TextMask::only(bg_span.start, bg_span.end);
                    let black = Brush::Solid(peniko::Color::BLACK);
                    crate::paint::text_clip::clip_to_text(
                        painter,
                        transform,
                        &rect.into(),
                        |p| p.fill(Fill::NonZero, transform, &brush, &shape),
                        &mut |p: &mut dyn Painter| {
                            crate::paint::text_clip::draw_text_mask(
                                p,
                                text,
                                transform,
                                scale,
                                &only,
                                &black,
                                inline_layout,
                            )
                        },
                    );
                } else {
                    painter.fill(Fill::NonZero, transform, &brush, &shape);
                }
            }
            // The border: top and bottom on every fragment, the left and right
            // on the fragments that close them (`box-decoration-break:
            // slice`). Each fragment's sides go through the block border
            // painter (#2396), so a dashed, dotted, double or 3D style is
            // drawn as a box's is, its dashes fitted to the fragment's own
            // sides; an open end is a side of width 0.
            let Some(cs) = tree.get(bg_span.owner).map(|o| &o.computed_style) else {
                return;
            };
            let [bt, br, bb, bl] = inline_border_widths(cs);
            if bt + br + bb + bl <= 0.0 {
                return;
            }
            let current = cs.color.unwrap_or(peniko::Color::BLACK);
            let side =
                |w: f64, c: Option<peniko::Color>, s| (w as f32, Some(c.unwrap_or(current)), s);
            let sides = [
                side(bt, cs.border_top_color, cs.border_top_style),
                side(
                    if frag.closes_right { br } else { 0.0 },
                    cs.border_right_color,
                    cs.border_right_style,
                ),
                side(bb, cs.border_bottom_color, cs.border_bottom_style),
                side(
                    if frag.closes_left { bl } else { 0.0 },
                    cs.border_left_color,
                    cs.border_left_style,
                ),
            ];
            crate::paint::borders::paint_border_sides(
                painter,
                &sides,
                scale,
                rect.x0,
                rect.y0,
                rect.width(),
                rect.height(),
                crate::paint::radii::BorderRadii::ZERO,
                transform,
            );
        },
    );
}

/// The union of the opaque backgrounds that layered span `span`'s entry fills
/// (its own, and those of the inline elements in it that it draws), in device px
/// relative to the IFC root's content origin: where its background covers
/// what the root drew under it (#2819). `None` when it fills none.
pub(in crate::paint) fn layered_background_path(
    tree: &NodeTree,
    inline_layout: &crate::node::InlineLayout,
    scale: f64,
    root: RawNodeId,
    span: RawNodeId,
) -> Option<peniko::kurbo::BezPath> {
    let spans = LayeredSpans::of(tree, inline_layout)?;
    let range = spans.range(span)?;
    let scope = InlineScope::Span(&spans, root, span, range);
    let mut path = peniko::kurbo::BezPath::new();
    inline_background_rects(
        |id| tree.get(id),
        inline_layout,
        scale,
        scope.window(),
        |frag| {
            // Only an opaque fill hides what is under it; one clipped to its
            // text (#2719) covers the glyphs alone, which are drawn over the
            // highlight anyway.
            let clipped_to_text = tree
                .get(frag.span.owner)
                .is_some_and(|o| o.computed_style.background_clip_text.last() == Some(&true));
            if frag.span.color.components[3] >= 1.0
                && !clipped_to_text
                && scope.shows(tree, frag.span.owner)
            {
                let r = frag.rect;
                path.move_to((r.x0, r.y0));
                path.line_to((r.x1, r.y0));
                path.line_to((r.x1, r.y1));
                path.line_to((r.x0, r.y1));
                path.close_path();
            }
        },
    );
    (!path.elements().is_empty()).then_some(path)
}

/// An inline element's border widths, `[top, right, bottom, left]` in CSS
/// px: 0 for a side styled `none` or `hidden`.
pub(in crate::paint) fn inline_border_widths(
    cs: &crate::computed_style::ComputedStyle,
) -> [f64; 4] {
    use crate::computed_style::BorderStyleValue as S;
    let border = |w: f32, s: S| {
        if matches!(s, S::None | S::Hidden) {
            0.0
        } else {
            w.max(0.0) as f64
        }
    };
    [
        border(cs.border_top_width.to_px(), cs.border_top_style),
        border(cs.border_right_width.to_px(), cs.border_right_style),
        border(cs.border_bottom_width.to_px(), cs.border_bottom_style),
        border(cs.border_left_width.to_px(), cs.border_left_style),
    ]
}

/// One line's piece of an inline element's box ([`inline_background_rects`]).
pub(super) struct InlineBoxFragment<'a> {
    /// The element's span, as it is styled now.
    pub span: &'a crate::node::InlineBackgroundSpan,
    /// The fragment's border box, in device px relative to the IFC root's
    /// content origin.
    pub rect: Rect,
    /// The fragment holds the element's left edge (its start on a
    /// left-to-right line, its end on a right-to-left one).
    pub closes_left: bool,
    /// The fragment holds the element's right edge.
    pub closes_right: bool,
}

/// Every fragment [`paint_inline_backgrounds`] fills, in device px relative
/// to the IFC root's content origin (before its CSS transform).
///
/// One per line the element is on, or on a line of mixed directions one per
/// piece of it ([`crate::ifc::LineContent::pieces`]): its glyphs' extent, by Parley's cluster
/// byte-to-position mapping, joined with its edge boxes on that line less
/// their margins (#1426) — the start padding and border on its first line,
/// the end ones on its last (CSS `box-decoration-break: slice`) — grown
/// vertically by its padding and border. An element `vertical-align` moved
/// ([`crate::node::InlineLayout::element_shift`], #1817) takes its own
/// text's content area where parley drew it, not the grown line's (#1357):
/// a `<sup>`'s background is around the raised text. It is moved by the
/// offset of the relative inline elements it is or is in
/// ([`crate::node::InlineLayout::element_relative_offset`], #1425).
///
/// The layout is built in CSS px, so everything here is multiplied by `scale`,
/// as [`render_text`](super::paint_text::render_text) scales the glyphs drawn
/// over it (#1762).
///
/// `get` looks a node up (the tree's own, or a slab borrowed elsewhere).
pub(super) fn inline_background_rects<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    scale: f64,
    window: Option<(usize, usize)>,
    f: impl FnMut(InlineBoxFragment<'_>),
) {
    span_box_rects(
        get,
        inline_layout,
        &inline_layout.background_spans,
        true,
        scale,
        window,
        f,
    );
}

/// [`inline_background_rects`] for the elements `spans` names: their fragments'
/// border boxes, snapped as a background's are. `live` re-reads each recorded
/// span from its owner's style as it is now (and skips an owner that no longer
/// draws a background or border) and skips a hidden one, as a recorded
/// background span needs; `false` takes `spans` as they are, hidden or not,
/// for spans built from the styles of this paint
/// ([`inline_outline_spans`](super::outlines::inline_outline_spans), which
/// leaves out a hidden outlined element itself).
pub(super) fn span_box_rects<'a>(
    get: impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    spans: &[crate::node::InlineBackgroundSpan],
    live: bool,
    scale: f64,
    window: Option<(usize, usize)>,
    mut f: impl FnMut(InlineBoxFragment<'_>),
) {
    if spans.is_empty() {
        return;
    }
    // What each line holds, read in one pass over the lines: asking every
    // line's items again for every span made a paragraph of many pills
    // quadratic (500 pills in 1500 runs took a second a paint).
    let lines = FragmentLines::of(inline_layout);
    // The atomic inlines and inner edge boxes each element holds, by line
    // (#2597, #3838).
    let held = boxes_held(&get, spans, &lines);

    for bg_span in spans {
        // Only the elements in a span's window, for its entry (#2819).
        if !touches(window, bg_span.start, bg_span.end) {
            continue;
        }
        // The background is the inline element's own visual, so it follows
        // that element's visibility — not the visibility of the text inside
        // it, which a `visibility: visible` child can override (#829). An
        // outline's spans are the caller's to filter: a hidden element draws
        // no outline, but a hidden layered descendant's fragments are still
        // part of its ancestor's (#3851).
        let owner = get(bg_span.owner);
        if live && owner.is_some_and(is_hidden) {
            continue;
        }
        // The rectangle is the element's as it is styled **now**: a
        // transition or animation frame writes its colour, padding and radius
        // with no re-shape (#679). A background faded out to nothing draws
        // nothing; only an owner that is gone falls back to what was recorded.
        let current;
        let bg_span = match owner {
            Some(_) if !live => bg_span,
            Some(owner) => {
                match crate::ifc::inline_background_span(owner, bg_span.start, bg_span.end) {
                    Some(span) => {
                        current = span;
                        &current
                    }
                    None => continue,
                }
            }
            None => bg_span,
        };
        let boxes = held.get(&bg_span.owner).map_or(&[][..], Vec::as_slice);
        let on = lines_of_span(&lines.ranges, bg_span.start, bg_span.end, true);
        note_span_line_visits(on.len());
        // Each edge on the nearest device pixel, as Chrome 156 snaps a
        // fragment's box (#2607): the IFC root's content origin is on the
        // device grid, so its own grid is the device's. The rule a block
        // box's edges snap by (#2368).
        let snap = |v: f64| crate::paint::pixel_snap::snap_edge(v * scale);
        let read = span_fragment_rects(
            &get,
            inline_layout,
            &lines,
            boxes,
            owner,
            bg_span,
            on,
            |rect, closes_left, closes_right| {
                f(InlineBoxFragment {
                    span: bg_span,
                    rect: Rect::new(snap(rect.x0), snap(rect.y0), snap(rect.x1), snap(rect.y1)),
                    closes_left,
                    closes_right,
                });
            },
        );
        note_held_box_visits(read);
    }
}

/// The border box of each of an element's fragments, in CSS px relative to the
/// IFC root's content origin, with whether it closes its left and its right
/// side: what [`inline_background_rects`] draws, and what a point over an
/// element's padding or border finds
/// ([`inline_element_at`](super::hit_test::inline_element_at), #2618). `owner`
/// is the element (`None` once it is gone), `span` its bytes and padding,
/// `boxes` the atomic inlines and inner edge boxes it holds, in line order
/// ([`boxes_held`]), `on` the lines it may be on. Answers how many of `boxes`
/// it read.
#[allow(clippy::too_many_arguments)]
pub(super) fn span_fragment_rects<'a>(
    get: &impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    inline_layout: &crate::node::InlineLayout,
    lines: &FragmentLines,
    boxes: &[(usize, f64, f64)],
    owner: Option<&Node>,
    bg_span: &crate::node::InlineBackgroundSpan,
    on: std::ops::Range<usize>,
    mut f: impl FnMut(Rect, bool, bool),
) -> usize {
    let layout = &inline_layout.layout;
    let mut read = 0;
    // The boxes from the first line it may be on.
    let mut held = boxes[boxes.partition_point(|b| b.0 < on.start)..]
        .iter()
        .peekable();
    {
        let style = owner.map(|o| &*o.computed_style);
        let ltr = owner.is_none_or(crate::ifc::element_is_ltr);
        let px = |v: crate::computed_style::LengthPercentageAutoValue| match v {
            crate::computed_style::LengthPercentageAutoValue::Length(px) => px as f64,
            _ => 0.0,
        };
        let (margin_left, margin_right) =
            style.map_or((0.0, 0.0), |cs| (px(cs.margin_left), px(cs.margin_right)));
        let [bt, _, bb, _] = style.map_or([0.0; 4], inline_border_widths);
        let shift = inline_layout.element_shift(bg_span.owner, get) as f64;
        let moved_by = inline_layout.element_vertical_align_span(bg_span.owner, get);
        // And the offset of the relative inline elements it is or is in
        // (#1425): its box moves with its text.
        let (mdx, mdy) = inline_layout.element_relative_offset(bg_span.owner, get);
        let (mdx, mdy) = (mdx as f64, mdy as f64);

        for i in on {
            let (Some(line), Some(content)) = (layout.get(i), lines.lines.get(i)) else {
                continue;
            };
            let line_range = lines.ranges[i].clone();

            // The element's edge boxes on this line, as `(x, width)`.
            let (mut start_box, mut end_box) = (None, None);
            for &(o, end, x, w) in &content.edges {
                if o == bg_span.owner {
                    let slot = if end { &mut end_box } else { &mut start_box };
                    *slot = Some((x, w));
                }
            }

            // The element's content on this line: its glyphs' extent, less
            // the white space the line hangs at its end (#2607), and the
            // atomic inlines and inner elements' edge boxes it holds (#2597,
            // #3838). `boxes` is in line order, so the lines walk it
            // once (#3850): the lines before this one are passed.
            // On a line of mixed directions each is a part of its own, and
            // the box may be in several pieces (#3983).
            let text_extent = content.extent(bg_span.start, bg_span.end);
            let holds_text = text_extent.is_some();
            let mut parts: Vec<(f64, f64)> = Vec::with_capacity(4);
            if content.mixed {
                parts.extend(content.cluster_extents(bg_span.start, bg_span.end));
            } else {
                parts.extend(text_extent);
            }
            while held.next_if(|b| b.0 < i).is_some() {
                read += 1;
            }
            while let Some(&(_, x0, x1)) = held.next_if(|b| b.0 == i) {
                read += 1;
                parts.push((x0, x1));
            }
            if start_box.is_none() && end_box.is_none() && parts.is_empty() {
                continue;
            }

            // Each edge box without its margin, which is on its outer side:
            // the left of a left-to-right start box and of a right-to-left
            // end box.
            let inner = |(x, w): (f64, f64), outer_left: bool| {
                if outer_left {
                    (x + margin_left, x + w)
                } else {
                    (x, x + w - margin_right)
                }
            };
            parts.extend(start_box.map(|b| inner(b, ltr)));
            parts.extend(end_box.map(|b| inner(b, !ltr)));
            let (closes_left, closes_right) = if ltr {
                (start_box.is_some(), end_box.is_some())
            } else {
                (end_box.is_some(), start_box.is_some())
            };

            let line_metrics = line.metrics();
            // The element's baseline: the line's, or, for an element
            // `vertical-align` moved, its text's where parley put it. The
            // line grows to hold the moved span (#1357), so the line's
            // baseline moved by the shift would count it twice.
            let at = bg_span.start.max(line_range.start);
            // An element that holds no text on the line (only an atomic
            // inline) has no glyph run to read: its baseline is the one an
            // atomic it holds stands on, else, for a shift by a length or a
            // keyword parley does not place (`super`, `sub`, a percentage),
            // the line's moved by it (#3829: Chrome 159 draws a `vertical-
            // align: 10px` span holding only an inline-block 10px above the
            // line's baseline, as it draws one holding text).
            let moved = match moved_by {
                Some(s) if shift != 0.0 || s.from_layout => {
                    // Its own text's run, where it has text here: the byte
                    // past an element holding none is the next text's.
                    (holds_text && shift != 0.0)
                        .then(|| crate::ifc::span_baseline(layout, &line, at))
                        .flatten()
                        .or_else(|| {
                            let owner = bg_span.owner;
                            inline_layout.element_baseline_by_boxes(&line, owner, get)
                        })
                        .or_else(|| {
                            (!s.from_layout).then_some(line.metrics().baseline + shift as f32)
                        })
                }
                _ => None,
            };
            let baseline = moved.unwrap_or(line_metrics.baseline) as f64;
            // The content area: the element's **primary** font's ascent and
            // descent, each rounded, around that baseline, as Chrome 159
            // draws it (#3790). Not its glyph runs' fonts: a glyph a fallback
            // face drew (`"Rinch Axis Test", Inter` holding a `y`, which is
            // Inter's) leaves the box the axis face's, 3px below a 24px Inter
            // line's top and 20 tall. Not the line's extent either, which an
            // atomic inline or a larger font elsewhere on the line grows.
            // An element with no font's metrics read takes its text's run's
            // font where it was moved, and the line's extent where not.
            let primary = style.and_then(|cs| cs.content_area_px());
            let (top, bottom) = match (primary, moved) {
                (Some((ascent, descent)), _) => {
                    (baseline - ascent as f64, baseline + descent as f64)
                }
                (None, Some(_)) => match crate::ifc::span_content_box(layout, &line, at) {
                    Some((t, b)) => (t as f64, b as f64),
                    None => (baseline, baseline),
                },
                (None, None) => (
                    baseline - crate::ifc::line_ascent(line_metrics) as f64,
                    baseline + crate::ifc::line_descent(line_metrics) as f64,
                ),
            };
            let pt = bg_span.padding_top as f64;
            let pb = bg_span.padding_bottom as f64;

            // The border box: the content area grown by the padding and the
            // border (those of the sides it closes are in its edge boxes),
            // moved by any relative offset (#1425).
            // The outermost pieces hold the edges.
            let pieces = content.pieces(parts);
            let last = pieces.len() - 1;
            for (n, (left, right)) in pieces.into_iter().enumerate() {
                let rect = Rect::new(
                    left + mdx,
                    top - pt - bt + mdy,
                    right.max(left) + mdx,
                    bottom + pb + bb + mdy,
                );
                f(rect, closes_left && n == 0, closes_right && n == last);
            }
        }
    }
    read
}

/// What [`inline_background_rects`] reads of each line, gathered in one pass
/// over the lines.
pub(super) struct FragmentLines {
    /// Each line's bytes of the text. A line holding no text (only atomic
    /// inlines or edge boxes) is the empty range where the text before it
    /// ends: parley answers `usize::MAX..0` for it, which no byte search
    /// finds, so an element holding only an atomic inline drew nothing
    /// (#2597).
    pub(super) ranges: Vec<std::ops::Range<usize>>,
    lines: Vec<crate::ifc::LineContent>,
}

impl FragmentLines {
    fn of(inline: &crate::node::InlineLayout) -> Self {
        Self::of_lines(inline, 0..usize::MAX)
    }

    /// [`Self::of`], with the content of the lines in `read` only: every
    /// line's text range, and an empty content elsewhere.
    pub(super) fn of_lines(
        inline: &crate::node::InlineLayout,
        read: std::ops::Range<usize>,
    ) -> Self {
        let layout = &inline.layout;
        let mut ranges = Vec::with_capacity(layout.len());
        let mut lines = Vec::with_capacity(layout.len());
        let mut text_end = 0;
        for (i, line) in layout.lines().enumerate() {
            ranges.push(line_bytes(&line, &mut text_end));
            lines.push(if read.contains(&i) {
                crate::ifc::LineContent::of(&line, inline)
            } else {
                crate::ifc::LineContent::default()
            });
        }
        Self { ranges, lines }
    }
}

/// The boxes each element of `spans` holds on its lines, as `(line, left,
/// right)`: the atomic inlines in it (#2597) and the edge boxes of the inline
/// elements in it (their padding, border and margin, #1426), each counted
/// for every inline element it stands in, up to the first ancestor that is
/// not one. An element's box takes them in as it takes in its text: its
/// fragment is its content's extent, and an inner element's sides are its
/// content (Chrome 159 rings `<span>a<span style="padding: 8px">b</span>
/// </span>` out to the inner one's end padding, #3838, where the glyphs end
/// 10px before it).
///
/// Each element's list is in line order with one entry per line, the union
/// of what it holds there: a fragment takes in only that extent, so a line
/// reads one entry, not the element's every box (#3850). A line of mixed
/// directions, where the fragment may be in pieces, has one for each (#3983).
pub(super) fn boxes_held<'a>(
    get: &impl Fn(crate::node::RawNodeId) -> Option<&'a Node>,
    spans: &[crate::node::InlineBackgroundSpan],
    lines: &FragmentLines,
) -> std::collections::HashMap<crate::node::RawNodeId, Vec<(usize, f64, f64)>> {
    let mut held: std::collections::HashMap<_, Vec<(usize, f64, f64)>> =
        std::collections::HashMap::new();
    if lines
        .lines
        .iter()
        .all(|l| l.atomics.is_empty() && l.edges.is_empty())
    {
        return held;
    }
    let owners: std::collections::HashSet<crate::node::RawNodeId> =
        spans.iter().map(|s| s.owner).collect();
    for (i, line) in lines.lines.iter().enumerate() {
        let atomics = line.atomics.iter().map(|&(id, x0, x1)| (id, x0, x1));
        // An edge box a negative margin made narrower than nothing holds
        // nothing: no reversed extent.
        let edges = line
            .edges
            .iter()
            .map(|&(id, _, x, w)| (id, x, x + w.max(0.0)));
        for (id, x0, x1) in atomics.chain(edges) {
            let mut at = get(id).and_then(|n| n.parent);
            while let Some(node) = at.and_then(get) {
                let inline = node.is_element()
                    && (node.display_mode == crate::node::DisplayMode::Inline
                        || node.inline_flow_role() == crate::node::InlineFlowRole::Contents);
                if !inline {
                    break;
                }
                if owners.contains(&node.id) {
                    let boxes = held.entry(node.id).or_default();
                    match boxes.last_mut() {
                        Some(last) if last.0 == i && !line.mixed => {
                            last.1 = last.1.min(x0);
                            last.2 = last.2.max(x1);
                        }
                        _ => boxes.push((i, x0, x1)),
                    }
                }
                at = node.parent;
            }
        }
    }
    held
}
