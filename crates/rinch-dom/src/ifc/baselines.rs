//! Baselines of atomic inlines and text layouts, and the vertical-align helpers that use them.

use super::*;

/// Where the first line of `layout` sits its baseline, from the top of the
/// layout — the content-box top of the box it was measured for. `None` when it
/// laid out no line, or only the empty line of an IFC with no content
/// ([`EMPTY_IFC_BOX`]), which has no line box (CSS 2.1 §9.4.2), as
/// [`last_line_baseline`] skips it (#2475): a flex item holding only
/// collapsible spaces has no baseline, and an `inline-flex` whose first item
/// it is synthesizes one from that item's border box (#2580).
pub(crate) fn first_line_baseline(layout: &parley::layout::Layout<Brush>) -> Option<f32> {
    if layout.inline_boxes().any(|b| b.id == EMPTY_IFC_BOX) {
        return None;
    }
    layout.lines().next().map(|line| line.metrics().baseline)
}

/// Its last line's baseline, from the layout's top (`None` when it has no
/// line): an `inline-block`'s baseline is its last line box's (CSS 2.1
/// §10.8.1, #663).
///
/// An IFC with no content ([`EMPTY_IFC_BOX`]: collapsible spaces, a comment,
/// an out-of-flow box) has no line box in CSS (§9.4.2), so it has no
/// baseline either, though parley lays out one empty line. Counted, the
/// anonymous block holding the spaces after an inline-block's last block
/// child put the inline-block's baseline at its bottom, and the line it sat
/// in grew by the strut's descent:
/// `<span style="display: inline-block"><p>a</p><div>b</div> </span>` stood
/// 5px taller than in Chrome 157, which takes the `<div>`'s line (#2475).
pub(crate) fn last_line_baseline(layout: &parley::layout::Layout<Brush>) -> Option<f32> {
    if layout.inline_boxes().any(|b| b.id == EMPTY_IFC_BOX) {
        return None;
    }
    layout.lines().last().map(|line| line.metrics().baseline)
}

/// Atomic inline `id`'s baseline from its border-box top, read from the
/// Taffy layout its detached compute just made (#663): what parley 0.12 lines
/// the box up by (`InlineBox::baseline`) against the line's strut.
///
/// - an `inline-flex` / `inline-grid` takes its **first** baseline, the first
///   in-flow item's (css-flexbox-1 §8.5, css-grid-1 §11.8; approximated: no
///   baseline alignment groups, no reordering);
/// - any other atomic inline (an `inline-block`, a `<button>`) its **last**
///   line box's, found through its last in-flow block child that has one, or
///   none — lined up by its bottom edge — when it has no line box or its
///   `overflow` is neither `visible` nor `clip` (CSS 2.1 §10.8.1);
/// - a range input its border-box bottom (#3738);
/// - a replaced element and any other form control with no line of its own,
///   none.
pub(crate) fn atomic_inline_baseline(tree: &crate::node::NodeTree, id: RawNodeId) -> Option<f32> {
    use crate::computed_style::{DisplayValue, OverflowValue};
    let node = tree.nodes.get(id)?;
    let taffy_id = tree.taffy.taffy_of_node(node.id)?;
    let style = &node.computed_style;
    let first = matches!(
        style.display,
        DisplayValue::InlineFlex | DisplayValue::InlineGrid
    );
    let clips = |o: OverflowValue| !matches!(o, OverflowValue::Visible | OverflowValue::Clip);
    if let Some(NodeContext::FormControl(_)) = tree.taffy.get_node_context(taffy_id) {
        let height = tree.taffy.unrounded_layout(taffy_id).size.height;
        // A range input stands on its border-box bottom, its bottom margin
        // below the baseline (Chrome 159, padded and bordered alike; #3738).
        if crate::form_control::step::is_range_input(node) {
            return Some(height);
        }
        return crate::form_control::input_baseline(node, height);
    }
    // An inline alt placeholder (#2309) is an inline-block of its text, on
    // its last line's baseline, as Chrome's alt container is.
    if let Some(NodeContext::Image(image)) = tree.taffy.get_node_context(taffy_id)
        && image.natural.is_none()
        && let Some(alt) = &image.alt
        && alt.inline
    {
        let layout = tree.taffy.unrounded_layout(taffy_id);
        let content = layout.size.width
            - layout.padding.left
            - layout.padding.right
            - layout.border.left
            - layout.border.right;
        return Some(layout.border.top + layout.padding.top + alt.last_baseline(content));
    }
    // A cell standing in an anonymous inline-table
    // (`table_layout::wrap_cell_in_inline_table`): the table's baseline is
    // its row's, the cell's first line when the cell is baseline-aligned,
    // else the bottom of its content box (CSS 2.1 §17.5.3; Chrome 157 sits a
    // `vertical-align: middle` cell's content bottom on the line's
    // baseline). A cell with no line has its content bottom too.
    if let Some(align) = style.anonymous_inline_table {
        let first_line = (align == VerticalAlignValue::Baseline)
            .then(|| taffy_baseline(tree, taffy_id, true, 0))
            .flatten();
        let layout = tree.taffy.unrounded_layout(taffy_id);
        return first_line.or(Some(
            layout.size.height - layout.padding.bottom - layout.border.bottom,
        ));
    }
    if !first && (clips(style.overflow_x) || clips(style.overflow_y)) {
        return None;
    }
    taffy_baseline(tree, taffy_id, first, 0)
}

/// [`atomic_inline_baseline`]'s walk over the Taffy subtree at `taffy_id`:
/// its first (`first`) or last line's baseline, from its border-box top.
fn taffy_baseline(
    tree: &crate::node::NodeTree,
    taffy_id: taffy::NodeId,
    first: bool,
    depth: usize,
) -> Option<f32> {
    // Deep enough for any real tree; a cycle cannot happen, a pathological
    // nesting just lines the box up by its bottom.
    if depth > 256 {
        return None;
    }
    let taffy = &tree.taffy;
    let layout = taffy.unrounded_layout(taffy_id);
    let top = layout.padding.top + layout.border.top;
    let leaf = match taffy.get_node_context(taffy_id) {
        Some(NodeContext::InlineRoot(root)) => Some(*root),
        Some(NodeContext::Text(text)) => Some(*text),
        _ => None,
    };
    if let Some(leaf) = leaf {
        let width = layout.size.width
            - layout.padding.left
            - layout.padding.right
            - layout.border.left
            - layout.border.right;
        // The measure at the width it has; the closest one when Taffy clamped
        // the measured width (a box `380` wide whose line measured 380.86),
        // the newest of equally close ones.
        let height = layout.size.height
            - layout.padding.top
            - layout.padding.bottom
            - layout.border.top
            - layout.border.bottom;
        let off = |e: &crate::node::LineBaselines| (e.0 - width).abs() + (e.1 - height).abs();
        let nearest = |entries: Option<&Vec<crate::node::LineBaselines>>| {
            entries?
                .iter()
                .rev()
                .min_by(|a, b| off(a).total_cmp(&off(b)))
                .copied()
        };
        let exact = |e: &crate::node::LineBaselines| off(e) <= 0.5;
        // The records since the root's content last changed come first; the
        // ones from before it (`AtomicInlineCaches::stale_line_baselines`) answer only
        // for the box's exact size, which a later compute that Taffy answered
        // from its cache may not have measured again (#896).
        let current = nearest(tree.atomic.atomic_line_baselines.get(&leaf));
        let stale = nearest(tree.atomic.stale_line_baselines.get(&leaf));
        let entry = match (current, stale) {
            (Some(c), _) if exact(&c) => c,
            (_, Some(s)) if exact(&s) => s,
            (Some(c), _) => c,
            (None, s) => s?,
        };
        let entry = &entry;
        // Measured at the width the box has, the line is where that measure
        // put it — a box whose declared height its lines overflow included
        // (its baseline is its last line's, below its bottom). Measured at
        // another width (Taffy answered the layout from a cache the records
        // no longer match exactly), a last line keeps its distance from the
        // content bottom — when the content is what makes the box as tall as
        // it is. A box with a declared `height` or `min-height` is not
        // measured at its own width at all (Taffy needs no measure for a
        // leaf whose size is known), and its lines stand at the top of its
        // content box however tall it is: counted up from its bottom, a 40px
        // box's one line was 20px too low, which only a zero top margin hid
        // (review of #2308: `margin-top: -10px` put the box 10px above its
        // line).
        let same_width = (entry.0 - width).abs() <= 0.5;
        let content_sized = taffy.style(taffy_id).is_ok_and(|s| {
            // A content keyword floor is the content's height: still content-sized
            let min = s.min_size.height;
            s.size.height == taffy::Dimension::auto()
                && (min == taffy::Dimension::auto()
                    || (min.is_sizing_keyword() && !min.is_stretch()))
        });
        return if first {
            entry.2
        } else if same_width || !content_sized {
            entry.3
        } else {
            entry.3.map(|b| height - (entry.1 - b))
        }
        .map(|b| top + b);
    }
    let count = taffy.child_count(taffy_id);
    let in_flow = |child: taffy::NodeId| {
        let style = taffy.style(child).ok();
        style.is_some_and(|s| {
            s.display != taffy::Display::None && s.position != taffy::Position::Absolute
        })
    };
    // A block container's last baseline skips its table children, at any
    // depth through block containers: Chrome 157 lines an inline-block up by
    // the last line box *outside* a table (`<p>` then `<table>`: the `<p>`'s
    // line), or by its bottom when there is none, a caption or `display:
    // table` alike (#2475). A flex or grid container's items are not
    // skipped.
    let skips_tables = !first
        && taffy
            .style(taffy_id)
            .is_ok_and(|s| s.display == taffy::Display::Block);
    let is_table = |child: taffy::NodeId| {
        tree.dom_node_of(child)
            .and_then(|id| tree.nodes.get(id))
            .is_some_and(|n| n.computed_style.table_part == crate::computed_style::TablePart::Table)
    };
    let at = |i: usize| -> Option<f32> {
        let child = taffy.child_at_index(taffy_id, i).ok()?;
        if !in_flow(child) || (skips_tables && is_table(child)) {
            return None;
        }
        let y = taffy.unrounded_layout(child).location.y;
        taffy_baseline(tree, child, first, depth + 1).map(|b| y + b)
    };
    // A flex container's first baseline is its first item's, and an item with
    // none has one synthesized from its border box: its bottom edge
    // (css-flexbox-1 §8.5, css-align-3 §9.1). An `inline-flex` whose first
    // item is empty or holds only collapsible spaces sits that item's bottom
    // on the line, as Chrome 157 does; rinch went on to the next item's line
    // (#2580). Only where the first item in DOM order is the one Chrome
    // picks: not when an item is baseline-aligned (its baseline wins), the
    // direction is reversed or an item has a non-zero `order` (the startmost
    // item is then another, and rinch does not reorder items); those keep the
    // search for the first item with a line, which matches Chrome 157 in the
    // shapes pinned by `inline_flex_first_baseline_2580_tests.rs`.
    let flex = taffy
        .style(taffy_id)
        .ok()
        .filter(|s| first && s.display == taffy::Display::Flex);
    if let Some(container) = flex {
        let items: Vec<taffy::NodeId> = (0..count)
            .filter_map(|i| taffy.child_at_index(taffy_id, i).ok())
            .filter(|&child| in_flow(child))
            .collect();
        let baseline_aligned = |child: taffy::NodeId| {
            taffy.style(child).is_ok_and(|s| {
                s.align_self
                    .or(container.align_items)
                    .is_some_and(|a| a.keyword() == taffy::style::AlignItemsKeyword::Baseline)
            })
        };
        let ordered = |child: taffy::NodeId| {
            tree.dom_node_of(child)
                .and_then(|id| tree.nodes.get(id))
                .is_some_and(|n| n.computed_style.order != 0)
        };
        let reversed = matches!(
            container.flex_direction,
            taffy::FlexDirection::RowReverse | taffy::FlexDirection::ColumnReverse
        );
        let in_dom_order = !reversed && !items.iter().any(|&c| baseline_aligned(c) || ordered(c));
        if let (true, Some(&item)) = (in_dom_order, items.first()) {
            let item_layout = taffy.unrounded_layout(item);
            let baseline = taffy_baseline(tree, item, true, depth + 1);
            return Some(item_layout.location.y + baseline.unwrap_or(item_layout.size.height));
        }
    }
    let found = if first {
        (0..count).find_map(at)
    } else {
        (0..count).rev().find_map(at)
    };
    found.or_else(|| marker_line_baseline(tree, taffy_id).map(|b| top + b))
}

/// The baseline of the line an empty list item's outside marker stands in
/// (`RareLayout::marker_line_floor`): an item with no line box of its own is given
/// the marker's line, at the top of its content box, and lines an
/// `inline-block` list up by it as Chrome 157 does — by the bottom edge, the
/// line around `<ul style="display: inline-block"><li></li></ul>` stood 25px
/// tall where Chrome's is 20.
fn marker_line_baseline(tree: &crate::node::NodeTree, taffy_id: taffy::NodeId) -> Option<f32> {
    let dom = tree.dom_node_of(taffy_id)?;
    let node = tree.nodes.get(dom)?;
    node.rare_layout().marker_line_floor?;
    let marker = node.children.iter().copied().find(|&c| {
        tree.nodes
            .get(c)
            .is_some_and(|n| n.is_pseudo_element && n.tag() == Some("rinch-marker"))
    })?;
    // The marker's text is measured either as its own IFC or as a text leaf.
    let text = tree.nodes.get(marker)?.children.first().copied();
    [Some(marker), text]
        .into_iter()
        .flatten()
        .find_map(|id| tree.atomic.atomic_line_baselines.get(&id)?.last()?.2)
}

/// The `white-space-collapse` parley 0.12 is handed for an element's text:
/// which of its spaces hang at a line's end (CSS Text 4 §4.3). rinch
/// collapses white space itself ([`IfcText`]), so everything parley sees is
/// preserved — `Preserve` (hangs at a soft wrap, and only as far as it
/// overflows before a forced break or the end) — except `break-spaces`, whose
/// spaces never hang (`BreakSpaces`, #1043).
pub(crate) fn white_space_hanging(
    white_space: crate::computed_style::WhiteSpaceValue,
) -> parley::style::WhiteSpaceCollapse {
    match white_space {
        crate::computed_style::WhiteSpaceValue::BreakSpaces => {
            parley::style::WhiteSpaceCollapse::BreakSpaces
        }
        _ => parley::style::WhiteSpaceCollapse::Preserve,
    }
}

/// An atomic inline's top and bottom margins, in CSS px: its line lines up
/// its **margin box** (CSS 2.1 §10.8: the height of an inline-block's or a
/// replaced element's inline box is its margin box's), so they grow the line,
/// and a box with no baseline sits its bottom margin edge on it. A `<img
/// style="margin-bottom: 16px">` in a line of its own took 16px less in
/// rinch than in Chrome (#1405). `auto` is 0; a percentage (of the
/// containing block's width) is not resolved and counts 0. The horizontal
/// margins are still left out (#1405).
pub(crate) fn atomic_vertical_margins(style: &crate::computed_style::ComputedStyle) -> (f32, f32) {
    use crate::computed_style::LengthPercentageAutoValue as M;
    let px = |m: M| match m {
        M::Length(px) => px,
        _ => 0.0,
    };
    (px(style.margin_top), px(style.margin_bottom))
}

/// An atomic inline's `vertical-align` as parley 0.12 lines a box up by it
/// (CSS 2.1 §10.8.1; #663): every keyword, and a length or percentage (of the
/// box's own `line-height`) raising it. Before 0.12 an atomic inline sat on
/// the baseline whatever it declared. A text span's `vertical-align` is a
/// parley length too ([`RinchDocument::span_vertical_align`], #1357).
pub(crate) fn atomic_vertical_align(
    style: &crate::computed_style::ComputedStyle,
    scale: f32,
) -> parley::style::VerticalAlign {
    use parley::style::VerticalAlign as V;
    match style.vertical_align {
        VerticalAlignValue::Baseline => V::BASELINE,
        VerticalAlignValue::Sub => V::SUB,
        VerticalAlignValue::Super => V::SUPER,
        VerticalAlignValue::Top => V::TOP,
        VerticalAlignValue::Bottom => V::BOTTOM,
        VerticalAlignValue::Middle => V::MIDDLE,
        VerticalAlignValue::TextTop => V::TEXT_TOP,
        VerticalAlignValue::TextBottom => V::TEXT_BOTTOM,
        VerticalAlignValue::LengthPercentage(lp) => {
            V::length(lp.resolve(style.line_height_px()) * scale)
        }
    }
}

/// Whether `v` is a `vertical-align` keyword parley places by font metrics
/// or by the line rather than by a shift rinch computes (#1357).
pub(crate) fn is_metrics_vertical_align(v: VerticalAlignValue) -> bool {
    matches!(
        v,
        VerticalAlignValue::Top
            | VerticalAlignValue::Middle
            | VerticalAlignValue::Bottom
            | VerticalAlignValue::TextTop
            | VerticalAlignValue::TextBottom
    )
}

/// A measure's `LayoutOutput` with its first baseline (#1013).
///
/// `compute_leaf_layout` reports `Baselines::NONE` whatever the measure did, so
/// Taffy synthesized every text leaf's and IFC root's baseline from its bottom
/// border edge, and `align-items: baseline` in a flex or grid row lined items
/// up by their bottoms. Taffy measures a baseline from the **border-box** top
/// (`flexbox.rs` adds only the item's top margin), so the content-box baseline
/// gets the box's top padding and border, resolved exactly as
/// `compute_leaf_layout` resolves them. A block container above the leaf needs
/// nothing: Taffy's block algorithm propagates its first in-flow child's.
pub(crate) fn with_first_baseline(
    mut out: taffy::LayoutOutput,
    inputs: &taffy::LayoutInput,
    style: &taffy::Style,
    content_baseline: Option<f32>,
) -> taffy::LayoutOutput {
    if let Some(baseline) = content_baseline {
        use taffy::{CoreStyle, ResolveOrZero};
        let pw = inputs.parent_size.width;
        let padding = style.padding().resolve_or_zero(pw, |_, _| 0.0);
        let border = style.border().resolve_or_zero(pw, |_, _| 0.0);
        out.baselines.first = Some(padding.top + border.top + baseline);
    }
    out
}
