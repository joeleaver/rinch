//! SVG presentation attributes (#3308): `fill="…"`, `stroke-width="…"` and
//! the rest of SVG's paint properties, written as attributes on an SVG
//! element, are declarations of the element's own cascade at the
//! presentational-hint level (SVG 2 §6.6), so a stylesheet rule or the
//! `style` attribute beats them and they inherit as the properties do.
//!
//! Each attribute value is parsed by Stylo as the property it names, the way
//! the property is parsed in a stylesheet (unitless lengths allowed, as SVG
//! allows them, and `var()` kept for the cascade to substitute), and only a
//! value that parses becomes a declaration: a bad attribute is ignored, as a
//! browser ignores it. The declarations reach `Node::presentational_hints`
//! as the block's own serialization, so a value cannot add a declaration of
//! its own, and equal hints share one parsed block
//! (`NodeTree::declaration_blocks`).

use crate::node::Node;
use style::context::QuirksMode;
use style::properties::{
    Importance, PropertyDeclaration, PropertyDeclarationBlock, PropertyId,
    SourcePropertyDeclaration, parse_one_declaration_into,
};
use style::stylesheets::{CssRuleType, Origin};
use style_traits::ParsingMode;

/// The presentation attributes mapped here: every SVG paint property Stylo's
/// servo build cascades (`paint-order` and `vector-effect` are Gecko-only
/// there, and `paint/svg.rs` reads them itself).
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

/// Whether `tag` is an SVG element: the `<svg>` itself or a tag only SVG has.
pub(crate) fn is_svg_element(tag: &str) -> bool {
    tag == "svg" || rinch_core::dom::is_svg_content_tag(tag)
}

/// Whether writing `name` on `tag` can change that element's hints.
pub(crate) fn maps_attribute(tag: &str, name: &str) -> bool {
    PROPERTIES.contains(&name) && is_svg_element(tag)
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
    let attrs = node.attributes();
    let mut block = PropertyDeclarationBlock::new();
    for name in PROPERTIES {
        let Some(value) = attrs.get(name) else {
            continue;
        };
        let Ok(id) = PropertyId::parse_enabled_for_all_content(name) else {
            continue;
        };
        if let Some(mut parsed) = parse(id, value) {
            block.extend(parsed.drain(), Importance::Normal);
        }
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
}
