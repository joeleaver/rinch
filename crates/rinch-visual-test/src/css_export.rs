//! CSS export - converts ComputedStyle JSON to CSS property strings.

mod background;
mod emit;
#[cfg(test)]
mod tests;

use background::emit_background;
use emit::*;
use serde_json::Value;

/// Convert a computed_styles JSON object to an inline CSS string.
pub fn computed_style_to_css(styles: &Value) -> String {
    let mut css = String::new();

    let obj = match styles.as_object() {
        Some(o) => o,
        None => return css,
    };

    // Display
    if let Some(v) = obj.get("display").and_then(|v| v.as_str()) {
        let css_val = match v {
            "Flex" => "flex",
            "Block" => "block",
            "Grid" => "grid",
            "None" => "none",
            "Contents" => "contents",
            "Inline" => "inline",
            "InlineBlock" => "inline-block",
            "InlineFlex" => "inline-flex",
            "InlineGrid" => "inline-grid",
            "ListItem" => "list-item",
            _ => "flex",
        };
        css.push_str(&format!("display: {}; ", css_val));
    }

    // Position. `static` is the CSS *and* rinch default (`PositionValue`'s
    // `#[default]`), so that is the one to skip — emitting it for every node
    // while dropping `relative` (as this used to) silently moved the containing
    // block of every absolutely-positioned descendant in the browser render.
    if let Some(v) = obj.get("position").and_then(|v| v.as_str()) {
        let css_val = match v {
            "Absolute" => Some("absolute"),
            "Fixed" => Some("fixed"),
            "Relative" => Some("relative"),
            "Sticky" => Some("sticky"),
            // "Static" is the default; anything unrecognised is treated as it.
            _ => None,
        };
        if let Some(css_val) = css_val {
            css.push_str(&format!("position: {}; ", css_val));
        }
    }

    // Overflow
    emit_overflow(&mut css, obj, "overflow_x", "overflow-x");
    emit_overflow(&mut css, obj, "overflow_y", "overflow-y");

    // Dimensions
    emit_dimension(&mut css, obj, "width", "width");
    emit_dimension(&mut css, obj, "height", "height");
    emit_dimension(&mut css, obj, "min_width", "min-width");
    emit_dimension(&mut css, obj, "min_height", "min-height");
    emit_dimension(&mut css, obj, "max_width", "max-width");
    emit_dimension(&mut css, obj, "max_height", "max-height");

    // Flexbox
    emit_flex_direction(&mut css, obj);
    emit_flex_wrap(&mut css, obj);
    emit_f32(&mut css, obj, "flex_grow", "flex-grow", 0.0);
    emit_f32(&mut css, obj, "flex_shrink", "flex-shrink", 1.0);
    emit_dimension(&mut css, obj, "flex_basis", "flex-basis");
    emit_align(&mut css, obj, "align_items", "align-items");
    emit_align(&mut css, obj, "align_self", "align-self");
    emit_justify(&mut css, obj, "justify_content", "justify-content");

    // Padding
    emit_length_percentage(&mut css, obj, "padding_top", "padding-top");
    emit_length_percentage(&mut css, obj, "padding_right", "padding-right");
    emit_length_percentage(&mut css, obj, "padding_bottom", "padding-bottom");
    emit_length_percentage(&mut css, obj, "padding_left", "padding-left");

    // Margin
    emit_length_percentage_auto(&mut css, obj, "margin_top", "margin-top");
    emit_length_percentage_auto(&mut css, obj, "margin_right", "margin-right");
    emit_length_percentage_auto(&mut css, obj, "margin_bottom", "margin-bottom");
    emit_length_percentage_auto(&mut css, obj, "margin_left", "margin-left");

    // Gap
    emit_length_percentage(&mut css, obj, "gap_row", "row-gap");
    emit_length_percentage(&mut css, obj, "gap_column", "column-gap");

    // Positioning (inset)
    emit_length_percentage_auto(&mut css, obj, "top", "top");
    emit_length_percentage_auto(&mut css, obj, "right", "right");
    emit_length_percentage_auto(&mut css, obj, "bottom", "bottom");
    emit_length_percentage_auto(&mut css, obj, "left", "left");

    // Border widths
    emit_length_percentage(&mut css, obj, "border_top_width", "border-top-width");
    emit_length_percentage(&mut css, obj, "border_right_width", "border-right-width");
    emit_length_percentage(&mut css, obj, "border_bottom_width", "border-bottom-width");
    emit_length_percentage(&mut css, obj, "border_left_width", "border-left-width");

    // Per-side border styles. `ComputedStyle` carries `border_*_style`, so read
    // it rather than inferring "solid" from a non-zero width: `border-style:
    // none` with a resolved width paints nothing in rinch, and inferring solid
    // put a phantom border in the browser reference on every such node.
    emit_border_style(&mut css, obj, "border_top_style", "border-top-style");
    emit_border_style(&mut css, obj, "border_right_style", "border-right-style");
    emit_border_style(&mut css, obj, "border_bottom_style", "border-bottom-style");
    emit_border_style(&mut css, obj, "border_left_style", "border-left-style");

    // Per-side border colors. These serialize as "#rrggbb"/"#rrggbbaa" or null;
    // there is no aggregate `border_color` field (looking one up here always
    // missed, so every border fell back to the browser's `currentColor`).
    emit_color(&mut css, obj, "border_top_color", "border-top-color");
    emit_color(&mut css, obj, "border_right_color", "border-right-color");
    emit_color(&mut css, obj, "border_bottom_color", "border-bottom-color");
    emit_color(&mut css, obj, "border_left_color", "border-left-color");

    // Border radius (now supports percentages)
    emit_length_percentage(
        &mut css,
        obj,
        "border_radius_top_left",
        "border-top-left-radius",
    );
    emit_length_percentage(
        &mut css,
        obj,
        "border_radius_top_right",
        "border-top-right-radius",
    );
    emit_length_percentage(
        &mut css,
        obj,
        "border_radius_bottom_right",
        "border-bottom-right-radius",
    );
    emit_length_percentage(
        &mut css,
        obj,
        "border_radius_bottom_left",
        "border-bottom-left-radius",
    );

    // Background. `ComputedStyle` has no `background_color` field — it carries a
    // `background: BackgroundValue` enum, serialized as "None",
    // `{"Color": "#rrggbb"}` or a gradient/image variant. Reading the
    // non-existent flat key meant the exported page had no element backgrounds
    // at all, which is most of the ink on a real screen.
    emit_background(&mut css, obj);

    // Text color (already serialized as "#rrggbb" or "#rrggbbaa")
    emit_color(&mut css, obj, "color", "color");

    // Opacity / visibility / stacking
    emit_f32(&mut css, obj, "opacity", "opacity", 1.0);
    emit_visibility(&mut css, obj);
    if let Some(z) = obj.get("z_index").and_then(|v| v.as_i64()) {
        css.push_str(&format!("z-index: {}; ", z));
    }

    // Typography
    if let Some(v) = obj.get("font_size").and_then(|v| v.as_f64())
        && (v - 16.0).abs() > 0.01
    {
        css.push_str(&format!("font-size: {}px; ", v));
    }
    if let Some(v) = obj.get("font_weight").and_then(|v| v.as_f64())
        && (v - 400.0).abs() > 0.01
    {
        css.push_str(&format!("font-weight: {}; ", v as i32));
    }
    if let Some(v) = obj.get("font_family").and_then(|v| v.as_str())
        && !v.is_empty()
    {
        css.push_str(&format!("font-family: {}; ", v));
    }
    emit_font_style(&mut css, obj);
    emit_line_height(&mut css, obj);
    emit_letter_spacing(&mut css, obj);
    emit_word_spacing(&mut css, obj);
    emit_text_align(&mut css, obj);
    emit_text_decoration(&mut css, obj);
    emit_white_space(&mut css, obj);

    css.trim_end().to_string()
}
