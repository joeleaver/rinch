//! `:has()` anchors across child-list changes that Stylo's own gathering
//! missed (#3598): a child arriving or leaving at the front of its siblings
//! under a sibling combinator, and a child whose `:nth-child(… of S)` index
//! moved. Both are fixed in the Stylo fork since #3619 (its next-sibling
//! stand-in, and `of S` filed under `NTH` for `relative_position.rs`). Each result is checked against a document built
//! fresh in the final state.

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

/// The anchor's color in a document built fresh with `items`.
fn fresh(has: &str, items: &[Item]) -> Rgb {
    let (mut doc, wrap, _) = build(has, items);
    color(&mut doc, wrap)
}

/// Removing the first child, which paired with the one after it, takes the
/// match away; inserting a first child that pairs with the one after it
/// makes one. Stylo took that next sibling as the first child's stand-in and
/// skipped both.
#[test]
fn a_first_child_pairing_with_the_next_one() {
    for has in ["div:has(> .x + .y)", "div:has(> .x ~ .y)"] {
        let (mut doc, wrap, kids) = build(has, &[("span", "x"), ("span", "x y")]);
        assert_eq!(color(&mut doc, wrap), RED, "{has}");
        doc.remove_child(wrap, kids[0]);
        assert_eq!(color(&mut doc, wrap), BLACK, "{has}: the .x before it left");

        let (mut doc, wrap, kids) = build(has, &[("span", "x y")]);
        assert_eq!(color(&mut doc, wrap), BLACK, "{has}");
        let e = child(&mut doc, ("span", "x y"));
        doc.insert_before(wrap, e, kids[0]);
        assert_eq!(color(&mut doc, wrap), RED, "{has}: an .x arrived before it");

        let (mut doc, wrap, kids) = build(has, &[("span", "x"), ("span", "x y")]);
        let e = child(&mut doc, ("p", ""));
        doc.replace_node(kids[0], e);
        assert_eq!(color(&mut doc, wrap), BLACK, "{has}: the .x was replaced");
    }
}

/// An `of S` index moves with a child of `S` arriving or leaving before it,
/// including one swapped for an element of the same name.
#[test]
fn an_nth_child_of_s_index_moves() {
    let has = "div:has(> p.y:nth-child(2 of .x))";
    let (mut doc, wrap, kids) = build(has, &[("span", ""), ("p", "x y")]);
    assert_eq!(color(&mut doc, wrap), BLACK);
    let e = child(&mut doc, ("span", "x"));
    doc.replace_node(kids[0], e);
    assert_eq!(color(&mut doc, wrap), RED, "a same-name swap brought an .x");

    let has = "div:has(> :nth-child(3 of p).y)";
    let items = [("p", "y"), ("span", ""), ("p", ""), ("p", "x y")];
    let (mut doc, wrap, kids) = build(has, &items);
    assert_eq!(color(&mut doc, wrap), RED);
    let e = child(&mut doc, ("p", ""));
    doc.insert_before(wrap, e, kids[1]);
    assert_eq!(color(&mut doc, wrap), BLACK, "the third p is no longer .y");
}

/// A sheet loaded after the first style pass brings the first `:has()` that
/// holds an `of S` counting from the end: the child-list hook must read the
/// rebuilt stylist's `of S` directions, not the ones it read before (#3605).
#[test]
fn an_of_s_has_loaded_later_is_seen() {
    let (mut doc, wrap, _) = build("span.none", &[("p", "x y"), ("span", "x")]);
    assert_eq!(color(&mut doc, wrap), BLACK);
    doc.load_css("div:has(> p.y:nth-last-child(2 of .x)) { color: red; }");
    assert_eq!(color(&mut doc, wrap), RED);
    // A `span`, so no dependency of the `:has()` names the child itself:
    // only the position hook's walk reaches the `p.y` before it.
    let e = child(&mut doc, ("span", "x"));
    doc.append_child(wrap, e);
    assert_eq!(
        color(&mut doc, wrap),
        BLACK,
        "the p.y is third from the end"
    );
}

/// xorshift, for a reproducible run.
struct Rng(u64);

impl Rng {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n as u64) as usize
    }
}

/// Random `replace_node`, `insert_before` and `remove_child` changes under
/// `:has()` arguments that read siblings and positions, each checked against
/// a fresh document. Before #3598, 27 of 4000 replacements alone were stale.
#[test]
fn random_child_list_changes_match_a_fresh_document() {
    const HAS: &[&str] = &[
        "div:has(> .x + .y)",
        "div:has(> .x ~ .y)",
        "div:has(> p.y:nth-child(2 of .x))",
        "div:has(> :nth-child(3 of p).y)",
        "div:has(> p:nth-last-child(2 of .x))",
        "div:has(> :nth-last-child(2 of p))",
        "div:has(> :is(p:nth-last-child(2 of .x)))",
        "div:has(> p.y:nth-child(2 of .x)), span:nth-last-child(2)",
        "div:has(> p:nth-child(2).x)",
        "div:has(> .x:first-child)",
        "div:has(> .x:last-child)",
        // An `of S` index of 1, which `is_simple_edge` mistakes for an edge
        // (#3611), and compounds left of a sibling combinator with no class,
        // id or attribute to key them by (#3604).
        "div:has(> p:nth-last-child(1 of .x))",
        "div:has(> p.y:nth-child(1 of .x))",
        "div:has(> p + .y)",
        "div:has(> * + .y)",
        "div:has(> :not(.y) + .y)",
    ];
    const TAGS: [&str; 2] = ["p", "span"];
    const CLASSES: [&str; 4] = ["", "x", "y", "x y"];
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for round in 0..1000 {
        let has = HAS[rng.below(HAS.len())];
        let n = 1 + rng.below(5);
        let mut items: Vec<Item> = (0..n)
            .map(|_| (TAGS[rng.below(2)], CLASSES[rng.below(4)]))
            .collect();
        let (mut doc, wrap, mut kids) = build(has, &items);
        let at = rng.below(n);
        let what = match rng.below(4) {
            0 => {
                doc.remove_child(wrap, kids[at]);
                items.remove(at);
                kids.remove(at);
                format!("remove {at}")
            }
            1 => {
                let item = (TAGS[rng.below(2)], CLASSES[rng.below(4)]);
                let e = child(&mut doc, item);
                doc.insert_before(wrap, e, kids[at]);
                items.insert(at, item);
                format!("insert {item:?} at {at}")
            }
            2 if n > 1 => {
                let from = (at + 1 + rng.below(n - 1)) % n;
                doc.replace_node(kids[at], kids[from]);
                items[at] = items[from];
                items.remove(from);
                format!("replace {at} with sibling {from}")
            }
            _ => {
                let item = (TAGS[rng.below(2)], CLASSES[rng.below(4)]);
                let e = child(&mut doc, item);
                doc.replace_node(kids[at], e);
                items[at] = item;
                format!("replace {at} with {item:?}")
            }
        };
        assert_eq!(
            color(&mut doc, wrap),
            fresh(has, &items),
            "round {round}: {has}, {what}, now {items:?}"
        );
    }
}
