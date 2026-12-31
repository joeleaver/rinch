//! [`InlineLayout`], the cached Parley layout of an inline formatting context
//! root, and its queries about atomic inlines, line reach and painted text.

use peniko::Brush;

use super::{
    EllipsisCut, IfcTextRange, InlineBackgroundSpan, InlineDecorationSpan, InlineRelativeSpan,
    InlineVerticalAlignSpan, LayoutResult, OutOfFlowMark, RawNodeId,
};

/// Cached Parley inline layout for an IFC (Inline Formatting Context) root.
///
/// Stored on the IFC root element. Rebuilt when any inline child mutates.
pub struct InlineLayout {
    /// The Parley text layout covering all inline content: resident, or
    /// evicted once paint stops drawing the root (`crate::text_residency`).
    /// Read its glyphs only after [`crate::text_residency::ensure_shaped`].
    pub layout: crate::shaped_text::ShapedText,
    /// The concatenated text content that was laid out.
    pub text_content: String,
    /// Map from inline child RawNodeId → computed position within the layout.
    pub child_positions: Vec<(RawNodeId, LayoutResult)>,
    /// Map from IFC flat byte ranges to DOM text nodes / `<br>` elements.
    pub text_ranges: Vec<IfcTextRange>,
    /// The flat bytes of the bidi control characters an element's
    /// `unicode-bidi` put around its content (#2588), ascending: `(start,
    /// end, closing)`, `closing` for the PDF/PDI after the content. No text
    /// node owns them; a caller counting the DOM's or a model's text steps
    /// over them (`DomLayout::generated_flat_ranges`).
    pub bidi_control_ranges: Vec<(usize, usize, bool)>,
    /// The colour the root's own style gave the layout
    /// (`crate::ifc::root_text_color` at the build): what text no range
    /// covers was shaped in. See [`IfcTextRange::color`].
    pub root_color: peniko::Color,
    /// Background spans for inline elements (code, mark, etc.).
    pub background_spans: Vec<InlineBackgroundSpan>,
    /// Wavy-underline spans (`text-decoration-style: wavy`), which Parley cannot
    /// express as a style and the painter draws itself.
    pub decoration_spans: Vec<InlineDecorationSpan>,
    /// `vertical-align` spans (#724) — see [`InlineVerticalAlignSpan`].
    pub vertical_align_spans: Vec<InlineVerticalAlignSpan>,
    /// `position: relative` inline elements (#1425, #2346) — see
    /// [`InlineRelativeSpan`]. Empty unless some inline element in the IFC is
    /// relatively positioned with a non-zero offset, which every consumer
    /// checks first.
    pub relative_spans: Vec<InlineRelativeSpan>,
    /// The relative inline elements of these lines whose offset resolved to
    /// zero: kept out of [`Self::relative_spans`], so they cost paint
    /// nothing, and kept at all so that a later resolve
    /// (`RinchDocument::refresh_relative_spans`) can move them — a
    /// percentage `top` whose block's height became definite (#2457), an
    /// inset changed from `auto` (#2412).
    pub relative_spans_resting: Vec<InlineRelativeSpan>,
    /// The max_width used to build this layout (for cache invalidation).
    pub max_width: f32,
    /// The content width a paragraph that does not wrap was aligned within
    /// (#1237), `f32::INFINITY` when none was given: with `max_width`, what
    /// decides whether the paint layout must be built again. `max_width` is
    /// the box's unrounded content width and this its rounded one (#3202).
    pub align_width: f32,
    /// Whether spaces at the end of a line can be content, not collapsed
    /// away: the IFC holds text under `pre`, `pre-wrap` or `break-spaces` (any element's,
    /// #1192), or is a contenteditable root. Not `pre-line`'s, which collapses
    /// spaces and removes them at the end of a line (CSS Text 3 §4.1.3).
    /// Read by [`Self::measured_width`].
    pub preserves_spaces: bool,
    /// The flat byte ranges of `break-spaces` text, sorted and disjoint: its
    /// spaces and tabs never hang, so a line ending in them is as wide as
    /// they make it (#1043). Read by [`Self::measured_width`].
    pub break_spaces: Vec<std::ops::Range<usize>>,
    /// The width these lines ask for when an empty element hangs past the end
    /// of one, `None` when none does
    /// (`RinchDocument::edges_hang_width`, #3983). Read by
    /// [`Self::measured_width`].
    pub(crate) edges_hang_width: Option<f32>,
    /// What hanging the preserved spaces at a soft wrap cost this layout
    /// (the `ifc_hang_*` perf counters).
    pub hang: crate::ifc::HangStats,
    /// Where each positioned inline span an absolute box hangs from lies in
    /// these lines (#631), or `None` for one with no fragment in them. Empty
    /// when the lines are built; filled by
    /// `RinchDocument::measure_inline_containing_blocks`, so an answer here
    /// is about exactly these lines.
    pub(crate) span_fragments:
        std::collections::HashMap<RawNodeId, Option<crate::out_of_flow::SpanFragments>>,
    /// Where each out-of-flow box met among this content would have sat in
    /// these lines — its static position (#632, #634). In the order the walk
    /// met them. A box hoisted out of an inline element inside an anonymous
    /// box's run is met in the element and again after it; the first note is
    /// its place, and the one its `RareLayout::static_ifc_root` indexes. Empty for
    /// nearly every layout.
    pub(crate) out_of_flow: Vec<OutOfFlowMark>,
    /// Where `text-overflow: ellipsis` cuts these lines (#1100), or `None`
    /// for a layout with no line cut — nearly every one. The lines
    /// themselves are not changed: paint hides what is past each cut and
    /// draws a "…" there.
    pub ellipsis: Option<Box<EllipsisCut>>,
    /// How far lines were moved down to clear floats beside the root that
    /// they did not fit beside (`crate::ifc::Broken::float_drop`); `0` for
    /// nearly every layout. `Self::content_height` counts it.
    pub float_drop: f32,
    /// The root's `line_clamp` (#1703): past this many lines the box ends
    /// (`Self::content_height`) and the last kept line ends in "…"; the
    /// lines after it are laid out and painted as they are. `None` for
    /// nearly every layout.
    pub line_clamp: Option<usize>,
    /// The clamp's content goes on past [`Self::line_clamp`]'s last line
    /// even when it is this layout's last (#2581: a clamp counted through
    /// block children, `RareLayout::clamp_lines`), so that line ends in "…".
    pub clamp_continues: bool,
    /// The room the floats beside the root left its lines when they were
    /// broken, `None` for lines given the whole width.
    pub(crate) float_bands: Option<crate::float_wrap::FloatBands>,
    /// Where the lines' glyphs reach past the lines' own room, in CSS px
    /// `[x0, y0, x1, y1]` from the content origin, or `None` when they stay
    /// inside it — nearly every layout ([`Self::glyph_overflow_of`], #1724,
    /// #1632). Read by the damage ink and the clip proof
    /// (`paint::text::inline_ink_past_lines`).
    pub(crate) glyph_overflow: Option<[f32; 4]>,
    /// Whether these lines are also the ones another width would build, and
    /// what that question needs (`crate::ifc::WidthKeep`, #3243); `None` for
    /// a layout built again whenever a width moves, and for a measure's.
    pub(crate) width_keep: Option<crate::ifc::WidthKeep>,
    /// Where the lines reach horizontally, `[x0, x1]` in CSS px from the
    /// content origin, `None` for a layout with no lines
    /// ([`Self::lines_x_reach_of`]). Read through [`Self::lines_x_reach`].
    pub(crate) lines_x_reach: Option<[f32; 2]>,
    /// The atomic inlines that are `<img>` elements, in order: the only
    /// inline boxes a read-only selection's highlight covers (#3839; Chrome
    /// 159 paints its selection over a selected image, and over no other
    /// atomic inline, `text_query::selection_rects_for_inline`).
    pub(crate) image_boxes: Vec<RawNodeId>,
    /// Where each of [`Self::image_boxes`] stands in these lines, sorted by
    /// id: measured in one walk when a selected image first asks
    /// (`text_query::selected_image_stretch`), so lines with no selected
    /// image never are.
    pub(crate) image_rows: std::cell::OnceCell<Box<[crate::text_query::ImageRows]>>,
}

impl InlineLayout {
    /// Where each atomic inline (an `inline-block`, `inline-flex`,
    /// `inline-grid`, inline table or replaced element) stands in
    /// [`Self::text_content`]: the flat byte offset of the text after it, in
    /// order. Not an element's edge box nor a float's mark, which are no
    /// content of a line.
    pub fn atomic_inline_offsets(&self) -> impl Iterator<Item = usize> + '_ {
        self.atomic_inlines().map(|(_, at)| at)
    }

    /// Each atomic inline of [`Self::atomic_inline_offsets`] with its node id
    /// (its box's id in [`Self::layout`]), in order.
    pub fn atomic_inlines(&self) -> impl Iterator<Item = (RawNodeId, usize)> + '_ {
        // An evicted layout holds no inline box (`crate::text_residency`).
        self.layout
            .resident()
            .into_iter()
            .flat_map(|l| l.inline_boxes())
            .filter(|b| !crate::ifc::is_edge_box(b.id) && b.kind == parley::InlineBoxKind::InFlow)
            .map(|b| (b.id, b.index))
    }

    /// The height of the lines: parley's layout height, which sums the
    /// lines' heights, and the gaps left above lines moved down below a
    /// float.
    #[inline]
    pub(crate) fn content_height(&self) -> f32 {
        if let Some(line) = self.clamped_line() {
            return line.metrics().block_max_coord + self.float_drop;
        }
        self.layout.height() + self.float_drop
    }

    /// The last line [`Self::line_clamp`] keeps, when there are lines past
    /// it.
    #[inline]
    pub(crate) fn clamped_line(&self) -> Option<parley::layout::Line<'_, Brush>> {
        self.line_clamp.and_then(|n| self.last_line_of(n))
    }

    /// [`Self::clamped_line`] for a clamp of `n` lines.
    fn last_line_of(&self, n: usize) -> Option<parley::layout::Line<'_, Brush>> {
        if n == 0 || self.layout.len() < n || (self.layout.len() == n && !self.clamp_continues) {
            return None;
        }
        self.layout.get(n - 1)
    }

    /// How far the relative inline elements of these lines move what they
    /// draw, `[left, up, right, down]` in CSS px, each `<= 0` on the left and
    /// up sides and `>= 0` on the right and down ones: the sum of each
    /// direction's offsets over [`Self::relative_spans`]. Nested relative
    /// elements compose (`text_query::unmoved_point` adds every offset
    /// around a byte), so no byte is drawn moved further than this. A
    /// rectangle holding the lines as laid out, grown by it, holds them as
    /// drawn: hit testing's flow extent (#3056) and
    /// `paint::inline_box_reach` read it.
    pub fn relative_reach(&self) -> [f64; 4] {
        let mut d = [0.0f64; 4];
        for span in &self.relative_spans {
            let (dx, dy) = (span.dx as f64, span.dy as f64);
            d[0] += dx.min(0.0);
            d[1] += dy.min(0.0);
            d[2] += dx.max(0.0);
            d[3] += dy.max(0.0);
        }
        d
    }

    /// Where the lines reach horizontally, `[x0, x1]` in CSS px from the
    /// content origin: the union of every line's line box
    /// (`inline_min_coord..inline_max_coord`) and its content, from where it
    /// is placed (`offset`) to `advance` past that. A line can start left of
    /// the origin (a negative `text-indent`, an rtl line wider than its box)
    /// and end past the layout's `width()`, which measures advances, not
    /// placement. Hit testing's flow extent reads it (#2956), so the prune
    /// reaches every point a line's text can be hit at. `None` when there
    /// are no lines.
    pub fn lines_x_reach(&self) -> Option<[f32; 2]> {
        self.lines_x_reach
    }

    /// [`Self::lines_x_reach`] measured over `layout`, once when the lines
    /// are built. The line box counts for a justified line, whose clusters
    /// are spread past `advance` (which leaves the justification out); an
    /// unbounded line box (lines broken in infinite room) is left out, its
    /// content alone counting.
    pub(crate) fn lines_x_reach_of(layout: &parley::layout::Layout<Brush>) -> Option<[f32; 2]> {
        let mut reach: Option<[f32; 2]> = None;
        for line in layout.lines() {
            let m = line.metrics();
            let start = m.inline_min_coord + m.offset;
            let (mut x0, mut x1) = (start, start + m.advance);
            if m.inline_min_coord.is_finite() && m.inline_max_coord.is_finite() {
                x0 = x0.min(m.inline_min_coord);
                x1 = x1.max(m.inline_max_coord);
            }
            reach = Some(reach.map_or([x0, x1], |[a0, a1]| [a0.min(x0), a1.max(x1)]));
        }
        reach
    }

    /// Where `layout`'s glyphs reach, in CSS px `[x0, y0, x1, y1]` from the
    /// content origin, when that is past the room the lines were given: each
    /// line's content (not its line box) from where it is placed to where it ends ([`parley`]'s
    /// `offset` and `advance` — a `nowrap` line or an unbreakable word wider
    /// than its box overflows it, #1632), and from the top to the bottom of
    /// its content area (the fonts' ascent and descent, which leave a line
    /// box whose `line-height` is less than their sum, #1724). The room is
    /// `[0, width] x [0, layout height]`, where `width` is the width the
    /// lines were broken or aligned within (`max_width`, `align_width`), or
    /// the layout's own when neither is finite. `None` when every line stays
    /// inside it, so the paint prune's fast path stays one compare.
    ///
    /// Measured from the font metrics, not the glyph outlines: a diacritic
    /// taller than the font's ascent, an italic's overhang and faux bold's
    /// thickening are not counted.
    pub(crate) fn glyph_overflow_of(
        layout: &parley::layout::Layout<Brush>,
        max_width: f32,
        align_width: f32,
    ) -> Option<[f32; 4]> {
        let room = if max_width.is_finite() && align_width.is_finite() {
            max_width.min(align_width)
        } else if max_width.is_finite() {
            max_width
        } else if align_width.is_finite() {
            align_width
        } else {
            layout.width()
        };
        Self::glyph_overflow_within(Self::glyph_reach_of(layout), room, layout.height())
    }

    /// Where `layout`'s glyphs reach, `[x0, y0, x1, y1]`, whatever the room:
    /// what [`Self::glyph_overflow_of`] compares with it. `None` for a
    /// layout with no lines.
    pub(crate) fn glyph_reach_of(layout: &parley::layout::Layout<Brush>) -> Option<[f32; 4]> {
        let mut reach: Option<[f32; 4]> = None;
        // An inline element's negative margin is a box of negative width: the
        // text after it starts before where the line does, or what is before
        // it ends past where the line ends.
        let steps_back = layout.inline_boxes().any(|b| b.width < 0.0);
        for line in layout.lines() {
            let m = line.metrics();
            let start = m.inline_min_coord + m.offset;
            // The content only: a line box holds no ink of its own.
            let mut r = [
                start,
                m.content_block_min_coord,
                start + m.advance,
                m.content_block_max_coord,
            ];
            if steps_back {
                for item in line.items() {
                    if let parley::layout::PositionedLayoutItem::GlyphRun(run) = item {
                        r[0] = r[0].min(run.offset());
                        r[2] = r[2].max(run.offset() + run.advance());
                    }
                }
            }
            reach = Some(reach.map_or(r, |a| {
                [
                    a[0].min(r[0]),
                    a[1].min(r[1]),
                    a[2].max(r[2]),
                    a[3].max(r[3]),
                ]
            }));
        }
        reach
    }

    /// `reach` ([`Self::glyph_reach_of`]) when it is past `[0, room] x [0,
    /// height]`, else `None`.
    pub(crate) fn glyph_overflow_within(
        reach: Option<[f32; 4]>,
        room: f32,
        height: f32,
    ) -> Option<[f32; 4]> {
        reach.filter(|r| r[0] < 0.0 || r[1] < 0.0 || r[2] > room || r[3] > height)
    }

    /// The width of what paint draws of the lines, for the clip proof: the
    /// layout's width, or no wider than the box for lines cut by
    /// `text-overflow: ellipsis` (#1100), whose glyphs past the box are not
    /// drawn.
    #[inline]
    pub(crate) fn painted_width(&self) -> f32 {
        let w = self.layout.width();
        if self.ellipsis.is_some() {
            w.min(self.max_width)
        } else {
            w
        }
    }

    /// The text paint draws on each line — what the line holds (less a
    /// forced break's newline) less what `text-overflow: ellipsis` hides,
    /// with a "…" where it cuts; `None` when no line is cut. For tests.
    #[doc(hidden)]
    pub fn painted_lines(&self) -> Option<Vec<String>> {
        let cut = self.ellipsis.as_ref()?;
        let hidden = |b: usize| {
            let i = cut.hidden.partition_point(|r| r.end <= b);
            cut.hidden.get(i).is_some_and(|r| r.start <= b)
        };
        let mut lines = Vec::new();
        for (index, line) in self.layout.lines().enumerate() {
            let range = line.text_range();
            let mut s: String = self
                .text_content
                .get(range.clone())
                .unwrap_or("")
                .char_indices()
                .filter(|&(i, c)| c != '\n' && !hidden(range.start + i))
                .map(|(_, c)| c)
                .collect();
            if cut.marks.iter().any(|m| m.line == index) {
                s.push('\u{2026}');
            }
            lines.push(s);
        }
        Some(lines)
    }

    /// [`Self::painted_lines`] joined by `\n`. For tests.
    #[doc(hidden)]
    pub fn painted_text(&self) -> Option<String> {
        Some(self.painted_lines()?.join("\n"))
    }
}

impl std::fmt::Debug for InlineLayout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InlineLayout")
            .field("text_len", &self.text_content.len())
            .field("child_positions", &self.child_positions.len())
            .finish()
    }
}
