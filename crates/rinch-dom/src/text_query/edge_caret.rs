//! The caret beside an inline element's edge: its margin, border and padding,
//! which hold no byte of the text (#1426, #3870).
//!
//! **The rule.** A caret has two neighbours on its line: the content logically
//! before it and the content after it, a character or an atomic inline. At the
//! line's start or end one of them is that end of the line, which has the
//! paragraph's bidi level. The caret stands against the neighbour of the
//! **lower level**, at the side of it that faces the caret by its own
//! direction, and against the one before where the levels are equal. So at a
//! change of direction it is where the enclosing text reads on, as Chrome 159
//! draws it: at the end of `<b>code</b>` in Hebrew text it is left of `code`,
//! not after the `e`.
//!
//! - The end of the line is where its outermost letter or atomic inline ends,
//!   inside the edges there. A line's end thus has one place, never the far
//!   side of the last word (#2950): `use foo <b>bar</b>` in a right-to-left
//!   paragraph has it left of `use`.
//! - A hard break ends the line. Only after text of a higher level that runs
//!   the paragraph's way and ends the line visually too (`אב <b>12</b><br>`,
//!   left to right) is the caret against the break, past the edges.
//! - From there the caret is past each edge between the neighbour and itself
//!   that is drawn on that side of the neighbour. An edge drawn elsewhere is
//!   not passed: `</b>` in the example is at the right of `bar`.
//! - Where the neighbour after has the lower level, the caret is past every
//!   edge drawn in a row there: against the text of the higher level.
//! - Text of a higher level that runs the paragraph's way, beside text that
//!   runs against it, keeps the caret at its own side: at the end of
//!   `<b>12</b>` between Hebrew words, left to right, it is at the right of
//!   `12`, and at its start at the left (#3983).
//! - Beside an element that holds nothing, it is against that element's edges.
//!
//! A byte of the text has two carets, one for each affinity: before the
//! character after it, or after the character before it. Those are Parley's
//! (`Cursor::geometry`), with the same line ends. Between characters that run
//! on in one direction they are one place, before any edge.
//! Downstream after text of a higher level, an edge there is not passed.

use super::caret::cluster_holding;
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
    /// The nearest content. `None` at the line's end.
    content: Option<Content>,
    /// The edges between, `(element, end)`, from the caret outwards.
    edges: Vec<(u64, bool)>,
}

/// A character or an atomic inline.
struct Content {
    /// The side of it that faces the caret.
    x: f32,
    /// Its bidi level, odd where it runs right to left.
    level: u8,
    is_break: bool,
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
        let [prev, mut next] = [false, true].map(|forward| self.beside(at, after, forward));
        if prev.content.is_none() {
            // A line with a break alone has no content.
            next.content = next.content.filter(|c| !c.is_break);
        }
        let own = if end { &prev } else { &next };
        if own.edges.contains(&(element, !end)) {
            // It holds nothing on the line.
            return self.beside_own(element, end, after);
        }
        // The x beside the neighbour, whether the caret is to the right of it,
        // and the edges between.
        let (x, right, between) = match (&prev.content, &next.content) {
            (None, None) => return self.beside_own(element, end, after),
            (Some(last), None) => (self.line_end(last, true), !self.line.is_rtl(), &prev),
            (None, Some(first)) => (self.line_end(first, false), self.line.is_rtl(), &next),
            (Some(last), Some(following)) if following.is_break => {
                let edge = self.line_end(last, true);
                let along = last.level > following.level && last.level % 2 == following.level % 2;
                if along && (last.x - edge).abs() < 0.05 {
                    return Some(following.x);
                }
                (edge, !self.line.is_rtl(), &prev)
            }
            (Some(before), Some(following)) if self.is_along(before, following) => {
                (before.x, before.level % 2 == 0, &prev)
            }
            (Some(before), Some(following)) if self.is_along(following, before) => {
                (following.x, following.level % 2 == 1, &next)
            }
            (Some(before), Some(following)) if following.level < before.level => {
                return Some(self.past_all(following.x, following.level % 2 == 1));
            }
            (Some(before), Some(_)) => (before.x, before.level % 2 == 0, &prev),
        };
        Some(self.past(x, between.edges.iter().rev(), right))
    }

    /// Whether `inner` is of a higher level than `outer` and runs the
    /// paragraph's way, and `outer` does not.
    fn is_along(&self, inner: &Content, outer: &Content) -> bool {
        let along = |c: &Content| c.level % 2 == self.line.base_level().to_u8() % 2;
        inner.level > outer.level && along(inner) && !along(outer)
    }

    /// Where the line's content starts or ends, `content` being what it does
    /// so with: at its side, but for white space that hangs, where it runs
    /// with the paragraph.
    fn line_end(&self, content: &Content, end: bool) -> f32 {
        let edge = self.line.content_edge(end) + self.line.metrics().inline_min_coord;
        if content.level != self.line.base_level().to_u8() {
            edge
        } else if end != self.line.is_rtl() {
            edge.min(content.x)
        } else {
            edge.max(content.x)
        }
    }

    /// `x` moved to the right (or left) past the edge boxes of `edges`'
    /// elements, one for each entry in turn, that are drawn right against it.
    fn past<'e>(&self, x: f32, edges: impl Iterator<Item = &'e (u64, bool)>, right: bool) -> f32 {
        edges.fold(x, |x, &(owner, _)| {
            let facing = |b: &PositionedInlineBox| if right { b.x } else { b.x + b.width };
            boxes_of(&self.line)
                .filter(|b| edge_box_owner(b.id).is_some_and(|(e, _)| e == owner))
                .find(|b| (facing(b) - x).abs() < 0.05)
                .map_or(x, |b| if right { b.x + b.width } else { b.x })
        })
    }

    /// `x` moved to the right (or left) past every edge box in a row there.
    fn past_all(&self, mut x: f32, right: bool) -> f32 {
        let mut boxes: Vec<_> = boxes_of(&self.line)
            .filter(|b| is_edge_box(b.id) && b.width != 0.)
            .collect();
        if !right {
            boxes.reverse();
        }
        for b in boxes {
            let (near, far) = if right {
                (b.x, b.x + b.width)
            } else {
                (b.x + b.width, b.x)
            };
            if (near - x).abs() < 0.05 {
                x = far;
            }
        }
        x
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
                let level = drawn.bidi_level.to_u8();
                found.content = Some(Content {
                    x,
                    level,
                    is_break: false,
                });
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
            && (forward || !c.is_hard_line_break())
            && let Some(x) = crate::float_wrap::cluster_x(&c)
        {
            let right = forward == c.is_rtl();
            found.content = Some(Content {
                x: if right { x + c.advance() } else { x },
                level: c.run().bidi_level().to_u8(),
                is_break: c.is_hard_line_break(),
            });
        }
        found
    }
}
