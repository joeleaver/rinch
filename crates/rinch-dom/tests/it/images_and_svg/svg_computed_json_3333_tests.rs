//! SVG's computed properties in the computed style's JSON (#3333), which the
//! MCP `get_computed_styles` tool and `TestApp::computed_style` read: one
//! key per property, in its CSS spelling, a running transition's value
//! included. They used to be skipped, so neither could read them.

use rinch_core::dom::DomTree;
use rinch_dom::RinchDocument;
use rinch_dom::transition::types::TransitionProperty;
use serde_json::Value;

use super::svg_3308_support::{doc, start};

fn style(d: &RinchDocument, id: &str) -> Value {
    let node = d.query_selector(id).expect(id);
    serde_json::to_value(&d.tree.get(node.0).unwrap().computed_style).unwrap()
}

/// The issue's path: every paint and geometry property, from the `style`
/// attribute, the presentation attributes and the initial values.
#[test]
fn every_svg_property_reads_in_its_css_spelling() {
    let d = doc(
        "",
        r#"<path id="p" d="M0 5 H10" pathLength="100" fill-opacity="0.5"
                 style="stroke: red; stroke-dasharray: 100 200; stroke-dashoffset: 40"/>"#,
    );
    let s = style(&d, "#p");
    let want = [
        ("fill", "#000000"),
        ("fill_opacity", "0.5"),
        ("fill_rule", "nonzero"),
        ("stroke", "#ff0000"),
        ("stroke_opacity", "1"),
        ("stroke_width", "1px"),
        ("stroke_dasharray", "100px, 200px"),
        ("stroke_dashoffset", "40px"),
        ("stroke_linecap", "butt"),
        ("stroke_linejoin", "miter"),
        ("stroke_miterlimit", "4"),
        ("cx", "0px"),
        ("r", "0px"),
        ("rx", "auto"),
        ("d", r#"path("M 0 5 H 10")"#),
    ];
    for (key, value) in want {
        assert_eq!(s[key], Value::from(value), "{key} in {s:#}");
    }
}

#[test]
fn an_html_element_has_no_svg_keys() {
    let d = doc("", "");
    let svg_host = style(&d, "div");
    for key in ["fill", "stroke", "stroke_dashoffset", "d", "cx", "r"] {
        assert!(svg_host.get(key).is_none(), "{key}");
    }
}

/// A `stroke-dashoffset` transition, read half-way: the interpolated value.
#[test]
fn a_transitions_value_reads_mid_way() {
    let mut d = doc(
        "#c { stroke-dashoffset: 0; transition: stroke-dashoffset 200ms linear } \
         #c.on { stroke-dashoffset: 40px }",
        r#"<circle id="c" r="10" stroke="green"/>"#,
    );
    let (_, start) = start(&mut d, "#c", "on", TransitionProperty::StrokeDashoffset);
    d.set_animation_clock_ms(Some(start + 100.0));
    rinch_dom::transition::tick_transitions(&mut d.tree, start + 100.0);
    assert_eq!(style(&d, "#c")["stroke_dashoffset"], Value::from("20px"));
    assert_eq!(style(&d, "#c")["r"], Value::from("10px"));
}
