//! Emitters for the other value types: one per serialized shape.

use serde_json::Value;

/// Emit a color field. Colors serialize as `"#rrggbb"`/`"#rrggbbaa"`, or `null`
/// when unset — in which case nothing is emitted and the property inherits.
pub(super) fn emit_color(
    css: &mut String,
    obj: &serde_json::Map<String, Value>,
    key: &str,
    prop: &str,
) {
    if let Some(v) = obj.get(key).and_then(|v| v.as_str()) {
        css.push_str(&format!("{}: {}; ", prop, v));
    }
}

/// Emit one side's `border-style` from a `BorderStyleValue`.
pub(super) fn emit_border_style(
    css: &mut String,
    obj: &serde_json::Map<String, Value>,
    key: &str,
    prop: &str,
) {
    if let Some(v) = obj.get(key).and_then(|v| v.as_str()) {
        let css_val = match v {
            "Solid" => "solid",
            "Dashed" => "dashed",
            "Dotted" => "dotted",
            "Double" => "double",
            "Hidden" => "hidden",
            "Inset" => "inset",
            "Outset" => "outset",
            "Groove" => "groove",
            "Ridge" => "ridge",
            // "None" is the default; nothing to emit.
            _ => return,
        };
        css.push_str(&format!("{}: {}; ", prop, css_val));
    }
}

pub(super) fn emit_visibility(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("visibility").and_then(|v| v.as_str()) {
        let css_val = match v {
            "Hidden" => "hidden",
            "Collapse" => "collapse",
            // "Visible" is the default; nothing to emit.
            _ => return,
        };
        css.push_str(&format!("visibility: {}; ", css_val));
    }
}

pub(super) fn emit_overflow(
    css: &mut String,
    obj: &serde_json::Map<String, Value>,
    key: &str,
    prop: &str,
) {
    if let Some(v) = obj.get(key).and_then(|v| v.as_str()) {
        let css_val = match v {
            "Hidden" => "hidden",
            "Scroll" => "scroll",
            "Auto" => "auto",
            "Clip" => "clip",
            // "Visible" is the default; nothing to emit.
            _ => return,
        };
        css.push_str(&format!("{}: {}; ", prop, css_val));
    }
}

pub(super) fn emit_dimension(
    css: &mut String,
    obj: &serde_json::Map<String, Value>,
    key: &str,
    prop: &str,
) {
    if let Some(v) = obj.get(key) {
        if let Some(s) = v.as_str()
            && s == "Auto"
        {
            return;
        } // Skip auto
        if let Some(o) = v.as_object() {
            if let Some(len) = o.get("Length").and_then(|v| v.as_f64()) {
                css.push_str(&format!("{}: {}px; ", prop, len));
            } else if let Some(pct) = o.get("Percent").and_then(|v| v.as_f64()) {
                css.push_str(&format!("{}: {}%; ", prop, pct * 100.0));
            }
        }
    }
}

pub(super) fn emit_length_percentage(
    css: &mut String,
    obj: &serde_json::Map<String, Value>,
    key: &str,
    prop: &str,
) {
    if let Some(v) = obj.get(key) {
        if let Some(s) = v.as_str()
            && s == "Zero"
        {
            return;
        } // Skip zero
        if let Some(o) = v.as_object() {
            if let Some(len) = o.get("Length").and_then(|v| v.as_f64()) {
                if len.abs() > 0.01 {
                    css.push_str(&format!("{}: {}px; ", prop, len));
                }
            } else if let Some(pct) = o.get("Percent").and_then(|v| v.as_f64()) {
                css.push_str(&format!("{}: {}%; ", prop, pct * 100.0));
            }
        }
    }
}

pub(super) fn emit_length_percentage_auto(
    css: &mut String,
    obj: &serde_json::Map<String, Value>,
    key: &str,
    prop: &str,
) {
    if let Some(v) = obj.get(key) {
        if let Some(s) = v.as_str()
            && s == "Auto"
        {
            return;
        } // Skip auto
        if let Some(o) = v.as_object() {
            if let Some(len) = o.get("Length").and_then(|v| v.as_f64()) {
                css.push_str(&format!("{}: {}px; ", prop, len));
            } else if let Some(pct) = o.get("Percent").and_then(|v| v.as_f64()) {
                css.push_str(&format!("{}: {}%; ", prop, pct * 100.0));
            }
        }
    }
}

pub(super) fn emit_f32(
    css: &mut String,
    obj: &serde_json::Map<String, Value>,
    key: &str,
    prop: &str,
    default: f64,
) {
    if let Some(v) = obj.get(key).and_then(|v| v.as_f64())
        && (v - default).abs() > 0.01
    {
        css.push_str(&format!("{}: {}; ", prop, v));
    }
}

pub(super) fn emit_flex_direction(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("flex_direction").and_then(|v| v.as_str()) {
        let css_val = match v {
            "Column" => "column",
            "RowReverse" => "row-reverse",
            "ColumnReverse" => "column-reverse",
            // "Row" is the default; nothing to emit.
            _ => return,
        };
        css.push_str(&format!("flex-direction: {}; ", css_val));
    }
}

pub(super) fn emit_flex_wrap(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("flex_wrap").and_then(|v| v.as_str()) {
        let css_val = match v {
            "Wrap" => "wrap",
            "WrapReverse" => "wrap-reverse",
            // "NoWrap" is the default; nothing to emit.
            _ => return,
        };
        css.push_str(&format!("flex-wrap: {}; ", css_val));
    }
}

pub(super) fn emit_align(
    css: &mut String,
    obj: &serde_json::Map<String, Value>,
    key: &str,
    prop: &str,
) {
    if let Some(v) = obj.get(key).and_then(|v| v.as_str()) {
        let css_val = match v {
            "FlexStart" => "flex-start",
            "FlexEnd" => "flex-end",
            "Center" => "center",
            "Baseline" => "baseline",
            "Stretch" => "stretch",
            _ => return,
        };
        css.push_str(&format!("{}: {}; ", prop, css_val));
    }
}

pub(super) fn emit_justify(
    css: &mut String,
    obj: &serde_json::Map<String, Value>,
    key: &str,
    prop: &str,
) {
    if let Some(v) = obj.get(key).and_then(|v| v.as_str()) {
        let css_val = match v {
            "FlexStart" => "flex-start",
            "FlexEnd" => "flex-end",
            "Center" => "center",
            "SpaceBetween" => "space-between",
            "SpaceAround" => "space-around",
            "SpaceEvenly" => "space-evenly",
            _ => return,
        };
        css.push_str(&format!("{}: {}; ", prop, css_val));
    }
}

pub(super) fn emit_font_style(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("font_style").and_then(|v| v.as_str()) {
        let css_val = match v {
            "Italic" => "italic",
            "Oblique" => "oblique",
            // "Normal" is the default; nothing to emit.
            _ => return,
        };
        css.push_str(&format!("font-style: {}; ", css_val));
    }
}

pub(super) fn emit_line_height(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("line_height") {
        if let Some(s) = v.as_str()
            && s == "Normal"
        {
            return;
        }
        if let Some(o) = v.as_object() {
            if let Some(n) = o.get("Relative").and_then(|v| v.as_f64()) {
                css.push_str(&format!("line-height: {:.2}; ", n));
            } else if let Some(len) = o.get("Absolute").and_then(|v| v.as_f64()) {
                css.push_str(&format!("line-height: {:.2}px; ", len));
            }
        }
    }
}

pub(super) fn emit_letter_spacing(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("letter_spacing").and_then(|v| v.as_f64())
        && v.abs() > 0.001
    {
        // Only emit if non-zero
        css.push_str(&format!("letter-spacing: {:.2}px; ", v));
    }
}

pub(super) fn emit_word_spacing(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("word_spacing").and_then(|v| v.as_f64())
        && v.abs() > 0.001
    {
        // Only emit if non-zero
        css.push_str(&format!("word-spacing: {:.2}px; ", v));
    }
}

pub(super) fn emit_text_align(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("text_align").and_then(|v| v.as_str()) {
        let css_val = match v {
            "Center" => "center",
            "End" => "right",
            "Justify" => "justify",
            // "Start" is the default; nothing to emit.
            _ => return,
        };
        css.push_str(&format!("text-align: {}; ", css_val));
    }
}

pub(super) fn emit_text_decoration(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("text_decoration")
        && let Some(o) = v.as_object()
    {
        let underline = o
            .get("underline")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let strikethrough = o
            .get("strikethrough")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if underline && strikethrough {
            css.push_str("text-decoration: underline line-through; ");
        } else if underline {
            css.push_str("text-decoration: underline; ");
        } else if strikethrough {
            css.push_str("text-decoration: line-through; ");
        }
    }
}

pub(super) fn emit_white_space(css: &mut String, obj: &serde_json::Map<String, Value>) {
    if let Some(v) = obj.get("white_space").and_then(|v| v.as_str()) {
        let css_val = match v {
            "NoWrap" => "nowrap",
            "Pre" => "pre",
            "PreWrap" => "pre-wrap",
            "PreLine" => "pre-line",
            "BreakSpaces" => "break-spaces",
            // "Normal" is the default; nothing to emit.
            _ => return,
        };
        css.push_str(&format!("white-space: {}; ", css_val));
    }
}
