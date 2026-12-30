//! The caret beside an inline element's edge: its margin, border and padding,
//! which hold no byte of the text (#1426, #3870).
//!
//! **The rule**, for every caret of a layout. A caret stands against the
//! content it is logically beside, on that content's line: before a character
//! at its leading side, after one at its trailing side, each by the
//! character's own direction. A byte's caret is told which by its affinity
//! (and after a forced break is always before the next line's text); a caret
//! beside an edge by the side of the edge it is on:
//!
//! - directly beside content, it stands there. Inside a padded element's end
//!   that is after its last character, and past the end before the next one;
//! - with other edges between it and the content, past each of those that is
//!   drawn on that side of the content. An edge drawn elsewhere (the element
//!   runs both ways, and its other end is the outermost) is not passed;
//! - at its line's start or end, with no content beyond it, at that end of the
//!   line in the paragraph's direction, as a byte's caret is (#2950), inside
//!   or outside the edges there;
//! - in an element that holds nothing, between its two edges.

use super::caret::{caret_x, cluster_holding};
use super::*;
use crate::ifc::{edge_box_id, edge_box_owner, is_edge_box};
use parley::InlineBoxKind;
use parley::layout::{Layout, Line, PositionedInlineBox, PositionedLayoutItem};

/// The caret at the start of inline element `element`, or at its `end`, as
/// `(x, y, height)`: on the trailing side of the edge box there (`after`), or
/// on its leading one. `ltr` gives an element's own `direction`, which says
/// which of its edges is on which side. `None` where the element has no edge
/// box there, or none on the side of the line the caret is at.
pub(crate) fn edge_caret(
    layout: &Layout<Brush>,
    element: u64,
    end: bool,
    after: bool,
    ltr: &dyn Fn(u64) -> bool,
) -> Option<(f32, f32, f32)> {
    let id = edge_box_id(element, end);
    let (index, line) = layout
        .lines()
        .enumerate()
        .find(|(_, line)| boxes_of(line).any(|b| b.id == id))?;
    let on = EdgeLine {
        layout,
        index,
        line,
        ltr,
    };
    let x = on.caret(element, end, after)?;
    let top = crate::ifc::line_top(&on.line);
    Some((x, top, crate::ifc::line_bottom(&on.line) - top))
}

fn boxes_of<'a>(line: &Line<'a, Brush>) -> impl Iterator<Item = PositionedInlineBox> + use<'a> {
    line.items().filter_map(|item| match item {
        PositionedLayoutItem::InlineBox(b) => Some(b),
        PositionedLayoutItem::GlyphRun(_) => None,
    })
}

/// What a caret is logically beside, on one side of it.
struct Beside {
    /// The x of the side of the nearest content that faces the caret, and
    /// whether that content runs right to left. `None` at the line's end.
    content: Option<(f32, bool)>,
    /// Its bidi level is the paragraph's.
    at_base: bool,
    /// The edges between, `(element, end)`, from the caret outwards.
    edges: Vec<(u64, bool)>,
}

struct EdgeLine<'a> {
    layout: &'a Layout<Brush>,
    /// The line's index.
    index: usize,
    line: Line<'a, Brush>,
    ltr: &'a dyn Fn(u64) -> bool,
}

impl EdgeLine<'_> {
    fn caret(&self, element: u64, end: bool, after: bool) -> Option<f32> {
        let id = edge_box_id(element, end);
        let at = self.layout.inline_boxes().position(|b| b.id == id)?;
        let [prev, next] = [false, true].map(|forward| self.beside(at, after, forward));
        let near = if after { &next } else { &prev };
        let (Some(before), Some(following)) = (prev.content, next.content) else {
            // The line's start or end.
            let outer = if prev.content.is_none() { &prev } else { &next };
            let inner = if prev.content.is_none() { &next } else { &prev };
            if outer.edges.is_empty() && inner.content.is_some() && !inner.at_base {
                let byte = self.layout.inline_boxes().nth(at)?.index;
                let affinity = if prev.content.is_none() {
                    Affinity::Downstream
                } else {
                    Affinity::Upstream
                };
                return Some(caret_x(self.layout, byte, affinity));
            }
            return self.beside_own(element, end, after);
        };
        if near.edges.is_empty() {
            return Some(if after { following.0 } else { before.0 });
        }
        // Out from the content of the element itself, whose edges are between.
        let (from, (x, rtl)) = if end {
            (&prev, before)
        } else {
            (&next, following)
        };
        if from.edges.iter().any(|&(_, e)| e != end) {
            return self.beside_own(element, end, after);
        }
        // The side of the content the caret is on.
        let right = end != rtl;
        Some(
            from.edges
                .iter()
                .rev()
                .fold(x, |x, &(owner, _)| match self.edge_on(owner, right) {
                    Some(b) if right && (b.x - x).abs() < 0.05 => b.x + b.width,
                    Some(b) if !right && (b.x + b.width - x).abs() < 0.05 => b.x,
                    _ => x,
                }),
        )
    }

    /// The caret drawn against the element's own edges, by the way the line
    /// runs where the element starts or ends ([`parley::InlineEdges`]).
    fn beside_own(&self, element: u64, end: bool, after: bool) -> Option<f32> {
        let id = edge_box_id(element, end);
        let rtl = boxes_of(&self.line).find(|b| b.id == id)?.is_rtl();
        let there = self.edge_on(element, end != rtl)?;
        Some(if after != rtl {
            there.x + there.width
        } else {
            there.x
        })
    }

    /// The right or left edge box of `element` on the line.
    fn edge_on(&self, element: u64, right: bool) -> Option<PositionedInlineBox> {
        let id = edge_box_id(element, right == (self.ltr)(element));
        boxes_of(&self.line).find(|b| b.id == id)
    }

    /// What is `forward` of the caret on the `after` side of the layout's
    /// inline box `at`, or behind it.
    fn beside(&self, at: usize, after: bool, forward: bool) -> Beside {
        let boxes: Vec<_> = self.layout.inline_boxes().collect();
        let byte = boxes[at].index;
        let mut found = Beside {
            content: None,
            at_base: true,
            edges: Vec::new(),
        };
        let from = at + usize::from(after);
        let there: Vec<_> = if forward {
            boxes[from..]
                .iter()
                .take_while(|b| b.index == byte)
                .collect()
        } else {
            let before = boxes[..from].iter().rev();
            before.take_while(|b| b.index == byte).collect()
        };
        let base = self.line.base_level();
        for b in there {
            // Struts, floats and out-of-flow boxes take no room.
            if b.kind != InlineBoxKind::InFlow {
                continue;
            }
            if is_edge_box(b.id) {
                if let Some(owner) = edge_box_owner(b.id) {
                    found.edges.push(owner);
                }
                continue;
            }
            // An atomic inline, on this line or the next.
            if let Some(drawn) = boxes_of(&self.line).find(|d| d.id == b.id) {
                let right = forward == drawn.is_rtl();
                let x = if right {
                    drawn.x + drawn.width
                } else {
                    drawn.x
                };
                found.content = Some((x, drawn.is_rtl()));
                found.at_base = drawn.bidi_level == base;
            }
            return found;
        }
        let cluster = if forward {
            cluster_holding(self.layout, byte)
        } else {
            byte.checked_sub(1)
                .and_then(|byte| cluster_holding(self.layout, byte))
        };
        if let Some(c) = cluster
            && c.path().line_index() == self.index
            && !c.is_hard_line_break()
            && let Some(x) = crate::float_wrap::cluster_x(&c)
        {
            let right = forward == c.is_rtl();
            found.content = Some((if right { x + c.advance() } else { x }, c.is_rtl()));
            found.at_base = c.run().bidi_level() == base;
        }
        found
    }
}
