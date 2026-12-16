//! A text control's text geometry: the one builder its value is shaped
//! with ([`field_text_layout`]), its text column and wrap width, where its
//! text and caret stand, and the shaped metrics kept on the node
//! ([`displayed_metrics`]).

use super::*;
/// The width of the caret paint draws in a text control, in logical px.
pub const CARET_WIDTH: f32 = 1.5;

/// A single-line `<input>`'s baseline from its border-box top, `height`
/// tall: its one line is centred in the box ([`field_text_origin`]), and its
/// baseline is the primary font's ascent below that line's top (#663: what
/// lines the control up with the text around it, as in Chrome). `None` until
/// its font metrics are known ([`cached_char_metrics`]).
pub(crate) fn input_baseline(node: &Node, height: f32) -> Option<f32> {
    if !is_single_line(node) {
        return None;
    }
    let (_, m) = node.form_caches()?.form_char_metrics.get()?;
    if m.ascent_em <= 0.0 {
        return None;
    }
    let size = node.computed_style.font_size;
    let (ascent, descent) = (m.ascent_em * size, m.descent_em * size);
    Some((height - (ascent + descent)) / 2.0 + ascent)
}

/// Whether `node` lays its text out as **one unwrapped line** scrolled
/// horizontally to keep the caret in view (#1721): every `<input>`, as in
/// Chrome 155. A `<textarea>` wraps at its content box instead, and scrolls
/// vertically (#827).
pub fn is_single_line(node: &Node) -> bool {
    node.tag() == Some("input")
}

/// A text control's text column, `(left, width)` in logical px from its
/// border-box left edge: its **content box** — border and padding in on each
/// side — for a single-line `<input>` (#1721) and a `<textarea>` (#827)
/// alike, as Chrome lays out both.
///
/// A laid-out `<textarea>`'s width is its **unrounded** content width
/// (`FormCaches::textarea_content_width`), not the rounded `layout.width`
/// less its edges: the width a `field-sizing: content` textarea's text was
/// measured at (`content_sized_measure`), and the fractional width Chrome
/// breaks any textarea's lines at. Broken at the rounded width, a line
/// within that rounding of the edge wrapped in paint and not in the
/// measure, and the box scrolled by a line (review of #3203).
pub fn text_column(node: &Node) -> (f32, f32) {
    let style = &node.computed_style;
    let left = style.border_left_width.to_px() + style.padding_left.to_px();
    if !is_single_line(node)
        && let Some(width) = node
            .form_caches()
            .and_then(|c| c.textarea_content_width.get())
    {
        return (left, width);
    }
    let right = style.border_right_width.to_px() + style.padding_right.to_px();
    (left, (node.layout.width - left - right).max(0.0))
}

/// `node`'s unrounded content-box width from its last layout (`unrounded`,
/// Taffy's), for [`text_column`]: its border-box width less the padding and
/// border Taffy resolved, as Taffy hands a leaf's measure its available
/// width.
pub(crate) fn unrounded_content_width(unrounded: &taffy::Layout) -> f32 {
    let (p, b) = (unrounded.padding, unrounded.border);
    (unrounded.size.width - p.left - p.right - b.left - b.right).max(0.0)
}

/// A `<textarea>`'s content box height, in logical px: the height its text
/// scrolls through (#827).
pub(super) fn content_height(node: &Node) -> f32 {
    let style = &node.computed_style;
    let top = style.border_top_width.to_px() + style.padding_top.to_px();
    let bottom = style.border_bottom_width.to_px() + style.padding_bottom.to_px();
    (node.layout.height - top - bottom).max(0.0)
}

/// The width a control's text is broken at: none for a single-line `<input>`
/// (one line, scrolled), its column for a `<textarea>`. `scale` is the
/// layout's device scale.
pub fn wrap_width(node: &Node, scale: f32) -> Option<f32> {
    (!is_single_line(node)).then(|| text_column(node).1 * scale)
}

/// The Parley layout of a text control's displayed `text` — **the one
/// builder** every consumer of a field's text geometry shapes with (#827,
/// #320): paint (at the device `scale`, with the text's `brush`), the
/// press → offset map and the caret and glyph rects
/// (`RinchApp::input_text_layout`), [`painted_caret_rect`], and the cached
/// caret and extent `displayed_metrics` keeps for the scroll. They used to
/// be four hand-kept copies of one configuration, and a property one of them
/// pushed and the others did not moved the painted text out from under the
/// caret.
///
/// The configuration is the one ordinary text gets,
/// `ComputedStyle::build_parley_layout` (#320): the font's size, family,
/// weight and style, `line-height`, `letter-spacing`, `word-spacing` and
/// `overflow-wrap`, as Chrome 155 sets a control's text. Before, it was the
/// font's size, family and weight alone, so a field's spacing and italic were
/// dropped and a `<textarea>`'s lines stood at the font's normal pitch inside
/// a box its `rows` sized at its `line-height`.
///
/// The paragraph runs in the field's own `direction` ([`field_base_direction`],
/// #2939): an LTR field whose value starts with Hebrew still starts at the
/// left, as in Chrome; parley's default took the direction from the text. A
/// `<textarea>`'s lines are aligned by its `text-align` within its column, as
/// block text is; a single-line `<input>`'s one line is placed by
/// [`field_line_offset`] instead, which needs the column and the caret.
pub fn field_text_layout(
    node: &Node,
    text: &str,
    scale: f32,
    brush: Option<peniko::Brush>,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
) -> parley::layout::Layout<peniko::Brush> {
    // One unwrapped line for an `<input>` (#1721); a textarea wraps.
    let wrap = wrap_width(node, scale);
    field_text_layout_at(node, text, scale, brush, wrap, font_cx, layout_cx)
}

/// [`field_text_layout`] broken at `wrap` (device px) instead of the
/// control's laid-out column: what a `field-sizing: content` `<textarea>`'s
/// measure shapes its text with, at the width it is being measured at, before
/// it has a layout (#3203). One builder, so the measured lines are the lines
/// paint draws at that width.
pub(crate) fn field_text_layout_at(
    node: &Node,
    text: &str,
    scale: f32,
    brush: Option<peniko::Brush>,
    wrap: Option<f32>,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
) -> parley::layout::Layout<peniko::Brush> {
    // In the field's line, which a single-line field holds at `normal`
    // under a `line-height` no taller than its font (#3779).
    let mut layout = node.computed_style.build_parley_layout_in_line(
        text,
        scale,
        brush,
        font_cx,
        layout_cx,
        wrap,
        Some(field_base_direction(node)),
        super::field_line_height(node),
    );
    if !is_single_line(node) {
        layout.align(
            node.computed_style.text_align.to_parley(),
            parley::layout::AlignmentOptions::default(),
        );
    }
    layout
}

/// The paragraph direction a text control's value runs in (#2939): its
/// computed `direction` — which `dir=auto` takes from the value (#2272) — or,
/// under `unicode-bidi: plaintext` (a `<textarea dir=auto>`, by the UA
/// sheet), each paragraph's first strong character's (#2940).
pub fn field_base_direction(node: &Node) -> parley::BaseDirection {
    use style::computed_values::unicode_bidi::T as U;
    match crate::ifc::unicode_bidi_of(node) {
        (U::Plaintext, _) => parley::BaseDirection::Auto,
        (_, true) => parley::BaseDirection::Ltr,
        (_, false) => parley::BaseDirection::Rtl,
    }
}

/// Where a line `width` wide (logical px) starts in a text control's column,
/// from the column's left edge, before any scroll, in a paragraph that is
/// right-to-left when `rtl` (#2939). As Chrome 158 places it: by the field's
/// `text-align` (`start`/`end` by the direction, `justify` as `start`) in
/// the whole column, a caret at its right edge held inside it
/// ([`clamp_caret_x`]). Measured on a 102px column, Inter 16px: `dir=rtl`
/// "abc" (27.92px) inks 83..110 — the text ends at the column's right edge
/// — and its caret at offset 0 is drawn at 110, 1px wide; `text-align:
/// center` inks 46..73, and an empty centred field's caret is at the
/// column's middle. A line wider than the column is start-aligned whatever
/// the alignment (CSS Text 3 §7.1): an rtl one overflows to the left, its
/// start in view.
pub(super) fn line_offset(node: &Node, width: f32, rtl: bool) -> f32 {
    use crate::computed_style::TextAlignValue as A;
    let (_, column) = text_column(node);
    let free = column - width;
    if free <= 0.0 {
        return if rtl { free } else { 0.0 };
    }
    match node.computed_style.text_align {
        A::Left => 0.0,
        A::Right => free,
        A::Center => free / 2.0,
        A::End if !rtl => free,
        A::Start | A::Justify if rtl => free,
        _ => 0.0,
    }
}

/// A text control's caret x, logical px from its border-box left, held
/// inside its column (#2939): a caret at the end of a line aligned to the
/// right edge — an rtl value's start, a right-aligned value's end, an empty
/// rtl field — would stand on the edge and paint past it; Chrome draws it
/// just inside, its right side on the edge.
pub fn clamp_caret_x(node: &Node, x: f32) -> f32 {
    let (left, column) = text_column(node);
    x.min(left + column - CARET_WIDTH)
}

/// Where `layout` (a [`field_text_layout`] at `scale`) has its x = 0 in its
/// control's column, logical px from the column's left before any scroll
/// (#2939): a single-line `<input>`'s line placed by its alignment and
/// direction; 0 for a `<textarea>`, whose lines parley aligned within the
/// column itself.
pub fn field_line_offset(
    node: &Node,
    layout: &parley::layout::Layout<peniko::Brush>,
    scale: f32,
) -> f32 {
    if is_single_line(node) {
        line_offset(node, layout.full_width() / scale, layout.is_rtl())
    } else {
        0.0
    }
}

/// Where an empty text control's caret stands, logical px from its column's
/// left (#2939): where its alignment puts an empty line — the left of an LTR
/// start-aligned field, the right edge (less the caret) of an rtl or
/// right-aligned one, the middle of a centred one, as Chrome 158 draws it in
/// an `<input>` and a `<textarea>` alike. A shown placeholder does not move
/// it.
pub fn field_empty_caret_x(node: &Node) -> f32 {
    line_offset(
        node,
        0.0,
        field_base_direction(node) == parley::BaseDirection::Rtl,
    )
}

/// Where a text control's caret stands at byte `byte` of `layout` (a
/// [`field_text_layout`] of `node`'s text, built at `scale`), `(x, top)` in
/// the layout's own units: the x ordinary text's caret has, and the top of
/// the **glyphs** on its line — the baseline less the primary font's
/// ascent, rounded to a whole CSS px and then scaled
/// ([`ComputedStyle::normal_ascent_px`], #3784) — not the line box's top. The two differ by the half-leading once a field's
/// `line-height` is taller than its font (#320 made a field honour it):
/// Chrome 155 at 16px with `line-height: 48px` draws an `<input>`'s and a
/// `<textarea>`'s caret 14px below the line top, over the glyphs. Paint's
/// caret and IME underline, the caret rect (`text_caret_rect`, MCP
/// `get_caret_position`), the IME anchor and the scroll all place it here.
/// A line whose glyphs reach above its box (a `line-height` under the
/// font's) keeps the caret on the glyphs too.
///
/// The ascent is the **primary** font's, whose content area is the caret
/// ([`field_caret_height`], #3731), even where a glyph on the
/// line comes from a fallback face with a taller one (#3755): Chrome 159
/// draws an `<input>`'s caret from the baseline up by the ascent of the
/// font its style names. In a 20px field of the Rinch Axis Test face with
/// Inter after it, `xy` (the face has no `y`) puts the caret 1px below the
/// field's top at `line-height: normal` and 10px at `40px`; the tallest
/// run's ascent (Inter's) put it 3px higher. Where no font's metrics were
/// read, the tallest run's ascent stands in.
pub fn field_caret_position(
    node: &Node,
    layout: &parley::layout::Layout<peniko::Brush>,
    scale: f32,
    byte: usize,
    affinity: rinch_core::dom::CaretAffinity,
) -> (f32, f32) {
    let (x, line_top) =
        crate::text_query::caret_position_for_offset_layout_with_affinity(layout, byte, affinity);
    let primary = node
        .computed_style
        .normal_ascent_px()
        .map(|ascent| ascent.round() * scale);
    let top = layout
        .lines()
        .find(|line| crate::ifc::line_top(line) == line_top)
        .and_then(|line| {
            let baseline = line.metrics().baseline;
            match primary {
                Some(ascent) => Some(baseline - ascent),
                None => line
                    .runs()
                    .map(|run| baseline - run.font_metrics().ascent.round())
                    .reduce(f32::min),
            }
        })
        .unwrap_or(line_top);
    (x, top)
}

/// Where a text control's layout starts, `(x, y)` in logical px from its
/// border-box top-left, for `layout` (a [`field_text_layout`] built at
/// `scale`) shown through the field's scroll `(scroll_x, scroll_y)`
/// ([`field_scroll`]): the text column's left plus the line's offset in it
/// ([`field_line_offset`], #2939) less the horizontal scroll; for a
/// `<textarea>` the content box's top less the vertical scroll, for a
/// single-line `<input>` its line centred in the border box. Paint, the
/// press map, the caret rect and the IME area all place the text here
/// (#827).
pub fn field_text_origin(
    node: &Node,
    layout: &parley::layout::Layout<peniko::Brush>,
    scale: f32,
    scroll: (f32, f32),
) -> (f32, f32) {
    origin_at(
        node,
        field_line_offset(node, layout, scale),
        layout.height() / scale,
        scroll,
    )
}

/// The y, in logical px from the border box's top, that paint places a
/// single-line field's `layout` (a [`field_text_layout`] built at `scale`)
/// at, so that its baseline lands where `css` (the same text built at 1x)
/// puts it, times `scale` (#3789). Chrome 159 lays a field out in CSS px and
/// scales it: at device scale 2 a 20px `"Rinch Axis Test", Inter` `<input>`
/// holding `xy` (a 24px line in a 20px field) has its baseline on device
/// row 34, 17 × 2. Centring the device-scale line ([`field_text_origin`] at
/// `scale`) split the half pixel in device px and put it on 35, a device px
/// off the caret rect, the press map and the IME area, which are all at 1x.
/// The caret paint draws then stands at the 1x caret's place, times `scale`.
pub fn field_device_origin_y(
    node: &Node,
    layout: &parley::layout::Layout<peniko::Brush>,
    css: &parley::layout::Layout<peniko::Brush>,
    scale: f32,
    scroll: (f32, f32),
) -> f32 {
    let baseline = |l: &parley::layout::Layout<peniko::Brush>| {
        l.lines().next().map(|line| line.metrics().baseline)
    };
    match (baseline(css), baseline(layout)) {
        (Some(css_baseline), Some(device_baseline)) => {
            field_text_origin(node, css, 1.0, scroll).1 + css_baseline - device_baseline / scale
        }
        _ => field_text_origin(node, layout, scale, scroll).1,
    }
}

/// [`field_text_origin`] for a line at `offset` in the column, `text_height`
/// tall (logical px).
pub(super) fn origin_at(
    node: &Node,
    offset: f32,
    text_height: f32,
    scroll: (f32, f32),
) -> (f32, f32) {
    let (left, _) = text_column(node);
    let style = &node.computed_style;
    let y = if is_single_line(node) {
        (node.layout.height - text_height) / 2.0
    } else {
        style.border_top_width.to_px() + style.padding_top.to_px() - scroll.1
    };
    (left + offset - scroll.0, y)
}

/// The text a control paints and the byte its caret stands at in it: the
/// value with an IME composition spliced in at the caret, password bullets,
/// or the placeholder (`None` for the caret: a placeholder never scrolls).
/// Paint's own rule ([`crate::paint`]'s `paint_input_value`), for
/// [`input_scroll_x`] and a textarea's caret reveal.
pub(super) fn displayed_text(node: &Node, value: &str) -> (String, Option<usize>) {
    let attr = |k: &str| node.attributes().get(k);
    let focused = attr("data-focused") == Some("true");
    let is_password = attr("type") == Some("password");
    let mut cursor = attr("data-cursor-pos")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0)
        .min(value.len());
    while !value.is_char_boundary(cursor) {
        cursor -= 1;
    }
    let preedit = attr("data-preedit").unwrap_or("");
    if focused && !preedit.is_empty() && !is_password {
        let text = format!("{}{}{}", &value[..cursor], preedit, &value[cursor..]);
        return (text, Some(cursor + preedit.len()));
    }
    if value.is_empty() {
        return (String::new(), None);
    }
    if is_password {
        const BULLET: &str = "\u{2022}";
        let caret = value[..cursor].chars().count() * BULLET.len();
        return (BULLET.repeat(value.chars().count()), Some(caret));
    }
    (value.to_string(), Some(cursor))
}

/// A text control's displayed text, `(caret x, caret y, full width,
/// height)` in logical px: `text` shaped at scale 1 by [`field_text_layout`]
/// (one unwrapped line for an `<input>`, wrapped at the column for a
/// `<textarea>`), and the downstream caret at byte `caret` in it — or, for a
/// textarea, the caret with the field's own affinity, as paint draws it. Kept
/// on the node (`FormCaches::input_line_metrics`) under a hash of everything it is
/// shaped from — the text, the caret, the wrap width, the font generation and
/// every style input of the builder
/// (`ComputedStyle::hash_text_layout_inputs`) — so the calls a frame or an event-loop pass makes
/// at an unchanged state (paint, the IME poll, a click, the caret rect, the
/// wheel's extent) shape nothing. A focused field also keeps the layout
/// itself (`FormCaches::input_text_layout`) under the same hash less the caret,
/// so a caret move — an arrow, a click — reads the new caret off it and
/// shapes nothing either. Each shape is counted as
/// [`Counter::ShapeInputScroll`](crate::perf::Counter::ShapeInputScroll).
pub(super) fn displayed_metrics(
    node: &Node,
    text: &str,
    caret: usize,
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<peniko::Brush>,
    tree: &NodeTree,
) -> crate::node::InputLineMetrics {
    use std::hash::{Hash, Hasher};
    let style = &node.computed_style;
    let wrap = wrap_width(node, 1.0);
    let composing = node
        .attributes()
        .get("data-preedit")
        .is_some_and(|p| !p.is_empty());
    let affinity = if is_single_line(node) || composing {
        rinch_core::dom::CaretAffinity::Downstream
    } else {
        caret_affinity(node)
    };
    // What the text is shaped from, and then the caret on it.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    tree.font_generation.hash(&mut h);
    text.hash(&mut h);
    wrap.map(f32::to_bits).hash(&mut h);
    // Everything `field_text_layout` reads (#320), and what places its line
    // (#2939).
    style.hash_text_layout_inputs(&mut h);
    (field_base_direction(node) as u8).hash(&mut h);
    (style.text_align as u8).hash(&mut h);
    // Whether the line is held at `normal` (#3779) turns on the type too.
    node.attributes().get("type").hash(&mut h);
    text_column(node).1.to_bits().hash(&mut h);
    let text_key = h.finish();
    caret.hash(&mut h);
    // Where the caret's top stands on its line (#3755).
    style.normal_ascent_px().map(f32::to_bits).hash(&mut h);
    (affinity == rinch_core::dom::CaretAffinity::Upstream).hash(&mut h);
    let key = h.finish();
    let caches = node.form_caches_or_init();
    if let Some((k, m)) = caches.input_line_metrics.get()
        && k == key
    {
        return m;
    }
    // A caret move in the focused field reuses the layout it was shaped into
    // (`FormCaches::input_text_layout`); anything else shapes.
    let focused = node.attributes().get("data-focused") == Some("true");
    let mut kept = caches.input_text_layout.borrow_mut();
    if !matches!(&*kept, Some((k, _)) if *k == text_key) {
        tree.perf.bump(crate::perf::Counter::ShapeInputScroll);
        *kept = Some((
            text_key,
            field_text_layout(node, text, 1.0, None, font_cx, layout_cx),
        ));
    }
    let layout = &kept.as_ref().expect("shaped above").1;
    let (caret_x, caret_y) =
        field_caret_position(node, layout, 1.0, caret.min(text.len()), affinity);
    let m = (
        caret_x,
        caret_y,
        layout.full_width(),
        layout.height(),
        field_line_offset(node, layout, 1.0),
    );
    if !focused {
        *kept = None;
    }
    caches.input_line_metrics.set(Some((key, m)));
    m
}

/// The height of a text control's caret, in logical px: [`field_caret_height`]
/// at scale 1, the height of the caret rect and of the scroll that keeps the
/// caret in view.
pub(super) fn caret_height(node: &Node) -> f32 {
    field_caret_height(node, 1.0)
}

/// The height of a text control's caret at `scale`, in that scale's px: its
/// primary font's content area in CSS px, the ascent and the descent each
/// rounded to a whole px (`ComputedStyle::normal_ascent_px`,
/// `normal_descent_px`), times `scale`, whatever its `line-height` (#3731).
/// Chrome 159's caret is its text's content area: 24px in 20px Inter, 20 in
/// the axis face and 26 in Space Grotesk, at `line-height: 40px` as at
/// `normal`, and 22 in Liberation Serif, whose line gap makes its normal
/// line 23 (measured with the host's face; no bundled face has a line gap,
/// which `normal_line_px` counts).
///
/// Chrome draws a caret's 1x rect scaled (#3784): at device scale 2 a 15px
/// Inter field's caret is 38 device px, 19 × 2, where rounding at the device
/// scale gives 29 + 7; at 1.5 it is 28.5, its last row half covered.
/// [`field_caret_position`] rounds the ascent above the baseline the same
/// way, so the caret's top and bottom move together. `1.2em` where no
/// font's metrics were read.
pub fn field_caret_height(node: &Node, scale: f32) -> f32 {
    let style = &node.computed_style;
    match (style.normal_ascent_px(), style.normal_descent_px()) {
        (Some(ascent), Some(descent)) => (ascent.round() + descent.round()) * scale,
        _ => style.normal_line_px() * scale,
    }
}

#[cfg(test)]
#[path = "caret_height_tests.rs"]
mod caret_height_tests;
