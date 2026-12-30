//! `RinchDocument::property_value` over every property a transition can move:
//! its `current` is the value in the style layout and paint read, whatever
//! decides it. A property added to `_ALL_ANIMATABLE` without a row fails.

use rinch_core::dom::{DomContent, DomTree, NodeId};

use super::PropertyValueSource::{self, Animation, EndedAnimation, Own, Transition};
use crate::RinchDocument;
use crate::computed_style::svg::{SvgGeometry, SvgPaintValue, SvgStyle};
use crate::computed_style::{
    BackgroundValue, ComputedStyle, DimensionValue, LengthPercentageAutoValue as Lpa,
    LengthPercentageValue as Lp, VisibilityValue,
};
use crate::transition::{_ALL_ANIMATABLE, AnimatableValue as V, TransitionProperty as P};

const T0: f64 = 1_000_000.0;
const BOX: &str = "display: flex; position: absolute; border: 0 solid; ";

/// What layout and paint read of an element.
struct Used<'a> {
    layout: Option<&'a taffy::Style>,
    style: &'a ComputedStyle,
}

impl Used<'_> {
    fn layout(&self) -> &taffy::Style {
        self.layout.expect("a box")
    }
    fn svg(&self) -> &SvgStyle {
        self.style.svg.as_ref().expect("an SVG element")
    }
    fn shape(&self) -> &SvgGeometry {
        self.style.svg_geometry.as_ref().expect("a shape")
    }
}

struct Row {
    property: P,
    css: &'static str,
    /// Its value before, and after.
    ends: [&'static str; 2],
    /// The number of its value before, half way, and after.
    n: [f32; 3],
    /// Whether layout or paint use the value whose number this is.
    uses: fn(&Used, f32) -> bool,
}

fn px(property: P, css: &'static str, uses: fn(&Used, f32) -> bool) -> Row {
    Row {
        property,
        css,
        ends: ["10px", "30px"],
        n: [10.0, 20.0, 30.0],
        uses,
    }
}

fn number(property: P, css: &'static str, uses: fn(&Used, f32) -> bool) -> Row {
    Row {
        property,
        css,
        ends: ["0.25", "0.75"],
        n: [0.25, 0.5, 0.75],
        uses,
    }
}

fn colour(property: P, css: &'static str, uses: fn(&Used, f32) -> bool) -> Row {
    Row {
        property,
        css,
        ends: ["rgb(20, 0, 0)", "rgb(220, 0, 0)"],
        n: [20.0, 120.0, 220.0],
        uses,
    }
}

fn red(c: peniko::Color) -> f32 {
    f32::from(c.to_rgba8().r)
}

fn is(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

fn path_width(d: &Option<crate::computed_style::svg_path::SvgPath>) -> f32 {
    use peniko::kurbo::Shape;
    d.as_ref().expect("a path").outline().bounding_box().width() as f32
}

#[rustfmt::skip]
fn rows() -> Vec<Row> {
    use taffy::{Dimension as D, LengthPercentage as L, LengthPercentageAuto as A};
    vec![
        number(P::Opacity, "opacity", |u, n| is(u.style.opacity, n)),
        colour(P::BackgroundColor, "background-color", |u, n| {
            matches!(u.style.background, BackgroundValue::Color(c) if is(red(c), n))
        }),
        colour(P::Color, "color", |u, n| is(red(u.style.color.unwrap()), n)),
        colour(P::BorderTopColor, "border-top-color", |u, n| is(red(u.style.border_top_color.unwrap()), n)),
        colour(P::BorderRightColor, "border-right-color", |u, n| is(red(u.style.border_right_color.unwrap()), n)),
        colour(P::BorderBottomColor, "border-bottom-color", |u, n| is(red(u.style.border_bottom_color.unwrap()), n)),
        colour(P::BorderLeftColor, "border-left-color", |u, n| is(red(u.style.border_left_color.unwrap()), n)),
        px(P::Width, "width", |u, n| u.layout().size.width == D::length(n)),
        px(P::Height, "height", |u, n| u.layout().size.height == D::length(n)),
        px(P::PaddingTop, "padding-top", |u, n| u.layout().padding.top == L::length(n)),
        px(P::PaddingRight, "padding-right", |u, n| u.layout().padding.right == L::length(n)),
        px(P::PaddingBottom, "padding-bottom", |u, n| u.layout().padding.bottom == L::length(n)),
        px(P::PaddingLeft, "padding-left", |u, n| u.layout().padding.left == L::length(n)),
        px(P::MarginTop, "margin-top", |u, n| u.layout().margin.top == A::length(n)),
        px(P::MarginRight, "margin-right", |u, n| u.layout().margin.right == A::length(n)),
        px(P::MarginBottom, "margin-bottom", |u, n| u.layout().margin.bottom == A::length(n)),
        px(P::MarginLeft, "margin-left", |u, n| u.layout().margin.left == A::length(n)),
        px(P::BorderTopWidth, "border-top-width", |u, n| u.layout().border.top == L::length(n)),
        px(P::BorderRightWidth, "border-right-width", |u, n| u.layout().border.right == L::length(n)),
        px(P::BorderBottomWidth, "border-bottom-width", |u, n| u.layout().border.bottom == L::length(n)),
        px(P::BorderLeftWidth, "border-left-width", |u, n| u.layout().border.left == L::length(n)),
        px(P::BorderRadiusTopLeft, "border-top-left-radius", |u, n| {
            u.style.border_radius_top_left == Lp::Length(n) && u.style.border_radius_top_left_y == Lp::Length(n)
        }),
        px(P::BorderRadiusTopRight, "border-top-right-radius", |u, n| {
            u.style.border_radius_top_right == Lp::Length(n) && u.style.border_radius_top_right_y == Lp::Length(n)
        }),
        px(P::BorderRadiusBottomRight, "border-bottom-right-radius", |u, n| {
            u.style.border_radius_bottom_right == Lp::Length(n) && u.style.border_radius_bottom_right_y == Lp::Length(n)
        }),
        px(P::BorderRadiusBottomLeft, "border-bottom-left-radius", |u, n| {
            u.style.border_radius_bottom_left == Lp::Length(n) && u.style.border_radius_bottom_left_y == Lp::Length(n)
        }),
        px(P::FontSize, "font-size", |u, n| is(u.style.font_size, n)),
        Row {
            property: P::Transform,
            css: "transform",
            ends: ["translateX(10px)", "translateX(30px)"],
            n: [10.0, 20.0, 30.0],
            uses: |u, n| is(u.style.transform.matrix[4] as f32, n),
        },
        // Visible all the way.
        Row {
            property: P::Visibility,
            css: "visibility",
            ends: ["visible", "hidden"],
            n: [1.0, 1.0, 0.0],
            uses: |u, n| (u.style.visibility == VisibilityValue::Visible) == (n == 1.0),
        },
        px(P::BackgroundPositionX, "background-position-x", |u, n| u.style.background_position_x == Lp::Length(n)),
        px(P::BackgroundPositionY, "background-position-y", |u, n| u.style.background_position_y == Lp::Length(n)),
        colour(P::Fill, "fill", |u, n| matches!(u.svg().fill, SvgPaintValue::Color(c) if is(red(c), n))),
        colour(P::Stroke, "stroke", |u, n| matches!(u.svg().stroke, SvgPaintValue::Color(c) if is(red(c), n))),
        number(P::FillOpacity, "fill-opacity", |u, n| is(u.svg().fill_opacity, n)),
        number(P::StrokeOpacity, "stroke-opacity", |u, n| is(u.svg().stroke_opacity, n)),
        px(P::StrokeWidth, "stroke-width", |u, n| u.svg().stroke_width == Lp::Length(n)),
        px(P::StrokeDasharray, "stroke-dasharray", |u, n| *u.svg().stroke_dasharray == [Lp::Length(n)]),
        px(P::StrokeDashoffset, "stroke-dashoffset", |u, n| u.svg().stroke_dashoffset == Lp::Length(n)),
        px(P::Cx, "cx", |u, n| u.shape().cx == Lp::Length(n)),
        px(P::Cy, "cy", |u, n| u.shape().cy == Lp::Length(n)),
        px(P::R, "r", |u, n| u.shape().r == Lp::Length(n)),
        px(P::Rx, "rx", |u, n| u.shape().rx == Lpa::Length(n)),
        px(P::Ry, "ry", |u, n| u.shape().ry == Lpa::Length(n)),
        px(P::X, "x", |u, n| u.shape().x == Lp::Length(n)),
        px(P::Y, "y", |u, n| u.shape().y == Lp::Length(n)),
        Row {
            property: P::D,
            css: "d",
            ends: ["path(\"M0 0 L10 0\")", "path(\"M0 0 L30 0\")"],
            n: [10.0, 20.0, 30.0],
            uses: |u, n| is(path_width(&u.shape().d), n),
        },
        px(P::MinWidth, "min-width", |u, n| u.layout().min_size.width == D::length(n)),
        px(P::MinHeight, "min-height", |u, n| u.layout().min_size.height == D::length(n)),
        px(P::MaxWidth, "max-width", |u, n| u.layout().max_size.width == D::length(n)),
        px(P::MaxHeight, "max-height", |u, n| u.layout().max_size.height == D::length(n)),
        px(P::Top, "top", |u, n| u.layout().inset.top == A::length(n)),
        px(P::Right, "right", |u, n| u.layout().inset.right == A::length(n)),
        px(P::Bottom, "bottom", |u, n| u.layout().inset.bottom == A::length(n)),
        px(P::Left, "left", |u, n| u.layout().inset.left == A::length(n)),
        px(P::RowGap, "row-gap", |u, n| u.layout().gap.height == L::length(n)),
        px(P::ColumnGap, "column-gap", |u, n| u.layout().gap.width == L::length(n)),
        px(P::FlexBasis, "flex-basis", |u, n| u.layout().flex_basis == D::length(n)),
    ]
}

/// The one number that tells the values of a row apart.
fn number_of(v: &V) -> f32 {
    match v {
        V::Float(n)
        | V::Dimension(DimensionValue::Length(n))
        | V::LengthPercentage(Lp::Length(n))
        | V::LengthPercentageAuto(Lpa::Length(n)) => *n,
        V::Color(c) | V::SvgPaint(SvgPaintValue::Color(c)) => red(*c),
        V::CornerRadius(Lp::Length(x), Lp::Length(y)) if x == y => *x,
        V::Transform(t) => t.composed().matrix[4] as f32,
        V::Visibility(v) => f32::from(u8::from(*v == VisibilityValue::Visible)),
        V::DashArray(dashes) => match **dashes {
            [Lp::Length(n)] => n,
            _ => panic!("{v:?}"),
        },
        V::Path(d) => path_width(d),
        _ => panic!("not a value of the table: {v:?}"),
    }
}

fn frame(doc: &mut RinchDocument, at_ms: f64) {
    doc.set_animation_clock_ms(Some(T0 + at_ms));
    doc.tick_transitions();
    doc.tick_animations();
    doc.resolve_layout(800.0, 600.0);
}

/// An element that has `row`'s property, in a document styled by `css`.
fn page(row: &Row, css: &str) -> (RinchDocument, NodeId) {
    let mut doc = RinchDocument::new();
    doc.set_animation_clock_ms(Some(T0));
    doc.load_css(css);
    let tag = match row.property {
        P::Cx | P::Cy | P::R => "circle",
        P::Rx | P::Ry | P::X | P::Y => "rect",
        P::Fill
        | P::Stroke
        | P::FillOpacity
        | P::StrokeOpacity
        | P::StrokeWidth
        | P::StrokeDasharray
        | P::StrokeDashoffset
        | P::D => "path",
        _ => "div",
    };
    let id = doc.create_element(tag);
    let body = doc.body();
    if tag == "div" {
        doc.append_child(body, id);
    } else {
        let svg = doc.create_element("svg");
        doc.append_child(svg, id);
        doc.append_child(body, svg);
    }
    (doc, id)
}

#[track_caller]
fn check(
    doc: &RinchDocument,
    id: NodeId,
    row: &Row,
    own: f32,
    current: f32,
    source: PropertyValueSource,
    when: &str,
) {
    let what = format!("{}, {when}", row.css);
    let v = doc
        .property_value(id.0, row.property)
        .unwrap_or_else(|| panic!("{what}: no answer"));
    // A colour is held in 8 bits; every other number here is exact.
    let near = |a: f32, b: f32| (a - b).abs() < if a > 100.0 { 1.01 } else { 0.01 };
    assert!(near(number_of(&v.own), own), "{what}: {v:?}");
    assert!(near(number_of(&v.current), current), "{what}: {v:?}");
    assert_eq!(v.source, source, "{what}");
    let used = Used {
        layout: doc
            .tree
            .taffy
            .taffy_of_node(id.0)
            .and_then(|t| doc.tree.taffy.style(t).ok()),
        style: &doc.tree.get(id.0).unwrap().computed_style,
    };
    assert!((row.uses)(&used, number_of(&v.current)), "{what}: {v:?}");
}

#[test]
fn every_property_answers_with_the_value_that_is_used() {
    let rows = rows();
    for p in _ALL_ANIMATABLE {
        let n = rows.iter().filter(|r| r.property == *p).count();
        assert_eq!(n, 1, "{p:?}: its rows");
    }
    for row in &rows {
        let [from, to] = row.ends;
        let [n0, half, n1] = row.n;
        let css = row.css;

        let (mut doc, id) = page(row, "");
        let style = |v| format!("{BOX}{css}: {v}; transition: {css} 100ms linear");
        doc.set_attribute(id, "style", &style(from));
        doc.resolve_layout(800.0, 600.0);
        check(&doc, id, row, n0, n0, Own, "at rest");
        doc.set_attribute(id, "style", &style(to));
        doc.resolve_layout(800.0, 600.0);
        frame(&mut doc, 50.0);
        check(&doc, id, row, n1, half, Transition, "in its transition");
        frame(&mut doc, 200.0);
        check(&doc, id, row, n1, n1, Own, "after its transition");

        // Keyframes move every property but these.
        if css.ends_with("-radius") || css == "visibility" {
            continue;
        }
        let keyframes = format!("@keyframes k {{ from {{ {css}: {from} }} to {{ {css}: {to} }} }}");
        let (mut doc, id) = page(row, &keyframes);
        let style = format!("{BOX}{css}: {from}; animation: k 100ms linear forwards");
        doc.set_attribute(id, "style", &style);
        doc.resolve_layout(800.0, 600.0);
        frame(&mut doc, 50.0);
        check(&doc, id, row, n0, half, Animation, "in its animation");
        frame(&mut doc, 200.0);
        check(&doc, id, row, n0, n1, EndedAnimation, "after its animation");

        // The element's own `!important` value wins over them (#3958).
        let (mut doc, id) = page(row, &keyframes);
        let style = format!("{BOX}{css}: {from} !important; animation: k 100ms linear forwards");
        doc.set_attribute(id, "style", &style);
        doc.resolve_layout(800.0, 600.0);
        for at in [50.0, 200.0] {
            frame(&mut doc, at);
            check(&doc, id, row, n0, n0, Own, "important, under its animation");
        }
    }
}
