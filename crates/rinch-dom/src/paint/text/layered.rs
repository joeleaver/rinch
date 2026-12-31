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
/// a flowed (boxless) `display: inline` element that
/// `crate::ifc::is_inline_layer`, positioned or a stacking context, whose
/// entry draws it as one group, its filter applied to all its fragments at
/// once (#2869).
///
/// CSS 2.1 Appendix E paints a positioned inline element at step 8 (or at its
/// `z-index`), in tree order with the other positioned boxes, its background,
/// border, text and decorations with it. Paint draws its runs in its entry
/// (`InlineScope::Span`) and the root skips them (`InlineScope::Root`). Its
/// byte range is the `InlineRelativeSpan` the IFC walk records for exactly
/// these elements, moving or resting, which a change of the answer rebuilds
/// (`same_relative_offset_inputs`; an `opacity` tick, `settle_ticked_text`).
///
/// **Every flowed inline element that is an entry of a sequence is one of
/// them** ([`crate::stacking::paints_at_stacking_root`]). An entry nothing
/// painted would lose the whole sequence it holds: a `sticky` span, once left
/// out here, lost every relative box in it (#3956).
pub fn paints_in_own_entry(node: &Node) -> bool {
    let own = node.is_flowed_inline_element() && crate::ifc::is_inline_layer(&node.computed_style);
    debug_assert!(
        !node.is_flowed_inline_element() || own == crate::stacking::paints_at_stacking_root(node),
        "inline element {} is an entry of a sequence that nothing paints, or the reverse",
        node.id
    );
    own
}

/// Whether `node` is an atomic inline (an `inline-block`, an image, a form
/// control) painted in its **own** entry of a stacking sequence rather than
/// with its line (#3956): one that is an entry of a sequence at all, which
/// [`crate::stacking::paints_at_stacking_root`] alone decides, so that a box
/// the collector hoists is painted from there and any other by its line.
///
/// Such a box is positioned or a stacking context (a `transform`, an
/// `opacity`, a `filter`, a mask): CSS 2.1 Appendix E paints it at step 8, or
/// at its `z-index`, in tree order with the others, over what is in flow. Its
/// offset or transform can take it anywhere: over a later block's background,
/// or out of its paragraph's ink, where the paragraph's own paint is not asked
/// for it. `paint_sequence_entry` draws it and `paint_inline_layout` leaves it
/// out; in a snapshot that has no sequence to draw it, its line does
/// (`layered_entry_is_painted`).
pub(crate) fn atomic_paints_in_own_entry(tree: &NodeTree, node: &Node) -> bool {
    node.display_mode.is_atomic_inline()
        && crate::stacking::paints_at_stacking_root(node)
        && crate::paint::layered_entry_is_painted(tree, node)
}

/// What layered span `span` draws (#2869), in device px relative to its IFC
/// root's content origin, or `None` when it is none of the IFC's: the boxes
/// of the lines its bytes are on, as wide as each line reaches, moved by the
/// relative offset it is drawn at, with what the root draws past its lines
/// ([`inline_ink_past_lines`]: backgrounds' padding and borders, overflowing
/// glyphs) and a margin of `margin` CSS px all round for what is measured by
/// neither (a glyph's outline past its font's ascent, a text shadow). Every
/// box the span paints counts with all that its subtree paints, wherever that
/// is ([`boxes_painted_by`]).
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
        boxes_painted_by(tree, inline_layout, span, scale)
            .into_iter()
            .fold(ink.inflate(m, m), |i, b| i.union(b)),
    )
}

/// What each box that `span`'s entry paints draws, its whole subtree with it,
/// in device px relative to the IFC root's content origin: the atomic inlines
/// in the span, on their line or in an entry of their own, and the
/// out-of-flow boxes in the sequence of a span that is a stacking context.
/// [`UNBOUNDED`](crate::paint::layer_bounds::UNBOUNDED) for one that cannot be
/// measured.
///
/// Asked of every box, not of those known to reach past the lines: what
/// reaches past them can be any number of levels down (#3956).
#[cfg(feature = "filter-raster")]
fn boxes_painted_by(
    tree: &NodeTree,
    inline_layout: &crate::node::InlineLayout,
    span: RawNodeId,
    scale: f64,
) -> Vec<Rect> {
    use crate::paint::layer_bounds::{UNBOUNDED, subtree_paints_within};
    let inside = |id: RawNodeId| {
        std::iter::successors(tree.get_live(id), |n| {
            n.parent.and_then(|p| tree.get_live(p))
        })
        .skip(1)
        .take_while(|n| n.is_flowed_inline_element())
        .any(|n| n.id == span)
    };
    // `(x, y)`: where the box's containing space starts.
    let drawn = |n: &Node, x: f64, y: f64| {
        let x = x + n.layout.x as f64 * scale;
        let y = y + n.layout.y as f64 * scale;
        subtree_paints_within(tree, n.id, scale, x, y)
    };
    let mut boxes: Vec<Rect> = inline_layout
        .child_positions
        .iter()
        .filter_map(|&(id, _)| tree.get_live(id))
        .filter(|n| n.display_mode.is_atomic_inline() && inside(n.id))
        .filter_map(|n| drawn(n, 0.0, 0.0))
        .collect();
    let Some(node) = tree.get_live(span).filter(|n| n.creates_stacking_context()) else {
        return boxes;
    };
    let Some(root) = node.ifc_root.and_then(|r| tree.get_live(r)) else {
        return boxes;
    };
    let (ox, oy) = crate::paint::ifc_root_content_origin(root);
    let (ox, oy) = (ox as f64 * scale, oy as f64 * scale);
    let order = crate::stacking::stacking_paint_order(tree, span, scale, -ox, -oy);
    boxes.extend(order.iter().filter_map(|e| {
        // The rest is on the lines, or an atomic inline counted above.
        let n = tree.get_live(e.node_id).filter(|n| n.ifc_root.is_none())?;
        if n.box_position() == crate::computed_style::PositionValue::Fixed {
            return Some(UNBOUNDED);
        }
        drawn(n, e.offset_x, e.offset_y)
    }));
    boxes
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

    /// The layered spans drawn under the lines of `of` (the IFC root for
    /// `None`), with their byte ranges (#3982): those in the negative layer
    /// of the stacking context those lines are in. Empty for a span that is
    /// not itself under the root's lines: it is drawn over them, with all it
    /// holds.
    pub(crate) fn under_lines_of(
        &self,
        tree: &NodeTree,
        root: RawNodeId,
        of: Option<RawNodeId>,
    ) -> Vec<(RawNodeId, usize, usize)> {
        if of.is_some_and(|of| !self.is_under_root_lines(tree, root, of)) {
            return Vec::new();
        }
        self.spans
            .iter()
            .filter(|s| is_negative(tree, s.0) && self.context_of(tree, root, s.0) == of)
            .copied()
            .collect()
    }

    /// Whether layered span `id` is drawn under the lines of `root` itself:
    /// it is negative, and so is every stacking context of the IFC around it.
    pub(crate) fn is_under_root_lines(
        &self,
        tree: &NodeTree,
        root: RawNodeId,
        id: RawNodeId,
    ) -> bool {
        std::iter::successors(Some(id), |&id| self.context_of(tree, root, id))
            .all(|id| is_negative(tree, id))
    }

    /// The layered span nearest around `id` whose lines are drawn under the
    /// root's, `id` being drawn over them; `None` when it is over the root's.
    pub(crate) fn nearest_under_root_lines(
        &self,
        tree: &NodeTree,
        root: RawNodeId,
        id: RawNodeId,
    ) -> Option<RawNodeId> {
        std::iter::successors(self.context_of(tree, root, id), |&id| {
            self.context_of(tree, root, id)
        })
        .find(|&id| self.is_under_root_lines(tree, root, id))
    }

    /// The layered span whose stacking sequence draws layered span `id`;
    /// `None` when a sequence outside the IFC does.
    fn context_of(&self, tree: &NodeTree, root: RawNodeId, id: RawNodeId) -> Option<RawNodeId> {
        let mut cur = tree.get_live(id)?.parent;
        while let Some(span) = cur.and_then(|c| self.owner_of(tree, root, c)) {
            let node = tree.get_live(span)?;
            if node.creates_stacking_context() {
                return Some(span);
            }
            cur = node.parent;
        }
        None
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

/// Whether `id` is in the negative layer of its stacking context.
fn is_negative(tree: &NodeTree, id: RawNodeId) -> bool {
    tree.get_live(id)
        .is_some_and(|n| crate::stacking::PaintOrderKey::of(n).z < 0)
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

/// The bytes `line` holds. One without text (only boxes on it) has the
/// inverted range `usize::MAX..0` in parley, which touches nothing: it is
/// empty where the line before ends, `text_end`, which this moves on (#3956).
pub(super) fn line_bytes(
    line: &parley::layout::Line<'_, peniko::Brush>,
    text_end: &mut usize,
) -> std::ops::Range<usize> {
    let range = line.text_range();
    let range = if range.start > range.end {
        *text_end..*text_end
    } else {
        range
    };
    *text_end = range.end;
    range
}
