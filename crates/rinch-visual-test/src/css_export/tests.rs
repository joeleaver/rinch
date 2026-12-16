use super::*;
use serde_json::json;

#[test]
fn test_basic_styles() {
    let styles = json!({
        "display": "Flex",
        "flex_direction": "Column",
        "padding_top": {"Length": 16.0},
        // `ComputedStyle` has no flat `background_color` field; it carries a
        // `background: BackgroundValue` enum. Fixtures here must use the
        // shape rinch-dom actually serializes, or they pass while the
        // exporter emits nothing for a real screen.
        "background": {"Color": "#1a1a1a"}
    });
    let css = computed_style_to_css(&styles);
    assert!(css.contains("display: flex"));
    assert!(css.contains("flex-direction: column"));
    assert!(css.contains("padding-top: 16px"));
    assert!(css.contains("background-color: #1a1a1a"));
}

#[test]
fn test_skip_defaults() {
    // `Static` is the default `PositionValue`, so it is the one to omit.
    let styles = json!({
        "display": "Flex",
        "position": "Static",
        "overflow_x": "Visible",
        "flex_direction": "Row",
        "flex_wrap": "NoWrap",
        "background": "None",
        "visibility": "Visible",
        "border_top_style": "None"
    });
    let css = computed_style_to_css(&styles);
    assert!(css.contains("display: flex"));
    assert!(!css.contains("position"));
    assert!(!css.contains("overflow"));
    assert!(!css.contains("flex-direction"));
    assert!(!css.contains("flex-wrap"));
    assert!(!css.contains("background"));
    assert!(!css.contains("visibility"));
    assert!(!css.contains("border-top-style"));
}

/// `position: relative` establishes a containing block, so dropping it (as
/// the exporter used to, treating `relative` rather than `static` as the
/// default) re-parents every absolutely-positioned descendant in the
/// browser reference.
#[test]
fn test_relative_position_is_emitted() {
    let css = computed_style_to_css(&json!({"position": "Relative"}));
    assert!(css.contains("position: relative"), "{css}");

    let css = computed_style_to_css(&json!({"position": "Sticky"}));
    assert!(css.contains("position: sticky"), "{css}");
}

#[test]
fn test_border_style_and_color_come_from_their_own_fields() {
    // A resolved non-zero width with `border-style: none` paints nothing in
    // rinch; inferring "solid" from the width alone put a phantom border in
    // the browser reference.
    let css = computed_style_to_css(&json!({
        "border_top_width": {"Length": 1.0},
        "border_top_style": "None",
    }));
    assert!(!css.contains("border-top-style"), "{css}");

    let css = computed_style_to_css(&json!({
        "border_top_width": {"Length": 1.0},
        "border_top_style": "Solid",
        "border_top_color": "#ff0000",
    }));
    assert!(css.contains("border-top-width: 1px"), "{css}");
    assert!(css.contains("border-top-style: solid"), "{css}");
    assert!(css.contains("border-top-color: #ff0000"), "{css}");
}

#[test]
fn test_background_gradient_and_image() {
    let css = computed_style_to_css(&json!({
        "background": {
            "LinearGradient": {
                "angle_degrees": 90.0,
                "stops": [
                    {"position": "Zero", "color": "#000000"},
                    {"position": {"Percent": 1.0}, "color": "#ffffff"}
                ]
            }
        }
    }));
    assert!(
        css.contains("background-image: linear-gradient(90deg, #000000 0px, #ffffff 100%)"),
        "{css}"
    );

    // #2719: a conic stop is a share of a turn, written as a percentage.
    let css = computed_style_to_css(&json!({
        "background": {
            "ConicGradient": {
                "from_degrees": 37.0,
                "position_x": {"Percent": 0.3},
                "position_y": {"Length": 41.0},
                "repeating": true,
                "stops": [
                    {"position": {"Percent": 0.0}, "color": "#000000"},
                    {"position": {"Percent": 0.25}, "color": "#ffffff"}
                ]
            }
        }
    }));
    assert!(
        css.contains(
            "background-image: repeating-conic-gradient(from 37deg at 30% 41px, \
             #000000 0%, #ffffff 25%)"
        ),
        "{css}"
    );

    let css = computed_style_to_css(&json!({
        "background": {"Image": {"url": "/tmp/a b.png"}}
    }));
    assert!(
        css.contains("background-image: url(\"/tmp/a b.png\")"),
        "{css}"
    );
}

/// #1798: the gradient fields as `rinch-dom` serializes them now — stop
/// positions, `repeating`, a radial gradient's shape and centre. The
/// export read a stop's old `offset` field, so after #1798 every stop
/// came out at `0.00%`; this test serializes a real computed style
/// rather than hand-written JSON so a field rename fails it.
#[test]
fn gradients_export_from_a_real_computed_style() {
    use rinch_core::dom::{DomContent, DomTree};
    let css_of = |style: &str| {
        let mut doc = rinch_dom::RinchDocument::new();
        let body = doc.body();
        let n = doc.create_element("div");
        doc.set_attribute(n, "style", style);
        doc.append_child(body, n);
        doc.resolve_layout(100.0, 100.0);
        let cs = &doc.tree.get(n.0).unwrap().computed_style;
        computed_style_to_css(&serde_json::to_value(cs).unwrap())
    };
    let css = css_of(
        "background: repeating-linear-gradient(90deg, transparent 0 31px, #262a33 31px 32px)",
    );
    assert!(
        css.contains(
            "background-image: repeating-linear-gradient(90deg, #00000000 0px, \
             #00000000 31px, #262a33 31px, #262a33 32px)"
        ),
        "{css}"
    );
    let css = css_of("background: radial-gradient(120% 60% at 50% -8%, red, transparent 55%)");
    assert!(
        css.contains("radial-gradient(ellipse 120% 60% at 50% -8%, #ff0000, #00000000 55%)"),
        "{css}"
    );
}

#[test]
fn test_visibility_and_z_index() {
    let css = computed_style_to_css(&json!({"visibility": "Hidden", "z_index": 5}));
    assert!(css.contains("visibility: hidden"), "{css}");
    assert!(css.contains("z-index: 5"), "{css}");
}

#[test]
fn test_dimensions() {
    let styles = json!({
        "width": {"Length": 200.0},
        "height": {"Percent": 0.5},
        "min_width": "Auto"
    });
    let css = computed_style_to_css(&styles);
    assert!(css.contains("width: 200px"));
    assert!(css.contains("height: 50%"));
    assert!(!css.contains("min-width"));
}

#[test]
fn test_colors() {
    let styles = json!({
        "background": {"Color": "#ff5733"},
        "color": "#000000ff",
        "border_left_color": "#00000080"
    });
    let css = computed_style_to_css(&styles);
    assert!(css.contains("background-color: #ff5733"));
    assert!(css.contains("color: #000000ff"));
    assert!(css.contains("border-left-color: #00000080"));
}

#[test]
fn test_typography() {
    let styles = json!({
        "font_size": 20.0,
        "font_weight": 700.0,
        "font_family": "Arial, sans-serif",
        "font_style": "Italic",
        "line_height": {"Relative": 1.5},
        "text_align": "Center"
    });
    let css = computed_style_to_css(&styles);
    assert!(css.contains("font-size: 20px"));
    assert!(css.contains("font-weight: 700"));
    assert!(css.contains("font-family: Arial, sans-serif"));
    assert!(css.contains("font-style: italic"));
    assert!(css.contains("line-height: 1.5"));
    assert!(css.contains("text-align: center"));
}

#[test]
fn test_text_decoration() {
    let styles = json!({
        "text_decoration": {
            "underline": true,
            "strikethrough": false
        }
    });
    let css = computed_style_to_css(&styles);
    assert!(css.contains("text-decoration: underline"));

    let styles = json!({
        "text_decoration": {
            "underline": true,
            "strikethrough": true
        }
    });
    let css = computed_style_to_css(&styles);
    assert!(css.contains("text-decoration: underline line-through"));
}

#[test]
fn test_flexbox() {
    let styles = json!({
        "display": "Flex",
        "flex_grow": 1.0,
        "flex_shrink": 0.0,
        "align_items": "Center",
        "justify_content": "SpaceBetween"
    });
    let css = computed_style_to_css(&styles);
    assert!(css.contains("display: flex"));
    assert!(css.contains("flex-grow: 1"));
    assert!(css.contains("flex-shrink: 0"));
    assert!(css.contains("align-items: center"));
    assert!(css.contains("justify-content: space-between"));
}

#[test]
fn test_border_radius() {
    let styles = json!({
        "border_radius_top_left": {"Length": 8.0},
        "border_radius_top_right": {"Length": 8.0},
        "border_radius_bottom_right": "Zero",
        "border_radius_bottom_left": "Zero"
    });
    let css = computed_style_to_css(&styles);
    assert!(css.contains("border-top-left-radius: 8px"));
    assert!(css.contains("border-top-right-radius: 8px"));
    assert!(!css.contains("border-bottom-right-radius"));
    assert!(!css.contains("border-bottom-left-radius"));
}

/// Every `DisplayValue` variant rinch-dom can serialize must have an arm
/// here, because the fallback is `"flex"` rather than an error (#607).
///
/// `inline-grid` is the variant that prompted this: a node whose `display`
/// is `InlineGrid` would otherwise have been exported to the browser
/// reference as `display: flex`, which is not merely a different value — it
/// is a different formatting context, so the reference render would have
/// disagreed with rinch by design and the comparison would have reported a
/// rinch bug that does not exist.
///
/// The unknown-string case is the control: it is what the `"flex"` fallback
/// is for, and it is why a missing arm is silent.
#[test]
fn every_display_value_has_an_arm_rather_than_falling_back_to_flex() {
    // The whole emitted string, not `contains`: "display: inline" is a
    // prefix of "display: inline-grid", so a substring check would let
    // `Inline` pass while emitting the wrong value.
    let css_for = |v: &str| computed_style_to_css(&json!({"display": v}));
    for (variant, css) in [
        ("InlineGrid", "display: inline-grid;"),
        ("Grid", "display: grid;"),
        ("InlineFlex", "display: inline-flex;"),
        ("InlineBlock", "display: inline-block;"),
        ("Inline", "display: inline;"),
        ("Block", "display: block;"),
        ("Contents", "display: contents;"),
        ("None", "display: none;"),
        ("Flex", "display: flex;"),
        ("ListItem", "display: list-item;"),
        // The control: this is what the fallback is for, and why a missing
        // arm is silent rather than an error.
        ("SomethingNew", "display: flex;"),
    ] {
        assert_eq!(css_for(variant), css, "DisplayValue::{variant}");
    }
}
