//! Line metrics: ascent, descent, line top and bottom, span content boxes, and what a line holds
//! (`LineContent`).

use super::*;

/// A line's typographic extent above its baseline: the tallest ascent of its
/// glyphs and the part of its inline boxes over the baseline. parley 0.12
/// dropped `LineMetrics::ascent` (linebender/parley#697); its
/// `content_block_min_coord` is the top of that extent.
pub(crate) fn line_ascent(m: &parley::LineMetrics) -> f32 {
    m.baseline - m.content_block_min_coord
}

/// The top of what a line covers: its line box's (`block_min_coord`), or its
/// glyphs' when they reach higher — under a negative half-leading, where they
/// stand out of a line box shorter than they are (Chrome highlights and
/// hit-tests that content area). The glyphs are the line's text runs, each
/// its font's ascent above the baseline: what parley 0.11.1 folded into
/// `block_min_coord`. Not 0.12's `content_block_min_coord`, which also holds
/// the strut — the block's own font — so a 16px run in a 32px block reached
/// 8px above its line (`review_1587_tests`, `span32`).
pub(crate) fn line_top(line: &parley::layout::Line<'_, Brush>) -> f32 {
    line_top_over(line, &|_| None)
}

/// [`line_top`] with each run's text measured by the content area `primary`
/// gives for its first byte: the rounded ascent and descent of the primary
/// font of the element the text is in
/// ([`crate::node::IfcTextRange::content_area`]), or, where it gives `None`,
/// the run's own font. Chrome 159 highlights a glyph a fallback face drew
/// over its element's font (#3790): at `line-height: 10px` in 20px
/// `"Rinch Axis Test", Inter`, a `y` (Inter's) is selected 16px above the
/// baseline, the axis face's ascent, not Inter's 19.
pub(crate) fn line_top_over(
    line: &parley::layout::Line<'_, Brush>,
    primary: &dyn Fn(usize) -> Option<(f32, f32)>,
) -> f32 {
    let m = line.metrics();
    // Rounded as parley 0.11.1 rounded them in a quantized layout (every
    // IFC's), so a highlight stays on whole pixels.
    line.runs()
        .map(|run| m.baseline - run_content_area(&run, primary).0)
        .fold(m.block_min_coord, f32::min)
}

/// The content area a run's text is measured by, `(ascent, descent)`:
/// `primary`'s for its first byte, or the run's font's, rounded.
fn run_content_area(
    run: &parley::layout::Run<'_, Brush>,
    primary: &dyn Fn(usize) -> Option<(f32, f32)>,
) -> (f32, f32) {
    content_area_of(run, run.text_range().start, primary)
}

/// The content area of the text at layout byte `byte` of `run`: `primary`'s
/// for it, or the run's font's ascent and descent, each rounded.
fn content_area_of(
    run: &parley::layout::Run<'_, Brush>,
    byte: usize,
    primary: &dyn Fn(usize) -> Option<(f32, f32)>,
) -> (f32, f32) {
    primary(byte).unwrap_or_else(|| {
        let metrics = run.font_metrics();
        (metrics.ascent.round(), metrics.descent.round())
    })
}

/// The content area of each stretch of text on `line`, left to right, as
/// `(left, right, top, bottom)`, layout-local: one per glyph run (one
/// style's stretch of a shaped run), its text's content area as
/// [`line_top_over`] measures it (`primary`'s; text it does not know is
/// one area, the union of its runs' fonts')
/// around the baseline parley put that stretch on, which `vertical-align`
/// moved (#1357). What a selection over a line that mixes fonts is cut by
/// (#3826): Chrome 159 highlights each piece of text down to its own
/// content area where that stands out of the line box.
pub(crate) fn line_text_extents(
    line: &parley::layout::Line<'_, Brush>,
    primary: &dyn Fn(usize) -> Option<(f32, f32)>,
) -> Vec<(f32, f32, f32, f32)> {
    // `(left, right, top, bottom, whether `primary` knew its content area)`.
    let mut runs: Vec<(f32, f32, f32, f32, bool)> = line
        .items()
        .filter_map(|item| match item {
            parley::layout::PositionedLayoutItem::GlyphRun(g) => {
                let run = g.run();
                // The stretch's first byte: its style's first cluster in
                // the run (a style's stretches of one run are one font).
                let byte = run
                    .clusters()
                    .find(|c| c.style_index() == g.style_index())
                    .map_or(run.text_range().start, |c| c.text_range().start);
                let known = primary(byte);
                let (ascent, descent) = content_area_of(run, byte, primary);
                let (left, baseline) = (g.offset(), g.baseline());
                Some((
                    left,
                    left + g.advance(),
                    baseline - ascent,
                    baseline + descent,
                    known.is_some(),
                ))
            }
            parley::layout::PositionedLayoutItem::InlineBox(_) => None,
        })
        .collect();
    // Text whose element's primary font is unknown (a bare layout, no IFC)
    // is measured by its runs' fonts, which cannot tell a fallback face from
    // a styled one: Chrome cuts at neither a fallback glyph nor anything
    // this cannot see, so that text is one content area, the union of its
    // runs' (a Hebrew fallback face 1px taller than the line's Inter
    // spaces cut a right-to-left line into five pieces).
    let unknown = runs
        .iter()
        .filter(|r| !r.4)
        .fold(None, |acc: Option<(f32, f32)>, r| {
            Some(acc.map_or((r.2, r.3), |(t, b)| (t.min(r.2), b.max(r.3))))
        });
    let mut out: Vec<(f32, f32, f32, f32)> = runs
        .drain(..)
        .map(|(l, r, t, b, known)| match unknown {
            Some((ut, ub)) if !known => (l, r, ut, ub),
            _ => (l, r, t, b),
        })
        .collect();
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The content area of the text at layout byte `byte` on `line`, as `(top,
/// bottom)`: its font's rounded ascent and descent around the baseline parley
/// placed its span on, which `vertical-align` moved (#1357). `None` when no
/// glyph run on the line holds the byte's span.
///
/// What a shifted element's background box and a shifted glyph's bounds are
/// measured from: the line's own extent already holds the shifted span, so
/// the line moved by the shift counts it twice.
pub(crate) fn span_content_box(
    layout: &parley::Layout<Brush>,
    line: &parley::layout::Line<'_, Brush>,
    byte: usize,
) -> Option<(f32, f32)> {
    let cluster = parley::layout::Cluster::from_byte_index(layout, byte)?;
    let run = cluster.run();
    let metrics = run.font_metrics();
    let (ascent, descent) = (metrics.ascent.round(), metrics.descent.round());
    let baseline = span_baseline(layout, line, byte)?;
    Some((baseline - ascent, baseline + descent))
}

/// The baseline parley placed the span holding layout byte `byte` on, on
/// `line`: the line's, moved by any `vertical-align` (#1357). `None` when no
/// glyph run on the line holds the byte's span.
pub(crate) fn span_baseline(
    layout: &parley::Layout<Brush>,
    line: &parley::layout::Line<'_, Brush>,
    byte: usize,
) -> Option<f32> {
    let style = parley::layout::Cluster::from_byte_index(layout, byte)?.style_index();
    line.items().find_map(|item| match item {
        parley::layout::PositionedLayoutItem::GlyphRun(run) if run.style_index() == style => {
            Some(run.baseline())
        }
        _ => None,
    })
}

/// [`line_top`]'s counterpart at the bottom: the line box's, or its runs'
/// descent below the baseline.
pub(crate) fn line_bottom(line: &parley::layout::Line<'_, Brush>) -> f32 {
    let m = line.metrics();
    line.runs()
        .map(|run| m.baseline + run_content_area(&run, &|_| None).1)
        .fold(m.block_max_coord, f32::max)
}

/// [`line_ascent`]'s counterpart below the baseline (`LineMetrics::descent`
/// before parley 0.12).
pub(crate) fn line_descent(m: &parley::LineMetrics) -> f32 {
    m.content_block_max_coord - m.baseline
}

/// What one line holds, for the boxes of the inline elements on it: their
/// edge boxes, the atomic inlines, and the glyph clusters but for the white
/// space the line hangs at its end (#2607). Read by paint
/// (`paint::text::backgrounds::inline_background_rects`) and by hit testing
/// ([`crate::text_query::glyph_cluster_in_inline`]), so the box an element
/// draws and the text a point over it finds agree.
#[derive(Default)]
pub(crate) struct LineContent {
    /// The edge boxes (#1426), `(owner, is end, x, width)`, those past the
    /// hung white space moved back over it.
    pub(crate) edges: Vec<(RawNodeId, bool, f64, f64)>,
    /// The atomic inlines, `(node, left, right)`.
    pub(crate) atomics: Vec<(RawNodeId, f64, f64)>,
    /// The glyph clusters, `(first byte, left, right)`, in byte order, less
    /// the hung white space.
    pub(crate) clusters: Vec<(usize, f64, f64)>,
    /// The hung white space's extent, `(left, right)`.
    pub(crate) hung: Option<(f64, f64)>,
    /// Text on the line runs against its paragraph, so what an element holds
    /// may stand in several pieces, with other text between them (#3983).
    pub(crate) mixed: bool,
}

impl LineContent {
    /// `line`'s content, in `inline`'s lines. The collapsible spaces (and
    /// tabs) at a line's logical end are removed from it in CSS (CSS Text 3
    /// §4.1.3) and hang past its visual end in parley: no part of an inline
    /// element's fragment in Chrome 157 (its box closes against the content
    /// before them, and an end edge box after them is moved back over them),
    /// no text a point finds, and no part of a fragment in `getClientRects`
    /// (`out_of_flow::span_fragments::measure_span_fragments`, #1779). Their visual end is
    /// the right of a left-to-right line and the left of a right-to-left one
    /// (or of a left-to-right word set in one); with an atomic inline past
    /// them they are not at the end. An NBSP is no collapsible space, and
    /// Chrome keeps a preserved space (`pre-wrap`, `break-spaces`) in the
    /// fragment, so in lines that preserve spaces anywhere
    /// ([`crate::node::InlineLayout::preserves_spaces`]) nothing is taken out.
    pub(crate) fn of(
        line: &parley::layout::Line<'_, Brush>,
        inline: &crate::node::InlineLayout,
    ) -> Self {
        use parley::layout::PositionedLayoutItem;
        let mut content = Self::default();
        // `(first byte, left, right, white space, right-to-left)`.
        let mut clusters: Vec<(usize, f64, f64, bool, bool)> = Vec::new();
        // A run is handed out once per style it holds; its clusters are
        // walked once, from where its first piece starts.
        let mut last_run = None;
        for item in line.items() {
            match item {
                PositionedLayoutItem::GlyphRun(piece) => {
                    let run = piece.run();
                    if last_run == Some(run.index()) {
                        continue;
                    }
                    last_run = Some(run.index());
                    let mut x = piece.offset() as f64;
                    for cluster in run.visual_clusters() {
                        let advance = cluster.advance() as f64;
                        let start = cluster.text_range().start;
                        content.mixed |= cluster.is_rtl() != line.is_rtl();
                        clusters.push((
                            start,
                            x,
                            x + advance,
                            collapsible_space_at(inline, start),
                            cluster.is_rtl(),
                        ));
                        x += advance;
                    }
                }
                PositionedLayoutItem::InlineBox(b) => {
                    last_run = None;
                    let (x, w) = (b.x as f64, b.width as f64);
                    if let Some((owner, end)) = edge_box_owner(b.id) {
                        content.edges.push((owner, end, x, w));
                    } else if !is_edge_box(b.id) {
                        content.atomics.push((b.id as RawNodeId, x, x + w));
                    }
                }
            }
        }
        clusters.sort_by_key(|c| c.0);
        // The spaces that end the line in byte order; an atomic inline has
        // no byte, so one may stand among them: only those visually past
        // all the other content are at the line's end (review of #2623:
        // `<i></i> </span>` hangs the space after the box, not the one
        // before it).
        let trailing = clusters.iter().rev().take_while(|c| c.3).count();
        let first = clusters.len() - trailing;
        if trailing > 0 {
            const EPS: f64 = 0.01;
            let span = |it: &mut dyn Iterator<Item = (f64, f64)>| {
                it.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), (x0, x1)| {
                    (a.min(x0), b.max(x1))
                })
            };
            let (lo, hi) = span(
                &mut clusters[..first]
                    .iter()
                    .map(|c| (c.1, c.2))
                    .chain(content.atomics.iter().map(|a| (a.1, a.2))),
            );
            let alone = lo > hi;
            let right = |c: &(usize, f64, f64, bool, bool)| c.1 >= hi - EPS;
            let left = |c: &(usize, f64, f64, bool, bool)| c.2 <= lo + EPS;
            let on_right = if alone {
                !clusters[first].4
            } else {
                clusters[first..].iter().any(right)
            };
            let hung: Vec<bool> = clusters
                .iter()
                .enumerate()
                .map(|(i, c)| i >= first && (alone || if on_right { right(c) } else { left(c) }))
                .collect();
            let gone: Vec<(f64, f64)> = clusters
                .iter()
                .zip(&hung)
                .filter(|(_, h)| **h)
                .map(|(c, _)| (c.1, c.2))
                .collect();
            if !gone.is_empty() {
                let (h0, h1) = span(&mut gone.iter().copied());
                for e in &mut content.edges {
                    let past: f64 = gone
                        .iter()
                        .filter(|c| {
                            if on_right {
                                c.1 <= e.2 + EPS
                            } else {
                                c.0 >= e.2 + e.3 - EPS
                            }
                        })
                        .map(|c| c.1 - c.0)
                        .sum();
                    e.2 += if on_right { -past } else { past };
                }
                let mut keep = hung.iter().map(|h| !h);
                clusters.retain(|_| keep.next().unwrap_or(true));
                content.hung = Some((h0, h1));
            }
        }
        content.clusters = clusters.into_iter().map(|c| (c.0, c.1, c.2)).collect();
        content
    }

    /// The pieces a box holding `parts` has on the line, left to right: the
    /// `(left, right)` stretches of it that nothing else on the line stands
    /// between. One, from the leftmost to the rightmost, on a line that is
    /// not [`Self::mixed`]. A part of no width is a piece only where there is
    /// no other.
    ///
    /// Chrome 159 draws an inline element's box, and finds a point in it,
    /// piece by piece: `abc אבג` in a padded `<b>` between Hebrew words, left
    /// to right, is a box round `abc` and one round `אבג`, the words between
    /// them outside both (#3983).
    pub(crate) fn pieces(&self, mut parts: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
        const EPS: f64 = 0.05;
        if self.mixed && parts.iter().any(|p| p.1 > p.0) {
            parts.retain(|p| p.1 > p.0);
        }
        parts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut pieces: Vec<(f64, f64)> = Vec::with_capacity(1);
        for (x0, x1) in parts {
            match pieces.last_mut() {
                Some(last) if !self.mixed || x0 <= last.1 + EPS => last.1 = last.1.max(x1),
                _ => pieces.push((x0, x1)),
            }
        }
        pieces
    }

    /// The visual extents of the clusters of bytes `start..end` on a
    /// [`Self::mixed`] line.
    pub(crate) fn cluster_extents(
        &self,
        start: usize,
        end: usize,
    ) -> impl Iterator<Item = (f64, f64)> + '_ {
        let from = self.clusters.partition_point(|c| c.0 < start);
        let to = self.clusters.partition_point(|c| c.0 < end);
        let held = self.clusters.get(from..to).unwrap_or_default();
        held.iter().map(|&(_, x0, x1)| (x0, x1))
    }

    /// The visual extent of the clusters of bytes `start..end` on this line.
    pub(crate) fn extent(&self, start: usize, end: usize) -> Option<(f64, f64)> {
        let from = self.clusters.partition_point(|c| c.0 < start);
        let to = self.clusters.partition_point(|c| c.0 < end);
        self.clusters
            .get(from..to)?
            .iter()
            .fold(None, |acc, &(_, x0, x1)| {
                Some(acc.map_or((x0, x1), |(a, b): (f64, f64)| (a.min(x0), b.max(x1))))
            })
    }
}

/// Whether the cluster at byte `start` of `inline`'s text is a collapsible
/// space or tab: one CSS removes at the end of a line ([`LineContent::of`]).
pub(crate) fn collapsible_space_at(inline: &crate::node::InlineLayout, start: usize) -> bool {
    !inline.preserves_spaces
        && matches!(
            inline.text_content.as_bytes().get(start),
            Some(b' ' | b'\t')
        )
}
