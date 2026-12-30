//! How far an inline formatting context moves its text and element boxes:
//! relative-position offsets and `vertical-align` shifts, by byte offset.

use super::{InlineLayout, InlineVerticalAlignSpan, Node, RawNodeId};

impl InlineLayout {
    /// The `vertical-align` shift an inline element's own box is drawn at —
    /// its background, border and edge boxes: the shift of the nearest
    /// element from `owner` up whose `vertical-align` moved it (#1817). Its
    /// text moves by the same amount ([`Self::vertical_align_shift_at`]),
    /// unless something inside it is shifted again. `get` looks a node up.
    pub(crate) fn element_shift<'a>(
        &self,
        owner: RawNodeId,
        get: impl Fn(RawNodeId) -> Option<&'a Node>,
    ) -> f32 {
        self.element_vertical_align_span(owner, get)
            .map_or(0.0, |s| self.span_shift(s, s.start))
    }

    /// The `vertical-align` span [`Self::element_shift`] reads for `owner`:
    /// that of the nearest element from `owner` up whose `vertical-align`
    /// moved it. `None` when nothing around it is moved.
    pub(crate) fn element_vertical_align_span<'a>(
        &self,
        owner: RawNodeId,
        get: impl Fn(RawNodeId) -> Option<&'a Node>,
    ) -> Option<&InlineVerticalAlignSpan> {
        if self.vertical_align_spans.is_empty() {
            return None;
        }
        let mut cur = Some(owner);
        // Inline nesting is shallow; the bound only guards a cycle.
        for _ in 0..64 {
            let id = cur?;
            if let Some(s) = self.vertical_align_spans.iter().find(|s| s.owner == id) {
                return Some(s);
            }
            cur = get(id).and_then(|n| n.parent);
        }
        None
    }

    /// The baseline parley put inline element `owner` on, on `line`, read
    /// from an atomic inline it holds there that stands on it (#3829): one
    /// whose own `vertical-align` is `baseline`, with no element between it
    /// and `owner` moved again. Its baseline (`PositionedInlineBox::
    /// baseline`, else its margin box's bottom) is the element's. What an
    /// element that `vertical-align` moved and that holds no text on the line
    /// is measured from: parley records no baseline for a style without
    /// glyphs. `None` when no such box is on the line.
    pub(crate) fn element_baseline_by_boxes<'a>(
        &self,
        line: &parley::layout::Line<'_, peniko::Brush>,
        owner: RawNodeId,
        get: impl Fn(RawNodeId) -> Option<&'a Node> + Copy,
    ) -> Option<f32> {
        use crate::computed_style::VerticalAlignValue;
        let stands_on = |id: RawNodeId| {
            let node = get(id)?;
            if node.computed_style.vertical_align != VerticalAlignValue::Baseline {
                return None;
            }
            let mut cur = node.parent;
            for _ in 0..64 {
                let at = cur?;
                if at == owner {
                    return Some(());
                }
                let element = get(at)?;
                if element.computed_style.vertical_align != VerticalAlignValue::Baseline {
                    return None;
                }
                cur = element.parent;
            }
            None
        };
        line.items().find_map(|item| match item {
            parley::layout::PositionedLayoutItem::InlineBox(b)
                if !crate::ifc::is_edge_box(b.id) && stands_on(b.id as RawNodeId).is_some() =>
            {
                Some(b.y + b.baseline.unwrap_or(b.height))
            }
            _ => None,
        })
    }

    /// The `position: relative` offset (#1425, #2346) an inline element's own
    /// box is drawn at — its background, border and edge boxes, and the
    /// atomic inlines it holds: the sum of the offsets of `owner` and every
    /// relatively positioned inline element around it in this IFC. `(0, 0)`
    /// when nothing is relatively positioned. `get` looks a node up.
    pub(crate) fn element_relative_offset<'a>(
        &self,
        owner: RawNodeId,
        get: impl Fn(RawNodeId) -> Option<&'a Node>,
    ) -> (f32, f32) {
        let mut sum = (0.0, 0.0);
        if self.relative_spans.is_empty() {
            return sum;
        }
        let mut cur = Some(owner);
        // Inline nesting is shallow; the bound only guards a cycle.
        for _ in 0..64 {
            let Some(id) = cur else { break };
            if let Some(s) = self.relative_spans.iter().find(|s| s.owner == id) {
                sum.0 += s.dx;
                sum.1 += s.dy;
            }
            cur = get(id).and_then(|n| n.parent);
        }
        sum
    }

    /// The `position: relative` offset (#1425, #2346) of inline box `box_id`
    /// of these lines: an atomic inline's (its own, #3956, and that of the
    /// relative inline elements around it: `write_inline_positions` moves it
    /// by this), or an edge box's (its element's, as its background moves).
    /// `(0, 0)` when nothing is relatively positioned. `get` looks a node up.
    pub(crate) fn inline_box_relative_offset<'a>(
        &self,
        box_id: u64,
        get: impl Fn(RawNodeId) -> Option<&'a Node>,
    ) -> (f32, f32) {
        if self.relative_spans.is_empty() {
            return (0.0, 0.0);
        }
        let owner = match crate::ifc::edge_box_owner(box_id) {
            Some((element, _)) => Some(element),
            None if crate::ifc::is_edge_box(box_id) => None,
            None => Some(box_id),
        };
        owner.map_or((0.0, 0.0), |o| self.element_relative_offset(o, get))
    }

    /// The part of [`Self::inline_box_relative_offset`] that is atomic inline
    /// `box_id`'s **own** `position: relative` offset (#3956), `None` when it
    /// has none. It moves the box and leaves its line where it is, so what
    /// stands on the line beside the box (a caret, a selection's rows) goes
    /// with the box sideways and not up or down.
    pub(crate) fn own_box_offset(&self, box_id: u64) -> Option<(f32, f32)> {
        self.relative_spans
            .iter()
            .find(|s| s.owner == box_id)
            .map(|s| (s.dx, s.dy))
    }

    /// The `position: relative` offset (#1425, #2346) of the glyph at layout
    /// byte `byte`: the sum of every relative span covering it, so nested
    /// relative spans compose. `(0, 0)` when none does.
    pub(crate) fn relative_offset_at(&self, byte: usize) -> (f32, f32) {
        let mut sum = (0.0, 0.0);
        for s in &self.relative_spans {
            if s.start <= byte && byte < s.end {
                sum.0 += s.dx;
                sum.1 += s.dy;
            }
        }
        sum
    }

    /// Where the glyph at layout byte `byte` is drawn relative to where its
    /// line put it: its relative offset (#1425). A `vertical-align` (#724)
    /// is not in it: parley places the glyph by it, in its line, which grows
    /// to hold it (#1357). The one lookup paint and every text query share.
    pub(crate) fn glyph_offset_at(&self, byte: usize) -> (f32, f32) {
        self.relative_offset_at(byte)
    }

    /// The primary font's content area of the text at layout byte `byte`
    /// ([`super::IfcTextRange::content_area`], #3790): what a selection over
    /// it reaches above and below its baseline. `None` for a byte no text
    /// node or `<br>` lays out (a bidi control, an atomic inline's
    /// placeholder) and where no font's metrics were read.
    pub(crate) fn content_area_at(&self, byte: usize) -> Option<(f32, f32)> {
        let i = self.text_ranges.partition_point(|r| r.flat_end <= byte);
        let range = self.text_ranges.get(i)?;
        (range.flat_start <= byte).then_some(range.content_area)?
    }

    /// Whether any glyph of this IFC is drawn off its line: a
    /// `vertical-align` span (#724) or a relative inline element (#1425).
    pub(crate) fn shifts_glyphs(&self) -> bool {
        !self.vertical_align_spans.is_empty() || !self.relative_spans.is_empty()
    }

    /// The `vertical-align` shift (#724) at layout byte `byte`, or `0.0` when
    /// no span covers it (the common case: no descendant declared a non-
    /// `baseline` `vertical-align`).
    ///
    /// A **linear** scan, deliberately not `crate::paint::text::TextMask`'s
    /// binary search: unlike a background or a wavy underline, two of these
    /// spans *can* nest byte-for-byte (`<sub><sup>x</sup></sub>`), and
    /// `ifc::walk_inline_children` pushes a descendant's span before its
    /// ancestor's (post-order — a `push_inline_spans` call closes a stretch,
    /// which happens as each element's own walk returns). So the first match
    /// in **insertion order** is always the innermost one covering `byte`,
    /// and its `shift_px` already holds its ancestors' shifts (#1357). The
    /// list stays this short in practice (elements with a non-`baseline`
    /// `vertical-align` are rare), so the scan costs nothing a sort-then-
    /// search would have saved.
    pub(crate) fn vertical_align_shift_at(&self, byte: usize) -> f32 {
        self.vertical_align_spans
            .iter()
            .find(|s| s.start <= byte && byte < s.end)
            .map(|s| self.span_shift(s, byte))
            .unwrap_or(0.0)
    }

    /// `span`'s shift at layout byte `byte`. `0.0` for a span parley places
    /// that holds no text.
    fn span_shift(&self, span: &InlineVerticalAlignSpan, byte: usize) -> f32 {
        if span.from_layout && span.start >= span.end {
            // No glyph of its own to read it from: the byte is the next
            // text's (#3829; `element_baseline_by_boxes` reads such an
            // element's baseline from its atomic inlines).
            0.0
        } else if span.from_layout {
            self.layout_baseline_shift(byte)
        } else {
            span.shift_px
        }
    }

    /// Where parley put the baseline of the glyph run holding layout byte
    /// `byte`, from its line's baseline (Y-down; `0.0` when no run holds it):
    /// the shift of a span placed by its font metrics or by the line (#1357).
    /// A glyph run is one style's stretch of a run (a shaped run can hold
    /// several styles), so the byte's cluster names the style to look for.
    pub(crate) fn layout_baseline_shift(&self, byte: usize) -> f32 {
        let Some(cluster) = parley::layout::Cluster::from_byte_index(&self.layout, byte) else {
            return 0.0;
        };
        let style = cluster.style_index();
        let run = cluster.run().text_range();
        let line = cluster.line();
        let baseline = line.metrics().baseline;
        for item in line.items() {
            if let parley::layout::PositionedLayoutItem::GlyphRun(g) = item
                && g.style_index() == style
                && g.run().text_range() == run
            {
                return g.baseline() - baseline;
            }
        }
        0.0
    }
}
