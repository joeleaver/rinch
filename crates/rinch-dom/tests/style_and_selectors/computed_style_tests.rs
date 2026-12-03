use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::{
    BackgroundValue, BorderStyleValue, CursorValue, DisplayValue, OverflowValue,
    PointerEventsValue, PositionValue, TextOverflowValue, VisibilityValue, WhiteSpaceValue,
};

// Helper to check approximate float equality
fn approx_eq(a: f32, b: f32, epsilon: f32) -> bool {
    (a - b).abs() < epsilon
}

// ===== Visibility Tests =====

#[test]
fn test_visibility_default() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.visibility, VisibilityValue::Visible),
        "default visibility should be Visible"
    );
}

#[test]
fn test_visibility_hidden() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "visibility: hidden; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.visibility, VisibilityValue::Hidden),
        "visibility should be Hidden"
    );
}

#[test]
fn test_visibility_collapse() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "visibility: collapse; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.visibility, VisibilityValue::Collapse),
        "visibility should be Collapse"
    );
}

// ===== Pointer-events Tests =====

#[test]
fn test_pointer_events_default() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.pointer_events, PointerEventsValue::Auto),
        "default pointer-events should be Auto"
    );
}

#[test]
fn test_pointer_events_none() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "pointer-events: none; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.pointer_events, PointerEventsValue::None),
        "pointer-events should be None"
    );
}

// ===== Cursor Tests =====

#[test]
fn test_cursor_default() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.cursor, CursorValue::Auto),
        "default cursor should be Auto"
    );
}

#[test]
fn test_cursor_pointer() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "cursor: pointer; width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.cursor, CursorValue::Pointer),
        "cursor should be Pointer"
    );
}

#[test]
fn test_cursor_text() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "cursor: text; width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.cursor, CursorValue::Text),
        "cursor should be Text"
    );
}

// ===== Border Colors Tests =====

#[test]
fn test_border_color_uniform() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "border: 2px solid red; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        node.computed_style.border_top_color.is_some(),
        "border_top_color should be set"
    );
    assert!(
        node.computed_style.border_right_color.is_some(),
        "border_right_color should be set"
    );
    assert!(
        node.computed_style.border_bottom_color.is_some(),
        "border_bottom_color should be set"
    );
    assert!(
        node.computed_style.border_left_color.is_some(),
        "border_left_color should be set"
    );

    // Check that all border colors are red (approximately)
    let top_rgba = node.computed_style.border_top_color.unwrap().to_rgba8();
    assert_eq!(top_rgba.r, 255, "border-top should be red");
    assert_eq!(top_rgba.g, 0, "border-top should be red");
    assert_eq!(top_rgba.b, 0, "border-top should be red");
}

#[test]
fn test_border_color_per_side() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "border-style: solid; border-width: 2px; border-top-color: red; border-bottom-color: blue; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();

    // Check top is red
    let top_rgba = node
        .computed_style
        .border_top_color
        .expect("border_top_color should be set")
        .to_rgba8();
    assert_eq!(top_rgba.r, 255, "border-top should be red");
    assert_eq!(top_rgba.g, 0, "border-top should be red");
    assert_eq!(top_rgba.b, 0, "border-top should be red");

    // Check bottom is blue
    let bottom_rgba = node
        .computed_style
        .border_bottom_color
        .expect("border_bottom_color should be set")
        .to_rgba8();
    assert_eq!(bottom_rgba.r, 0, "border-bottom should be blue");
    assert_eq!(bottom_rgba.g, 0, "border-bottom should be blue");
    assert_eq!(bottom_rgba.b, 255, "border-bottom should be blue");
}

// ===== Border Styles Tests =====

#[test]
fn test_border_style_solid() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "border: 2px solid red; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(
            node.computed_style.border_top_style,
            BorderStyleValue::Solid
        ),
        "border-top-style should be Solid"
    );
    assert!(
        matches!(
            node.computed_style.border_right_style,
            BorderStyleValue::Solid
        ),
        "border-right-style should be Solid"
    );
}

#[test]
fn test_border_style_dashed() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "border: 2px dashed red; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(
            node.computed_style.border_top_style,
            BorderStyleValue::Dashed
        ),
        "border-top-style should be Dashed"
    );
}

#[test]
fn test_border_style_dotted() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "border: 2px dotted red; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(
            node.computed_style.border_top_style,
            BorderStyleValue::Dotted
        ),
        "border-top-style should be Dotted"
    );
}

#[test]
fn test_border_style_none() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.border_top_style, BorderStyleValue::None),
        "default border-top-style should be None"
    );
}

// ===== Outline Tests =====

#[test]
fn test_outline_width_and_color() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "outline: 3px solid red; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        approx_eq(node.computed_style.outline_width, 3.0, 0.01),
        "outline_width should be 3.0, got {}",
        node.computed_style.outline_width
    );
    assert!(
        node.computed_style.outline_color.is_some(),
        "outline_color should be set"
    );
    assert!(
        matches!(node.computed_style.outline_style, BorderStyleValue::Solid),
        "outline_style should be Solid"
    );

    let rgba = node.computed_style.outline_color.unwrap().to_rgba8();
    assert_eq!(rgba.r, 255, "outline color should be red");
}

#[test]
fn test_outline_offset() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "outline: 1px solid black; outline-offset: 5px; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        approx_eq(node.computed_style.outline_offset, 5.0, 0.01),
        "outline_offset should be 5.0, got {}",
        node.computed_style.outline_offset
    );
}

// ===== Z-index Tests =====

#[test]
fn test_z_index_auto() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        node.computed_style.z_index.is_none(),
        "default z_index should be None (auto)"
    );
}

#[test]
fn test_z_index_positive() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "z-index: 10; position: relative; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert_eq!(
        node.computed_style.z_index,
        Some(10),
        "z_index should be Some(10)"
    );
}

#[test]
fn test_z_index_negative() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "z-index: -5; position: relative; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert_eq!(
        node.computed_style.z_index,
        Some(-5),
        "z_index should be Some(-5)"
    );
}

// ===== Transform Tests =====

#[test]
fn test_transform_none() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        node.computed_style.transform.is_identity,
        "default transform should be identity"
    );
}

#[test]
fn test_transform_rotate() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "transform: rotate(45deg); width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        !node.computed_style.transform.is_identity,
        "transform should not be identity after rotate"
    );
}

#[test]
fn test_transform_scale() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "transform: scale(2); width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        !node.computed_style.transform.is_identity,
        "transform should not be identity after scale"
    );
    // Check that matrix[0] (scale_x) is approximately 2.0
    assert!(
        approx_eq(node.computed_style.transform.matrix[0] as f32, 2.0, 0.01),
        "transform matrix[0] should be approximately 2.0, got {}",
        node.computed_style.transform.matrix[0]
    );
    assert!(
        approx_eq(node.computed_style.transform.matrix[3] as f32, 2.0, 0.01),
        "transform matrix[3] should be approximately 2.0, got {}",
        node.computed_style.transform.matrix[3]
    );
}

/// The four coefficients `TransformValue` carries for percentage translates
/// are accumulated in the frame each translate actually runs in (#212), so a
/// regression names the accumulation rather than the composition downstream.
#[test]
fn test_transform_percentage_translate_coefficients() {
    // (declaration, expected pct_translate_w, expected pct_translate_h)
    let cases: [(&str, [f64; 2], [f64; 2]); 4] = [
        // Leading translate: the frame is the identity, so the coefficients
        // are just the fractions. This is what every shipped component does.
        ("translate(-50%, -50%)", [-0.5, 0.0], [0.0, -0.5]),
        // Behind a scale, the x fraction picks up the scale.
        ("scale(2) translateX(50%)", [1.0, 0.0], [0.0, 0.0]),
        // Behind a 90° rotation, `translateX` moves along the *y* axis, so its
        // contribution lands in the second coefficient.
        ("rotate(90deg) translateX(50%)", [0.0, 0.5], [0.0, 0.0]),
        // Two translates in different frames: the second is rotated, the
        // first is not.
        (
            "translateX(50%) rotate(90deg) translateY(50%)",
            [0.5, 0.0],
            [-0.5, 0.0],
        ),
    ];

    for (decl, want_w, want_h) in cases {
        let mut doc = RinchDocument::new();
        let body = doc.body();
        let div = doc.create_element("div");
        doc.set_attribute(
            div,
            "style",
            &format!("width: 100px; height: 40px; transform: {decl}"),
        );
        doc.append_child(body, div);
        doc.resolve_layout(800.0, 600.0);

        let tf = &doc.tree.get(div.0).unwrap().computed_style.transform;
        assert!(
            !tf.is_identity,
            "{decl}: a percentage translate is not a no-op"
        );
        for i in 0..2 {
            assert!(
                (tf.pct_translate_w[i] - want_w[i]).abs() < 1e-9,
                "{decl}: pct_translate_w = {:?}, expected {want_w:?}",
                tf.pct_translate_w
            );
            assert!(
                (tf.pct_translate_h[i] - want_h[i]).abs() < 1e-9,
                "{decl}: pct_translate_h = {:?}, expected {want_h:?}",
                tf.pct_translate_h
            );
        }
    }
}

/// `translate3d()` is the 2D translate with a z that flattening drops — not the
/// identity it used to fall through to, and its percentage part accumulates
/// like any other translate's (#212, #405).
#[test]
fn test_transform_translate3d_is_not_identity() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "width: 100px; height: 40px; transform: scale(2) translate3d(50%, 10px, 5px)",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let tf = &doc.tree.get(div.0).unwrap().computed_style.transform;
    assert!(!tf.is_identity, "translate3d must not flatten to identity");
    assert!(
        (tf.pct_translate_w[0] - 1.0).abs() < 1e-9,
        "the 50% must be doubled by the preceding scale, got {:?}",
        tf.pct_translate_w
    );
    // The px part rides the matrix and is doubled by the scale like any other
    // length: e = 2 * 0, f = 2 * 10.
    assert!(
        tf.matrix[4].abs() < 1e-9 && (tf.matrix[5] - 20.0).abs() < 1e-9,
        "translate3d's px part should compose normally, got {:?}",
        tf.matrix
    );
}

// ===== Background Gradient Tests =====

#[test]
fn test_background_solid_color() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "background-color: red; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.background, BackgroundValue::Color(_)),
        "background should be Color variant"
    );

    if let BackgroundValue::Color(color) = node.computed_style.background {
        let rgba = color.to_rgba8();
        assert_eq!(rgba.r, 255, "background color should be red");
        assert_eq!(rgba.g, 0, "background color should be red");
        assert_eq!(rgba.b, 0, "background color should be red");
    }
}

#[test]
fn test_background_linear_gradient() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "background: linear-gradient(to right, red, blue); width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(
            node.computed_style.background,
            BackgroundValue::LinearGradient { .. }
        ),
        "background should be LinearGradient variant"
    );

    if let BackgroundValue::LinearGradient { stops, .. } = &node.computed_style.background {
        assert!(
            stops.len() >= 2,
            "linear gradient should have at least 2 stops"
        );
    }
}

#[test]
fn test_background_radial_gradient() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "background: radial-gradient(red, blue); width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(
            node.computed_style.background,
            BackgroundValue::RadialGradient { .. }
        ),
        "background should be RadialGradient variant"
    );

    if let BackgroundValue::RadialGradient { stops, .. } = &node.computed_style.background {
        assert!(
            stops.len() >= 2,
            "radial gradient should have at least 2 stops"
        );
    }
}

// ===== Text Shadow Tests =====

#[test]
fn test_text_shadow_none() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        node.computed_style.text_shadow.is_empty(),
        "default text_shadow should be empty vec"
    );
}

#[test]
fn test_text_shadow_single() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "text-shadow: 2px 2px 4px black; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert_eq!(
        node.computed_style.text_shadow.len(),
        1,
        "text_shadow should have 1 entry"
    );

    let shadow = &node.computed_style.text_shadow[0];
    assert!(
        approx_eq(shadow.offset_x, 2.0, 0.01),
        "shadow offset_x should be 2.0, got {}",
        shadow.offset_x
    );
    assert!(
        approx_eq(shadow.offset_y, 2.0, 0.01),
        "shadow offset_y should be 2.0, got {}",
        shadow.offset_y
    );
    assert!(
        approx_eq(shadow.blur_radius, 4.0, 0.01),
        "shadow blur_radius should be 4.0, got {}",
        shadow.blur_radius
    );
}

// ===== Position Tests =====

#[test]
fn test_position_sticky() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "position: sticky; width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.position, PositionValue::Sticky),
        "position should be Sticky"
    );
}

#[test]
fn test_position_static_default() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        matches!(node.computed_style.position, PositionValue::Static),
        "default position should be Static"
    );
}

// ===== Filter Tests =====

#[test]
fn test_filter_brightness() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "filter: brightness(0.5); width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        approx_eq(node.computed_style.filter_brightness, 0.5, 0.01),
        "filter_brightness should be approximately 0.5, got {}",
        node.computed_style.filter_brightness
    );
}

#[test]
fn test_filter_grayscale() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "filter: grayscale(100%); width: 100px; height: 100px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert!(
        approx_eq(node.computed_style.filter_grayscale, 1.0, 0.01),
        "filter_grayscale should be approximately 1.0, got {}",
        node.computed_style.filter_grayscale
    );
}

// ===== Text Overflow Tests =====

#[test]
fn test_text_overflow_ellipsis() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "overflow: hidden; white-space: nowrap; text-overflow: ellipsis; width: 200px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert_eq!(
        node.computed_style.text_overflow,
        TextOverflowValue::Ellipsis,
        "text_overflow should be Ellipsis, got {:?}",
        node.computed_style.text_overflow
    );
    assert_eq!(
        node.computed_style.white_space,
        WhiteSpaceValue::NoWrap,
        "white_space should be NoWrap, got {:?}",
        node.computed_style.white_space
    );
    assert!(
        matches!(node.computed_style.overflow_x, OverflowValue::Hidden),
        "overflow_x should be Hidden, got {:?}",
        node.computed_style.overflow_x
    );
}

#[test]
fn test_text_overflow_default_is_clip() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 200px");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let node = doc.tree.get(div.0).unwrap();
    assert_eq!(
        node.computed_style.text_overflow,
        TextOverflowValue::Clip,
        "default text_overflow should be Clip"
    );
}

// ===== Tag-selector matching (stylo local_name regression) =====

#[test]
fn tag_selector_matches_table_cells_and_custom_tags() {
    // Regression: stylo's `local_name()` returned an interned atom only for a
    // hardcoded tag list; unlisted tags (`td`/`tr`/`th`, custom elements) fell back
    // to the empty atom and silently failed every type selector. Now any tag is
    // interned on demand, so bare tag selectors match it.
    let mut doc = RinchDocument::new();
    let body = doc.body();

    let style = doc.create_element("style");
    let css = doc.create_text("td { display: flex; } widget-x { display: flex; }");
    doc.append_child(style, css);
    doc.append_child(body, style);

    let td = doc.create_element("td");
    doc.append_child(body, td);
    let widget = doc.create_element("widget-x");
    doc.append_child(body, widget);

    doc.resolve_layout(800.0, 600.0);

    assert_eq!(
        doc.tree.get(td.0).unwrap().computed_style.display,
        DisplayValue::Flex,
        "a `td` tag selector now matches (was silently dropped)"
    );
    assert_eq!(
        doc.tree.get(widget.0).unwrap().computed_style.display,
        DisplayValue::Flex,
        "an unlisted custom-element tag selector matches via dynamic interning"
    );
}

/// Removing a selector-affecting attribute must re-resolve styles (symmetric with
/// setting one — issue #67). A `[data-x]` rule must stop applying once the
/// attribute is gone (e.g. a popup option losing its highlight).
#[test]
fn removing_attribute_restyles_the_node() {
    let blue = |bg: &BackgroundValue| {
        matches!(bg, BackgroundValue::Color(c)
            if c.components[2] > 0.9 && c.components[0] < 0.1)
    };
    let mut doc = RinchDocument::new();
    doc.load_css(
        "div { background-color: rgb(255, 255, 255); } \
         div[data-hl] { background-color: rgb(0, 0, 255); }",
    );
    let body = doc.body();
    let el = doc.create_element("div");
    doc.set_attribute(el, "data-hl", "");
    doc.append_child(body, el);
    doc.resolve_layout(400.0, 300.0);
    assert!(
        blue(&doc.tree.get(el.0).unwrap().computed_style.background),
        "with [data-hl] the option is blue"
    );

    doc.remove_attribute(el, "data-hl");
    doc.resolve_layout(400.0, 300.0);
    assert!(
        !blue(&doc.tree.get(el.0).unwrap().computed_style.background),
        "removing [data-hl] must drop the highlight background"
    );
}

/// #228: a `:focus-visible` rule applies only while the keyboard focus ring
/// flag is set — pointer-driven `:focus` alone must not match it, and clearing
/// the flag must drop the rule again.
#[test]
fn focus_visible_rule_needs_the_keyboard_flag() {
    let mut doc = RinchDocument::new();
    doc.load_css("div:focus-visible { outline-width: 3px; outline-style: solid; }");
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.set_attribute(div, "tabindex", "0");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);
    let outline = |doc: &RinchDocument| doc.tree.get(div.0).unwrap().computed_style.outline_width;
    assert_eq!(outline(&doc), 0.0, "unfocused: no ring");

    // Pointer-driven focus: :focus only.
    doc.update_focus(Some(div.0));
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        outline(&doc),
        0.0,
        ":focus alone must not match :focus-visible"
    );

    // Keyboard-driven focus sets the ring flag.
    doc.set_focus_visible(div.0, true);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        outline(&doc),
        3.0,
        "keyboard focus must match :focus-visible"
    );

    // Pointer interaction clears it again.
    doc.set_focus_visible(div.0, false);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(outline(&doc), 0.0, "clearing the flag must drop the ring");

    // And losing focus clears the flag itself.
    doc.set_focus_visible(div.0, true);
    doc.update_focus(None);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(outline(&doc), 0.0, "blur must drop the ring with the focus");
    assert!(
        !doc.tree.get(div.0).unwrap().is_focus_visible,
        "update_focus(None) must clear is_focus_visible on the old node"
    );
}

/// The theme's focus ring is a *bare* `:focus-visible { ... }` rule — stylo
/// buckets it into a state-gated `rare_pseudo_classes` map that is never
/// consulted for an unfocused node, so `focus_sensitive` cannot be set ahead
/// of the first focus. The `has_bare_focus_rules` fallback must invalidate
/// anyway or the default theme's ring never paints on the first Tab. (The
/// test above sidesteps this with `div:focus-visible`, which buckets by tag.)
#[test]
fn bare_focus_visible_rule_paints_on_first_focus() {
    let mut doc = RinchDocument::new();
    doc.load_css(":focus-visible { outline-width: 2px; outline-style: solid; }");
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", "width: 100px; height: 100px");
    doc.set_attribute(div, "tabindex", "0");
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);
    let outline = |doc: &RinchDocument| doc.tree.get(div.0).unwrap().computed_style.outline_width;
    assert_eq!(outline(&doc), 0.0, "unfocused: no ring");

    // First keyboard focus this node has ever seen: with the bare rule in a
    // state-gated bucket, only the has_bare_focus_rules fallback invalidates.
    doc.update_focus(Some(div.0));
    doc.set_focus_visible(div.0, true);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        outline(&doc),
        2.0,
        "a bare :focus-visible ring must paint on the FIRST focus"
    );

    doc.update_focus(None);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(outline(&doc), 0.0, "blur drops the bare ring");
}

/// #2208 review: the bare ring inside a cascade layer (the theme sheet under
/// `ComponentStyles::Layered`), and inside an `@media` inside a layer, still
/// paints on the first focus — the bare-focus scan recurses into every rule
/// that holds rules, not only `@media` and `@supports`.
#[test]
fn bare_focus_visible_rule_in_a_layer_paints_on_first_focus() {
    for css in [
        "@layer rinch-theme { :focus-visible { outline-width: 2px; outline-style: solid; } }",
        "@layer a { @media screen { :focus-visible { outline-width: 2px; outline-style: solid; } } }",
    ] {
        let mut doc = RinchDocument::new();
        doc.load_css(css);
        let body = doc.body();
        let div = doc.create_element("div");
        doc.set_attribute(div, "style", "width: 100px; height: 100px");
        doc.set_attribute(div, "tabindex", "0");
        doc.append_child(body, div);
        doc.resolve_layout(800.0, 600.0);
        let outline =
            |doc: &RinchDocument| doc.tree.get(div.0).unwrap().computed_style.outline_width;
        assert_eq!(outline(&doc), 0.0, "{css}: unfocused, no ring");
        doc.update_focus(Some(div.0));
        doc.set_focus_visible(div.0, true);
        doc.resolve_layout(800.0, 600.0);
        assert_eq!(
            outline(&doc),
            2.0,
            "{css}: the layered ring paints on the first focus"
        );
    }
}

// ===== #250: inline-style colours go through stylo (regression guard) =====

/// #250 was reported as "a named colour outside rinch-dom's legacy dozen (or an
/// `hsl()`) paints blank from an inline style". It does not: `style=""` is
/// compiled by stylo's full CSS Color 4 parser, not by `layout::parse_color`.
/// This pins that so the legacy parser's gaps can never leak back in here.
#[test]
fn inline_style_named_and_hsl_colours_resolve_via_stylo() {
    let mut doc = RinchDocument::new();
    let body = doc.body();

    let named = doc.create_element("div");
    doc.set_attribute(
        named,
        "style",
        "background-color: rebeccapurple; width: 10px; height: 10px",
    );
    doc.append_child(body, named);

    let hsl = doc.create_element("div");
    doc.set_attribute(
        hsl,
        "style",
        "background-color: hsl(270 50% 40%); width: 10px; height: 10px",
    );
    doc.append_child(body, hsl);

    doc.resolve_layout(800.0, 600.0);

    for (id, authored) in [(named, "rebeccapurple"), (hsl, "hsl(270 50% 40%)")] {
        let node = doc.tree.get(id.0).unwrap();
        let BackgroundValue::Color(color) = node.computed_style.background else {
            panic!("`background-color: {authored}` should resolve to a solid colour");
        };
        let rgba = color.to_rgba8();
        assert_eq!(
            (rgba.r, rgba.g, rgba.b, rgba.a),
            (102, 51, 153, 255),
            "`background-color: {authored}` should compute to #663399"
        );
    }
}

// ===== Ported from the deleted `ComputedStyle::from_props` tests (#254) =====
//
// `from_props` was a second, hand-rolled style resolver that nothing but its
// own three tests called. Those tests therefore asserted what `from_props`
// did, not what the renderer does — and since every real style resolution goes
// through stylo (`style_resolution/` -> `ComputedStyle::from_stylo`), the two
// could drift apart without a single test noticing.
//
// The assertions worth keeping are the ones about *values CSS should produce*.
// They are re-stated here against a real `RinchDocument`, so they now run
// through the cascade the renderer actually uses. Two of the three gained
// coverage in the move: the `flex: 1` shorthand is now checked as stylo
// expands it, and `flex-direction` is checked by the layout it produces rather
// than by reading a struct field back.

/// Was `test_computed_style_from_props`: `display`, `width`, `flex-grow` and a
/// longhand `padding` resolve to the expected computed values.
#[test]
fn declared_longhands_resolve_through_the_cascade() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(
        div,
        "style",
        "display: flex; width: 100px; flex-grow: 1; padding-top: 10px",
    );
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);

    let style = &doc.tree.get(div.0).unwrap().computed_style;
    assert!(
        matches!(style.display, DisplayValue::Flex),
        "display should be Flex, got {:?}",
        style.display
    );
    assert!(
        matches!(style.width, rinch_dom::computed_style::DimensionValue::Length(v)
            if approx_eq(v, 100.0, 0.01)),
        "width should be 100px, got {:?}",
        style.width
    );
    assert!(
        approx_eq(style.flex_grow, 1.0, 0.01),
        "flex-grow should be 1, got {}",
        style.flex_grow
    );
    assert!(
        matches!(style.padding_top, rinch_dom::computed_style::LengthPercentageValue::Length(v)
            if approx_eq(v, 10.0, 0.01)),
        "padding-top should be 10px, got {:?}",
        style.padding_top
    );
}

/// Was `test_flex_shorthand`: `flex: 1` expands to `1 1 0%`.
///
/// **This is the one place the port changed an expected value, and it is the
/// issue's thesis showing up as a concrete number.** The deleted test asserted
/// a flex-basis of `Length(0.0)`, because that is what `from_props` built.
/// Stylo produces `Percent(0.0)`, and stylo is right: CSS Flexbox expands
/// `flex: <number>` to `<number> 1 0%`, a percentage. So the dead resolver's
/// test had been green for as long as it existed while encoding a value the
/// real cascade never produces — exactly the drift that makes a second
/// unmaintained style path worth deleting rather than maintaining.
///
/// The two coincide for a container with a definite main size, which is why
/// nothing downstream ever noticed.
#[test]
fn the_flex_shorthand_expands_to_one_one_zero() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let container = doc.create_element("div");
    doc.set_attribute(container, "style", "display: flex; width: 300px");
    doc.append_child(body, container);
    let item = doc.create_element("div");
    doc.set_attribute(item, "style", "flex: 1");
    doc.append_child(container, item);
    doc.resolve_layout(800.0, 600.0);

    let style = &doc.tree.get(item.0).unwrap().computed_style;
    assert!(
        approx_eq(style.flex_grow, 1.0, 0.01),
        "flex: 1 sets flex-grow: 1, got {}",
        style.flex_grow
    );
    assert!(
        approx_eq(style.flex_shrink, 1.0, 0.01),
        "flex: 1 sets flex-shrink: 1, got {}",
        style.flex_shrink
    );
    assert!(
        matches!(style.flex_basis, rinch_dom::computed_style::DimensionValue::Percent(v)
            if approx_eq(v, 0.0, 0.01)),
        "flex: 1 sets flex-basis: 0%, got {:?}",
        style.flex_basis
    );

    // And the expansion is load-bearing, not decorative: a lone `flex: 1` item
    // fills its container because the basis is 0 and the grow factor is 1.
    let laid_out = doc.tree.get(item.0).unwrap().layout;
    assert!(
        approx_eq(laid_out.width, 300.0, 0.5),
        "the item should grow to the container's 300px, got {}",
        laid_out.width
    );
}

/// Was `test_to_taffy_style`: `display: flex` + `flex-direction: column` reach
/// Taffy.
///
/// The original read the two fields back off a `taffy::Style` it had just
/// built, which cannot fail for any reason a user would care about. This
/// asserts the same wiring by its consequence — children stack on the cross
/// axis — so it fails if the direction stops reaching the layout engine.
#[test]
fn flex_direction_column_reaches_the_layout_engine() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let container = doc.create_element("div");
    doc.set_attribute(
        container,
        "style",
        "display: flex; flex-direction: column; width: 200px",
    );
    doc.append_child(body, container);
    for _ in 0..2 {
        let child = doc.create_element("div");
        doc.set_attribute(child, "style", "width: 50px; height: 30px");
        doc.append_child(container, child);
    }
    doc.resolve_layout(800.0, 600.0);

    let style = &doc.tree.get(container.0).unwrap().computed_style;
    assert!(
        matches!(style.display, DisplayValue::Flex),
        "display should be Flex, got {:?}",
        style.display
    );

    let kids = doc.tree.get(container.0).unwrap().children.clone();
    assert_eq!(kids.len(), 2, "both children are in the tree");
    let first = doc.tree.get(kids[0]).unwrap().layout;
    let second = doc.tree.get(kids[1]).unwrap().layout;
    assert!(
        approx_eq(second.y - first.y, 30.0, 0.5),
        "a column flex container stacks its children vertically: expected the \
         second child 30px below the first, got {} -> {}",
        first.y,
        second.y
    );
    assert!(
        approx_eq(first.x, second.x, 0.5),
        "and does not advance them along the inline axis: {} vs {}",
        first.x,
        second.x
    );
}

// ===== #256: colours derived from `currentcolor` reach the cascade =====
//
// `ComputedColor` has five variants. `color_from_stylo` answers only for
// `Absolute`, and each of these ten call sites hand-checked `is_currentcolor()`
// first — so `currentcolor` itself worked and the other three element-dependent
// forms (`color-mix()`, a relative colour, `contrast-color()`) fell out as
// `None`, i.e. the declaration was silently dropped. They now go through
// stylo's own `resolve_to_absolute`, which is total over all five.

/// One `<div>` with `style`, laid out; returns its computed style.
fn computed(style: &str) -> rinch_dom::computed_style::ComputedStyle {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "style", &format!("width: 10px; height: 10px; {style}"));
    doc.append_child(body, div);
    doc.resolve_layout(800.0, 600.0);
    rinch_dom::computed_style::ComputedStyle::clone(&doc.tree.get(div.0).unwrap().computed_style)
}

fn rgba8(color: Option<peniko::Color>) -> Option<(u8, u8, u8, u8)> {
    let c = color?.to_rgba8();
    Some((c.r, c.g, c.b, c.a))
}

#[test]
fn background_color_mix_over_currentcolor_resolves() {
    let style =
        computed("color: rgb(255, 0, 0); background-color: color-mix(in srgb, currentcolor, blue)");
    let BackgroundValue::Color(color) = style.background else {
        panic!(
            "a mix over currentcolor should resolve to a solid colour, got {:?}",
            style.background
        );
    };
    let c = color.to_rgba8();
    assert_eq!((c.r, c.g, c.b, c.a), (128, 0, 128, 255));
}

/// All four sides, so no side's call site is left unpinned — each is its own
/// line at the cascade and a rewrite could miss one.
#[test]
fn border_colours_relative_to_currentcolor_resolve_on_every_side() {
    let style = computed(
        "color: rgb(10, 20, 30); border: 2px solid; \
         border-top-color: rgb(from currentcolor r g b / 50%); \
         border-right-color: color-mix(in srgb, currentcolor, transparent); \
         border-bottom-color: contrast-color(currentcolor); \
         border-left-color: rgb(from currentcolor r g b / 25%)",
    );
    assert_eq!(rgba8(style.border_top_color), Some((10, 20, 30, 128)));
    assert_eq!(rgba8(style.border_right_color), Some((10, 20, 30, 128)));
    assert_eq!(
        rgba8(style.border_bottom_color),
        Some((255, 255, 255, 255)),
        "white contrasts with a near-black currentcolor"
    );
    assert_eq!(rgba8(style.border_left_color), Some((10, 20, 30, 64)));
}

#[test]
fn outline_colour_contrast_over_currentcolor_resolves() {
    let style =
        computed("color: rgb(255, 255, 255); outline: 2px solid contrast-color(currentcolor)");
    assert_eq!(rgba8(style.outline_color), Some((0, 0, 0, 255)));
}

#[test]
fn shadow_colours_derived_from_currentcolor_resolve() {
    let style = computed(
        "color: rgb(255, 0, 0); \
         box-shadow: 1px 1px 2px color-mix(in srgb, currentcolor, blue); \
         text-shadow: 1px 1px 2px color-mix(in srgb, currentcolor, blue)",
    );
    assert_eq!(
        rgba8(style.box_shadow[0].color),
        Some((128, 0, 128, 255)),
        "a box-shadow colour derived from currentcolor used to be None"
    );
    assert_eq!(rgba8(style.text_shadow[0].color), Some((128, 0, 128, 255)));
}

#[test]
fn gradient_stops_derived_from_currentcolor_resolve() {
    let style = computed(
        "color: rgb(255, 0, 0); \
         background-image: linear-gradient(color-mix(in srgb, currentcolor, blue), \
                                           rgb(from currentcolor r g b / 50%) 100%)",
    );
    let BackgroundValue::LinearGradient { stops, .. } = style.background else {
        panic!("expected a linear gradient, got {:?}", style.background);
    };
    assert_eq!(rgba8(stops[0].color), Some((128, 0, 128, 255)));
    assert_eq!(rgba8(stops[1].color), Some((255, 0, 0, 128)));
}

/// The rewrite must be *identity* on everything that already worked. Stylo's
/// `resolve_to_absolute` returns `Absolute` unchanged and `CurrentColor` as
/// `current` — exactly what the hand-written branches did — so this pins that
/// the ten sites did not change meaning for the 99% case.
#[test]
fn absolute_and_bare_currentcolor_are_unchanged() {
    let style = computed(
        "color: rgb(1, 2, 3); border: 2px solid; outline: 1px solid rebeccapurple; \
         background-color: currentcolor; box-shadow: 1px 1px 2px rgb(4, 5, 6)",
    );
    assert_eq!(rgba8(style.border_top_color), Some((1, 2, 3, 255)));
    assert_eq!(rgba8(style.outline_color), Some((102, 51, 153, 255)));
    let BackgroundValue::Color(bg) = style.background else {
        panic!("expected a solid background");
    };
    let c = bg.to_rgba8();
    assert_eq!((c.r, c.g, c.b, c.a), (1, 2, 3, 255));
    assert_eq!(rgba8(style.box_shadow[0].color), Some((4, 5, 6, 255)));
}

// ── :disabled / :enabled (issue #429) ───────────────────────────────────────

/// #429: `:disabled` matched nothing at all. `match_non_ts_pseudo_class`
/// answered a hardcoded `false` for it (and a hardcoded `true` for
/// `:enabled`), so `button:disabled { ... }` never applied however the element
/// was marked — components had to write a `--disabled` modifier class beside
/// the attribute, which is why it went unnoticed.
///
/// The assertion is deliberately on the **computed style**, not on any flag:
/// the flag is the mechanism, a rule that changes a resolved value is the
/// feature. Both directions are pinned, so a matcher that answered a
/// hardcoded `true` would fail just as loudly as the `false` that shipped.
///
/// Kills `Disabled => false` (the enabled-state assertion below is unaffected,
/// the disabled one drops 0.5 → 1.0) and `Disabled => true` (the reverse).
#[test]
fn a_disabled_rule_matches_a_disabled_control() {
    let mut doc = RinchDocument::new();
    doc.load_css("button:disabled { opacity: 0.5 }");
    let body = doc.body();
    let btn = doc.create_element("button");
    doc.set_attribute(btn, "style", "width: 80px; height: 30px");
    doc.append_child(body, btn);
    doc.resolve_layout(800.0, 600.0);
    let opacity = |doc: &RinchDocument| doc.tree.get(btn.0).unwrap().computed_style.opacity;

    assert_eq!(opacity(&doc), 1.0, "an enabled control must not match");

    doc.set_attribute(btn, "disabled", "");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(opacity(&doc), 0.5, "a disabled control must match");

    // And the rule must drop again when the attribute goes — a reactive
    // `disabled` prop toggles both ways.
    doc.remove_attribute(btn, "disabled");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(opacity(&doc), 1.0, "re-enabling must drop the rule");
}

/// The boolean-attribute rule `:disabled` shares with the focus machinery:
/// presence is enough whatever the value, including the literal `"false"`
/// (issue #612), and `data-disabled` is the second accepted spelling — with
/// rinch's own `"false"` escape, which that issue kept.
///
/// Both halves matter, and they are opposite answers to the same string, which
/// is why they are in one test: `disabled="false"` matches `:disabled` because a
/// browser matches it (Chrome 150, `<button disabled="false">` → `.disabled ===
/// true` and `el.matches(":disabled") === true`), while
/// `data-disabled="false"` does not, because rinch's own attribute has an escape
/// HTML never gave it and both backends implement that escape on purpose.
///
/// Kills a matcher that demands the literal `"true"` — no in-tree writer
/// produces it, every one writes `disabled=""`. Applied, this test stops on
/// its first assertion: `disabled=""` resolves 1.0 where 0.5 is required.
#[test]
fn the_disabled_selector_follows_the_boolean_attribute_rule() {
    let mut doc = RinchDocument::new();
    doc.load_css("input:disabled, textarea:disabled { opacity: 0.5 }");
    let body = doc.body();
    let mk = |doc: &mut RinchDocument, attr: Option<(&str, &str)>| {
        let el = doc.create_element("input");
        doc.set_attribute(el, "style", "width: 80px; height: 30px");
        if let Some((k, v)) = attr {
            doc.set_attribute(el, k, v);
        }
        let body = doc.body();
        doc.append_child(body, el);
        el
    };
    let empty = mk(&mut doc, Some(("disabled", "")));
    let arbitrary = mk(&mut doc, Some(("disabled", "disabled")));
    let data = mk(&mut doc, Some(("data-disabled", "")));
    let html_false = mk(&mut doc, Some(("disabled", "false")));
    let html_false_mixed_case = mk(&mut doc, Some(("disabled", "FALSE")));
    let data_false = mk(&mut doc, Some(("data-disabled", "false")));
    let data_false_mixed_case = mk(&mut doc, Some(("data-disabled", "FALSE")));
    let plain = mk(&mut doc, None);
    // A second tag from the disableable set. `.rinch-textarea__input:disabled`
    // is a shipped rule, so dropping `textarea` from `tag_is_disableable`
    // would silently stop it applying — and, with only `<input>` here, would
    // change no test.
    let textarea = {
        let el = doc.create_element("textarea");
        doc.set_attribute(el, "disabled", "");
        let body = doc.body();
        doc.append_child(body, el);
        el
    };
    let _ = body;
    doc.resolve_layout(800.0, 600.0);
    let opacity = |doc: &RinchDocument, id: rinch_core::dom::NodeId| {
        doc.tree.get(id.0).unwrap().computed_style.opacity
    };

    assert_eq!(opacity(&doc, empty), 0.5, r#"disabled="" is disabled"#);
    assert_eq!(
        opacity(&doc, arbitrary),
        0.5,
        r#"disabled="disabled" is disabled"#
    );
    assert_eq!(
        opacity(&doc, data),
        0.5,
        r#"data-disabled="" is the second spelling"#
    );
    assert_eq!(
        opacity(&doc, html_false),
        0.5,
        "disabled=\"false\" disables: presence is the whole value in HTML, and \
         Chrome matches :disabled on it (#612)"
    );
    assert_eq!(
        opacity(&doc, html_false_mixed_case),
        0.5,
        "no string spelling of false reaches the HTML attribute — removing it is \
         how markup says enabled"
    );
    assert_eq!(
        opacity(&doc, data_false),
        1.0,
        "data-disabled=\"false\" still opts out: rinch's own attribute keeps the \
         escape both backends implement (#612)"
    );
    assert_eq!(
        opacity(&doc, data_false_mixed_case),
        1.0,
        "and that escape is ASCII-case-insensitive, matching the web selector's \
         `\"false\" i`"
    );
    assert_eq!(opacity(&doc, plain), 1.0, "no attribute is enabled");
    assert_eq!(
        opacity(&doc, textarea),
        0.5,
        "the rule is not <input>-only — every disableable tag matches"
    );
}

/// `<fieldset disabled>` disables its subtree for styling exactly as it does
/// for focus, and HTML's first-`<legend>` carve-out survives — a control the
/// focus machinery still admits must not style as disabled.
///
/// The fieldset starts **enabled** and is disabled mid-test, which pins two
/// things the always-disabled version could not. It proves the subtree really
/// is following the fieldset rather than sitting at a value it held all along,
/// and it exercises the invalidation claim: `set_attribute` re-resolves the
/// node **and its subtree**, so no `*_sensitive` flag is needed for an
/// attribute-driven pseudo-class the way `:hover`/`:focus` need one. Without
/// that descendant invalidation the nested control would keep its stale 1.0.
///
/// `<fieldset>` is also the **only** tag whose `disabled` reaches past itself.
/// The `data-disabled` div is here to hold that line: rinch removes such a
/// node from the Tab order, but it must not drag its subtree into `:disabled`.
///
/// Kills a matcher that reads only the element's own attribute (`nested` stays
/// 1.0 after the toggle), one that skips the legend exemption (`in_legend`
/// falls to 0.5), and one where **any** disabled ancestor disables the subtree
/// (`under_div` rises to 0.5).
#[test]
fn a_disabled_fieldset_styles_its_subtree_except_the_first_legend() {
    let mut doc = RinchDocument::new();
    doc.load_css("input:disabled { opacity: 0.5 }");
    let body = doc.body();
    let fieldset = doc.create_element("fieldset");
    doc.append_child(body, fieldset);

    let legend = doc.create_element("legend");
    doc.append_child(fieldset, legend);
    let in_legend = doc.create_element("input");
    doc.append_child(legend, in_legend);

    // Below the legend, and one level of nesting down, so the walk is tested
    // rather than a parent-to-child special case.
    let wrapper = doc.create_element("div");
    doc.append_child(fieldset, wrapper);
    let nested = doc.create_element("input");
    doc.append_child(wrapper, nested);

    // A non-fieldset carrying the attribute: disabled itself for focus
    // purposes, but its subtree is untouched.
    let div = doc.create_element("div");
    doc.set_attribute(div, "data-disabled", "");
    doc.append_child(body, div);
    let under_div = doc.create_element("input");
    doc.append_child(div, under_div);

    doc.resolve_layout(800.0, 600.0);
    let opacity = |doc: &RinchDocument, id: rinch_core::dom::NodeId| {
        doc.tree.get(id.0).unwrap().computed_style.opacity
    };

    assert_eq!(
        opacity(&doc, nested),
        1.0,
        "baseline: an enabled fieldset disables nothing"
    );

    doc.set_attribute(fieldset, "disabled", "");
    doc.resolve_layout(800.0, 600.0);

    assert_eq!(
        opacity(&doc, nested),
        0.5,
        "a control below a disabled fieldset styles as disabled — and the \
         descendant restyle reached it without a *_sensitive flag"
    );
    assert_eq!(
        opacity(&doc, in_legend),
        1.0,
        "a control in the fieldset's first legend stays enabled"
    );
    assert_eq!(
        opacity(&doc, under_div),
        1.0,
        "only <fieldset> reaches past itself: a data-disabled <div> does not \
         disable its subtree"
    );

    // And the toggle runs both ways.
    doc.remove_attribute(fieldset, "disabled");
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        opacity(&doc, nested),
        1.0,
        "re-enabling the fieldset releases its subtree"
    );
}

/// `:enabled` was the same defect wearing the opposite sign — a hardcoded
/// `true`, so it matched a *disabled* control and a `<div>` alike. Fixing only
/// `:disabled` would have left a control matching **both** at once.
///
/// Kills `Enabled => true` — the value that shipped. Applied, the disabled
/// control resolves 0.5 where 1.0 is required. (The `<div>` case is the tag
/// test's job; `a_disabled_div_is_not_a_disabled_control` is what pins it.)
#[test]
fn the_enabled_selector_is_the_complement_over_form_controls() {
    let mut doc = RinchDocument::new();
    doc.load_css(":enabled { opacity: 0.5 }");
    let body = doc.body();
    let enabled = doc.create_element("input");
    doc.append_child(body, enabled);
    let disabled = doc.create_element("input");
    doc.set_attribute(disabled, "disabled", "");
    doc.append_child(body, disabled);
    // Not a form control at all: HTML defines neither pseudo-class over it.
    let div = doc.create_element("div");
    doc.append_child(body, div);

    doc.resolve_layout(800.0, 600.0);
    let opacity = |doc: &RinchDocument, id: rinch_core::dom::NodeId| {
        doc.tree.get(id.0).unwrap().computed_style.opacity
    };

    assert_eq!(opacity(&doc, enabled), 0.5, "an enabled control matches");
    assert_eq!(
        opacity(&doc, disabled),
        1.0,
        "a disabled control must not match :enabled"
    );
    assert_eq!(
        opacity(&doc, div),
        1.0,
        "a <div> is neither enabled nor disabled"
    );
}

/// `:disabled` is specified over form controls only, so a `<div>` carrying the
/// attribute must not match — desktop must not style what `rinch-web` leaves
/// alone in a real browser. This is the one place the CSS rule is deliberately
/// narrower than the focus rule, which applies to any `tabindex` node.
///
/// Kills a matcher that drops the tag test and asks the attribute alone.
#[test]
fn a_disabled_div_is_not_a_disabled_control() {
    let mut doc = RinchDocument::new();
    doc.load_css(":disabled { opacity: 0.5 }");
    let body = doc.body();
    let div = doc.create_element("div");
    doc.set_attribute(div, "disabled", "");
    doc.append_child(body, div);
    // The positive control, in the same document and the same bare rule: a
    // real control with the same attribute does match, so a pass cannot mean
    // "the bare :disabled rule never applies to anything".
    let input = doc.create_element("input");
    doc.set_attribute(input, "disabled", "");
    doc.append_child(body, input);

    doc.resolve_layout(800.0, 600.0);
    let opacity = |doc: &RinchDocument, id: rinch_core::dom::NodeId| {
        doc.tree.get(id.0).unwrap().computed_style.opacity
    };

    assert_eq!(
        opacity(&doc, input),
        0.5,
        "positive control: a bare :disabled rule does apply to a real control"
    );
    assert_eq!(
        opacity(&doc, div),
        1.0,
        "a <div disabled> is not a disabled control"
    );
}

/// `"0"` is the one string where rinch's `data-` escape and the *writer's*
/// `attr_is_truthy` disagree, so it is the only value that can tell which rule a
/// reader is actually using.
///
/// This is the fixed-point trap this repo keeps hitting, measured rather than
/// guessed: every other fixture samples `data-disabled` at `""`, `"false"`,
/// `"FALSE"`, `"true"` or `"no"`, and the two rules answer all five identically.
/// With only those, pointing `data_disabled_attribute_is_on` back at
/// `attr_is_truthy` passes `-p rinch-dom -p rinch -p rinch-core` entire. The
/// unit test `bool_attr::tests::the_data_escape_is_false_only` cannot catch it —
/// it pins the function, not which function the reader calls.
///
/// `nofocus_tests::only_false_opts_out_not_zero` is the same assertion on the
/// other `data-` reader.
#[test]
fn the_data_escape_excuses_only_false_at_the_reader() {
    let mut doc = RinchDocument::new();
    doc.load_css("input:disabled { opacity: 0.5 }");
    let body = doc.body();
    let zero = doc.create_element("input");
    doc.set_attribute(zero, "data-disabled", "0");
    doc.append_child(body, zero);
    doc.resolve_layout(800.0, 600.0);
    assert_eq!(
        doc.tree.get(zero.0).unwrap().computed_style.opacity,
        0.5,
        "`data-disabled=\"0\"` is ON: rinch's escape excuses only `\"false\"`, \
         matching the web's `[data-nofocus=\"false\" i]` selector (#612)"
    );
}

/// The styling half of the fieldset rule at the `"false"` spelling:
/// `<fieldset disabled="false">` disables its subtree, and the first `<legend>`
/// still escapes (issue #612).
///
/// Measured in Chrome 150, and the measurement is the subtle one: a child of
/// `<fieldset disabled="false">` answers `.disabled === false` — the IDL property
/// reflects only its own content attribute — while `matches(":disabled")` is
/// **true**, because it is *actually disabled*. Desktop has only the selector, so
/// the selector is what this pins. Every other fieldset fixture writes the bare
/// presence form, which is the spelling where the old escape and the new rule
/// agreed.
#[test]
fn a_fieldset_disabled_false_styles_its_subtree_except_the_legend() {
    let mut doc = RinchDocument::new();
    doc.load_css("input:disabled { opacity: 0.5 }");
    let body = doc.body();
    let fieldset = doc.create_element("fieldset");
    doc.append_child(body, fieldset);
    let legend = doc.create_element("legend");
    doc.append_child(fieldset, legend);
    let in_legend = doc.create_element("input");
    doc.append_child(legend, in_legend);
    let wrapper = doc.create_element("div");
    doc.append_child(fieldset, wrapper);
    let nested = doc.create_element("input");
    doc.append_child(wrapper, nested);

    doc.resolve_layout(800.0, 600.0);
    let opacity = |doc: &RinchDocument, id: rinch_core::dom::NodeId| {
        doc.tree.get(id.0).unwrap().computed_style.opacity
    };
    assert_eq!(opacity(&doc, nested), 1.0, "baseline: enabled fieldset");

    doc.set_attribute(fieldset, "disabled", "false");
    doc.resolve_layout(800.0, 600.0);

    assert_eq!(
        opacity(&doc, nested),
        0.5,
        "`<fieldset disabled=\"false\">` disables its subtree: presence is the \
         whole value, and Chrome matches :disabled on the child (#612)"
    );
    assert_eq!(
        opacity(&doc, in_legend),
        1.0,
        "and the first <legend>'s carve-out survives the \"false\" spelling"
    );
}

// ===== Stylo preferences (#680) =====

/// `set_stylo_prefs` holds stylo 0.22's preferences at what 0.11 answered:
/// `@property` registers nothing, `@supports at-rule()` and typed `calc()`
/// arithmetic do not parse, and `:nth-child(… of S)` is dropped. Each rule
/// below is one that 0.22's defaults would apply.
#[test]
fn stylo_prefs_keep_the_syntax_stylo_0_11_did_not_parse_off() {
    let cases = [
        (
            "@property",
            "@property --x { syntax: '<length>'; inherits: false; initial-value: 7px; } \
             .t { width: var(--x, 3px); }",
            3.0,
        ),
        (
            "@supports at-rule()",
            "@supports at-rule(@media) { .t { width: 7px; } }",
            800.0,
        ),
        (
            "typed calc()",
            ".t { width: calc(7px * (2px / 2px)); }",
            800.0,
        ),
        (
            ":nth-child(of)",
            ".t:nth-child(1 of .t) { width: 7px; }",
            800.0,
        ),
    ];
    for (name, css, want) in cases {
        let mut doc = RinchDocument::new();
        doc.load_css(&format!("div {{ height: 1px }} {css}"));
        let body = doc.body();
        let t = doc.create_element("div");
        doc.set_attribute(t, "class", "t");
        doc.append_child(body, t);
        doc.resolve_layout(800.0, 600.0);
        let got = doc.tree.get(t.0).unwrap().layout.width;
        assert_eq!(got, want, "{name}: stylo 0.11's answer");
    }
}
