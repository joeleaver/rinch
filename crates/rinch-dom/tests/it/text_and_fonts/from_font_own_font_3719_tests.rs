//! #3719: `font-size-adjust: from-font` reads the element's own first
//! available font, chosen and shaped with the element's own `font-weight`,
//! `font-stretch`, `font-style` and `font-variation-settings`.
//!
//! In the Stylo fork's prioritary order `font-size-adjust` depended only on
//! `appearance`, so it was applied before those four, and `from-font` read
//! the face at the parent's values: the factor of another face (or of the
//! same face at another location), which then adjusted the element's size.
//! The fork makes every other property of the first available font a
//! prerequisite of `font-size-adjust` (`docs/internals/dependencies.md`,
//! "Stylo Fork" item 10).
//!
//! The faces are those of `font_width_size_adjust_3687_tests.rs`: the
//! generated axis face (its `0` is 475 units at `wght` 400 and 675 at 900,
//! at `opsz` 20; `assets/fonts/axis-test/make_axis_font.py`) and Inter.
//! "Wide" is the axis face at `100%` and Inter at `75%`; "Sty" the axis face
//! upright and Inter italic. Expected widths are Chrome 159's (Linux,
//! headless; the faces loaded with `@font-face`, Wide's with `font-stretch`
//! and Sty's with `font-style` descriptors): a parent at `font-size: 20px;
//! <parent>`, a child at `font-size: 20px; <child>; width: 10ex` (or `10ch`),
//! read with `getBoundingClientRect`. With `from-font` the adjustment keeps
//! the face's own size, so every row is the face's unadjusted `10ex`/`10ch`,
//! `ex-height from-font` and `ch-width from-font` alike:
//!
//! | parent | child | `10ex` | `10ch` |
//! |---|---|---|---|
//! | AxisFace | `font-weight: 900` | 107.59375 | 134.984375 |
//! | AxisFace | `font-variation-settings: "wght" 900` | 107.59375 | 134.984375 |
//! | AxisFace, `font-weight: 900` | `font-weight: 400` | 107.59375 | 94.984375 |
//! | Wide | `font-stretch: 75%` | 109.171875 | 126.171875 |
//! | Sty | `font-style: italic` | 109.171875 | 126.171875 |
//! | AxisFace | `font-optical-sizing: none` | 100 | 80 |
//!
//! On the old pin (`ee1c2646`) the first row's `ch-width from-font` took the
//! parent's 0.475 and the child's text was set at about 14px.

use parley::fontique::{Blob, FontInfoOverride, FontStyle, FontWidth};
use rinch_core::dom::{DomContent, DomLayout, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::computed_style::DimensionValue;

const AXIS: &[u8] = include_bytes!("../../../assets/fonts/axis-test/RinchAxisTest.ttf");
const INTER: &[u8] = include_bytes!("../../../assets/fonts/Inter-Regular.ttf");

fn doc() -> RinchDocument {
    let mut d = RinchDocument::new();
    for (bytes, family, width, style) in [
        (AXIS, "AxisFace", None, None),
        (AXIS, "Wide", Some(FontWidth::NORMAL), None),
        (INTER, "Wide", Some(FontWidth::CONDENSED), None),
        (AXIS, "Sty", None, Some(FontStyle::Normal)),
        (INTER, "Sty", None, Some(FontStyle::Italic)),
    ] {
        d.font_cx.collection.register_fonts(
            Blob::new(std::sync::Arc::new(bytes)),
            Some(FontInfoOverride {
                family_name: Some(family),
                width,
                style,
                ..Default::default()
            }),
        );
    }
    let body = d.body();
    d.set_attribute(body, "style", "margin: 0");
    d
}

/// `10ex` and `10ch` of a child styled `font-size: 20px; {child}` in a
/// parent styled `font-size: 20px; {parent}`.
fn ex_ch(parent: &str, child: &str) -> (f32, f32) {
    let mut d = doc();
    let body = d.body();
    let p: NodeId = d.create_element("div");
    d.set_attribute(p, "style", &format!("font-size: 20px; {parent}"));
    d.append_child(body, p);
    let blocks: Vec<NodeId> = ["ex", "ch"]
        .iter()
        .map(|unit| {
            let b: NodeId = d.create_element("div");
            let style = format!("height: 1px; font-size: 20px; {child}; width: 10{unit}");
            d.set_attribute(b, "style", &style);
            d.append_child(p, b);
            b
        })
        .collect();
    d.resolve_layout(800.0, 600.0);
    let width = |b: NodeId| match d.tree.get(b.0).unwrap().computed_style.width {
        DimensionValue::Length(px) => px,
        other => panic!("width computed to {other:?}"),
    };
    (width(blocks[0]), width(blocks[1]))
}

/// Within 0.1px: rinch reads an adjusted size's units at the size its text
/// is drawn at, where Chrome is not always (`font_width_size_adjust_3687_tests`).
fn assert_near(got: (f32, f32), chrome: (f64, f64), case: &str) {
    for (unit, got, chrome) in [("ex", got.0, chrome.0), ("ch", got.1, chrome.1)] {
        assert!(
            (f64::from(got) - chrome).abs() <= 0.1,
            "{case}: 10{unit} {got}, Chrome 159 {chrome}"
        );
    }
}

const CASES: [(&str, &str, (f64, f64)); 6] = [
    (
        "font-family: AxisFace",
        "font-weight: 900",
        (107.59375, 134.984375),
    ),
    (
        "font-family: AxisFace",
        "font-variation-settings: \"wght\" 900",
        (107.59375, 134.984375),
    ),
    (
        "font-family: AxisFace; font-weight: 900",
        "font-weight: 400",
        (107.59375, 94.984375),
    ),
    (
        "font-family: Wide",
        "font-stretch: 75%",
        (109.171875, 126.171875),
    ),
    (
        "font-family: Sty",
        "font-style: italic",
        (109.171875, 126.171875),
    ),
    (
        "font-family: AxisFace",
        "font-optical-sizing: none",
        (100.0, 80.0),
    ),
];

#[test]
fn the_faces_without_an_adjustment() {
    // The control: what each child's own face gives with no adjustment.
    for (parent, child, chrome) in CASES {
        assert_near(ex_ch(parent, child), chrome, &format!("{parent} > {child}"));
    }
}

#[test]
fn from_font_reads_the_elements_own_weight_width_style_and_axes() {
    for basis in ["", "ex-height ", "ch-width "] {
        for (parent, child, chrome) in CASES {
            let child = format!("{child}; font-size-adjust: {basis}from-font");
            assert_near(
                ex_ch(parent, &child),
                chrome,
                &format!("{parent} > {child}"),
            );
        }
    }
}

#[test]
fn from_font_after_a_weight_from_a_custom_property() {
    // The weight's winning declaration references a custom property: it is
    // applied once that is resolved, and `from-font` waits for it. Chrome 159
    // gives the first row's numbers.
    let child = "--w: 900; font-weight: var(--w); font-size-adjust: ch-width from-font";
    assert_near(
        ex_ch("font-family: AxisFace", child),
        (107.59375, 134.984375),
        child,
    );
}
