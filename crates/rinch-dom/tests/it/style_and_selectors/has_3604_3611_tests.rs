//! Two `:has()` staleness bugs, each checked against Chrome 159's answer.
//!
//! - **#3604**, fixed in rinch's Stylo fork (`docs/internals/dependencies.md`
//!   "Stylo Fork"): Stylo's relative-selector dependency collector kept one
//!   compound's state for the next, so a compound holding only a type, `*` or
//!   `:not()`, left of one that was filed (the `p` of `:has(> p + .y)`), got
//!   no dependency. A child arriving or leaving before the `.y` left the
//!   anchor stale.
//! - **#3611**, fixed in rinch (`style_resolution/relative_position.rs`,
//!   `NthDirections`): `:nth-last-child(1 of S)` was taken for the edge
//!   `:last-child`, since `NthSelectorData::is_simple_edge` reads only An+B,
//!   so no `:has()` was known to count an `of S` from the end and a sibling
//!   appended after the `p` never restyled the anchor.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

type Rgb = (u8, u8, u8);
const BLACK: Rgb = (0, 0, 0);
const RED: Rgb = (255, 0, 0);

/// A child: its tag and its class attribute (`""` for none).
type Item = (&'static str, &'static str);

fn color(doc: &mut RinchDocument, id: NodeId) -> Rgb {
    doc.resolve_layout(800.0, 600.0);
    let c = doc.tree.get(id.0).unwrap().computed_style.color.unwrap();
    let c = c.to_rgba8();
    (c.r, c.g, c.b)
}

fn child(doc: &mut RinchDocument, (tag, class): Item) -> NodeId {
    let e = doc.create_element(tag);
    if !class.is_empty() {
        doc.set_attribute(e, "class", class);
    }
    e
}

/// A `<div>` holding `items`, red under `has`, styled once.
fn build(has: &str, items: &[Item]) -> (RinchDocument, NodeId, Vec<NodeId>) {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!(
        "div, p, span {{ color: black; }} {has} {{ color: red; }}"
    ));
    let body = doc.body();
    let wrap = doc.create_element("div");
    doc.append_child(body, wrap);
    let kids = items
        .iter()
        .map(|&item| {
            let e = child(&mut doc, item);
            doc.append_child(wrap, e);
            e
        })
        .collect();
    color(&mut doc, wrap);
    (doc, wrap, kids)
}

/// #3604: a first child inserted before a `p.y`, or the one before it
/// removed, under a `:has()` whose compound left of the `+` names no class,
/// id or attribute. Chrome 159: red after the insert, black after the removal.
#[test]
fn a_type_star_or_not_compound_before_a_sibling_combinator() {
    // (the :has() argument, a child that matches the left compound)
    let cases: [(&str, Item); 4] = [
        ("div:has(> p + .y)", ("p", "")),
        ("div:has(> * + .y)", ("span", "")),
        ("div:has(> :not(.y) + .y)", ("span", "")),
        ("div:has(> p ~ .y)", ("p", "")),
    ];
    for (has, left) in cases {
        // Inserted as the first child, before the `.y`.
        let (mut doc, wrap, kids) = build(has, &[("p", "y")]);
        assert_eq!(color(&mut doc, wrap), BLACK, "{has}: nothing before the .y");
        let e = child(&mut doc, left);
        doc.insert_before(wrap, e, kids[0]);
        assert_eq!(color(&mut doc, wrap), RED, "{has}: {left:?} inserted first");

        // Removed from before the `.y`.
        let (mut doc, wrap, kids) = build(has, &[left, ("p", "y")]);
        assert_eq!(color(&mut doc, wrap), RED, "{has}: {left:?} before the .y");
        doc.remove_child(wrap, kids[0]);
        assert_eq!(color(&mut doc, wrap), BLACK, "{has}: {left:?} removed");
    }
}

/// #3611: `[p.x.y, span.x, span.x.y, span.y]`, appended one by one (each
/// append restyles, so the anchor is red while the `p` is the only `.x`).
/// The only `p` ends up the third `.x` from the end, so
/// `p:nth-last-child(1 of .x)` matches no child and the anchor is black
/// (Chrome 159: black, also through `:is()`; `(3 of .x)`: red).
#[test]
fn nth_last_child_of_s_inside_has_counts_from_the_end() {
    let items = [("p", "x y"), ("span", "x"), ("span", "x y"), ("span", "y")];
    for (has, want) in [
        ("div:has(> p:nth-last-child(1 of .x))", BLACK),
        ("div:has(> :is(p:nth-last-child(1 of .x)))", BLACK),
        ("div:has(> p:nth-last-child(2 of .x))", BLACK),
        ("div:has(> p:nth-last-child(3 of .x))", RED),
        ("div:has(> span:nth-last-child(1 of .x))", RED),
    ] {
        let (mut doc, wrap, _) = build(has, &items);
        assert_eq!(color(&mut doc, wrap), want, "{has}");
    }
}
