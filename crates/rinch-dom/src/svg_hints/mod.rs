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
//! `Node::presentational_hints` as the block built from them ([`hints_block`]),
//! one declaration per attribute, so a value cannot add a declaration of its
//! own. Equal hints share one block (`NodeTree::declaration_blocks`), found
//! by the mapped attributes as written ([`write_hints_key`]): a changed `d`
//! is parsed once, into the block it is stored as, and not serialized and
//! parsed again as CSS text, which was about fifteen allocations a write
//! (#3527).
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
use style::values::specified::DProperty;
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
            // Path data, read the way the `d` property reads the string in
            // its `path()`: the commands up to the first error (SVG 2 §9.5.4,
            // as Chrome and Firefox draw a path with an error in it, #3321),
            // an empty path when the first one is wrong. Built here rather
            // than written out as `path("…")` and parsed again, which copied
            // the data twice more on every write of a live graph's path.
            let (path, _) = SVGPathData::parse_bytes(value.as_bytes());
            Some(SourcePropertyDeclaration::with_one(PropertyDeclaration::D(
                DProperty::Path(path),
            )))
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

/// The presentation attributes `node` carries that its element maps, as
/// `(name, value)` in the order their declarations are built: the paint
/// properties, the element's geometry, then on SVG content `opacity` and
/// `transform`. Empty for an element that is not SVG.
fn mapped_attributes(node: &Node) -> impl Iterator<Item = (&'static str, &str)> {
    let tag = node.tag().filter(|tag| is_svg_element(tag));
    let content = tag.is_some_and(maps_content);
    let geometry = GEOMETRY
        .iter()
        .filter(move |(_, tags)| tag.is_some_and(|tag| tags.contains(&tag)))
        .map(|(name, _)| *name);
    let properties = PROPERTIES.iter().copied().filter(move |_| tag.is_some());
    let content = CONTENT_PROPERTIES.iter().copied().filter(move |_| content);
    let attrs = node.attributes();
    properties
        .chain(geometry)
        .chain(content)
        .filter_map(move |name| Some((name, attrs.get(name)?)))
}

/// Write into `key` what [`hints_block`] builds `node`'s hints from, so that
/// two elements with equal keys have equal hints: each mapped attribute's
/// name, the length of its value and the value (the length keeps one value
/// from reading as the end of another).
pub(crate) fn write_hints_key(node: &Node, key: &mut String) {
    use std::fmt::Write as _;
    for (name, value) in mapped_attributes(node) {
        let _ = write!(key, "{name}={}:{value};", value.len());
    }
}

/// The declarations `node`'s SVG presentation attributes map to, or `None`
/// when it has none that parse. A function of [`write_hints_key`]'s pairs
/// alone.
pub(crate) fn hints_block(node: &Node) -> Option<PropertyDeclarationBlock> {
    let mut block = PropertyDeclarationBlock::new();
    for (name, value) in mapped_attributes(node) {
        let Ok(id) = PropertyId::parse_enabled_for_all_content(name) else {
            continue;
        };
        let parsed = if name == "transform" {
            transform::css(value).and_then(|css| parse(id, &css))
        } else if name == "opacity" {
            parse(id, value)
        } else {
            parse_attribute(id, name, value)
        };
        if let Some(mut parsed) = parsed {
            block.extend(parsed.drain(), Importance::Normal);
        }
    }
    (!block.is_empty()).then_some(block)
}

/// [`hints_block`] as CSS text, for an element whose hints are combined
/// with others' as text (the `<svg>` itself, whose `width` and `height` are
/// `replaced.rs`'s).
pub(crate) fn hints_css(node: &Node) -> Option<String> {
    let mut css = String::new();
    hints_block(node)?.to_css(&mut css).ok()?;
    Some(css)
}

/// Whether `tag` is SVG content whose presentational hints are its SVG ones
/// alone: no legacy HTML attribute and no replaced element's dimension maps
/// onto it, so its hint block is [`hints_block`] itself.
pub(crate) fn hints_are_svg_alone(tag: &str) -> bool {
    maps_content(tag)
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

    /// The hint blocks of `elements` as SVG content stores them
    /// (`DeclarationBlocks::get_or_build_hints`), one per element.
    fn stored_blocks(
        elements: &[(&str, &[(&str, &str)])],
    ) -> Vec<Option<servo_arc::Arc<style::shared_lock::Locked<PropertyDeclarationBlock>>>> {
        let mut doc = crate::RinchDocument::new();
        let ids: Vec<_> = elements
            .iter()
            .map(|(tag, attrs)| {
                let el = doc.create_element(tag);
                for (k, v) in *attrs {
                    doc.set_attribute(el, k, v);
                }
                el
            })
            .collect();
        ids.iter()
            .map(|el| doc.tree.nodes[el.0].presentational_hints.clone())
            .collect()
    }

    /// Equal attributes find the block already built; the key's lengths keep
    /// a value that spells out another attribute from finding its block.
    #[test]
    fn a_stored_block_is_shared_by_exactly_equal_attributes() {
        let blocks = stored_blocks(&[
            ("path", &[("fill", "none"), ("stroke", "red")]),
            ("circle", &[("stroke", "red"), ("fill", "none")]),
            ("path", &[("fill", "none;stroke=red")]),
            ("path", &[("fill", "none"), ("stroke", "blue")]),
        ]);
        let [Some(a), Some(b), c, Some(d)] = &blocks[..] else {
            panic!("{blocks:?}");
        };
        assert!(servo_arc::Arc::ptr_eq(a, b), "equal attributes, one block");
        assert!(
            !servo_arc::Arc::ptr_eq(a, d),
            "a changed value, a new block"
        );
        // `fill="none;stroke=red"` is no colour, so no declaration: no block,
        // and in any case not the first one.
        assert!(c.is_none(), "{c:?}");
    }

    /// The stored block is the one `hints_css` serializes, and an element
    /// whose mapped attributes are all gone holds none.
    #[test]
    fn a_stored_block_is_the_hints_and_goes_with_them() {
        let mut doc = crate::RinchDocument::new();
        let el = doc.create_element("path");
        doc.set_attribute(el, "d", "M0 0 L5 5 L oops");
        doc.set_attribute(el, "stroke-width", "2");
        let stored = doc.tree.nodes[el.0].presentational_hints.clone().unwrap();
        let mut css = String::new();
        stored
            .read_with(&doc.tree.guard.read())
            .to_css(&mut css)
            .unwrap();
        assert_eq!(Some(css), hints_css(&doc.tree.nodes[el.0]));
        assert!(
            hints_css(&doc.tree.nodes[el.0])
                .unwrap()
                .contains("path(\"M 0 0 L 5 5\")"),
            "the path up to its error"
        );
        doc.remove_attribute(el, "d");
        doc.remove_attribute(el, "stroke-width");
        assert!(doc.tree.nodes[el.0].presentational_hints.is_none());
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
