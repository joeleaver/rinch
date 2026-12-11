//! SVG presentation attributes (#3308): `fill="…"`, `stroke-width="…"`,
//! `cx="…"`, `d="…"` and the rest of SVG's paint and geometry properties,
//! written as attributes on an SVG element, are declarations of the
//! element's own cascade at the presentational-hint level (SVG 2 §6.6), so a
//! stylesheet rule or the `style` attribute beats them, and the paint ones
//! inherit as the properties do.
//!
//! Each attribute value is parsed by Stylo as the property it names, the way
//! the property is parsed in a stylesheet (unitless lengths allowed, as SVG
//! allows them, and `var()` kept for the cascade to substitute), and only a
//! value that parses becomes a declaration: a bad attribute is ignored, as a
//! browser ignores it. Two exceptions, both what Chrome does: `d` is path
//! data, the `d` property's string (`d="M0 0 L5 5"` is `d: path("M0 0 L5
//! 5")`), and one with a syntax error is the path up to the error (SVG 2
//! §9.5.4, #3321: `d="M0 0 L5 5 L oops"` is `d: path("M 0 0 L 5 5")`);
//! and an `rx`/`ry` that is no length at all is `0` (a negative one
//! is still ignored, leaving `auto`). The declarations reach
//! `Node::presentational_hints` as the block's own serialization, so a value
//! cannot add a declaration of its own, and equal hints share one parsed
//! block (`NodeTree::declaration_blocks`).
//!
//! The `transform` attribute (#3308, part 3) is a hint too, on every SVG
//! element but the `<svg>` itself, in SVG's own grammar ([`transform`]); so
//! is `opacity`, as Chrome maps it, which the painter used to read off the
//! attribute beneath any CSS `opacity` but `1` (a rule's `opacity: 1` lost to
//! the attribute, and no transition could start from it). The `<svg>`'s own
//! `opacity` attribute is still read by the painter (`paint/svg/mod.rs`):
//! its CSS `opacity` is its box's.

mod transform;

pub(crate) use transform::parse_svg_number;

use crate::node::Node;
use style::context::QuirksMode;
use style::properties::{
    Importance, PropertyDeclaration, PropertyDeclarationBlock, PropertyId,
    SourcePropertyDeclaration, parse_one_declaration_into,
};
use style::stylesheets::{CssRuleType, Origin};
use style::values::specified::svg_path::SVGPathData;
use style_traits::ParsingMode;

/// The paint presentation attributes, mapped on every SVG element: every SVG
/// paint property Stylo's servo build cascades (`paint-order` and
/// `vector-effect` are Gecko-only there, and `paint/svg/attrs.rs` reads them
/// itself).
const PROPERTIES: &[&str] = &[
    "fill",
    "fill-opacity",
    "fill-rule",
    "stroke",
    "stroke-dasharray",
    "stroke-dashoffset",
    "stroke-linecap",
    "stroke-linejoin",
    "stroke-miterlimit",
    "stroke-opacity",
    "stroke-width",
];

/// The geometry presentation attributes, each mapped on the elements it
/// applies to only (SVG 2 §9 and §6.6.1: `r` is a property, but `r="5"` on a
/// `<rect>` is no presentation attribute). A `<rect>`'s `width` and `height`
/// are the CSS `width` and `height`.
const GEOMETRY: &[(&str, &[&str])] = &[
    ("cx", &["circle", "ellipse"]),
    ("cy", &["circle", "ellipse"]),
    ("r", &["circle"]),
    ("rx", &["ellipse", "rect"]),
    ("ry", &["ellipse", "rect"]),
    ("x", &["rect"]),
    ("y", &["rect"]),
    ("width", &["rect"]),
    ("height", &["rect"]),
    ("d", &["path"]),
];

/// Whether `tag` is an SVG element: the `<svg>` itself or a tag only SVG has.
pub(crate) fn is_svg_element(tag: &str) -> bool {
    tag == "svg" || rinch_core::dom::is_svg_content_tag(tag)
}

/// Whether writing `name` on `tag` can change that element's hints.
pub(crate) fn maps_attribute(tag: &str, name: &str) -> bool {
    (PROPERTIES.contains(&name) && is_svg_element(tag))
        || maps_geometry(tag, name)
        || (CONTENT_PROPERTIES.contains(&name) && maps_content(tag))
}

/// The presentation attributes mapped on SVG content alone (every SVG
/// element but the `<svg>`, whose box CSS transforms and fades).
const CONTENT_PROPERTIES: &[&str] = &["transform", "opacity"];

/// Whether `tag` is SVG content: an SVG element other than the `<svg>`.
fn maps_content(tag: &str) -> bool {
    tag != "svg" && is_svg_element(tag)
}

/// Whether `name` is a geometry presentation attribute of `tag`.
fn maps_geometry(tag: &str, name: &str) -> bool {
    GEOMETRY
        .iter()
        .any(|(attr, tags)| *attr == name && tags.contains(&tag))
}

/// Whether `tag`'s `width` and `height` are its SVG geometry rather than a
/// box's size (a `<rect>`, #3308). Such an element is never laid out (its
/// `<svg>` paints it), so the two properties reach no Taffy style and a
/// change or a transition of them repaints it without a layout.
pub(crate) fn sizes_by_geometry(tag: &str) -> bool {
    tag == "rect"
}

/// `value` parsed as the property `id`, as a presentation attribute is.
fn parse(id: PropertyId, value: &str) -> Option<SourcePropertyDeclaration> {
    let mut parsed = SourcePropertyDeclaration::default();
    parse_one_declaration_into(
        &mut parsed,
        id,
        value,
        Origin::Author,
        &crate::layout::BLANK_URL_DATA,
        None,
        ParsingMode::ALLOW_UNITLESS_LENGTH,
        QuirksMode::NoQuirks,
        CssRuleType::Style,
    )
    .ok()?;
    Some(parsed)
}

/// The attribute `name="value"` parsed as the property `id`, with the two
/// exceptions the module doc names.
fn parse_attribute(id: PropertyId, name: &str, value: &str) -> Option<SourcePropertyDeclaration> {
    match name {
        "d" => {
            let path = |data: &dyn Fn(&mut String) -> Option<()>| {
                let mut css = String::from("path(");
                data(&mut css)?;
                css.push(')');
                parse(id.clone(), &css)
            };
            path(&|css| cssparser::serialize_string(value, css).ok()).or_else(|| {
                // SVG 2 §9.5.4 (path data error handling): a path with an
                // error in it is drawn up to the last command before the
                // error, as Chrome and Firefox draw it (#3321). Stylo's
                // parser keeps that prefix, and it is the value then. Read
                // only once the data as written has failed, so a valid path
                // (rewritten every frame by a live graph) is parsed once.
                let (prefix, _) = SVGPathData::parse_bytes(value.as_bytes());
                path(&|css| {
                    prefix
                        .to_css(&mut style_traits::CssWriter::new(css), true)
                        .ok()
                })
            })
        }
        "rx" | "ry" => parse(id.clone(), value).or_else(|| {
            // A negative length (an error, ignored) parses as `x`, which
            // takes one; anything else that is no radius is `0`.
            let x = PropertyId::parse_enabled_for_all_content("x").ok()?;
            match parse(x, value) {
                Some(_) => None,
                None => parse(id, "0"),
            }
        }),
        _ => parse(id, value),
    }
}

/// The one declaration `css` makes as the longhand `name` (an animated
/// sample's value, `animated_cascade.rs`), `None` when it does not parse.
pub(crate) fn parse_declaration(name: &str, css: &str) -> Option<PropertyDeclaration> {
    let id = PropertyId::parse_enabled_for_all_content(name).ok()?;
    parse(id, css)?.drain().declarations.next()
}

/// The declarations `node`'s SVG presentation attributes map to, as CSS
/// text, or `None` when it has none that parse.
pub(crate) fn hints_css(node: &Node) -> Option<String> {
    if !node.tag().is_some_and(is_svg_element) {
        return None;
    }
    let tag = node.tag()?;
    let attrs = node.attributes();
    let mut block = PropertyDeclarationBlock::new();
    let geometry = GEOMETRY
        .iter()
        .filter(|(_, tags)| tags.contains(&tag))
        .map(|(name, _)| *name);
    for name in PROPERTIES.iter().copied().chain(geometry) {
        let Some(value) = attrs.get(name) else {
            continue;
        };
        let Ok(id) = PropertyId::parse_enabled_for_all_content(name) else {
            continue;
        };
        if let Some(mut parsed) = parse_attribute(id, name, value) {
            block.extend(parsed.drain(), Importance::Normal);
        }
    }
    if maps_content(tag)
        && let Some(value) = attrs.get("opacity")
        && let Ok(id) = PropertyId::parse_enabled_for_all_content("opacity")
        && let Some(mut parsed) = parse(id, value)
    {
        block.extend(parsed.drain(), Importance::Normal);
    }
    if maps_content(tag)
        && let Some(value) = attrs.get("transform")
        && let Some(css) = transform::css(value)
        && let Ok(id) = PropertyId::parse_enabled_for_all_content("transform")
        && let Some(mut parsed) = parse(id, &css)
    {
        block.extend(parsed.drain(), Importance::Normal);
    }
    if block.is_empty() {
        return None;
    }
    let mut css = String::new();
    block.to_css(&mut css).ok()?;
    Some(css)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rinch_core::dom::{DomContent, DomTree};

    fn hints(tag: &str, attrs: &[(&str, &str)]) -> Option<String> {
        let mut doc = crate::RinchDocument::new();
        let el = doc.create_element(tag);
        for (k, v) in attrs {
            doc.set_attribute(el, k, v);
        }
        hints_css(&doc.tree.nodes[el.0])
    }

    #[test]
    fn values_parse_as_their_properties() {
        let css = hints(
            "path",
            &[
                ("stroke", "RED"),
                ("stroke-width", "2"),
                ("stroke-dasharray", "25 75"),
                ("fill", "none"),
            ],
        )
        .unwrap();
        assert!(css.contains("stroke: red"), "{css}");
        assert!(css.contains("stroke-width: 2px"), "{css}");
        assert!(css.contains("stroke-dasharray: 25px, 75px"), "{css}");
        assert!(css.contains("fill: none"), "{css}");
    }

    #[test]
    fn a_value_that_does_not_parse_is_ignored() {
        assert_eq!(hints("rect", &[("stroke-width", "-1")]), None);
        assert_eq!(hints("rect", &[("fill", "notacolor")]), None);
    }

    #[test]
    fn a_value_cannot_add_a_declaration() {
        assert_eq!(hints("rect", &[("fill", "red; width: 10px")]), None);
    }

    #[test]
    fn only_svg_elements_map_them() {
        assert_eq!(hints("div", &[("fill", "red")]), None);
        assert!(hints("svg", &[("fill", "red")]).is_some());
        assert!(hints("g", &[("fill", "red")]).is_some());
    }

    #[test]
    fn geometry_maps_on_the_shapes_it_applies_to() {
        let css = hints("circle", &[("cx", "10"), ("cy", "20%"), ("r", "5")]).unwrap();
        assert!(css.contains("cx: 10px"), "{css}");
        assert!(css.contains("cy: 20%"), "{css}");
        assert!(css.contains("r: 5px"), "{css}");
        let css = hints("rect", &[("x", "1"), ("width", "30"), ("rx", "2")]).unwrap();
        assert!(css.contains("x: 1px"), "{css}");
        assert!(css.contains("width: 30px"), "{css}");
        assert!(css.contains("rx: 2px"), "{css}");
        // `r` is no presentation attribute of a rect, nor `x` of a circle,
        // nor `width` of the `<svg>` here (`replaced.rs` maps that one).
        assert_eq!(hints("rect", &[("r", "5")]), None);
        assert_eq!(hints("circle", &[("x", "5"), ("width", "5")]), None);
        assert_eq!(hints("svg", &[("width", "5")]), None);
        assert!(maps_attribute("rect", "width"));
        assert!(!maps_attribute("svg", "width"));
        assert!(!maps_attribute("circle", "rx"));
    }

    #[test]
    fn path_data_is_the_d_propertys_string() {
        let css = hints("path", &[("d", "M0 0L10 10z")]).unwrap();
        assert!(css.starts_with("d: path(\"M 0 0 L 10 10 Z\")"), "{css}");
        // A quote in the data cannot end the string early: it is a syntax
        // error, and the path is what came before it (#3321).
        let css = hints("path", &[("d", "M0 0\"); fill: red")]).unwrap();
        assert!(css.starts_with("d: path(\"M 0 0\")"), "{css}");
        assert!(!css.contains("fill"), "{css}");
        // A command cut short is dropped; the commands before it stay.
        let css = hints("path", &[("d", "M0 0 L5 5 L")]).unwrap();
        assert!(css.starts_with("d: path(\"M 0 0 L 5 5\")"), "{css}");
        // An error at the first character leaves an empty path.
        let css = hints("path", &[("d", "oops")]).unwrap();
        assert!(css.starts_with("d: path(\"\")"), "{css}");
        assert_eq!(hints("circle", &[("d", "M0 0 L1 1")]), None);
    }

    #[test]
    fn an_invalid_geometry_value_is_dropped_but_a_radius_that_is_no_length_is_zero() {
        assert_eq!(hints("circle", &[("r", "-1")]), None);
        assert_eq!(hints("circle", &[("cx", "abc")]), None);
        assert_eq!(hints("rect", &[("rx", "-5")]), None);
        let css = hints("rect", &[("rx", "abc")]).unwrap();
        assert!(css.contains("rx: 0px"), "{css}");
        let css = hints("ellipse", &[("ry", "auto")]).unwrap();
        assert!(css.contains("ry: auto"), "{css}");
    }
}
