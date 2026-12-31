//! What an IFC root, or an inline element of it that paints in its own entry
//! of a stacking sequence (#2819), draws itself on the lines, and where a
//! point on it is taken (#3982).

use std::ops::ControlFlow;

use peniko::kurbo::Rect;

use crate::node::{InlineLayout, Node, NodeTree, RawNodeId};
use crate::paint::LayeredSpans;

/// Whether the point `(x, y)`, relative to IFC root `root`'s content origin
/// where its text is drawn, is on what `scope` draws itself on `root`'s lines
/// and takes. `scope` is `root`, or an inline element of it that
/// `paint::paints_in_own_entry`; `takes` says whether an element takes a
/// pointer.
///
/// The rule is Chrome 159's, per inline element:
/// - a glyph is taken by its text's element, between the ascent and descent
///   of its font and not in the line's leading, or by an inline element
///   around that one, whose box is under it, as tall as that element's own
///   font: a `pointer-events: none` label in a link is the link's, one alone
///   in its block is not taken;
/// - an inline element's padding and border are its own, and where it does
///   not take them they are the inline elements' around it, as is an atomic
///   inline no pointer finds;
/// - the spaces a line drops at its end are nobody's;
/// - what an inline element inside draws in an entry of its own is asked
///   there. Where the lines leave it is still inside the inline elements
///   around it.
///
/// `root`'s own box is no part of this: a point on text that nothing takes
/// goes on to what is under the lines.
pub fn own_content_at(
    tree: &NodeTree,
    root: &Node,
    scope: RawNodeId,
    x: f32,
    y: f32,
    takes: impl Fn(&Node) -> bool,
) -> bool {
    let Some(own) = OwnContent::of(tree, root, scope) else {
        return false;
    };
    own.glyphs(Some((x, y)), &takes, |_| ControlFlow::Break(()))
        .is_break()
        || crate::paint::element_box_at(
            |id| tree.get(id),
            own.inline,
            own.window,
            x,
            y,
            |n| own.draws(n.id) && takes(n),
        )
        .is_some()
}

/// The rects [`own_content_at`] finds a point in, relative to `root`'s
/// content origin.
pub fn own_content_rects(
    tree: &NodeTree,
    root: &Node,
    scope: RawNodeId,
    takes: impl Fn(&Node) -> bool,
) -> Vec<Rect> {
    let Some(own) = OwnContent::of(tree, root, scope) else {
        return Vec::new();
    };
    let mut rects: Vec<Rect> = Vec::new();
    let _ = own.glyphs(None, &takes, |r| {
        match rects.last_mut() {
            Some(last) if last.y0 == r.y0 && last.y1 == r.y1 && (last.x1 - r.x0).abs() < 0.01 => {
                last.x1 = r.x1;
            }
            _ => rects.push(r),
        }
        ControlFlow::Continue(())
    });
    rects.extend(crate::paint::element_box_rects(
        |id| tree.get(id),
        own.inline,
        own.window,
        |n| own.draws(n.id) && takes(n),
    ));
    rects
}

/// Rows around a line's baseline that take the point of a glyph: the
/// ascent and descent of the element whose box they are (the glyph's own
/// font's for `None`), and how far down `vertical-align` moves them.
type Rows = (Option<(f32, f32)>, f32);

/// What takes the glyphs of one text range of the layout.
#[derive(Default)]
struct TextRows {
    start: usize,
    end: usize,
    rows: Vec<Rows>,
}

/// One scope's content on the lines of its IFC.
struct OwnContent<'a> {
    tree: &'a NodeTree,
    inline: &'a InlineLayout,
    root: &'a Node,
    scope: RawNodeId,
    layered: Option<LayeredSpans>,
    /// The scope's bytes; `None` for the root, whose are all of them.
    window: Option<(usize, usize)>,
    /// How far the scope's content is drawn from where the lines put it.
    moved: (f32, f32),
}

impl<'a> OwnContent<'a> {
    fn of(tree: &'a NodeTree, root: &'a Node, scope: RawNodeId) -> Option<Self> {
        let inline = root.text_layout.as_ref()?;
        let layered = LayeredSpans::of(tree, inline);
        let window = if scope == root.id {
            None
        } else {
            Some(layered.as_ref()?.range(scope)?)
        };
        let moved = window.map_or((0.0, 0.0), |(start, _)| inline.relative_offset_at(start));
        Some(Self {
            tree,
            inline,
            root,
            scope,
            layered,
            window,
            moved,
        })
    }

    /// Whether the scope draws inline element `id` itself.
    fn draws(&self, id: RawNodeId) -> bool {
        self.layered
            .as_ref()
            .and_then(|l| l.owner_of(self.tree, self.root.id, id))
            .unwrap_or(self.root.id)
            == self.scope
    }

    /// Put in `rows` those of the elements that take the glyphs of text node
    /// `text`, at layout byte `byte`, and whose boxes the scope draws: the
    /// text's own, and the inline ones around it.
    fn rows_over_text(
        &self,
        text: RawNodeId,
        byte: usize,
        takes: &impl Fn(&Node) -> bool,
        rows: &mut Vec<Rows>,
    ) {
        rows.clear();
        let Some(parent) = self.tree.get(text).and_then(|t| t.parent) else {
            return;
        };
        if self.tree.get(parent).is_some_and(takes) {
            rows.push((None, self.inline.vertical_align_shift_at(byte)));
        }
        self.rows_around(parent, false, takes, rows);
    }

    /// Put in `rows` those of the elements around the box `id` on a line: an
    /// atomic inline, or the padding at an end of an inline element, which is
    /// that element's own (`paint::element_box_at`).
    fn rows_over_box(&self, id: u64, takes: &impl Fn(&Node) -> bool, rows: &mut Vec<Rows>) {
        rows.clear();
        if let Some((owner, _)) = crate::ifc::edge_box_owner(id) {
            self.rows_around(owner, false, takes, rows);
        } else if let Some(parent) = self.tree.get(id).and_then(|n| n.parent) {
            self.rows_around(parent, true, takes, rows);
        }
    }

    /// Add to `rows` those of the inline elements from `first` up (`first`
    /// itself only if `with_first`) that take a pointer. None are left if the
    /// scope draws none of what `first` holds.
    fn rows_around(
        &self,
        first: RawNodeId,
        with_first: bool,
        takes: &impl Fn(&Node) -> bool,
        rows: &mut Vec<Rows>,
    ) {
        let mut at = first;
        // Up to the root, or past it (an anonymous one holds the run of the
        // element it is in).
        while let Some(node) = self
            .tree
            .get(at)
            .filter(|n| at != self.root.id && n.ifc_root == Some(self.root.id))
        {
            if (with_first || at != first) && node.is_flowed_inline_element() && takes(node) {
                let shift = self.inline.element_shift(at, |id| self.tree.get(id));
                rows.push((node.computed_style.content_area_px(), shift));
            }
            if self.layered.as_ref().is_some_and(|l| l.contains(at)) {
                if at == self.scope {
                    return;
                }
                rows.clear();
            }
            let Some(up) = node.parent else { break };
            at = up;
        }
        if self.scope != self.root.id {
            rows.clear();
        }
    }

    /// Put in `text` the text range holding layout byte `byte`, and what
    /// takes its glyphs, unless it holds that range already. Bytes of no text
    /// node are the root's own.
    fn read_text_at(&self, byte: usize, takes: &impl Fn(&Node) -> bool, text: &mut TextRows) {
        if (text.start..text.end).contains(&byte) {
            return;
        }
        let ranges = &self.inline.text_ranges;
        let next = ranges.get(ranges.partition_point(|r| r.flat_end <= byte));
        match next.filter(|r| r.flat_start <= byte) {
            Some(r) => {
                (text.start, text.end) = (r.flat_start, r.flat_end);
                if r.is_br {
                    text.rows.clear();
                } else {
                    self.rows_over_text(r.node_id, byte, takes, &mut text.rows);
                }
            }
            None => {
                (text.start, text.end) = (byte, next.map_or(usize::MAX, |r| r.flat_start));
                text.rows.clear();
                if self.scope == self.root.id && takes(self.root) {
                    text.rows.push((None, 0.0));
                }
            }
        }
    }

    /// Hand `f` the rects of each glyph the scope draws and takes, and of its
    /// inline elements behind each box on the lines, or only of those that
    /// hold `point`.
    fn glyphs(
        &self,
        point: Option<(f32, f32)>,
        takes: &impl Fn(&Node) -> bool,
        mut f: impl FnMut(Rect) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        use parley::layout::PositionedLayoutItem;
        let inline = self.inline;
        let (dx, dy) = self.moved;
        let point = point.map(|(x, y)| (x - dx, y - dy));
        let mut text = TextRows::default();
        let mut around = Vec::new();
        let hand = |left: f32, right: f32, top: f32, bottom: f32, f: &mut dyn FnMut(Rect) -> _| {
            if point.is_some_and(|(_, y)| y < top || bottom < y) {
                return ControlFlow::Continue(());
            }
            f(Rect::new(
                (left + dx) as f64,
                (top + dy) as f64,
                (right + dx) as f64,
                (bottom + dy) as f64,
            ))
        };
        for line in inline.layout.lines() {
            let bytes = line.text_range();
            if self
                .window
                .is_some_and(|(s, e)| bytes.end <= s || bytes.start >= e)
            {
                continue;
            }
            let baseline = line.metrics().baseline;
            let mut hung = None;
            let mut last_run = None;
            for item in line.items() {
                let piece = match item {
                    PositionedLayoutItem::GlyphRun(piece) => piece,
                    PositionedLayoutItem::InlineBox(b) => {
                        last_run = None;
                        if b.width > 0.0
                            && point.is_none_or(|(x, _)| (b.x..b.x + b.width).contains(&x))
                        {
                            self.rows_over_box(b.id, takes, &mut around);
                            // `None` is the text's own font: a box has none.
                            for (area, shift) in &around {
                                let Some((ascent, descent)) = area else {
                                    continue;
                                };
                                let (top, bottom) =
                                    (baseline + shift - ascent, baseline + shift + descent);
                                hand(b.x, b.x + b.width, top, bottom, &mut f)?;
                            }
                        }
                        continue;
                    }
                };
                // A run is handed out once per style it holds.
                let run = piece.run();
                if last_run == Some(run.index()) {
                    continue;
                }
                last_run = Some(run.index());
                let mut right = piece.offset();
                let m = run.font_metrics();
                let rows = |&(area, shift): &Rows| {
                    let (ascent, descent) = area.unwrap_or((m.ascent, m.descent));
                    (baseline + shift - ascent, baseline + shift + descent)
                };
                if let Some((x, y)) = point {
                    // Not one of the run's glyphs, without a look at each.
                    if !(right..right + run.advance()).contains(&x) {
                        continue;
                    }
                    let run_bytes = run.text_range();
                    let (mut byte, mut holds) = (run_bytes.start, false);
                    while byte < run_bytes.end && !holds {
                        self.read_text_at(byte, takes, &mut text);
                        holds = text.rows.iter().map(rows).any(|(t, b)| t <= y && y <= b);
                        byte = text.end;
                    }
                    if !holds {
                        continue;
                    }
                }
                for cluster in run.visual_clusters() {
                    let left = right;
                    right += cluster.advance();
                    let byte = cluster.text_range().start;
                    if point.is_some_and(|(x, _)| !(left..right).contains(&x))
                        || self.window.is_some_and(|(s, e)| byte < s || byte >= e)
                    {
                        continue;
                    }
                    self.read_text_at(byte, takes, &mut text);
                    if !text.rows.is_empty() && crate::ifc::collapsible_space_at(inline, byte) {
                        let hung = hung
                            .get_or_insert_with(|| crate::ifc::LineContent::of(&line, inline).hung);
                        let mid = (left + right) as f64 / 2.0;
                        if hung.is_some_and(|(h0, h1)| (h0..h1).contains(&mid)) {
                            continue;
                        }
                    }
                    for (top, bottom) in text.rows.iter().map(rows) {
                        hand(left, right, top, bottom, &mut f)?;
                    }
                }
            }
        }
        ControlFlow::Continue(())
    }
}
