//! A text control's scroll: a single-line `<input>`'s horizontal one
//! (#1721) and a `<textarea>`'s vertical one (#827), its extent, the caret
//! reveal, and the caret rects drawn through it.

use super::*;
/// How far a text control's text is scrolled, `(x, y)` in logical px: a
/// single-line `<input>`'s horizontal scroll ([`input_scroll_x`]), or a
/// `<textarea>`'s vertical one — its scroll container offset
/// (`Node::scroll_offset`, which the wheel, a scrollbar drag, `scrollTop` and
/// the caret reveal ([`reveal_caret`]) write), held inside the range its
/// text has now (`displayed_metrics`) so a value that shrank since the last
/// layout is not drawn scrolled past its end. Every consumer of the field's
/// text geometry asks this (#827).
pub fn field_scroll(
    tree: &NodeTree,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    node_id: RawNodeId,
) -> (f32, f32) {
    let Some(node) = tree.get(node_id) else {
        return (0.0, 0.0);
    };
    if is_single_line(node) {
        return (input_scroll_x(tree, font_cx, layout_cx, node_id), 0.0);
    }
    if node.tag() != Some("textarea") {
        return (0.0, 0.0);
    }
    // Shaped (and kept for the wheel's extent) even at no scroll: paint asks
    // every frame, so a textarea the wheel has never moved still has one.
    let height = textarea_text_height(tree, font_cx, layout_cx, node_id);
    let max = (height - content_height(node)).max(0.0);
    (0.0, (node.scroll_offset.1 as f32).clamp(0.0, max))
}

/// A `<textarea>`'s text height in logical px, as [`displayed_metrics`]
/// shapes it (and keeps it, for [`textarea_scroll_extent`]). 0 for an empty
/// one: a placeholder never scrolls.
pub(super) fn textarea_text_height(
    tree: &NodeTree,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    node_id: RawNodeId,
) -> f32 {
    let Some(node) = tree.get(node_id) else {
        return 0.0;
    };
    let value = control_value(&tree.nodes, node_id).unwrap_or_default();
    let (text, caret) = displayed_text(node, &value);
    match caret {
        Some(caret) => displayed_metrics(node, &text, caret, font_cx, layout_cx, tree).3,
        None => {
            if let Some(caches) = node.form_caches() {
                caches.input_line_metrics.set(None);
            }
            0.0
        }
    }
}

/// A `<textarea>`'s scrollable text height in logical px — its content
/// extent as a scroll container, which `paint::scrollbar::content_extents`
/// (the wheel, the bars, `scroll_height`, layout's clamp) reads (#827). The
/// height of the text as last shaped for its scroll — by paint, every caret
/// move, and layout's clamp ([`refresh_textarea_extent`]); `None` for
/// anything else, or a textarea not yet shaped.
pub fn textarea_scroll_extent(node: &Node) -> Option<f32> {
    if node.tag() != Some("textarea") {
        return None;
    }
    node.form_caches()?
        .input_line_metrics
        .get()
        .map(|(_, m)| m.3)
}

/// Shape a `<textarea>`'s text for its scroll extent if what it is shaped
/// from changed (`displayed_metrics`'s cache), so a reader of
/// [`textarea_scroll_extent`] right after a layout sees this layout's width.
pub fn refresh_textarea_extent(
    tree: &NodeTree,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    node_id: RawNodeId,
) {
    if tree
        .get(node_id)
        .is_some_and(|n| n.tag() == Some("textarea"))
    {
        textarea_text_height(tree, font_cx, layout_cx, node_id);
    }
}

/// Where a focused text control's caret is painted, `(x, y, height)` in
/// logical window px — the caret of the **displayed** text, so during an IME
/// composition the end of the composition (paint's caret), through the
/// field's scroll (#1721, #827). The IME candidate box's anchor: it reads the
/// cached metrics (`displayed_metrics`) and shapes nothing at an unchanged
/// state, so the per-pass IME poll costs no shaping. `None` for anything but
/// a focused `<input>` or `<textarea>`.
pub fn input_displayed_caret_rect(
    tree: &NodeTree,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    node_id: RawNodeId,
) -> Option<(f32, f32, f32)> {
    let node = tree.get(node_id)?;
    if !is_value_control(node) || node.attributes().get("data-focused") != Some("true") {
        return None;
    }
    let scroll = field_scroll(tree, font_cx, layout_cx, node_id);
    let value = control_value(&tree.nodes, node_id).unwrap_or_default();
    let (text, caret) = displayed_text(node, &value);
    let caret_h = caret_height(node);
    let (caret_x, caret_y, text_h, offset) = match caret {
        Some(caret) => {
            let (x, y, _, height, offset) =
                displayed_metrics(node, &text, caret, font_cx, layout_cx, tree);
            (x, y, height, offset)
        }
        // An empty field: the caret where its alignment puts an empty line
        // (#2939), a single-line field's centred.
        None => (0.0, 0.0, caret_h, field_empty_caret_x(node)),
    };
    let (ox, oy) = origin_at(node, offset, text_h, scroll);
    let bx = clamp_caret_x(node, ox + caret_x) as f64;
    let by = (oy + caret_y) as f64;
    let (ax, ay) = crate::paint::point_from_painted_box(tree, node_id, 1.0, bx, by);
    let (_, ay2) =
        crate::paint::point_from_painted_box(tree, node_id, 1.0, bx, by + caret_h as f64);
    Some((ax as f32, ay as f32, (ay2 - ay).abs() as f32))
}

/// How far a single-line `<input>`'s text is scrolled left, in logical px
/// (#1721): 0 for a `<textarea>`, an unfocused field (Chrome 155 scrolls a
/// field back to its start on blur) or one showing its placeholder. An rtl
/// value wider than the column starts at its right end and scrolls the other
/// way, so its scroll runs from 0 down (#2939), as Chrome's `scrollLeft` in
/// an rtl field does; a value aligned away from the left that fits never
/// scrolls.
///
/// A focused field keeps its scroll in [`Node::input_scroll_x`] and moves it by
/// the least that shows its caret — an arrow, Home/End, typing or a press past
/// an edge — or, the first time after focus, centres a caret that is out of
/// view; then clamps it to the text's width plus the caret's. Chrome 155,
/// measured: a 120px field scrolls 0 → 6 → 15 as ArrowRight crosses its right
/// edge, by one character's advance a step, and focus restores a caret 192px
/// in at a scroll of 133.
///
/// Every consumer of the field's text geometry asks this, through
/// [`field_scroll`] — paint (text, selection, caret, IME underline), the
/// press → offset map, the caret rect, the IME cursor area — so they agree on
/// one offset; each call is idempotent once the caret is in view. It shapes
/// the displayed text at scale 1, with the font properties paint uses, only
/// for a focused field, and only when that text or caret changed
/// (`displayed_metrics`).
pub fn input_scroll_x(
    tree: &NodeTree,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    node_id: RawNodeId,
) -> f32 {
    let Some(node) = tree.get(node_id) else {
        return 0.0;
    };
    if !is_single_line(node) {
        return 0.0;
    }
    if node.attributes().get("data-focused") != Some("true") {
        node.input_scroll_x.set(f32::NAN);
        return 0.0;
    }
    let value = control_value(&tree.nodes, node_id).unwrap_or_default();
    let (text, caret) = displayed_text(node, &value);
    let Some(caret) = caret else {
        node.input_scroll_x.set(0.0);
        return 0.0;
    };
    let (caret_x, _, full_width, _, offset) =
        displayed_metrics(node, &text, caret, font_cx, layout_cx, tree);
    let (_, visible) = text_column(node);
    // The caret in the column before any scroll: its line starts at its
    // alignment's offset (#2939), which an rtl value wider than the column
    // puts left of the column, so its scroll runs negative (Chrome's
    // `scrollLeft` in an rtl field runs from 0 down).
    let caret_x = offset + caret_x;
    let stored = node.input_scroll_x.get();
    let fresh = stored.is_nan();
    let mut scroll = if fresh { 0.0 } else { stored };
    let out_left = caret_x < scroll;
    let out_right = caret_x + CARET_WIDTH > scroll + visible;
    if out_left || out_right {
        scroll = if fresh {
            caret_x + CARET_WIDTH / 2.0 - visible / 2.0
        } else if out_left {
            caret_x
        } else {
            caret_x + CARET_WIDTH - visible
        };
    }
    // A line aligned away from the left that fits does not scroll (a caret at
    // its right end is held inside the column, `clamp_caret_x`); an rtl line
    // wider than the column scrolls from its start, at 0, left to its end.
    let (min, max) = if offset < 0.0 {
        (offset, 0.0)
    } else if offset > 0.0 {
        (0.0, 0.0)
    } else {
        (0.0, (full_width + CARET_WIDTH - visible).max(0.0))
    };
    let scroll = scroll.clamp(min, max);
    node.input_scroll_x.set(scroll);
    scroll
}

/// Scroll a focused text control by the least that shows its caret, at the
/// move that put the caret there: a single-line `<input>` horizontally
/// ([`input_scroll_x`], #1721), a `<textarea>` vertically (#827). The shell
/// calls it at every caret sync and composition write, so a run of keys
/// between two frames scrolls as they would one frame apart.
///
/// A textarea's scroll is its scroll container offset, the one the wheel and
/// `scrollTop` move: the caret (its painted height) is brought inside the
/// field's **padding box**, its scrollport — up to its top when it is above,
/// down to its bottom when it is below, as Chrome does for an arrow, Ctrl+End
/// or a new line typed at the bottom, so a caret on the first or last line
/// leaves that side's padding scrolled out of view — and the offset is held
/// inside the text's range and put on the device grid. A move that leaves the caret in view
/// scrolls nothing, so a field the wheel scrolled stays where the wheel put
/// it until the caret moves out of view. A scroll it makes is queued for the
/// field's `onscroll` like layout's clamp. Returns whether it scrolled.
pub fn reveal_caret(
    tree: &mut NodeTree,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    node_id: RawNodeId,
) -> bool {
    let Some(node) = tree.get(node_id) else {
        return false;
    };
    if is_single_line(node) {
        input_scroll_x(tree, font_cx, layout_cx, node_id);
        return false;
    }
    if node.tag() != Some("textarea") || node.attributes().get("data-focused") != Some("true") {
        return false;
    }
    let value = control_value(&tree.nodes, node_id).unwrap_or_default();
    let (text, caret) = displayed_text(node, &value);
    let (caret_y, height) = match caret {
        Some(caret) => {
            let (_, y, _, height, _) =
                displayed_metrics(node, &text, caret, font_cx, layout_cx, tree);
            (y, height)
        }
        None => (0.0, 0.0),
    };
    // In the scroll container's own coordinates, where the padding box is
    // what shows: the text starts below the top padding, and the caret's box
    // is brought inside the padding box — not the content box — as Chrome
    // 155/156 reveals it. Measured in Chrome 156 on ten 20px lines in a
    // 64px padding box with 5px vertical padding: Ctrl+End 141 of a 146
    // range, Ctrl+Home from below 5, three ArrowDowns from the top 21.
    let style = &node.computed_style;
    let pad_top = style.padding_top.to_px();
    let content = content_height(node);
    let visible = content + pad_top + style.padding_bottom.to_px();
    let mut scroll = node.scroll_offset.1 as f32;
    // Held inside the text: the first line's caret starts a fraction above
    // the text's top, which would otherwise show a pixel of the padding.
    let caret_top = pad_top + caret_y.max(0.0);
    let caret_bottom = pad_top + (caret_y + caret_height(node)).min(height.max(0.0));
    if caret_top < scroll {
        scroll = caret_top;
    } else if caret_bottom > scroll + visible {
        scroll = caret_bottom - visible;
    }
    let max = (height - content).max(0.0);
    let scroll = tree.snap_scroll_offset(scroll.clamp(0.0, max) as f64);
    if scroll == node.scroll_offset.1 {
        return false;
    }
    if let Some(node) = tree.nodes.get_mut(node_id) {
        node.scroll_offset.1 = scroll;
    }
    tree.mark_scrolled(node_id);
    // `onscroll`, as for layout's clamp.
    tree.queue_scroll_clamp(node_id, scroll);
    true
}

/// Where a caret at byte `offset` of a text control's value is **painted**,
/// `(x, y, height)` in logical window px (issue #1678).
///
/// The layout paint draws — the value, or the placeholder when the value is
/// empty (the caret then sits at the placeholder's start), password bullets,
/// shaped by [`field_text_layout`] at scale 1 — placed where paint places it
/// ([`field_text_origin`], through [`field_scroll`]), with the caret height
/// paint draws (1.2 × the font size), then carried through the box's painted
/// position and transform.
pub fn painted_caret_rect(
    tree: &NodeTree,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    node_id: RawNodeId,
    offset: usize,
    affinity: rinch_core::dom::CaretAffinity,
) -> Option<(f32, f32, f32)> {
    let node = tree.get(node_id)?;
    if !is_value_control(node) {
        return None;
    }
    let value = control_value(&tree.nodes, node_id).unwrap_or_default();
    let value = value.as_ref();
    let placeholder = node.attributes().get("placeholder");
    // As paint asks it: case-sensitively.
    let is_password = node.attributes().get("type") == Some("password");
    let mut offset = offset.min(value.len());
    while !value.is_char_boundary(offset) {
        offset -= 1;
    }
    let bullets;
    let (text, offset) = if value.is_empty() {
        (placeholder.unwrap_or(""), 0)
    } else if is_password {
        const BULLET: &str = "\u{2022}";
        bullets = BULLET.repeat(value.chars().count());
        (
            bullets.as_str(),
            value[..offset].chars().count() * BULLET.len(),
        )
    } else {
        (value, offset)
    };

    let scroll = field_scroll(tree, font_cx, layout_cx, node_id);
    let layout = field_text_layout(node, text, 1.0, None, font_cx, layout_cx);
    let (ox, oy) = field_text_origin(node, &layout, 1.0, scroll);
    let (cx, cy) = if value.is_empty() {
        // Where the field's alignment puts an empty line (#2939), over
        // where a glyph would stand on it (#320), as paint draws it — not at
        // a shown placeholder's start.
        (
            field_empty_caret_x(node) - field_line_offset(node, &layout, 1.0) + scroll.0,
            field_caret_position(
                node,
                &layout,
                1.0,
                0,
                rinch_core::dom::CaretAffinity::Downstream,
            )
            .1,
        )
    } else {
        field_caret_position(node, &layout, 1.0, offset, affinity)
    };
    let bx = clamp_caret_x(node, ox + cx) as f64;
    let by = (oy + cy) as f64;
    let caret_h = caret_height(node) as f64;
    let (ax, ay) = crate::paint::point_from_painted_box(tree, node_id, 1.0, bx, by);
    let (_, ay2) = crate::paint::point_from_painted_box(tree, node_id, 1.0, bx, by + caret_h);
    Some((ax as f32, ay as f32, (ay2 - ay).abs() as f32))
}
