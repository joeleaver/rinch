//! An `<input>`'s or `<textarea>`'s value as paint draws it: the text (or
//! its placeholder, or password bullets, with an IME composition spliced
//! in), its selection, spelling marks, caret and composition underline.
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

/// What [`paint_input_value`] draws, after the composition, placeholder
/// and password rules: the text, whether it is the placeholder, the caret
/// and selection anchor bytes in it, and the composition's byte range.
struct Shown<'a> {
    text: std::borrow::Cow<'a, str>,
    is_placeholder: bool,
    cursor: usize,
    anchor: usize,
    preedit: Option<(usize, usize)>,
    composing: bool,
}

/// The text `node` shows for `value` (paint's rule, which
/// `form_control::displayed_text` mirrors for the 1x readers).
fn shown<'a>(node: &'a Node, value: &'a str) -> Shown<'a> {
    let attr = |k: &str| node.attributes().get(k);
    let focused = attr("data-focused") == Some("true");
    let cursor = attr("data-cursor-pos")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(0);
    let anchor = attr("data-selection-start")
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(cursor);
    let is_password = attr("type") == Some("password");
    let placeholder = attr("placeholder").unwrap_or("");
    // IME composition (preedit): the in-progress composition string lives
    // only in `data-preedit` (written by the runtime during composition) —
    // never in the field's `value`. Spliced into the displayed text at the
    // caret so it flows inline, its run underlined, the caret at its end.
    // Composition takes precedence over the placeholder.
    let preedit = attr("data-preedit").unwrap_or("");
    let composing = focused && !preedit.is_empty() && !is_password;
    if composing {
        let mut c = cursor.min(value.len());
        while !value.is_char_boundary(c) {
            c -= 1;
        }
        let end = c + preedit.len();
        return Shown {
            text: format!("{}{}{}", &value[..c], preedit, &value[c..]).into(),
            is_placeholder: false,
            cursor: end,
            anchor: end,
            preedit: Some((c, end)),
            composing,
        };
    }
    if value.is_empty() && !placeholder.is_empty() {
        return Shown {
            text: placeholder.into(),
            is_placeholder: true,
            cursor,
            anchor,
            preedit: None,
            composing,
        };
    }
    if is_password && !value.is_empty() {
        // Masked: one bullet per character, the bytes moved onto them.
        const BULLET: &str = "\u{2022}";
        let chars = |b: usize| value[..b.min(value.len())].chars().count() * BULLET.len();
        return Shown {
            text: BULLET.repeat(value.chars().count()).into(),
            is_placeholder: false,
            cursor: chars(cursor),
            anchor: chars(anchor),
            preedit: None,
            composing,
        };
    }
    Shown {
        text: value.into(),
        is_placeholder: false,
        cursor,
        anchor,
        preedit: None,
        composing,
    }
}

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
    let shown = shown(node, value);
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
    let text_layout = fc::field_text_layout(
        node,
        text,
        scale as f32,
        Some(Brush::Solid(color)),
        font_cx,
        layout_cx,
    );
    let (origin_x, _) = fc::field_text_origin(node, &text_layout, scale as f32, scroll);
    // Each line where the 1x text puts it, scaled (#3789, #3800): at scale
    // 1 the layout is the 1x one, and its lines are kept for a later scale
    // (#3801); off it, the kept 1x lines are read, or the text is shaped at
    // 1x once.
    let css = if scale == 1.0 {
        fc::keep_field_lines(node, fc::field_text_key(node, text, tree), &text_layout)
    } else {
        fc::field_lines(node, text, font_cx, layout_cx, tree)
    };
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

    // A text control's text, selection, caret and composition underline are
    // clipped as Chrome's inner editor clips them, whenever they could reach
    // past it. A single-line field: to its content box horizontally (its
    // padding box vertically) once its line overflows the column or is
    // scrolled (#1721), or its line or caret reaches past the padding box's
    // top or bottom (#3792: Chrome 159 cuts a 20px field's caret at its
    // bottom when the line, Inter's `y` beside the Rinch Axis Test face, is
    // 24 tall). A textarea, a scroll container: to its padding box once its
    // text is taller than the content box or scrolled (#827). Text that
    // fits needs no clip.
    let style = &node.computed_style;
    let (column_left, column_width) = fc::text_column(node);
    let column_left = column_left as f64 * scale;
    let column_width = column_width as f64 * scale;
    let top = style.border_top_width.to_px() as f64 * scale;
    let bottom = style.border_bottom_width.to_px() as f64 * scale;
    let padding_box = (y + top, (y + h - bottom).max(y + top));
    let clip = if is_textarea {
        let left = style.border_left_width.to_px() as f64 * scale;
        let right = style.border_right_width.to_px() as f64 * scale;
        let pad_top = style.padding_top.to_px() as f64 * scale;
        let pad_bottom = style.padding_bottom.to_px() as f64 * scale;
        let content_h = h - top - bottom - pad_top - pad_bottom;
        (scroll.1 > 0.0 || css.height as f64 * scale > content_h).then(|| {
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
        let line = lines.line_box(0).map(|(t, b)| (text_y + t, text_y + b));
        let caret_span = caret.map(|(_, t, h)| (t, t + h));
        let overflows_y = [line, caret_span]
            .into_iter()
            .flatten()
            .any(|(t, b)| t < padding_box.0 || b > padding_box.1);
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

    // The selection: each line's rect its 1x line box, scaled.
    if is_focused && shown.cursor != shown.anchor && !shown.is_placeholder && !text.is_empty() {
        let start = shown.cursor.min(shown.anchor).min(text.len());
        let end = shown.cursor.max(shown.anchor).min(text.len());
        let rects = crate::text_query::selection_rects_for_layout(&text_layout, start, end)
            .into_iter()
            .map(|(left, rect_top, width, height)| {
                let line = fc::line_index_at(&text_layout, rect_top + height / 2.0);
                match lines.line_box(line) {
                    Some((t, b)) => (left, t as f32, width, (b - t) as f32),
                    None => (left, rect_top, width, height),
                }
            })
            .collect();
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
        let (start_x, start_y) = fc::field_caret_position(
            node,
            &text_layout,
            scale as f32,
            a,
            rinch_core::dom::CaretAffinity::Downstream,
        );
        let (end_x, _) = crate::text_query::caret_position_for_offset_layout(&text_layout, b);
        let height = fc::field_caret_height(node, scale as f32) as f64;
        let dy = lines.dy(fc::line_index_at(
            &text_layout,
            start_y + height as f32 / 2.0,
        ));
        let underline_y = text_y + start_y as f64 + dy + height - scale;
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
    shown: &Shown<'_>,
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
    let (cx, cy) = if text.is_empty() || shown.is_placeholder {
        // Where the field's alignment puts an empty line (#2939) — not at a
        // shown placeholder's start — over where a glyph would stand on it
        // (#320), as `form_control::painted_caret_rect` puts it. Relative to
        // the text's origin, which sits at the placeholder's offset in the
        // column (and the empty field has no scroll).
        (
            (fc::field_empty_caret_x(node) - fc::field_line_offset(node, layout, scale as f32))
                * scale as f32,
            fc::field_caret_position(
                node,
                layout,
                scale as f32,
                0,
                rinch_core::dom::CaretAffinity::Downstream,
            )
            .1,
        )
    } else {
        fc::field_caret_position(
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
    let dy = lines.dy(fc::line_index_at(layout, cy + height as f32 / 2.0));
    (caret_x, text_y + cy as f64 + dy, height)
}
