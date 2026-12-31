//! A class off while the tree is edited and back on before the frame ends
//! (#4005): the edit is decided with the class off, and the class reads as
//! unchanged at the resolve (`style_resolution/mid_frame.rs`).

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;
use rinch_dom::perf::Counter;

fn doc(rules: &str, html: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!("div, p, i {{ color: black }} {rules}"));
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(800.0, 600.0);
    doc
}

fn by_id(doc: &RinchDocument, id: &str) -> NodeId {
    doc.query_selector(&format!("#{id}")).expect(id)
}

fn is_red(doc: &RinchDocument, node: NodeId) -> bool {
    let color = doc.tree.get(node.0).unwrap().computed_style.color.unwrap();
    color.to_rgba8().r > 0
}

fn element(doc: &mut RinchDocument, class: &str) -> NodeId {
    let e = doc.create_element("p");
    doc.set_attribute(e, "class", class);
    e
}

fn append(doc: &mut RinchDocument, class: &str, to: &str) {
    let (e, to) = (element(doc, class), by_id(doc, to));
    doc.append_child(to, e);
}

fn remove(doc: &mut RinchDocument, id: &str) {
    let n = by_id(doc, id);
    doc.remove_node(n);
}

/// `#r` loses its class, `edit` is made, and it gets the class back, in one
/// frame. `#x`, or `#r` if there is none, is red before if `was`, and is the
/// other color after.
fn flips(rule: &str, html: &str, was: bool, edit: fn(&mut RinchDocument)) {
    let mut d = doc(&format!("{rule} {{ color: red }}"), html);
    let r = by_id(&d, "r");
    let x = d.query_selector("#x").unwrap_or(r);
    assert_eq!(is_red(&d, x), was, "{rule}: before");
    let class = d.get_attribute(r, "class").unwrap();
    d.set_attribute(r, "class", "");
    edit(&mut d);
    d.set_attribute(r, "class", &class);
    d.resolve_layout(800.0, 600.0);
    assert_eq!(is_red(&d, x), !was, "{rule}: after");
}

const ON_ANCHOR: &str =
    r#"<div class="r" id="r"><p class="b" id="b"></p><i class="y" id="x"></i></div>"#;
const ABOVE: &str =
    r#"<div class="r" id="r"><div class="a" id="x"><p class="b" id="b">t</p></div></div>"#;
const BEFORE: &str =
    r#"<p class="r" id="r"></p><div class="a" id="x"><p class="b" id="b"></p></div>"#;

/// The class is one the selector outside the `:has()` needs: on the anchor,
/// above it, or before it.
#[test]
fn off_where_the_anchor_needs_it() {
    let gone: fn(&mut RinchDocument) = |d| remove(d, "b");
    let itself = r#"<div class="r" id="r"><p class="b" id="b"></p></div>"#;
    flips(".r:has(.b)", itself, true, gone);
    flips(".r:has(.b) .y", ON_ANCHOR, true, gone);
    flips(".r .a:has(.b)", ABOVE, true, gone);
    flips(".r + .a:has(.b)", BEFORE, true, gone);
    flips(".r ~ .a:has(.b)", BEFORE, true, gone);
    let beside = r#"<div class="r" id="r"><p class="b" id="b"></p></div><p class="c" id="x"></p>"#;
    flips(".r:has(.b) + .c", beside, true, gone);
    let come: fn(&mut RinchDocument) = |d| append(d, "b", "x");
    let none = r#"<p class="r" id="r"></p><div class="a" id="x"></div>"#;
    flips(".r + .a:has(.b)", none, false, come);
}

/// Or one of an element the rule goes on to from the anchor, which did match.
#[test]
fn off_what_the_rule_reaches_from_the_anchor() {
    let below = r#"<div class="a"><p class="b" id="b"></p><div class="y" id="r"></div></div>"#;
    flips(".a:has(.b) .y", below, true, |d| remove(d, "b"));
    let after = r#"<div class="a"><p class="b" id="b"></p></div><div class="y" id="r"></div>"#;
    flips(".a:has(.b) + .y", after, true, |d| remove(d, "b"));
}

/// The edit is of a text: `:empty` flips with no child leaving.
#[test]
fn off_while_a_text_is_emptied() {
    let emptied: fn(&mut RinchDocument) = |d| {
        let text = d.get_children(by_id(d, "b"))[0];
        d.set_text_content(text, "");
    };
    flips(".r .a:has(.b:empty)", ABOVE, false, emptied);
    let itself = r#"<div class="a" id="x"><p class="b" id="r">t</p></div>"#;
    flips(".a:has(.b:empty)", itself, false, |d| {
        let text = d.get_children(by_id(d, "r"))[0];
        d.set_text_content(text, "");
    });
}

/// The element arrives while the class before it is off, and is styled so.
#[test]
fn off_while_an_element_arrives() {
    let html = r#"<div><p class="r" id="r"></p><div id="to"></div></div><div><p class="a" id="x"></p></div>"#;
    for rule in [".r ~ .a", ".r + .a"] {
        flips(rule, html, false, |d| {
            let (x, to) = (by_id(d, "x"), by_id(d, "to"));
            let list = NodeId(d.tree.get(to.0).unwrap().parent.unwrap());
            d.insert_before(list, x, to);
        });
    }
    flips(".r + div .a", html, false, |d| {
        let (x, to) = (by_id(d, "x"), by_id(d, "to"));
        d.append_child(to, x);
    });
}

/// The rules change between the edit and the class's return.
#[test]
fn off_over_a_new_sheet() {
    flips(".r + .a:has(.b)", BEFORE, true, |d| {
        remove(d, "b");
        d.load_css(".new { top: 0 }");
        // An insertion elsewhere takes the sheet in, and resolves nothing else.
        let (e, body) = (element(d, "new"), d.body());
        d.append_child(body, e);
    });
}

/// Every row of a list changes so in one frame. The work grows with the rows
/// and no faster, though a sibling rule ties each row to all after it, and
/// though an insertion makes the document resolve once per row.
#[test]
fn off_every_row_is_linear() {
    fn work(rules: &str, rows: usize, backwards: bool, insert: bool) -> u64 {
        let row = r#"<div class="row"><p class="z"></p></div>"#;
        let mut d = doc(rules, &row.repeat(rows));
        let mut list = d.query_selector_all(".row");
        assert_eq!(list.len(), rows);
        if backwards {
            list.reverse();
        }
        d.tree.perf.reset();
        for &row in &list {
            let z = d.get_children(row)[0];
            d.set_attribute(row, "class", "");
            d.remove_node(z);
            d.set_attribute(row, "class", "row");
            if insert {
                let e = element(&mut d, "");
                d.append_child(row, e);
            }
        }
        d.resolve_layout(800.0, 600.0);
        assert!(list.iter().all(|&row| !is_red(&d, row)), "{rules}");
        let perf = &d.tree.perf;
        perf.get(Counter::RelativeInvalidations) + perf.get(Counter::ElementsCascaded)
    }
    for sibling in [".q + .row", ".q ~ .row", ".row + .row", ".row ~ .row"] {
        let rules = format!(".row:has(.z) {{ color: red }} {sibling} {{ top: 0 }}");
        for (backwards, insert) in [(false, false), (true, false), (false, true), (true, true)] {
            let (one, two) = (
                work(&rules, 40, backwards, insert),
                work(&rules, 80, backwards, insert),
            );
            assert!(one >= 40, "{sibling}: the rows were restyled: {one}");
            assert!(two <= 2 * one + 10, "{sibling}: {one} for 40, {two} for 80");
        }
    }
}
