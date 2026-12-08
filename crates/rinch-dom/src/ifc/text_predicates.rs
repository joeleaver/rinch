//! Text indent and node predicates used by IFC setup: white-space-only text, grid containers, first
//! formatted lines.

use super::*;

/// Whether `node` is a grid container whose text runs are anonymous grid
/// items (CSS Grid 1 §6.1, #2411): a block-level `display: grid` element that
/// is not a table (which `display_from_stylo` maps to a grid, and
/// `table_layout` lays out) and not a control or replaced element (which has
/// no inner display, #1288).
/// The `text-indent` an IFC root's lines are broken with (#2628), in px, and
/// its `each-line` and `hanging`.
///
/// A percentage is of the root's content width: the paint layout's
/// `align_width`, or the room a measure is given. Where the measure is of a
/// box being sized to fit (a float, an inline-block, an absolutely
/// positioned box with no width), it is cyclic and counts 0, as in Chrome
/// 157 (a `13%` float holding `alpha beta` is 79.03 wide, then laid out at
/// that width with 10.27 of indent); that measure is cached apart
/// ([`AtomicContributions::fitted`]), so a measure at the same width that is
/// not sizing the box does not read its lines.
///
/// An anonymous block box holds its container's first formatted line only
/// when no in-flow box comes before it (an out-of-flow one may): text after
/// a block child, even an empty one, is not indented (Chrome 157).
pub(crate) fn text_indent_of(
    nodes: &crate::node_slab::NodeSlab,
    root_id: RawNodeId,
    max_width: Option<f32>,
    align_width: Option<AlignWidth>,
    atomic: Option<&AtomicContributions<'_>>,
) -> (f32, parley::IndentOptions) {
    let ti = nodes[root_id].computed_style.text_indent;
    let none = (0.0, parley::IndentOptions::default());
    if ti.is_zero() || !holds_first_formatted_line(nodes, root_id) {
        return none;
    }
    let basis = if !ti.has_percentage() {
        0.0
    } else if let Some(a) = align_width {
        a.width
    } else if let Some(w) = atomic.and_then(|a| a.known_width) {
        w
    } else if let Some(a) = atomic.filter(|a| a.percent_cyclic) {
        a.fitted.set(true);
        0.0
    } else {
        max_width.filter(|w| w.is_finite()).unwrap_or(0.0)
    };
    (ti.resolve(basis), ti.options())
}

/// Whether IFC root `root_id` holds its block container's first formatted
/// line: always, but for an anonymous block box with an in-flow box before
/// it in its container ([`text_indent_of`]).
pub(super) fn holds_first_formatted_line(
    nodes: &crate::node_slab::NodeSlab,
    root_id: RawNodeId,
) -> bool {
    let node = &nodes[root_id];
    if !node.is_anonymous_block_box {
        return true;
    }
    let Some(container) = node.parent else {
        return true;
    };
    for &kid in RinchDocument::box_tree_children(nodes, container).iter() {
        if kid == root_id {
            return true;
        }
        let Some(k) = nodes.get_live(kid) else {
            continue;
        };
        match k.inline_flow_role() {
            InlineFlowRole::Comment | InlineFlowRole::NoBox | InlineFlowRole::OutOfFlow => {}
            _ => return false,
        }
    }
    true
}

pub(crate) fn is_grid_container(node: &Node) -> bool {
    use crate::computed_style::values::{DisplayValue, TablePart};
    node.computed_style.display == DisplayValue::Grid
        && node.computed_style.table_part == TablePart::None
        && !crate::replaced::ignores_inner_display(node)
}

/// Whether `node` is a text node holding only white space: "characters that
/// can be affected by the white-space property" (CSS Grid 1 §6.1, CSS Flexbox
/// 1 §4), which CSS Text 3 §4.1 lists as spaces, tabs and segment breaks (and a
/// form feed, which Chrome drops with them). An
/// empty text node counts (it holds no other character). A text run of these
/// alone in a grid or flex container is not rendered, whatever its
/// `white-space` (#2443).
pub(crate) fn is_white_space_text(node: &Node) -> bool {
    node.text_content().is_some_and(is_white_space_only)
}

/// Whether text node `id` is white space right after a cell that stands in
/// an anonymous inline-table (`table_layout::wrap_cell_in_inline_table`),
/// past comments and other white space: Chrome 157 takes such a text node
/// into the anonymous table, where white space is dropped, so neither the
/// space between two cells (`<span cell>12</span> <span cell>34</span>`)
/// nor the one before an element after a cell is laid out. Text that
/// starts with a space keeps it (`<span cell>12</span> y`), and so does a
/// space before a cell.
pub(crate) fn is_blank_after_inline_cell(
    nodes: &crate::node_slab::NodeSlab,
    id: RawNodeId,
) -> bool {
    let Some(node) = nodes.get(id) else {
        return false;
    };
    if !is_white_space_text(node) {
        return false;
    }
    // Such a cell's parent is an inline, or a row (`display: contents`) in
    // one: a block's blank text, the common case, is not looked at further.
    use crate::computed_style::values::DisplayValue;
    node.parent.and_then(|p| nodes.get(p)).is_some_and(|p| {
        matches!(
            p.computed_style.display,
            DisplayValue::Inline | DisplayValue::Contents
        )
    }) && crate::table_layout::follows_inline_cell_in(nodes, id)
}

/// Whether `text` holds nothing but spaces, tabs, segment breaks and form
/// feeds, which Chrome drops between flex and grid items as it drops a space
/// (#2443). A no-break space is not white space here: it is text.
pub(crate) fn is_white_space_only(text: &str) -> bool {
    text.chars()
        .all(|c| matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}'))
}

/// A space or tab that is not a no-break space nor a `break-spaces` one: a
/// run of them has one opportunity ([`wrap_allowed_after`]).
pub(super) fn is_plain_space(u: &LineUnit) -> bool {
    u.space && !u.nbsp && !u.breaks
}

/// Chrome's soft wrap opportunity after a run of spaces, whatever follows
/// (Blink's `NextBreakablePosition`): UAX #14 has none before a zero-width
/// space (LB7) or a closing punctuation mark (LB13). parley's breaker is
/// handed it ([`CHROME_LINE_BREAKS`]), and [`TextBreaks`] agrees.
pub(super) fn space_run_break(before: char, after: char) -> bool {
    before == ' ' && !matches!(after, ' ' | '\t')
}

/// [`space_run_break`] at `byte` of `text`.
pub(super) fn after_a_space_run(text: &str, byte: usize) -> bool {
    byte > 0
        && text.as_bytes().get(byte - 1) == Some(&b' ')
        && text[byte..]
            .chars()
            .next()
            .is_some_and(|after| space_run_break(' ', after))
}
