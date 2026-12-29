//! The fragments of a positioned inline span (#631, #1779): one walk of an
//! inline formatting context's lines measures every span a box hangs from
//! ([`measure_span_fragments`]), and the answers are kept beside the lines
//! (`InlineLayout::span_fragments`) for every later look.

use super::inline_rect::{font_box, inline_host};
use super::{ContainingBox, OutOfFlowKind, generates_layout_box, out_of_flow_kind};
use crate::RinchDocument;
use crate::computed_style::ComputedStyle;
use crate::node::NodeTree;
use crate::node::RawNodeId;
use std::collections::HashMap;

/// Where a positioned inline span's fragments lie in the lines of the inline
/// formatting context that flows it, before the span's own padding: the top
/// of its first fragment and the bottom of its last, and the two sides its
/// padding and border close (`box-decoration-break: slice`), in the lines'
/// own coordinates. Those are its first fragment's start side and its last
/// fragment's end side: the left of the first and the right of the last for
/// a left-to-right span, the right of the first and the left of the last for
/// a right-to-left one (#2616). Measured once per set of lines for every span a
/// box hangs from (`RinchDocument::measure_inline_containing_blocks`) and
/// kept beside the lines (`InlineLayout::span_fragments`), so that looking
/// at a box costs a lookup.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpanFragments {
    /// The left of the fragment that closes on the left: the first one of a
    /// left-to-right span, the last one of a right-to-left span.
    pub(super) left: f32,
    pub(super) top: f32,
    /// The right of the fragment that closes on the right: the last one of
    /// a left-to-right span, the first one of a right-to-left span.
    pub(super) right: f32,
    pub(super) bottom: f32,
    /// The leftmost and rightmost edge of **any** of its fragments, for the
    /// union of them all (`RinchDocument::inline_element_rect`, #1779): a
    /// wrapped span's second line can start left of its first fragment.
    pub(super) union_left: f32,
    pub(super) union_right: f32,
}

/// The containing block a positioned **inline** element forms (CSS 2.1
/// §10.1): from the top-left of its first fragment's padding box to the
/// bottom-right of its last fragment's, or for a right-to-left element from
/// the top-right of its first to the bottom-left of its last (Chrome 157,
/// #2616), in the lines last built for the
/// inline formatting context that flows it. `border_left`/`border_top` are
/// measured from the **border box** of the block container holding those
/// lines ([`inline_host`]), which is where the chain of an absolute box
/// inside the span ends ([`chain_end`](super::chain_end)).
///
/// `None` when the span has not been measured in the lines its context holds
/// now: the lines were rebuilt since (the pass that follows them measures it
/// again), there are none yet, or the span has no fragment in them — see
/// [`measure_span_fragments`].
///
/// rinch gives an inline element's padding no room on its line and draws no
/// inline border, so the padding box here is the fragments' box grown by the
/// padding, as the element's background is painted.
pub(super) fn inline_fragments_box(tree: &NodeTree, span_id: RawNodeId) -> Option<ContainingBox> {
    let span = tree.get(span_id)?;
    let root_id = span.ifc_root?;
    let inline = tree.get(root_id)?.text_layout.as_ref()?;
    let f = (*inline.span_fragments.get(&span_id)?)?;
    let cs = &span.computed_style;
    let left = f.left - cs.padding_left.to_px();
    let top = f.top - cs.padding_top.to_px();
    let right = f.right + cs.padding_right.to_px();
    let bottom = f.bottom + cs.padding_bottom.to_px();
    let (_, (ox, oy)) = inline_host(tree, root_id)?;
    Some(ContainingBox {
        width: (right - left).max(0.0),
        height: (bottom - top).max(0.0),
        border_left: ox + left,
        border_top: oy + top,
    })
}

/// One glyph cluster of an inline layout: its bytes, its visual extent and
/// its line.
struct ClusterBox {
    start: usize,
    x0: f32,
    x1: f32,
    line: usize,
    rtl: bool,
    /// A collapsible space or tab (`ifc::collapsible_space_at`); and, once
    /// the lines are walked, one at the logical end of its line — removed
    /// there in CSS, and no part of a fragment's extent in `getClientRects`
    /// (#1779, #2607).
    space: bool,
}

/// What a span holds in its inline formatting context, gathered in one walk
/// of the context's entries.
#[derive(Default)]
struct SpanContent {
    /// Whether the span's own entry was met (it is flowed by this context).
    seen: bool,
    /// Its text, as one range of the flat text.
    text: Option<(usize, usize)>,
    /// Its atomic inlines: `(line, left, right)`.
    boxes: Vec<(usize, f32, f32)>,
    /// What stood right before the span, for a span with no content.
    before: Before,
}

/// The last content before a span's own entry.
#[derive(Default, Clone, Copy)]
enum Before {
    /// Nothing: the span opens its context.
    #[default]
    Nothing,
    /// Text ending at this byte of the flat text.
    Text(usize),
    /// An atomic inline: its line and right edge.
    Box(usize, f32),
}

/// Measure, in the lines of the inline formatting context rooted at
/// `root_id`, the fragments of every span in `spans` — in **one** walk of the
/// lines and one of the context's entries, however many spans there are.
/// `font_box` answers a style's own font's ascent and descent; `steps` counts
/// the entries, ancestors, line items and clusters looked at.
///
/// Measured in Chrome 153:
///
/// - a fragment is the **span's own font's** rounded ascent and descent
///   around the line's baseline, whatever the line box's height and whatever
///   its children are set in — a 32px span in a 16px/20px line is 39px tall
///   and starts above the line, and a 16px span holding only 32px text is
///   20px tall;
/// - a span over several lines runs from its first fragment's left edge to
///   its last fragment's right edge, and when that is left of the first the
///   width is zero (`right: 0` then hangs the box from the first fragment's
///   left edge); a right-to-left span (its own `direction`) from its last
///   fragment's left edge to its first fragment's right edge (Chrome 157,
///   #2616), the sides its padding and border close;
/// - a fragment's left and right are the visual extent of its content on
///   the line, so a span of right-to-left text is as wide as its text;
/// - an empty span is a zero-width fragment where it sits in the line;
/// - a span holding only an atomic inline is as wide as that box and as tall
///   as its font, not as the box;
/// - the span's **own** `vertical-align` shift moves the fragment with its
///   glyphs; a shifted child at its start or end does not.
///
/// A span answers `None` when it has no entry in these lines: a **split**
/// inline (one holding a block-level child, #513, whose fragments lie in
/// several anonymous boxes). A box inside such a span keeps Taffy's answer,
/// the block holding its line. Lines a `text-overflow: ellipsis` cuts are the
/// lines as laid out (#1100), so a span in them is measured.
pub(super) fn measure_span_fragments(
    tree: &NodeTree,
    root_id: RawNodeId,
    spans: &[RawNodeId],
    font_box: &mut dyn FnMut(&ComputedStyle) -> (f32, f32),
    steps: &mut u64,
) -> HashMap<RawNodeId, Option<SpanFragments>> {
    use parley::layout::PositionedLayoutItem;

    let mut out: HashMap<RawNodeId, Option<SpanFragments>> =
        spans.iter().map(|&s| (s, None)).collect();
    // The clusters are read below: an evicted root is shaped again first
    // (`text_residency`), whether a query or the layout pass asks.
    crate::text_residency::ensure_shaped(tree, root_id);
    let Some(root) = tree.get(root_id) else {
        return out;
    };
    let Some(inline) = root.text_layout.as_ref() else {
        return out;
    };
    let layout = &inline.layout;

    // The lines: every cluster's extent, every atomic inline's, each line's
    // baseline and start.
    let mut clusters: Vec<ClusterBox> = Vec::new();
    let mut box_at: HashMap<RawNodeId, (usize, f32, f32)> = HashMap::new();
    let mut lines: Vec<(f32, f32)> = Vec::new();
    for (index, line) in layout.lines().enumerate() {
        let metrics = line.metrics();
        lines.push((metrics.baseline, metrics.inline_min_coord + metrics.offset));
        // A run is handed out once per style it holds; its clusters are
        // walked once, from where its first piece starts.
        let mut last_run = None;
        for item in line.items() {
            *steps += 1;
            match item {
                PositionedLayoutItem::GlyphRun(piece) => {
                    let run = piece.run();
                    if last_run == Some(run.index()) {
                        continue;
                    }
                    last_run = Some(run.index());
                    let mut x = piece.offset();
                    for cluster in run.visual_clusters() {
                        *steps += 1;
                        let advance = cluster.advance();
                        clusters.push(ClusterBox {
                            start: cluster.text_range().start,
                            x0: x,
                            x1: x + advance,
                            line: index,
                            rtl: cluster.is_rtl(),
                            space: crate::ifc::collapsible_space_at(
                                inline,
                                cluster.text_range().start,
                            ),
                        });
                        x += advance;
                    }
                }
                PositionedLayoutItem::InlineBox(b) => {
                    last_run = None;
                    if crate::ifc::is_edge_box(b.id) {
                        continue;
                    }
                    box_at.insert(b.id as RawNodeId, (index, b.x, b.x + b.width));
                }
            }
        }
    }
    clusters.sort_by_key(|c| c.start);
    // Keep `space` only on the white space that ends its line, as paint
    // finds it (`ifc::LineContent`, #2607): past all the line's other
    // content, an atomic inline included.
    let hung: Vec<Option<(f64, f64)>> = layout
        .lines()
        .map(|line| crate::ifc::LineContent::of(&line, inline).hung)
        .collect();
    for c in &mut clusters {
        c.space &= hung
            .get(c.line)
            .copied()
            .flatten()
            .is_some_and(|(h0, h1)| c.x0 as f64 >= h0 - 0.01 && c.x1 as f64 <= h1 + 0.01);
    }

    // Each text node's bytes of the flat text.
    let mut text_of: HashMap<RawNodeId, (usize, usize)> = HashMap::new();
    for range in &inline.text_ranges {
        *steps += 1;
        let e = text_of
            .entry(range.node_id)
            .or_insert((range.flat_start, range.flat_end));
        *e = (e.0.min(range.flat_start), e.1.max(range.flat_end));
    }

    // The entries, in document order: each one's content goes to every
    // wanted span above it.
    let mut content: HashMap<RawNodeId, SpanContent> = spans
        .iter()
        .filter(|&&s| tree.get(s).is_some_and(|n| !n.is_split_inline()))
        .map(|&s| (s, SpanContent::default()))
        .collect();
    let stop = if root.is_anonymous_block_box {
        root.parent
    } else {
        None
    };
    let mut before = Before::Nothing;
    for &(id, _) in &inline.child_positions {
        *steps += 1;
        let Some(node) = tree.get_live(id) else {
            continue;
        };
        if let Some(own) = content.get_mut(&id) {
            own.seen = true;
            own.before = before;
        }
        let text = text_of.get(&id).copied();
        let atomic = (node.is_element() && node.display_mode.is_atomic_inline())
            .then(|| box_at.get(&id).copied())
            .flatten();
        match (text, atomic) {
            (Some((_, end)), _) if text.is_some_and(|(s, e)| s < e) => before = Before::Text(end),
            (_, Some((line, _, right))) => before = Before::Box(line, right),
            _ => {}
        }
        if text.is_none() && atomic.is_none() {
            continue;
        }
        let mut above = node.parent;
        while let Some(p) = above {
            if p == root_id || Some(p) == stop {
                break;
            }
            *steps += 1;
            if let Some(span) = content.get_mut(&p) {
                if let Some((s, e)) = text {
                    let (a, b) = span.text.unwrap_or((s, e));
                    span.text = Some((a.min(s), b.max(e)));
                }
                if let Some(b) = atomic {
                    span.boxes.push(b);
                }
            }
            above = tree.get_live(p).and_then(|n| n.parent);
        }
    }

    for (&span_id, held) in &content {
        if !held.seen {
            continue;
        }
        let Some(span) = tree.get(span_id) else {
            continue;
        };
        let (ascent, descent) = font_box(&span.computed_style);
        // The span's **own** `vertical-align` shift: the one its direct
        // text is drawn with, which is the shifts of the span and the inline
        // elements around it in this context added up, outermost first, and
        // rounded, as parley places it (#1357;
        // `RinchDocument::composed_vertical_align_shift`). Not the shift of
        // its first or last byte, which is a child's when the span starts or
        // ends with a `<sub>`.
        let shift = {
            let mut own: Vec<f32> = Vec::new();
            let mut at = Some(span_id);
            while let Some(id) = at {
                if id == root_id || Some(id) == stop {
                    break;
                }
                *steps += 1;
                let Some(el) = tree.get_live(id) else { break };
                if el.is_element() && el.inline_flow_role() == crate::node::InlineFlowRole::Contents
                {
                    at = el.parent;
                    continue;
                }
                if !(el.is_element() && el.display_mode == crate::node::DisplayMode::Inline) {
                    break;
                }
                if el.computed_style.vertical_align
                    != crate::computed_style::VerticalAlignValue::Baseline
                {
                    let parent_size = el
                        .parent
                        .and_then(|p| tree.get_live(p))
                        .map_or(el.computed_style.font_size, |p| p.computed_style.font_size);
                    own.push(RinchDocument::vertical_align_shift_px(
                        &el.computed_style,
                        parent_size,
                    ));
                }
                at = el.parent;
            }
            own.iter().rev().fold(0.0f32, |acc, s| acc + s).round()
        };
        // The extent of every fragment, for the union (#1779).
        let mut extent: Option<(f32, f32)> = None;
        let mut join_extent = |x0: f32, x1: f32| {
            extent = Some(match extent {
                Some((a, b)) => (a.min(x0), b.max(x1)),
                None => (x0, x1),
            });
        };
        // (line, x) of the first fragment's start side and the last one's
        // end side: its left and right, or for a right-to-left span its
        // right and left (#2616), the sides its padding and border close.
        let rtl = !crate::ifc::element_is_ltr(span);
        let mut first: Option<(usize, f32)> = None;
        let mut last: Option<(usize, f32)> = None;
        let mut join_first = |line: usize, x0: f32, x1: f32| {
            let x = if rtl { x1 } else { x0 };
            first = Some(match first {
                Some((l, v)) if l < line => (l, v),
                Some((l, v)) if l == line => (l, if rtl { v.max(x) } else { v.min(x) }),
                _ => (line, x),
            });
        };
        let mut join_last = |line: usize, x0: f32, x1: f32| {
            let x = if rtl { x0 } else { x1 };
            last = Some(match last {
                Some((l, v)) if l > line => (l, v),
                Some((l, v)) if l == line => (l, if rtl { v.min(x) } else { v.max(x) }),
                _ => (line, x),
            });
        };
        if let Some((a, b)) = held.text.filter(|(a, b)| a < b) {
            let from = clusters.partition_point(|c| c.start < a);
            let to = clusters.partition_point(|c| c.start < b);
            if from < to {
                for c in clusters[from..to].iter().filter(|c| !c.space) {
                    join_extent(c.x0, c.x1);
                }
                // The white space a line ends with is no part of the first
                // or last fragment either (#2607); a span holding nothing
                // else there is an empty one.
                let line = clusters[from].line;
                for c in clusters[from..to].iter().take_while(|c| c.line == line) {
                    *steps += 1;
                    if !c.space {
                        join_first(line, c.x0, c.x1);
                    }
                }
                let line = clusters[to - 1].line;
                for c in clusters[from..to]
                    .iter()
                    .rev()
                    .take_while(|c| c.line == line)
                {
                    *steps += 1;
                    if !c.space {
                        join_last(line, c.x0, c.x1);
                    }
                }
            }
        }
        for &(line, left, right) in &held.boxes {
            *steps += 1;
            join_extent(left, right);
            join_first(line, left, right);
            join_last(line, left, right);
        }
        let (first, last) = match (first, last) {
            (Some(f), Some(l)) => (f, l),
            // Only spaces a line ends with on its first or last line: the
            // other end stands for both.
            (Some(f), None) => (f, f),
            (None, Some(l)) => (l, l),
            // Nothing of the span is on any line: an empty span. It sits
            // where the content before it ends — at the start of what
            // follows, when anything does.
            _ => {
                let at = match held.before {
                    Before::Box(line, right) => Some((line, right)),
                    Before::Nothing | Before::Text(_) => {
                        let byte = match held.before {
                            Before::Text(end) => end,
                            _ => 0,
                        };
                        let next = clusters.partition_point(|c| c.start < byte);
                        match (clusters.get(next), clusters.last()) {
                            (Some(c), _) => Some((c.line, if c.rtl { c.x1 } else { c.x0 })),
                            (None, Some(c)) => Some((c.line, if c.rtl { c.x0 } else { c.x1 })),
                            (None, None) => lines.first().map(|&(_, offset)| (0, offset)),
                        }
                    }
                };
                match at {
                    Some(at) => (at, at),
                    None => continue,
                }
            }
        };
        let (Some(&(base_first, _)), Some(&(base_last, _))) =
            (lines.get(first.0), lines.get(last.0))
        else {
            continue;
        };
        let (union_left, union_right) =
            extent.unwrap_or((first.1.min(last.1), first.1.max(last.1)));
        // The sides its padding and border close: the first fragment's
        // start and the last one's end.
        let (left, right) = if rtl {
            (last.1, first.1)
        } else {
            (first.1, last.1)
        };
        // Moved by its own `position: relative` offset and those of the
        // relative inline elements around it (#1425): measured in the lines,
        // which place it where it would be without them.
        let (dx, dy) = inline.element_relative_offset(span_id, |id| tree.get(id));
        out.insert(
            span_id,
            Some(SpanFragments {
                left: left + dx,
                top: base_first + shift - ascent.round() + dy,
                right: right + dx,
                bottom: base_last + shift + descent.round() + dy,
                union_left: union_left + dx,
                union_right: union_right + dx,
            }),
        );
    }
    out
}

impl RinchDocument {
    /// Measure, in the lines as they stand, every inline span an absolute box
    /// hangs from (#631) — the spans of the boxes the read-back placed and of
    /// the ancestor-resolved ones — and keep the answers beside the lines
    /// (`InlineLayout::span_fragments`), where [`ContainingBox::of`] reads
    /// them.
    ///
    /// Lines that still hold an answer for each of their spans are left
    /// alone, so a layout that rebuilt no such line costs a lookup per box.
    /// Lines that were rebuilt (they come back with no answers), or that a
    /// box newly hangs from a span of, are measured **once**, for all their
    /// spans together ([`measure_span_fragments`]): the cost is the context's
    /// size plus the spans' content, not their product
    /// (`abs_inline_measure_steps`).
    ///
    /// Called where lines are rebuilt and boxes placed after them: by
    /// `resolve_layout` after `build_ifc_layouts`, on its text-only path too.
    pub(crate) fn measure_inline_containing_blocks(&mut self) {
        let tree = &self.tree;
        let mut wanted: Vec<(RawNodeId, RawNodeId)> = Vec::new();
        let mut want = |kind: Option<OutOfFlowKind>| {
            if let Some(OutOfFlowKind::AncestorAbsolute(cb)) = kind
                && let Some(span) = tree.get_live(cb)
                && !generates_layout_box(span)
                && let Some(root) = span.ifc_root
            {
                wanted.push((root, cb));
            }
        };
        for &(_, kind) in &tree.out_of_flow.placed_absolutes {
            want(Some(kind));
        }
        // A box the read-back did not place (it is 0x0, or was never laid
        // out) is still asked about by the size check.
        for &id in &tree.out_of_flow.ancestor_absolutes {
            want(out_of_flow_kind(tree, id));
        }
        wanted.sort_unstable();
        wanted.dedup();

        let mut styles: Vec<(u64, (f32, f32))> = Vec::new();
        let mut at = 0;
        while at < wanted.len() {
            let root_id = wanted[at].0;
            let end = at + wanted[at..].iter().take_while(|w| w.0 == root_id).count();
            let spans: Vec<RawNodeId> = wanted[at..end].iter().map(|w| w.1).collect();
            at = end;
            let tree = &self.tree;
            let Some(inline) = tree.get(root_id).and_then(|n| n.text_layout.as_ref()) else {
                continue;
            };
            if spans.iter().all(|s| inline.span_fragments.contains_key(s)) {
                continue;
            }
            let (font_cx, layout_cx) = (&mut self.font_cx, &mut self.layout_cx);
            let mut font = |style: &ComputedStyle| {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                style.font_family.hash(&mut h);
                style.font_size.to_bits().hash(&mut h);
                style.font_weight.to_bits().hash(&mut h);
                (style.font_style as u8).hash(&mut h);
                style.font_settings.width().ratio().to_bits().hash(&mut h);
                // What `font_box` reads under a `font-size-adjust` (#3700).
                if style.font_settings.size_adjust().is_some() {
                    style.font_settings.hash_into(&mut h);
                }
                let key = h.finish();
                if let Some(&(_, m)) = styles.iter().find(|(k, _)| *k == key) {
                    return m;
                }
                let m = font_box(font_cx, layout_cx, style).map_or((0.0, 0.0), |b| b.px());
                styles.push((key, m));
                m
            };
            let mut steps = 0;
            let measured = measure_span_fragments(tree, root_id, &spans, &mut font, &mut steps);
            tree.perf.bump(crate::perf::Counter::AbsInlineMeasures);
            tree.perf
                .add(crate::perf::Counter::AbsInlineMeasureSteps, steps);
            if let Some(inline) = self.tree.nodes[root_id].text_layout.as_mut() {
                inline.span_fragments = measured;
            }
        }
    }
}
