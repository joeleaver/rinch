//! Edge, empty and float placeholder boxes: the inline-box ids that stand for an inline element's
//! edges, empty IFCs and floats in a Parley layout.

use super::*;

/// The bit an **edge box**'s parley id carries (#1426).
///
/// parley 0.11.1 has no per-span padding, so the room a `display: inline`
/// element's inline-start margin, border and padding take on its first line,
/// and its inline-end ones on its last, is an `InlineBox` of that width and
/// no height pushed before and after its content
/// ([`IfcText::push_edge_box`]). Such a box holds no node: its id is this bit,
/// [`EDGE_BOX_END`] for the end box, and the owner's node id (a
/// [`RawNodeId`]: its generation in the high 32 bits, its slot below these two
/// bits), so that the id cannot name a real node. Every walker of a layout's
/// inline boxes that maps a box to a node asks [`is_edge_box`] first.
pub const EDGE_BOX: u64 = 1 << 31;
/// Set with [`EDGE_BOX`] on an element's inline-end box.
pub const EDGE_BOX_END: u64 = 1 << 30;

/// The id of the zero-size out-of-flow box an IFC with no content at all
/// (no text, no inline box) is handed: parley 0.12 gives a layout with no
/// items one line holding the root's strut, kept for a caret, where CSS 2.1
/// §9.4.2 makes such a line box zero-height (Chrome 153: a block holding only
/// collapsible spaces, a comment, an empty `<span>` or an out-of-flow box is
/// 0 tall). With one item that is no content parley makes the line invisible.
/// It reads as an edge box ([`is_edge_box`]) of an owner no node has, so
/// every walker skips it.
pub const EMPTY_IFC_BOX: u64 = EDGE_BOX | EDGE_BOX_END | (EDGE_BOX_END - 1);

/// The id of the zero-size box an inline element that holds no text and no
/// inline box is handed ([`IfcText::push_empty_inline_box`], #1463): parley
/// adds a span box to a line only from what the span holds, and CSS 2.1
/// §10.8.1 gives every inline box on the line its strut, glyphs or not
/// (Chrome 157: `x <span style="font-size: 32px"></span>y` lowers its line's
/// baseline). A `Strut` box, or an `OutOfFlow` one where the element cuts
/// shaping (#2470), so it makes no line content (a line of only empty spans
/// stays 0 tall, §9.4.2). Like [`EMPTY_IFC_BOX`], an edge box of an owner no
/// node has.
pub const EMPTY_INLINE_BOX: u64 = EDGE_BOX | EDGE_BOX_END | (EDGE_BOX_END - 2);

/// Whether an inline box id is an edge box ([`EDGE_BOX`]) rather than an
/// atomic inline's node id.
pub fn is_edge_box(id: u64) -> bool {
    id & EDGE_BOX != 0
}

/// Set with [`EDGE_BOX`] on a float's box: where a float stands in the
/// content, which the line breaker places when it reaches it (`float_wrap`).
/// An edge box to every walker that skips edge boxes, and no element's edge
/// ([`edge_box_owner`] answers `None`): it takes no room on a line, and the
/// float's own box is laid out by Taffy.
pub const FLOAT_BOX: u64 = 1 << 29;

/// The owner of an edge box and whether it is the inline-end one. `None`
/// for a float's box ([`FLOAT_BOX`]).
pub(crate) fn edge_box_owner(id: u64) -> Option<(RawNodeId, bool)> {
    (is_edge_box(id) && id & FLOAT_BOX == 0)
        .then_some((id & !(EDGE_BOX | EDGE_BOX_END), id & EDGE_BOX_END != 0))
}

/// The id of the box marking where float `float` stands ([`FLOAT_BOX`]).
pub(crate) fn float_box_id(float: RawNodeId) -> u64 {
    debug_assert!(crate::node_slab::slot_of(float) < FLOAT_BOX as usize);
    EDGE_BOX | FLOAT_BOX | float
}

/// The float a [`FLOAT_BOX`] box stands for.
pub(crate) fn float_box_node(id: u64) -> Option<RawNodeId> {
    (id & (EDGE_BOX | FLOAT_BOX) == EDGE_BOX | FLOAT_BOX).then_some(id & !(EDGE_BOX | FLOAT_BOX))
}

/// Push `b` into `builder`. parley's `TreeBuilder` (0.11.1, and 0.12 still) commits the text
/// pushed so far only before an `InFlow` box, and gives any box the length of
/// the committed text as its position: a float's box (`CustomOutOfFlow`)
/// would stand before all of the text since the last span. An empty span
/// commits it first (the builder is in `Preserve` mode, so the white space is
/// untouched).
pub(super) fn push_inline_box(builder: &mut parley::TreeBuilder<'_, Brush>, b: &parley::InlineBox) {
    if b.kind != parley::InlineBoxKind::InFlow {
        builder.push_style_modification_span(std::iter::empty());
        builder.pop_style_span();
    }
    builder.push_inline_box(b.clone());
}

/// Whether `layout` holds a float's box: its line breaking must consume
/// them (`skip_float_boxes`), or parley yields the same box for ever.
pub(crate) fn has_float_boxes(layout: &parley::Layout<Brush>) -> bool {
    layout
        .inline_boxes()
        .any(|b| b.kind == parley::InlineBoxKind::CustomOutOfFlow)
}

/// The breaker's next line, past every float box it stops at
/// (`CustomOutOfFlow`, [`FLOAT_BOX`]), each taking no room. parley hands such
/// a box to the caller and does not move past it until the caller appends
/// it: a loop that only asked for the next line would get the same box back
/// for ever. [`hang_pass`] places floats where it meets them; every other
/// loop over a breaker comes through here.
pub(super) fn skip_float_boxes(
    breaker: &mut parley::layout::BreakLines<'_, Brush>,
) -> Option<parley::layout::YieldData> {
    loop {
        match breaker.break_next() {
            Some(parley::layout::YieldData::InlineBoxBreak(b)) => {
                breaker
                    .state_mut()
                    .append_inline_box_to_line(b.advance, 0.0, 0.0);
            }
            other => return other,
        }
    }
}

/// An edge box's id ([`EDGE_BOX`]).
pub(crate) fn edge_box_id(owner: RawNodeId, end: bool) -> u64 {
    debug_assert!(crate::node_slab::slot_of(owner) < EDGE_BOX_END as usize);
    EDGE_BOX | if end { EDGE_BOX_END } else { 0 } | owner
}

/// The room a `display: inline` element takes before its content on its
/// first line and after it on its last (#1426): its inline-start and
/// inline-end margin + border + padding, in CSS px, `(start, end)`. With
/// `ltr` false the start is the right side. A percentage margin or padding is
/// taken as 0 (its basis is the containing block's width, which the IFC does
/// not know when it is built).
///
/// A side is `None` when its margin, border and padding are all 0, and
/// `Some` otherwise, whatever they add up to: a negative margin takes room
/// back, pulling what follows over the element's edge, and a side with any
/// of the three non-zero makes an empty element's line non-empty — Blink's
/// `IsInlineBoxStartEmpty` / `IsInlineBoxEndEmpty` (Chrome 156: an empty
/// `<span style="margin-left:-5px">` gives a line, and so does
/// `margin-left:-5px; padding-left:5px`, which sums to 0; #2406).
pub(crate) fn inline_edge_widths(
    cs: &crate::computed_style::ComputedStyle,
    ltr: bool,
) -> (Option<f32>, Option<f32>) {
    use crate::computed_style::BorderStyleValue as S;
    use crate::computed_style::LengthPercentageAutoValue as M;
    let margin = |m: M| match m {
        M::Length(px) => px,
        _ => 0.0,
    };
    let border = |w: f32, s: S| {
        if matches!(s, S::None | S::Hidden) {
            0.0
        } else {
            w
        }
    };
    let side = |parts: [f32; 3]| parts.iter().any(|&p| p != 0.0).then(|| parts.iter().sum());
    let left = side([
        margin(cs.margin_left),
        border(cs.border_left_width.to_px(), cs.border_left_style),
        cs.padding_left.to_px(),
    ]);
    let right = side([
        margin(cs.margin_right),
        border(cs.border_right_width.to_px(), cs.border_right_style),
        cs.padding_right.to_px(),
    ]);
    if ltr { (left, right) } else { (right, left) }
}
