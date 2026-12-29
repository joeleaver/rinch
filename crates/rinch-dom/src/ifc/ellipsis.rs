//! `text-overflow: ellipsis`: cutting a line and placing the ellipsis (`ellipsis_cut`).

use super::*;

impl RinchDocument {
    /// Where `text-overflow: ellipsis` cuts `il`'s lines (#1100), or `None`
    /// when no line overflows `container_width`.
    ///
    /// A line overflows when its content (its advance less its trailing white
    /// space, after its `text-indent`, which may be negative) is wider than the
    /// box, by more than the noise in the box's width ([`cut_noise`]) (#1091:
    /// the question is asked per line, after wrapping). On such a line
    /// everything whose **visual** extent passes the point where the "…" still
    /// fits before the line's end edge is hidden — each cluster, and each
    /// atomic inline whole — and the "…" is placed right after what is
    /// kept: the box's right edge less the "…" when the line leaves the box by
    /// its right, its left edge plus the "…" when it leaves by its left (an
    /// overflowing right-to-left line, which parley aligns to the left of the
    /// box). That is Chrome 155's cut
    /// (`ellipsis_paint_cut_1100_tests.rs`): it is made by position, so a
    /// right-to-left run in a left-to-right line is cut where it is drawn,
    /// not at its logical end. Edge boxes (#1426) draw nothing and are never
    /// hidden; one that fits moves the "…" past it.
    ///
    /// With `text_overflow` every overflowing line is cut so. `clamp_line`
    /// (#1703, `-webkit-line-clamp`) is the last line a clamp keeps: it ends
    /// in "…" whether or not it overflows, placed after its content less its
    /// trailing white space, and cut as above only where the "…" would not
    /// fit (Chrome 155: `seven eight nine ten…`).
    ///
    /// Nothing but the "…" is shaped: the lines are the ones laid out, and
    /// paint draws the cut ([`crate::node::EllipsisCut`]).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn ellipsis_cut(
        nodes: &crate::node_slab::NodeSlab,
        root_id: RawNodeId,
        il: &InlineLayout,
        container_width: f32,
        text_overflow: bool,
        clamp_line: Option<usize>,
        font_cx: &mut parley::FontContext,
        layout_cx: &mut parley::LayoutContext<Brush>,
    ) -> Option<crate::node::EllipsisCut> {
        use parley::layout::PositionedLayoutItem;
        // A tolerance for the float sums: a cluster ending this close past
        // the limit still fits.
        const EPS: f32 = 0.01;
        let noise = cut_noise(container_width);
        let overflowing = |line: &parley::layout::Line<'_, Brush>| {
            let m = line.metrics();
            // Where its content ends from the line's start edge: a
            // `text-indent` moves it, out of the box as much as into it
            // (#3924; Chrome 159 cuts by the sum either way).
            let end = m.indent + m.advance - m.hanging_advance;
            text_overflow && end > container_width + noise
        };
        if clamp_line.is_none() && !il.layout.lines().any(|l| overflowing(&l)) {
            return None;
        }
        // The "…" is the root's text, undecorated: Chrome 155 draws it in the
        // block's font and colour, and draws no underline under it even where
        // the block itself is underlined.
        let mut style = EllipsisStyle::of(&nodes[root_id].computed_style, 1.0);
        style.underline = false;
        style.strikethrough = false;
        let mut glyph = style.shape(layout_cx, font_cx, "\u{2026}", 1.0, true);
        glyph.break_all_lines(None);
        let ellipsis_width = glyph.width();
        let glyph_baseline = glyph.lines().next().map_or(0.0, |l| l.metrics().baseline);

        let mut hidden: Vec<std::ops::Range<usize>> = Vec::new();
        let mut hidden_boxes = Vec::new();
        let mut marks = Vec::new();
        // One line's items: `(x0, x1, what)`. A cluster item is a unit that
        // is kept or hidden whole: a grapheme, and a ligature with every
        // cluster its glyph covers. Paint draws a glyph with the first
        // cluster it belongs to, so hiding part of either drew the whole
        // glyph under the "…" (review of #1860).
        enum Item {
            Cluster(Vec<std::ops::Range<usize>>, bool),
            Edge,
            Atomic(RawNodeId),
        }
        let mut items: Vec<(f32, f32, Item)> = Vec::new();
        // `(range, x0, x1, space, starts a unit)` per cluster of a line.
        let mut clusters: Vec<(std::ops::Range<usize>, f32, f32, bool, bool)> = Vec::new();
        let text = il.text_content.as_str();
        for (index, line) in il.layout.lines().enumerate() {
            // The clamp's line ends in "…" after its content, its trailing
            // white space not counted, unless it overflows as well.
            let clamped = clamp_line == Some(index) && !overflowing(&line);
            if !clamped && !overflowing(&line) {
                continue;
            }
            let m = line.metrics();
            items.clear();
            clusters.clear();
            for run in line.runs() {
                let Some(mut x) = run
                    .visual_clusters()
                    .next()
                    .and_then(|c| crate::float_wrap::cluster_x(&c))
                else {
                    continue;
                };
                for cluster in run.visual_clusters() {
                    let x1 = x + cluster.advance();
                    let r = cluster.text_range();
                    let starts = !cluster.is_ligature_continuation()
                        && rinch_words::is_grapheme_boundary(text, r.start);
                    clusters.push((r, x, x1, cluster.is_space_or_nbsp(), starts));
                    x = x1;
                }
            }
            // Group the clusters into units in text order.
            clusters.sort_by_key(|c| c.0.start);
            for (r, x0, x1, space, starts) in clusters.drain(..) {
                match items.last_mut() {
                    Some((ux0, ux1, Item::Cluster(ranges, uspace))) if !starts => {
                        *ux0 = ux0.min(x0);
                        *ux1 = ux1.max(x1);
                        *uspace &= space;
                        ranges.push(r);
                    }
                    _ => items.push((x0, x1, Item::Cluster(vec![r], space))),
                }
            }
            for item in line.items() {
                if let PositionedLayoutItem::InlineBox(b) = item {
                    let what = if is_edge_box(b.id) {
                        Item::Edge
                    } else {
                        Item::Atomic(b.id as RawNodeId)
                    };
                    items.push((b.x, b.x + b.width, what));
                }
            }
            // The side the line's content leaves the box by is its end
            // edge: the right for a left-to-right paragraph, the left for a
            // right-to-left one, whose overflowing lines parley moves left
            // of the box when it aligns them against it. An unconstrained
            // (`nowrap`/`pre`) right-to-left line is not so moved and leaves
            // by the right, where the "…" then goes, inside the box.
            let (lo, hi) = items
                .iter()
                .filter(|(_, _, w)| !matches!(w, Item::Cluster(_, true) | Item::Edge))
                .fold(
                    (f32::INFINITY, f32::NEG_INFINITY),
                    |(lo, hi), &(a, b, _)| (lo.min(a), hi.max(b)),
                );
            let (over_left, over_right) = (lo < -EPS, hi > container_width + EPS);
            let at_left = if over_left != over_right {
                over_left
            } else {
                // The line's own paragraph's direction (#2940: a `plaintext`
                // block's paragraphs each have theirs).
                line.is_rtl()
            };
            // Whether an extent `x0..x1` is past the point the "…" fits at.
            let past = |x0: f32, x1: f32| {
                if at_left {
                    x0 < ellipsis_width - EPS
                } else {
                    x1 > container_width - ellipsis_width + EPS
                }
            };
            // The kept content's extent at the end edge.
            let mut kept: Option<f32> = None;
            for (x0, x1, what) in items.drain(..) {
                if past(x0, x1) {
                    match what {
                        Item::Cluster(ranges, _) => {
                            hidden.extend(ranges.into_iter().filter(|r| !r.is_empty()))
                        }
                        Item::Atomic(id) => hidden_boxes.push(id),
                        _ => {}
                    }
                } else if !(clamped && matches!(what, Item::Cluster(_, true))) {
                    let edge = if at_left { x0 } else { x1 };
                    kept = Some(match kept {
                        None => edge,
                        Some(k) if at_left => k.min(edge),
                        Some(k) => k.max(edge),
                    });
                }
            }
            let x = match (kept, at_left) {
                (Some(edge), false) => edge,
                (Some(edge), true) => edge - ellipsis_width,
                (None, false) => (m.inline_min_coord + m.offset).max(0.0),
                (None, true) => {
                    (m.inline_min_coord + m.offset + m.advance).min(container_width)
                        - ellipsis_width
                }
            };
            marks.push(crate::node::EllipsisMark {
                line: index,
                x,
                y: m.baseline - glyph_baseline,
                // Past this x, in the line's visual order, everything is
                // hidden: paint stops walking the line there.
                hidden_past: (!at_left).then_some(container_width - ellipsis_width + EPS),
            });
        }
        hidden.sort_by_key(|r| r.start);
        let mut merged: Vec<std::ops::Range<usize>> = Vec::with_capacity(hidden.len());
        for r in hidden {
            match merged.last_mut() {
                Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                _ => merged.push(r),
            }
        }
        Some(crate::node::EllipsisCut {
            hidden: merged,
            hidden_boxes,
            marks,
            glyph,
        })
    }
}
