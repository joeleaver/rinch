//! An `<input>`'s or `<textarea>`'s value as paint draws it: the text it
//! shows (`form_control::displayed`, the rule the 1x readers share, #3817),
//! its selection, spelling marks, caret and composition underline.
//!
//! The text is shaped at the device scale for its glyphs, and each line is
//! drawn where the text shaped at 1x puts it, scaled
//! ([`crate::form_control::DeviceLines`], #3789, #3800), so paint agrees
//! with every 1x reader of the field's geometry and with Chrome. A line's
//! selection rect is its 1x line box scaled, and the caret is its 1x rect
//! scaled (#3784).

use peniko::color::{AlphaColor, Srgb};
use peniko::kurbo::{Affine, Rect};
use peniko::{Brush, Fill};

use super::contenteditable::paint_selection_rects;
use super::painter::Painter;
use super::text::render_painted_text_with_shadow;
use crate::form_control::{self as fc, DeviceLines};
use crate::node::{Node, NodeTree};

/// Paint text control `node`'s value `value` (`form_control::control_value`:
/// the `value` attribute, else a textarea's text children, #1159) in its box
/// at `(x, y, w, h)` (device px), through the field's `scroll`.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint_input_value(
    node: &Node,
    value: &str,
    tree: &NodeTree,
    painter: &mut dyn Painter,
    scale: f64,
    (x, y, w, h): (f64, f64, f64, f64),
    font_cx: &mut parley::FontContext,
    layout_cx: &mut parley::LayoutContext<Brush>,
    transform: Affine,
    scroll: (f32, f32),
) {
    let attr = |k: &str| node.attributes().get(k);
    let is_focused = attr("data-focused") == Some("true");
    let cursor_visible = attr("data-cursor-visible").is_none_or(|s| s == "true");
    let shown = fc::displayed(node, value);
    let text: &str = &shown.text;

    let base_color = node
        .computed_style
        .color
        .unwrap_or_else(|| AlphaColor::<Srgb>::from_rgba8(33, 37, 41, 255)); // #212529
    let color = if shown.is_placeholder {
        AlphaColor::<Srgb>::from_rgba8(134, 142, 150, 255) // #868e96
    } else {
        base_color
    };

    let is_textarea = node.tag() == Some("textarea");
    // The one builder and the one origin the hit-test, caret-rect and IME
    // paths use (`form_control::field_text_layout` / `field_text_origin`,
    // #827): built at the scaled font size, so its geometry is device px.
    tree.perf.bump(crate::perf::Counter::ShapePaint);
    let mut text_layout = fc::field_text_layout(
        node,
        text,
        scale as f32,
        Some(Brush::Solid(color)),
        font_cx,
        layout_cx,
    );
    // Each line where the 1x text puts it, scaled (#3789, #3800): at scale
    // 1 the layout is the 1x one, and its lines are kept for a later scale
    // (#3801); off it, the kept 1x lines are read, or the text is shaped at
    // 1x once, and a textarea's device lines are broken where they break
    // (#3816).
    let css = if scale == 1.0 {
        fc::keep_field_lines(node, fc::field_text_key(node, text, tree), &text_layout)
    } else {
        let css = fc::field_lines(node, text, font_cx, layout_cx, tree);
        fc::break_at_field_lines(node, &mut text_layout, &css, text, scale as f32);
        css
    };
    let (origin_x, _) = fc::field_text_origin(node, &text_layout, scale as f32, scroll);
    let lines = DeviceLines::place(node, &text_layout, &css, scale, scroll);
    let dys = lines.line_dys();
    let text_x = x + origin_x as f64 * scale;
    let text_y = y + lines.origin_y;

    // The caret, `(x, top, height)` in device px, when it is drawn.
    let caret = (is_focused && cursor_visible).then(|| {
        caret_rect(
            node,
            &shown,
            &text_layout,
            &lines,
            scale,
            (x, text_x, text_y),
        )
    });

    // The selection: each line's rect its 1x line box, scaled, and where
    // the text's content area stands out of that box (a `line-height`
    // smaller than the font), that area: the primary font's ascent and
    // descent, each rounded, scaled, around the line's baseline, beside a
    // glyph a fallback face drew too (#3829; Chrome 159, a 20px/10px
    // `"Rinch Axis Test", Inter` textarea holding `xyy` selects -5..15
    // around its first baseline, 11 down, cut at its top). Each rect comes
    // with its line, which is not always the one its midpoint stands in
    // (#3842).
    let area = node.computed_style.content_area_px();
    // Line `index`'s box grown by the primary font's content area around
    // its baseline, device px from the text's origin.
    let line_area = |index: usize| {
        let (t, b) = lines.line_box(index)?;
        let Some(((ascent, descent), l)) = area.zip(text_layout.get(index)) else {
            return Some((t, b));
        };
        let baseline = l.metrics().baseline as f64 + lines.dy(index);
        Some((
            t.min(baseline - ascent as f64 * scale),
            b.max(baseline + descent as f64 * scale),
        ))
    };
    let selection =
        (is_focused && shown.cursor != shown.anchor && !shown.is_placeholder && !text.is_empty())
            .then(|| {
                let start = shown.cursor.min(shown.anchor).min(text.len());
                let end = shown.cursor.max(shown.anchor).min(text.len());
                crate::text_query::field_selection_rects(&text_layout, start, end)
                    .into_iter()
                    .map(
                        |(line, (left, rect_top, width, height))| match line_area(line) {
                            Some((t, b)) => (left, t as f32, width, (b - t) as f32),
                            None => (left, rect_top, width, height),
                        },
                    )
                    .collect::<Vec<_>>()
            });

    // A text control's text, selection, caret and composition underline are
    // clipped as Chrome's inner editor clips them, whenever they could reach
    // past it. A single-line field: to its content box horizontally (its
    // padding box vertically) once its line overflows the column or is
    // scrolled (#1721), or what its line can draw (its glyphs, caret or
    // selection) reaches past the padding box's top or bottom (#3792:
    // Chrome 159 cuts a 20px field's caret at its bottom when the line,
    // Inter's `y` beside the Rinch Axis Test face, is 24 tall). A textarea, a scroll container: to its padding box once its
    // text is taller than the content box or scrolled (#827), or a line can
    // draw past it. Text that fits needs no clip.
    let style = &node.computed_style;
    let (column_left, column_width) = fc::text_column(node);
    let column_left = column_left as f64 * scale;
    let column_width = column_width as f64 * scale;
    let top = style.border_top_width.to_px() as f64 * scale;
    let bottom = style.border_bottom_width.to_px() as f64 * scale;
    let padding_box = (y + top, (y + h - bottom).max(y + top));
    // What the lines can draw vertically, device px: each line's box, its
    // glyphs' content area (every run's font and the control's own,
    // `ifc::line_ascent`) and its primary font's around its baseline, which
    // the selection and the caret on that line cover too. Read from the
    // text and not from whether a caret or a selection is up, so a glyph
    // that stands out of the padding box is cut whether or not the field is
    // focused or selected, as Chrome 159 cuts it (#3842: a 10px-tall
    // `font: 20px/10px Inter` textarea or input holding `Ågjy`, unfocused,
    // draws rows 0..10 only). The caret is asked too, for a caret placed
    // off the lines (an empty field's).
    let drawn_spans: Vec<(f64, f64)> = (0..text_layout.len())
        .filter_map(|index| {
            let (t, b) = line_area(index)?;
            let line = text_layout.get(index)?;
            let m = line.metrics();
            let baseline = m.baseline as f64 + lines.dy(index);
            Some((
                text_y + t.min(baseline - crate::ifc::line_ascent(m) as f64),
                text_y + b.max(baseline + crate::ifc::line_descent(m) as f64),
            ))
        })
        .chain(caret.map(|(_, t, h)| (t, t + h)))
        .collect();
    let clip = if is_textarea {
        let left = style.border_left_width.to_px() as f64 * scale;
        let right = style.border_right_width.to_px() as f64 * scale;
        let pad_top = style.padding_top.to_px() as f64 * scale;
        let pad_bottom = style.padding_bottom.to_px() as f64 * scale;
        let content_h = h - top - bottom - pad_top - pad_bottom;
        // Or when a line can draw past the padding box (the content area
        // of a line whose `line-height` is smaller than its font, #3829):
        // Chrome cuts its glyphs, caret and selection there.
        let reaches_out = drawn_spans
            .iter()
            .any(|&(t, b)| t < padding_box.0 || b > padding_box.1);
        (scroll.1 > 0.0 || css.height as f64 * scale > content_h || reaches_out).then(|| {
            Rect::new(
                x + left,
                padding_box.0,
                (x + w - right).max(x + left),
                padding_box.1,
            )
        })
    } else {
        let overflows_x = scroll.0 != 0.0
            || text_layout.full_width() as f64 + fc::CARET_WIDTH as f64 * scale > column_width;
        let overflows_y = drawn_spans
            .iter()
            .any(|&(t, b)| t < padding_box.0 || b > padding_box.1);
        (overflows_x || overflows_y).then(|| {
            Rect::new(
                x + column_left,
                padding_box.0,
                x + column_left + column_width,
                padding_box.1,
            )
        })
    };
    if let Some(clip) = clip {
        painter.push_clip(Fill::NonZero, transform, &clip.into());
    }

    if let Some(rects) = selection {
        // Device px already: the layout's x, the lines' scaled boxes.
        paint_selection_rects(painter, transform, rects, text_x, text_y, 1.0);
    }

    if !text.is_empty() {
        // Filled and outlined as the control says (#2719); its stroke width,
        // CSS px, onto the layout's device px.
        let mut text_paint = style.text_paint;
        text_paint.stroke_width *= scale as f32;
        render_painted_text_with_shadow(
            painter,
            &text_layout,
            Some(&dys),
            text_x,
            text_y,
            style.text_shadow.as_slice(),
            transform,
            // The layout is built at the scaled font size: device px.
            1.0,
            None,
            None,
            None,
            style.font_synthesis_weight,
            text_paint,
        );
    }

    // The spellchecker's marks (#2862). A single-line field shows them only
    // while it has the keyboard and a textarea always, as Chrome 158 does
    // (measured: an `<input>`'s marks go at blur and come back at the next
    // focus, a `<textarea>`'s stay).
    if !shown.is_placeholder
        && attr("type") != Some("password")
        && let Some(marks) = node.spelling.as_deref()
        && (is_textarea || is_focused || marks.show_when_blurred)
        && marks.text == value
    {
        super::spelling_marks::paint_spelling_marks(
            node,
            marks,
            shown.preedit,
            &text_layout,
            painter,
            transform,
            (text_x, text_y),
            scale,
            Some(&dys),
        );
    }

    if let Some((caret_x, caret_y, caret_height)) = caret {
        let caret_rect = Rect::new(
            caret_x,
            caret_y,
            caret_x + 1.5 * scale,
            caret_y + caret_height,
        );
        painter.fill_color(Fill::NonZero, transform, base_color, &caret_rect.into());
    }

    // Underline the IME composition run so it reads as an in-progress
    // composition: under the glyphs, at the caret's last device px (#320,
    // #3731, #3784).
    if let Some((a, b)) = shown.preedit {
        let (a, b) = (a.min(text.len()), b.min(text.len()));
        // On the line of its first byte's caret, read from that byte, not
        // found from where the caret stands (#3854).
        let (start_x, start_y, line) = fc::field_caret_on_line(
            node,
            &text_layout,
            scale as f32,
            a,
            rinch_core::dom::CaretAffinity::Downstream,
        );
        let (end_x, _) = crate::text_query::caret_position_for_offset_layout(&text_layout, b);
        let height = fc::field_caret_height(node, scale as f32) as f64;
        let underline_y = text_y + start_y as f64 + lines.dy(line) + height - scale;
        let ul_rect = Rect::new(
            text_x + start_x as f64,
            underline_y,
            text_x + end_x as f64,
            underline_y + scale,
        );
        painter.fill_color(Fill::NonZero, transform, base_color, &ul_rect.into());
    }

    if clip.is_some() {
        painter.pop_layer();
    }
}

/// Where the caret is painted, `(x, top, height)` in device px: on its line
/// of `layout` (the device-scale one), moved with the line onto its 1x
/// place ([`DeviceLines`]), its height the primary font's content area
/// rounded at 1x and scaled (#3731, #3784). `(x, text_x, text_y)`: the
/// box's left and the text's origin.
fn caret_rect(
    node: &Node,
    shown: &fc::Displayed<'_>,
    layout: &parley::layout::Layout<Brush>,
    lines: &DeviceLines,
    scale: f64,
    (x, text_x, text_y): (f64, f64, f64),
) -> (f64, f64, f64) {
    let text = &shown.text;
    // An upstream caret at a soft wrap is drawn at the end of the upper line
    // (#941). It is the committed text's caret: a composition moves the
    // caret to the preedit's end, which nothing set an affinity for.
    let affinity = if shown.composing || shown.is_placeholder {
        rinch_core::dom::CaretAffinity::Downstream
    } else {
        fc::caret_affinity(node)
    };
    // The caret and the line it is drawn on, read from its byte and
    // affinity: found from its midpoint, at a `line-height` of a pixel or two
    // it could be the line above (#3854, as #3842 found for a selection
    // rect).
    let (cx, cy, line) = if text.is_empty() || shown.is_placeholder {
        // Where the field's alignment puts an empty line (#2939) — not at a
        // shown placeholder's start — over where a glyph would stand on it
        // (#320), as `form_control::painted_caret_rect` puts it. Relative to
        // the text's origin, which sits at the placeholder's offset in the
        // column (and the empty field has no scroll).
        let (_, cy, line) = fc::field_caret_on_line(
            node,
            layout,
            scale as f32,
            0,
            rinch_core::dom::CaretAffinity::Downstream,
        );
        let cx = (fc::field_empty_caret_x(node)
            - fc::field_line_offset(node, layout, scale as f32))
            * scale as f32;
        (cx, cy, line)
    } else {
        fc::field_caret_on_line(
            node,
            layout,
            scale as f32,
            shown.cursor.min(text.len()),
            affinity,
        )
    };
    let height = fc::field_caret_height(node, scale as f32) as f64;
    let (column_left, column_width) = fc::text_column(node);
    // Held inside the column (#2939): a caret at a line's right edge.
    let right = x + (column_left + column_width) as f64 * scale - fc::CARET_WIDTH as f64 * scale;
    let caret_x = (text_x + cx as f64).min(right);
    (caret_x, text_y + cy as f64 + lines.dy(line), height)
}
