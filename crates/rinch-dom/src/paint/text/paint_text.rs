//! [`PaintText`]: a text's lines collected once for every pass that draws them,
//! with the per-element fill, stroke and weight-synthesis styles the passes read.

use peniko::Brush;
use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::Affine;

use super::draw::draw_text;
use super::mask::{TextMask, ellipsis_line_limits, limit_for_line, shown_clusters};
use super::passes::TextPass;
use super::range_element;
use crate::computed_style::TextPaintValue;
use crate::node::{Node, NodeTree};
use crate::paint::painter::Painter;

/// Render a Parley text layout using a Painter.
///
/// `scale` scales glyph positions and font sizes from logical to physical pixels
/// so text rasterizes crisply on HiDPI displays. Pass 1.0 for no scaling.
///
/// `mask` drops the glyphs of hidden elements, and their share of the
/// underline and line-through, while every shown glyph keeps the position it
/// was laid out at (#829).
///
/// `color` overrides the brush baked into the layout for the **glyphs**; a
/// decoration keeps its own brush, which is `text-decoration-color` and not
/// `color`. A text leaf passes its parent's **current** computed
/// colour (#904): its cached layout is rebuilt only by a layout compute, so a
/// colour-only change — a hover, a transition frame — is applied here rather
/// than by re-shaping.
///
/// `valign` is the IFC whose relative inline elements (#1425) move this
/// text's glyphs; `None` — the common case, including every render with no
/// `InlineLayout` in scope — moves nothing. A `vertical-align` (#724) is
/// parley's: the glyph runs' baselines carry it (#1357).
#[allow(clippy::too_many_arguments)]
pub(super) fn render_text(
    painter: &mut dyn Painter,
    text: &PaintText<'_>,
    x: f64,
    y: f64,
    css_transform: Affine,
    scale: f64,
    mask: Option<&TextMask>,
    color: Option<AlphaColor<Srgb>>,
    valign: Option<&crate::node::InlineLayout>,
) {
    let transform = css_transform * Affine::translate((x, y));
    let color_brush = color.map(Brush::Solid);
    draw_text(
        painter,
        text,
        transform,
        scale,
        mask,
        color_brush.as_ref(),
        None,
        valign,
        None,
        TextPass::Main,
    );
}

/// A text layout as a paint walks it: each line's positioned items and their
/// glyphs, collected once per line and shared by every pass that draws the
/// line (#1066).
///
/// Parley's own walk is quadratic in the glyph runs of a parley `Run`:
/// `Line::items` re-walks the run's clusters from its start for every glyph
/// run it yields, and so does `GlyphRun::glyphs`. A paragraph's spans of one
/// font are one `Run` per line, split into glyph runs by style, so a line of
/// many styled spans cost glyphs × glyph runs per walk — and an IFC paint
/// walks it once per pass: every `text-shadow` list a span casts of its own
/// (#1048), every text fragment (#1060), every blurred mask's key and
/// rasterisation. Here each glyph run's glyphs are sliced out of one walk of
/// its run's clusters, split by style index exactly as `GlyphRunIter` splits
/// them.
///
/// What is kept is bounded by what the passes need to share (review of #1700:
/// keeping every line copied a 8000-line `<pre>`'s glyphs, 12 MB, on every
/// paint). A line is kept only when a **masked** pass of a [`Self::share`]d
/// text draws it — a span's own list, a fragment: the passes that are many —
/// and an unmasked pass reuses a kept line or walks the line into one reused
/// buffer. A text drawn by a fixed number of unmasked passes ([`Self::new`])
/// keeps nothing, and pays the walk per pass as before.
pub(in crate::paint) struct PaintText<'a> {
    layout: &'a parley::layout::Layout<Brush>,
    shared: std::cell::Cell<bool>,
    /// The lines kept, by index.
    kept: std::cell::RefCell<std::collections::HashMap<usize, PaintLine<'a>>>,
    /// The line an unkept walk is collected into, reused line after line.
    scratch: std::cell::RefCell<Option<PaintLine<'a>>>,
    /// One parley run's glyphs, reused by every collection.
    run_glyphs: std::cell::RefCell<Vec<(u16, parley::layout::Glyph)>>,
    glyph_count: std::cell::OnceCell<usize>,
    /// [`ellipsis_line_limits`]: a line's glyphs past its cut are not
    /// collected.
    limits: Vec<(usize, f32)>,
    /// Where `font-synthesis-weight: none` keeps a faux-bold run regular
    /// (#2296); `None`, the common case, synthesises everywhere.
    pub(super) weight_synthesis_off: Option<WeightSynthesisOff>,
    /// Where the text is filled in another colour or outlined (#2719);
    /// `None`, the common case, draws every glyph in its brush alone.
    pub(super) effects: Option<TextEffects>,
    /// How far each line is drawn below where the layout puts it, by line
    /// index, in layout units: a text control's device-scale lines put on
    /// its 1x ones (#3800, `form_control::DeviceLines`). `None`, the common
    /// case, draws every line where it is.
    line_dy: Option<&'a [f64]>,
}

/// How each stretch of a text is filled and outlined (#2719): its element's
/// `-webkit-text-fill-color`, `-webkit-text-stroke` and `paint-order`
/// ([`TextPaintValue`]). Like a recolour
/// ([`LiveColours`](super::live_colours::LiveColours)) it is per element and
/// does not reach Parley, so text that differs only in it shares a glyph run,
/// and the run is split glyph by glyph.
///
/// Every pass over the text reads it ([`PaintText::set_effects`]): the main
/// pass fills and strokes in the element's colours; a `text-shadow` pass, and
/// the mask a `background-clip: text` background is cut by, draw the stroke
/// in the pass's own colour as well as the fill, as Chrome casts a stroked
/// glyph's shadow and clips a background to the stroked glyph.
pub(in crate::paint) struct TextEffects {
    /// The distinct styles; `styles[0]` is [`TextPaintValue::PLAIN`].
    pub(super) styles: Vec<TextPaintValue>,
    /// `(flat_start, flat_end, style)` per text range.
    ranges: Vec<(usize, usize, u16)>,
    /// Bytes no range covers (the "…" of an ellipsis cut): the root's.
    default: u16,
}

impl TextEffects {
    /// One element's text, all of it one way: `None` for plain text.
    pub(in crate::paint) fn uniform(paint: TextPaintValue) -> Option<Self> {
        (!paint.is_plain()).then(|| Self {
            styles: vec![TextPaintValue::PLAIN, paint],
            ranges: Vec::new(),
            default: 1,
        })
    }

    /// An IFC's text, per element. `None` when all of it is plain, which is
    /// always the answer, with no walk, until some element has computed one
    /// ([`PaintFeatures::text_paint_effects`](crate::PaintFeatures::text_paint_effects)).
    pub(in crate::paint) fn for_ifc(
        tree: &NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root: &Node,
    ) -> Option<Self> {
        if !tree.paint_features.text_paint_effects {
            return None;
        }
        let mut styles = vec![TextPaintValue::PLAIN];
        let mut index = |p: TextPaintValue| -> u16 {
            if p.is_plain() {
                return 0;
            }
            match styles.iter().position(|s| *s == p) {
                Some(i) => i as u16,
                None => {
                    styles.push(p);
                    (styles.len() - 1) as u16
                }
            }
        };
        let default = index(root.computed_style.text_paint);
        let ranges: Vec<(usize, usize, u16)> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let i =
                    range_element(tree, r).map_or(default, |e| index(e.computed_style.text_paint));
                (r.flat_start, r.flat_end, i)
            })
            .collect();
        (styles.len() > 1).then_some(Self {
            styles,
            ranges,
            default,
        })
    }

    /// How far any of the text's strokes reaches past its glyphs' outlines,
    /// in CSS px: a mitred corner's tip, at Skia's limit of 4, is up to
    /// twice the stroke's width out (`paint::text_stroke_reach`).
    pub(in crate::paint) fn stroke_reach(&self) -> f32 {
        self.styles
            .iter()
            .map(|s| 2.0 * s.stroke_width)
            .fold(0.0, f32::max)
    }

    /// Whether any of the text is stroked under its fill (`paint-order:
    /// stroke`).
    pub(in crate::paint) fn strokes_first(&self) -> bool {
        self.styles.iter().any(|s| s.stroke_first && s.strokes())
    }

    /// The style of the cluster starting at layout byte `byte`.
    pub(super) fn at(&self, byte: usize) -> u16 {
        let i = self.ranges.partition_point(|&(_, e, _)| e <= byte);
        match self.ranges.get(i) {
            Some(&(s, _, style)) if s <= byte => style,
            _ => self.default,
        }
    }
}

/// Which of a text's bytes are under `font-synthesis-weight: none` (#2296):
/// a run Parley would embolden is drawn from its face as it is there. The
/// property is per element and does not reach Parley, so text that differs
/// only in it shares a glyph run, and the run is split glyph by glyph (as a
/// recolour is, [`LiveColours`](super::live_colours::LiveColours)).
pub(in crate::paint) struct WeightSynthesisOff {
    /// `(flat_start, flat_end, off)` per text range.
    ranges: Vec<(usize, usize, bool)>,
    /// Bytes no range covers (the "…" of an ellipsis cut): the root's.
    default_off: bool,
}

impl WeightSynthesisOff {
    /// One element's text, all of it one way: `None` where it synthesises.
    pub(in crate::paint) fn uniform(synthesise: bool) -> Option<Self> {
        (!synthesise).then(|| Self {
            ranges: Vec::new(),
            default_off: true,
        })
    }

    /// An IFC's text, per element. `None` when every byte synthesises, which
    /// is always the answer, with no walk, until some element has computed
    /// `none` ([`PaintFeatures::font_synthesis_weight_off`](crate::PaintFeatures::font_synthesis_weight_off)).
    pub(in crate::paint) fn for_ifc(
        tree: &NodeTree,
        inline_layout: &crate::node::InlineLayout,
        root: &Node,
    ) -> Option<Self> {
        if !tree.paint_features.font_synthesis_weight_off {
            return None;
        }
        let default_off = !root.computed_style.font_synthesis_weight;
        let ranges: Vec<(usize, usize, bool)> = inline_layout
            .text_ranges
            .iter()
            .filter(|r| !r.is_br)
            .map(|r| {
                let off = range_element(tree, r)
                    .map_or(default_off, |e| !e.computed_style.font_synthesis_weight);
                (r.flat_start, r.flat_end, off)
            })
            .collect();
        (default_off || ranges.iter().any(|r| r.2)).then_some(Self {
            ranges,
            default_off,
        })
    }

    pub(super) fn off_at(&self, byte: usize) -> bool {
        self.ranges
            .iter()
            .find(|&&(s, e, _)| s <= byte && byte < e)
            .map_or(self.default_off, |r| r.2)
    }
}

/// One line of a [`PaintText`].
pub(in crate::paint) struct PaintLine<'a> {
    /// The line's index in the layout.
    pub(in crate::paint) index: usize,
    pub(in crate::paint) line: parley::layout::Line<'a, Brush>,
    /// The line's items in Parley's order, each glyph run with the range of
    /// its glyphs in `glyphs`.
    pub(in crate::paint) items: Vec<(
        parley::layout::PositionedLayoutItem<'a, Brush>,
        std::ops::Range<usize>,
    )>,
    glyphs: Vec<parley::layout::Glyph>,
    /// The ellipsis limit [`Self::collect`] stopped at.
    limit: Option<f32>,
    /// [`Self::glyph_bytes`], built the first time a pass asks for it.
    bytes: std::cell::OnceCell<Vec<usize>>,
}

impl<'a> PaintLine<'a> {
    /// A line not collected yet ([`Self::collect`]).
    fn empty(index: usize, line: parley::layout::Line<'a, Brush>) -> Self {
        Self {
            index,
            line,
            items: Vec::new(),
            glyphs: super::reuse::take(&super::reuse::LINE_GLYPHS),
            limit: None,
            bytes: std::cell::OnceCell::new(),
        }
    }

    /// The line's glyph runs, in order, each with its glyphs and their range
    /// in [`Self::glyph_bytes`].
    pub(in crate::paint) fn glyph_runs_at(
        &self,
    ) -> impl Iterator<
        Item = (
            &parley::layout::GlyphRun<'a, Brush>,
            &[parley::layout::Glyph],
            std::ops::Range<usize>,
        ),
    > + '_ {
        self.items.iter().filter_map(|(item, range)| match item {
            parley::layout::PositionedLayoutItem::GlyphRun(run) => {
                Some((run, &self.glyphs[range.clone()], range.clone()))
            }
            parley::layout::PositionedLayoutItem::InlineBox(_) => None,
        })
    }

    /// The layout byte each collected glyph's cluster starts at, in the
    /// glyphs' order: what a mask, a `vertical-align` span or a live colour
    /// is looked up by, a glyph carrying no byte of its own. One walk of the
    /// line's clusters, the first time a pass asks, shared by every pass over
    /// a kept line: a paint of 200 spans each casting its own `text-shadow`
    /// is 200 masked passes, and parley 0.12's cluster walk (a
    /// `Cluster::glyphs` iterator per grapheme) per pass was half its cost.
    pub(in crate::paint) fn glyph_bytes(&self) -> &[usize] {
        self.bytes.get_or_init(|| {
            let mut out = Vec::with_capacity(self.glyphs.len());
            // The parley run the last glyph run came from, its glyphs' bytes,
            // and where its next glyph run starts in them.
            let mut key = None;
            let mut run_bytes: Vec<usize> = Vec::new();
            let mut next = 0;
            for (item, range) in &self.items {
                let parley::layout::PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                    continue;
                };
                let run = glyph_run.run();
                let k = (run.index(), run.cluster_range().start);
                if key != Some(k) {
                    key = Some(k);
                    next = 0;
                    run_bytes.clear();
                    for cluster in shown_clusters(run, self.limit) {
                        let byte = cluster.text_range().start;
                        run_bytes.extend(cluster.glyphs().map(|_| byte));
                    }
                }
                // The run's glyphs in visual order, as `collect` took them;
                // a glyph past the walk (none should be) takes the run's
                // last byte.
                let last = run_bytes.last().copied().unwrap_or(run.text_range().start);
                out.extend((next..next + range.len()).map(|i| *run_bytes.get(i).unwrap_or(&last)));
                next += range.len();
            }
            out
        })
    }

    /// The line's glyph runs, in order, each with its glyphs.
    pub(in crate::paint) fn glyph_runs(
        &self,
    ) -> impl Iterator<
        Item = (
            &parley::layout::GlyphRun<'a, Brush>,
            &[parley::layout::Glyph],
        ),
    > + '_ {
        self.items.iter().filter_map(|(item, range)| match item {
            parley::layout::PositionedLayoutItem::GlyphRun(run) => {
                Some((run, &self.glyphs[range.clone()]))
            }
            parley::layout::PositionedLayoutItem::InlineBox(_) => None,
        })
    }

    /// Collect `line`'s items and glyphs into `self`, reusing its buffers.
    fn collect(
        &mut self,
        index: usize,
        line: parley::layout::Line<'a, Brush>,
        run_glyphs: &mut Vec<(u16, parley::layout::Glyph)>,
        limit: Option<f32>,
    ) {
        LINE_WALKS.with(|w| w.set(w.get() + 1));
        self.index = index;
        let reference = REFERENCE_GLYPHS.with(std::cell::Cell::get);
        self.line = line;
        self.items.clear();
        self.glyphs.clear();
        self.limit = limit;
        self.bytes = std::cell::OnceCell::new();
        // The parley run the last glyph run came from, and where its next
        // glyph run starts in `run_glyphs`.
        let mut key = None;
        let mut next = 0;
        for item in self.line.items() {
            let start = self.glyphs.len();
            if let parley::layout::PositionedLayoutItem::GlyphRun(glyph_run) = &item {
                if reference {
                    self.glyphs.extend(glyph_run.glyphs());
                } else if limit.is_none() {
                    // parley 0.12's `GlyphRun::glyphs` walks only the glyph
                    // run's own clusters (0.11.1's walked its run from the
                    // start, which made a line of many glyph runs quadratic,
                    // #1066), and walking the run cluster by cluster is now
                    // the dearer way: a `Cluster::glyphs` iterator per
                    // grapheme tripled a text page's paint. A line an
                    // ellipsis cuts still takes the walk below, which stops
                    // at the cut.
                    let before = self.glyphs.len();
                    self.glyphs.extend(glyph_run.glyphs());
                    let n = (self.glyphs.len() - before) as u64;
                    GLYPHS_COLLECTED.with(|g| g.set(g.get() + n));
                } else {
                    let run = glyph_run.run();
                    let k = (run.index(), run.cluster_range().start);
                    if key != Some(k) {
                        key = Some(k);
                        next = 0;
                        run_glyphs.clear();
                        // parley 0.12 keeps a style index per cluster, not per glyph:
                        // every glyph of a cluster has the cluster's style.
                        run_glyphs.extend(shown_clusters(run, limit).flat_map(|c| {
                            let style = c.style_index();
                            c.glyphs().map(move |g| (style, g))
                        }));
                        GLYPHS_COLLECTED.with(|g| g.set(g.get() + run_glyphs.len() as u64));
                    }
                    let rest = run_glyphs.get(next..).unwrap_or(&[]);
                    let count = rest.first().map_or(0, |&(first, _)| {
                        rest.iter()
                            .take_while(|&&(style, _)| style == first)
                            .count()
                    });
                    self.glyphs.extend(rest[..count].iter().map(|&(_, g)| g));
                    next += count;
                }
            }
            let end = self.glyphs.len();
            self.items.push((item, start..end));
        }
    }
}

/// The glyph buffer goes back to the thread's pool for the next text's line
/// (#3316).
impl Drop for PaintLine<'_> {
    fn drop(&mut self) {
        super::reuse::give(&super::reuse::LINE_GLYPHS, std::mem::take(&mut self.glyphs));
    }
}

thread_local! {
    /// How many times paint collected a line's items ([`PaintLine::collect`]).
    static LINE_WALKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// How many glyphs paint collected out of its runs ([`PaintLine::collect`]).
    static GLYPHS_COLLECTED: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Collect each glyph run's glyphs with Parley's own `GlyphRun::glyphs`
    /// rather than slicing one walk of the run (#1066). For the oracle test.
    static REFERENCE_GLYPHS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// How many times paint has walked a line's positioned items on this thread
/// since the last call, which it resets. For tests (#1066).
#[doc(hidden)]
pub fn take_text_line_walks() -> u64 {
    LINE_WALKS.with(|w| w.replace(0))
}

/// How many glyphs paint has collected out of parley runs on this thread
/// since the last call, which it resets. A line an ellipsis cut ends is
/// collected only up to its cut (#1100). For tests.
#[doc(hidden)]
pub fn take_text_glyphs_collected() -> u64 {
    GLYPHS_COLLECTED.with(|g| g.replace(0))
}

/// Collect glyph runs' glyphs through Parley's own `GlyphRun::glyphs`, the
/// walk used before #1066, on this thread until set back. Returns the
/// previous setting. For the pixel oracle.
#[doc(hidden)]
pub fn set_reference_text_walk(on: bool) -> bool {
    REFERENCE_GLYPHS.with(|r| r.replace(on))
}

impl<'a> PaintText<'a> {
    /// A text drawn by a fixed number of unmasked passes: nothing is kept.
    pub(in crate::paint) fn new(layout: &'a parley::layout::Layout<Brush>) -> Self {
        Self {
            layout,
            shared: std::cell::Cell::new(false),
            kept: Default::default(),
            scratch: Default::default(),
            run_glyphs: Default::default(),
            glyph_count: Default::default(),
            limits: Vec::new(),
            weight_synthesis_off: None,
            effects: None,
            line_dy: None,
        }
    }

    /// Draw line `i` `dys[i]` layout units below where the layout puts it
    /// (a line past the end of `dys` stays where it is).
    pub(in crate::paint) fn set_line_dy(&mut self, dys: Option<&'a [f64]>) {
        self.line_dy = dys;
    }

    /// How far line `index` is drawn below where the layout puts it, in
    /// layout units ([`Self::set_line_dy`]).
    pub(in crate::paint) fn line_dy(&self, index: usize) -> f64 {
        self.line_dy
            .and_then(|d| d.get(index))
            .copied()
            .unwrap_or(0.0)
    }

    /// Fill and outline the text as `effects` says (#2719).
    pub(in crate::paint) fn set_effects(&mut self, effects: Option<TextEffects>) {
        self.effects = effects;
    }

    /// Keep faux-bold runs regular where `off` says (`font-synthesis-weight:
    /// none`, #2296).
    pub(in crate::paint) fn set_weight_synthesis_off(&mut self, off: Option<WeightSynthesisOff>) {
        self.weight_synthesis_off = off;
    }

    /// An IFC's text: a line an ellipsis cut ends is walked only up to its
    /// cut (#1100).
    pub(in crate::paint) fn of_ifc(inline_layout: &'a crate::node::InlineLayout) -> Self {
        let mut text = Self::new(&inline_layout.layout);
        text.limits = ellipsis_line_limits(inline_layout);
        text
    }

    /// Mark the text as drawn by a pass per span list or per fragment: from
    /// now on, the lines a masked pass draws are kept for the passes after it.
    pub(in crate::paint) fn share(&self) {
        self.shared.set(true);
    }

    /// The layout itself.
    pub(in crate::paint) fn layout(&self) -> &'a parley::layout::Layout<Brush> {
        self.layout
    }

    /// Call `f` with each line `mask` may show ([`TextMask::may_show`]), in
    /// order.
    pub(in crate::paint) fn for_each_line(
        &self,
        mask: Option<&TextMask>,
        mut f: impl FnMut(&PaintLine<'a>),
    ) {
        let shared = self.shared.get();
        let keep = shared && mask.is_some();
        for (index, line) in self.layout.lines().enumerate() {
            if mask.is_some_and(|m| !m.may_show(line.text_range())) {
                continue;
            }
            if keep || (shared && self.kept.borrow().contains_key(&index)) {
                if !self.kept.borrow().contains_key(&index) {
                    let mut collected = PaintLine::empty(index, line.clone());
                    collected.collect(
                        index,
                        line,
                        &mut self.run_glyphs.borrow_mut(),
                        limit_for_line(&self.limits, index),
                    );
                    self.kept.borrow_mut().insert(index, collected);
                }
                f(&self.kept.borrow()[&index]);
            } else {
                let mut scratch = self.scratch.borrow_mut();
                let scratch = scratch.get_or_insert_with(|| PaintLine::empty(index, line.clone()));
                scratch.collect(
                    index,
                    line,
                    &mut self.run_glyphs.borrow_mut(),
                    limit_for_line(&self.limits, index),
                );
                f(scratch);
            }
        }
    }

    /// How many glyphs the whole text draws, counted once.
    pub(in crate::paint) fn glyph_count(&self) -> usize {
        *self.glyph_count.get_or_init(|| {
            let mut n = 0;
            self.for_each_line(None, |line| {
                n += line.glyph_runs().map(|(_, g)| g.len()).sum::<usize>();
            });
            n
        })
    }
}
