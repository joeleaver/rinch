//! `position: relative` inline elements, painted in their own entry of the
//! stacking sequence rather than with their IFC root's content (#2819).

// What `layered_span_extent` measures with: only the offscreen raster
// (`filter-raster`) asks for it.
#[cfg(feature = "filter-raster")]
use peniko::kurbo::Rect;

#[cfg(feature = "filter-raster")]
use super::backgrounds::FragmentLines;
#[cfg(feature = "filter-raster")]
use super::ink_reach::{inline_ink_past_lines, line_reach, lines_of_span};
use crate::node::{Node, NodeTree, RawNodeId};

/// Whether `node` is an inline element painted in its **own** entry of a
/// stacking sequence rather than with its IFC root's in-flow content (#2819):
/// a flowed (boxless) `display: inline` element with `position: relative`,
/// or a static one that is a stacking context (#2869: a `filter`, an
/// `opacity`, a mask, `ifc::is_static_inline_layer`), which its
/// entry draws as one group, its filter applied to all its fragments at once.
///
/// CSS 2.1 Appendix E paints a positioned inline element at step 8 (or at its
/// `z-index`), in tree order with the other positioned boxes, its background,
/// border, text and decorations with it. Such an element is already an entry
/// of the sequence ([`crate::stacking::paints_at_stacking_root`]); paint draws
/// its runs there (`InlineScope::Span`) and the root skips them
/// (`InlineScope::Root`). Its byte range is the `InlineRelativeSpan` the IFC
/// walk records for it, moving or resting, which a change of `position`
/// rebuilds (`same_relative_offset_inputs`).
///
/// Not a `sticky` inline, which the walk records no range for: it is still
/// drawn with the root's runs (a known difference, #2819). A static
/// stacking-context span's range is recorded with the relative ones, at a
/// zero offset (`InlineLayout::relative_spans_resting`); a change of whether
/// it is one rebuilds the lines (`same_relative_offset_inputs`), and so does
/// an `opacity` tick that makes it one (`settle_ticked_text`).
pub fn paints_in_own_entry(node: &Node) -> bool {
    node.is_flowed_inline_element()
        && (node.box_position() == crate::computed_style::PositionValue::Relative
            || crate::ifc::is_static_inline_layer(&node.computed_style))
}

/// Whether `node` is an atomic inline (an `inline-block`, an image, a form
/// control) painted in its **own** entry of a stacking sequence rather than
/// with its line (#3956): a `position: relative` one. It is a positioned box
/// (CSS 2.1 Appendix E step 8, or its `z-index`), and its offset can take it
/// anywhere: over a later block's background, or out of its paragraph's ink,
/// where the paragraph's own paint is not asked for it. `paint_sequence_entry`
/// draws it and `paint_inline_layout` leaves it out; in a snapshot that has
/// no sequence to draw it, its line does (`layered_entry_is_painted`).
///
/// Not a static one that is a stacking context (an `opacity`, a `transform`)
/// nor a `sticky` one: their line draws them.
pub(crate) fn atomic_paints_in_own_entry(tree: &NodeTree, node: &Node) -> bool {
    node.display_mode.is_atomic_inline()
        && node.box_position() == crate::computed_style::PositionValue::Relative
        && crate::paint::layered_entry_is_painted(tree, node)
}

/// What layered span `span` draws (#2869), in device px relative to its IFC
/// root's content origin, or `None` when it is none of the IFC's: the boxes
/// of the lines its bytes are on, as wide as each line reaches, moved by the
/// relative offset it is drawn at, with what the root draws past its lines
/// ([`inline_ink_past_lines`]: backgrounds' padding and borders, overflowing
/// glyphs) and a margin of `margin` CSS px all round for what is measured by
/// neither (a glyph's outline past its font's ascent, a text shadow). An
/// atomic inline in it that is drawn off its line, at its own offset
/// (#3956), counts with all its subtree paints there.
///
/// What a filter on the span is drawn through: its offscreen raster covers
/// this, grown by the filter's reach.
#[cfg(feature = "filter-raster")]
pub(crate) fn layered_span_extent(
    tree: &NodeTree,
    inline_layout: &crate::node::InlineLayout,
    span: RawNodeId,
    margin: f64,
    scale: f64,
    outlines: bool,
) -> Option<Rect> {
    let s = inline_layout
        .relative_spans
        .iter()
        .chain(&inline_layout.relative_spans_resting)
        .find(|s| s.owner == span)?;
    let layout = &inline_layout.layout;
    let ranges: Vec<std::ops::Range<usize>> = FragmentLines::of_lines(inline_layout, 0..0).ranges;
    let (dx, dy) = inline_layout.relative_offset_at(s.start);
    let (dx, dy) = (dx as f64, dy as f64);
    let mut ink: Option<Rect> = None;
    for line in lines_of_span(&ranges, s.start, s.end, true).filter_map(|i| layout.get(i)) {
        let m = line.metrics();
        let top = m.block_min_coord.min(m.content_block_min_coord) as f64;
        let bottom = m.block_max_coord.max(m.content_block_max_coord) as f64;
        let (x0, x1) = line_reach(m);
        let r = Rect::new(
            (x0 + dx) * scale,
            (top + dy) * scale,
            (x1 + dx) * scale,
            (bottom + dy) * scale,
        );
        ink = Some(ink.map_or(r, |i| i.union(r)));
    }
    let ink = ink?;
    let ink = match inline_ink_past_lines(|id| tree.get(id), inline_layout, scale, outlines) {
        Some(past) => ink.union(past),
        None => ink,
    };
    let m = margin * scale;
    Some(
        moved_boxes(tree, inline_layout, span, (dx, dy), scale)
            .fold(ink.inflate(m, m), |i, b| i.union(b)),
    )
}

/// What each atomic inline inside `span` that is not drawn at `lines`, the
/// offset the span's lines are, paints: its subtree, in device px relative to
/// the IFC root's content origin, as its `layout` is.
#[cfg(feature = "filter-raster")]
fn moved_boxes(
    tree: &NodeTree,
    inline_layout: &crate::node::InlineLayout,
    span: RawNodeId,
    lines: (f64, f64),
    scale: f64,
) -> impl Iterator<Item = Rect> {
    let inside = move |id: RawNodeId| {
        std::iter::successors(tree.get_live(id), |n| {
            n.parent.and_then(|p| tree.get_live(p))
        })
        .skip(1)
        .take_while(|n| n.is_flowed_inline_element())
        .any(|n| n.id == span)
    };
    inline_layout
        .child_positions
        .iter()
        .filter_map(|&(id, _)| tree.get_live(id))
        .filter(move |n| {
            let (dx, dy) = inline_layout.inline_box_relative_offset(n.id, |id| tree.get(id));
            n.display_mode.is_atomic_inline() && (dx as f64, dy as f64) != lines && inside(n.id)
        })
        .map(move |n| {
            let (x, y) = (n.layout.x as f64 * scale, n.layout.y as f64 * scale);
            let (w, h) = (n.layout.width as f64, n.layout.height as f64);
            let own = Rect::new(x, y, x + w * scale, y + h * scale);
            crate::paint::layer_bounds::unbudgeted_subtree_bounds(tree, n.id, scale, x, y)
                .map_or(own, |r| r.union(own))
        })
}

/// The inline elements of one IFC that [`paints_in_own_entry`] (#2819), each
/// with its byte range, sorted by node id.
pub(crate) struct LayeredSpans {
    spans: Vec<(RawNodeId, usize, usize)>,
}

impl LayeredSpans {
    /// `None` — the common case, one emptiness check — when the IFC holds no
    /// relative inline element.
    pub(crate) fn of(tree: &NodeTree, inline_layout: &crate::node::InlineLayout) -> Option<Self> {
        if inline_layout.relative_spans.is_empty()
            && inline_layout.relative_spans_resting.is_empty()
        {
            return None;
        }
        let mut spans: Vec<(RawNodeId, usize, usize)> = inline_layout
            .relative_spans
            .iter()
            .chain(&inline_layout.relative_spans_resting)
            .filter(|s| {
                tree.get_live(s.owner).is_some_and(|n| {
                    paints_in_own_entry(n) && crate::paint::layered_entry_is_painted(tree, n)
                })
            })
            .map(|s| (s.owner, s.start, s.end))
            .collect();
        spans.sort_unstable();
        spans.dedup_by_key(|s| s.0);
        (!spans.is_empty()).then_some(Self { spans })
    }

    /// The byte range of layered span `id`, when it is one.
    pub(crate) fn range(&self, id: RawNodeId) -> Option<(usize, usize)> {
        self.spans
            .binary_search_by_key(&id, |s| s.0)
            .ok()
            .map(|i| (self.spans[i].1, self.spans[i].2))
    }

    pub(crate) fn contains(&self, id: RawNodeId) -> bool {
        self.range(id).is_some()
    }

    /// The innermost layered span that is `id` or holds it in IFC `root`'s
    /// content: walked up the DOM while the nodes are `root`'s content (text,
    /// inline elements, the atomic inlines it places).
    pub(crate) fn owner_of(
        &self,
        tree: &NodeTree,
        root: RawNodeId,
        id: RawNodeId,
    ) -> Option<RawNodeId> {
        let mut cur = Some(id);
        while let Some(c) = cur {
            let node = tree.get_live(c)?;
            if node.ifc_root != Some(root) {
                return None;
            }
            if self.contains(c) {
                return Some(c);
            }
            cur = node.parent;
        }
        None
    }
}

/// Which of an IFC's content one paint of it draws (#2819).
#[derive(Clone, Copy)]
pub(crate) enum InlineScope<'a> {
    /// All of it: no inline element of it paints in an entry of its own.
    All,
    /// The root's own paint: everything but the content of its layered spans.
    Root(&'a LayeredSpans, RawNodeId),
    /// One layered span's entry: its content, less that of the layered spans
    /// inside it (each paints its own). The last field is the span's byte
    /// range, outside which nothing is drawn — so a paragraph of many such
    /// spans is not walked whole by each.
    Span(&'a LayeredSpans, RawNodeId, RawNodeId, (usize, usize)),
}

impl InlineScope<'_> {
    /// Whether this paint draws node `id` of the IFC (a text node, an inline
    /// element's background, an atomic inline).
    pub(crate) fn shows(&self, tree: &NodeTree, id: RawNodeId) -> bool {
        match *self {
            Self::All => true,
            Self::Root(spans, root) => spans.owner_of(tree, root, id).is_none(),
            Self::Span(spans, root, span, _) => spans.owner_of(tree, root, id) == Some(span),
        }
    }

    /// Whether this paint draws what belongs to the root itself: bytes no
    /// text range covers, the ellipsis, the highlights.
    pub(crate) fn shows_root(&self) -> bool {
        !matches!(self, Self::Span(..))
    }

    /// The bytes outside which this paint draws nothing (a span's range).
    pub(crate) fn window(&self) -> Option<(usize, usize)> {
        match *self {
            Self::Span(.., w) => Some(w),
            _ => None,
        }
    }
}

/// Whether byte range `start..end` touches `window` (both ends inclusive, so
/// an empty range at a window's edge, an empty element's, counts).
pub(super) fn touches(window: Option<(usize, usize)>, start: usize, end: usize) -> bool {
    window.is_none_or(|(s, e)| start <= e && end >= s)
}
