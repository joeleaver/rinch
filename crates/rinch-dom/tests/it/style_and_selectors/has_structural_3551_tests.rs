//! `:has()` restyles on child-list changes (#3551): an element arriving,
//! leaving or emptying below or after an anchor restyles it
//! (`style_resolution/relative_invalidation.rs`). The random twin oracle
//! (`style_invalidation_twin_tests/`) covers the ordinary verbs; these pin the
//! routes it does not take — the bulk clears of `set_inner_html` and
//! `set_text_content`, a subtree arriving whole, text emptying an element —
//! and an anchor inside a `display: none` subtree, which Stylo's own walk
//! skips.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

type Rgb = (u8, u8, u8);
const BLACK: Rgb = (0, 0, 0);
const RED: Rgb = (255, 0, 0);

/// `<div><section/></div>` under `css`, styled once: the `<div>` and the
/// `<section>`.
fn page(css: &str) -> (RinchDocument, NodeId, NodeId) {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!("div, section, p {{ color: black; }} {css}"));
    let body = doc.body();
    let wrap = doc.create_element("div");
    doc.append_child(body, wrap);
    let section = doc.create_element("section");
    doc.append_child(wrap, section);
    doc.resolve_layout(800.0, 600.0);
    (doc, wrap, section)
}

fn color(doc: &mut RinchDocument, id: NodeId) -> Rgb {
    doc.resolve_layout(800.0, 600.0);
    let c = doc.tree.get(id.0).unwrap().computed_style.color.unwrap();
    let c = c.to_rgba8();
    (c.r, c.g, c.b)
}

#[test]
fn set_inner_html_and_set_text_content_restyle_the_anchor() {
    let css = "div:has(p.x) { color: red; }";
    let (mut doc, wrap, section) = page(css);
    assert_eq!(color(&mut doc, wrap), BLACK);
    doc.set_inner_html(section, "<span><p class=x>t</p></span>");
    assert_eq!(color(&mut doc, wrap), RED, "set_inner_html brought a p.x");
    doc.set_inner_html(section, "<span></span>");
    assert_eq!(color(&mut doc, wrap), BLACK, "set_inner_html took it away");
    doc.set_inner_html(section, "<p class=x></p>");
    assert_eq!(color(&mut doc, wrap), RED);
    doc.set_text_content(section, "plain");
    assert_eq!(
        color(&mut doc, wrap),
        BLACK,
        "set_text_content took it away"
    );
}

#[test]
fn a_subtree_arriving_or_leaving_whole_restyles_the_anchor() {
    let css = "div:has(section p.x) { color: red; }";
    let (mut doc, wrap, section) = page(css);
    let span = doc.create_element("span");
    let p = doc.create_element("p");
    doc.set_attribute(p, "class", "x");
    doc.append_child(span, p);
    doc.append_child(section, span);
    assert_eq!(color(&mut doc, wrap), RED, "appended with a p.x inside");
    doc.remove_child(section, span);
    assert_eq!(color(&mut doc, wrap), BLACK, "removed with it");
}

#[test]
fn text_emptying_an_element_restyles_a_has_empty_anchor() {
    let css = "div:has(> section:empty) { color: red; }";
    let (mut doc, wrap, section) = page(css);
    assert_eq!(color(&mut doc, wrap), RED);
    let text = doc.create_text("t");
    doc.append_child(section, text);
    assert_eq!(color(&mut doc, wrap), BLACK, "a text child");
    doc.set_text_content(text, "");
    assert_eq!(color(&mut doc, wrap), RED, "its text emptied");
}

#[test]
fn an_anchor_under_display_none_is_restyled() {
    let css = ".gone { display: none; } div:has([data-x]) { color: red; }";
    let (mut doc, wrap, section) = page(css);
    let body = doc.body();
    let outer = doc.create_element("article");
    doc.append_child(body, outer);
    doc.append_child(outer, wrap);
    doc.set_attribute(outer, "class", "gone");
    assert_eq!(color(&mut doc, wrap), BLACK);
    doc.set_attribute(section, "data-x", "");
    assert_eq!(color(&mut doc, wrap), RED, "the anchor is hidden");
    doc.remove_attribute(section, "data-x");
    assert_eq!(color(&mut doc, wrap), BLACK);
}

/// Appending to a list costs the `:has()` invalidation nothing unless a
/// `:has()` was matched and reads a position (review of #3579: the child-list
/// hook walked every child on every change, so building a list was
/// quadratic in a document with no `:has()` at all).
#[test]
fn a_list_built_without_a_structural_has_examines_nothing() {
    use rinch_dom::perf::Counter::RelativeInvalidations;
    for css in ["", "div:has(p.x) { color: red; }"] {
        let (mut doc, _, section) = page(css);
        doc.tree.perf.reset();
        for _ in 0..50 {
            let p = doc.create_element("p");
            doc.append_child(section, p);
        }
        doc.resolve_layout(800.0, 600.0);
        let examined = doc.tree.perf.get(RelativeInvalidations);
        // With `div:has(p.x)` each new `p` inherits the search and is run
        // through the invalidator once, and the section once, no longer
        // `:empty`. The sibling before each `p` is not (#4002): an element
        // put last parts no two neighbours.
        let want = if css.is_empty() { 0 } else { 51 };
        assert_eq!(examined, want, "{css:?}");
    }
}

/// `<div>` holding a `<p>` per class in `rows` (`""` for none), under `css`.
fn rows(css: &str, rows: &[&str]) -> (RinchDocument, NodeId, Vec<NodeId>) {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!("div, p, span {{ color: black; }} {css}"));
    let body = doc.body();
    let wrap = doc.create_element("div");
    doc.append_child(body, wrap);
    let ps = rows
        .iter()
        .map(|class| row(&mut doc, wrap, "p", class))
        .collect();
    doc.resolve_layout(800.0, 600.0);
    (doc, wrap, ps)
}

fn row(doc: &mut RinchDocument, parent: NodeId, tag: &str, class: &str) -> NodeId {
    let e = doc.create_element(tag);
    if !class.is_empty() {
        doc.set_attribute(e, "class", class);
    }
    doc.append_child(parent, e);
    e
}

fn detached(doc: &mut RinchDocument, tag: &str) -> NodeId {
    doc.create_element(tag)
}

/// The position hook runs only for the children whose position a change
/// moved (#3580). Each `:has()` below reads a position of a child the change
/// did not touch, on the side the narrowing keeps.
#[test]
fn first_and_last_child_move_to_the_neighbour_of_the_change() {
    let (mut doc, wrap, ps) = rows("div:has(> p:first-child.x) { color: red; }", &["x", ""]);
    assert_eq!(color(&mut doc, wrap), RED);
    let p = detached(&mut doc, "p");
    doc.insert_before(wrap, p, ps[0]);
    assert_eq!(color(&mut doc, wrap), BLACK, "p.x is no longer first");
    doc.remove_child(wrap, p);
    assert_eq!(color(&mut doc, wrap), RED, "first again");

    let (mut doc, wrap, _) = rows("div:has(> p:last-child.x) { color: red; }", &["", "x"]);
    assert_eq!(color(&mut doc, wrap), RED);
    let p = row(&mut doc, wrap, "p", "");
    assert_eq!(color(&mut doc, wrap), BLACK, "p.x is no longer last");
    doc.remove_child(wrap, p);
    assert_eq!(color(&mut doc, wrap), RED, "last again");
    // A text node arriving after it moves nothing.
    let t = doc.create_text("t");
    doc.append_child(wrap, t);
    assert_eq!(
        color(&mut doc, wrap),
        RED,
        "a text node is not a sibling element"
    );
}

#[test]
fn nth_child_moves_the_later_children_and_nth_last_child_the_earlier() {
    let (mut doc, wrap, ps) = rows(
        "div:has(> p:nth-child(2).x) { color: red; }",
        &["", "x", ""],
    );
    assert_eq!(color(&mut doc, wrap), RED);
    let p = detached(&mut doc, "p");
    doc.insert_before(wrap, p, ps[0]);
    assert_eq!(color(&mut doc, wrap), BLACK, "p.x is now third");
    doc.remove_child(wrap, p);
    assert_eq!(color(&mut doc, wrap), RED, "second again");

    let (mut doc, wrap, _) = rows(
        "div:has(> p:nth-last-child(2).x) { color: red; }",
        &["", "x", ""],
    );
    assert_eq!(color(&mut doc, wrap), RED);
    let p = row(&mut doc, wrap, "p", "");
    assert_eq!(
        color(&mut doc, wrap),
        BLACK,
        "p.x is now third from the end"
    );
    doc.remove_child(wrap, p);
    assert_eq!(color(&mut doc, wrap), RED, "second from the end again");
}

#[test]
fn of_type_and_only_child_positions_move_too() {
    let (mut doc, wrap, ps) = rows("div:has(> p:nth-of-type(2).x) { color: red; }", &["", "x"]);
    assert_eq!(color(&mut doc, wrap), RED);
    let span = detached(&mut doc, "span");
    doc.insert_before(wrap, span, ps[0]);
    assert_eq!(color(&mut doc, wrap), RED, "a span moves no p's type index");
    let p = detached(&mut doc, "p");
    doc.insert_before(wrap, p, ps[0]);
    assert_eq!(color(&mut doc, wrap), BLACK, "p.x is the third p");

    let (mut doc, wrap, _) = rows("div:has(> p:last-of-type.x) { color: red; }", &["x"]);
    assert_eq!(color(&mut doc, wrap), RED);
    row(&mut doc, wrap, "p", "");
    assert_eq!(color(&mut doc, wrap), BLACK, "a p after it");

    let (mut doc, wrap, _) = rows("div:has(> p:only-child.x) { color: red; }", &["x"]);
    assert_eq!(color(&mut doc, wrap), RED);
    let p = row(&mut doc, wrap, "p", "");
    assert_eq!(color(&mut doc, wrap), BLACK, "a sibling");
    doc.remove_child(wrap, p);
    assert_eq!(color(&mut doc, wrap), RED, "alone again");
}

/// Building a list under a `:has()` that reads `:first-child` costs the
/// position hook nothing per row (#3580): no row's first-ness moves on an
/// append. Before, every searched row was run through the invalidator on
/// every append, and the hook looked at every child: 2750 for these 50.
#[test]
fn a_list_built_under_a_first_child_has_examines_a_constant_per_row() {
    use rinch_dom::perf::Counter::RelativeInvalidations;
    let (mut doc, wrap, _) = rows("div:has(> p:first-child.x) { color: red; }", &["x"]);
    doc.tree.perf.reset();
    for _ in 0..50 {
        row(&mut doc, wrap, "p", "");
    }
    doc.resolve_layout(800.0, 600.0);
    // Each append: the new row. Put last, it parts no two neighbours, so the
    // row before it is not run (#4002).
    assert_eq!(doc.tree.perf.get(RelativeInvalidations), 50);
}

/// A bulk clear takes each old child out of the list before it frees it
/// (#3590). It used to free each child while it was still listed, so the
/// next child's removal hook looked for its previous sibling element in a
/// freed slot and panicked, once the children were on a `:has()` search path.
#[test]
fn set_inner_html_over_children_on_a_has_search_path() {
    let (mut doc, wrap, _) = rows("div:has(> p.x) { color: red; }", &["", "x"]);
    assert_eq!(color(&mut doc, wrap), RED);
    doc.set_inner_html(wrap, "<p></p>");
    assert_eq!(color(&mut doc, wrap), BLACK, "the p.x was cleared");
    doc.set_inner_html(wrap, "<p></p><p class=x></p><p></p>");
    assert_eq!(color(&mut doc, wrap), RED, "a p.x parsed in");
    doc.set_inner_html(wrap, "");
    assert_eq!(color(&mut doc, wrap), BLACK, "cleared to empty");
}

/// `set_text_content`'s clear over children on a `:has()` search path
/// restyles the anchor. It shares `set_inner_html`'s clear since #3590; it
/// orphaned rather than freed its children, so it never panicked, and this
/// pins only its result.
#[test]
fn set_text_content_over_children_on_a_has_search_path() {
    let css = "div:has(> p.x + p) { color: red; }";
    let (mut doc, wrap, _) = rows(css, &["", "x", ""]);
    assert_eq!(color(&mut doc, wrap), RED);
    doc.set_text_content(wrap, "plain");
    assert_eq!(color(&mut doc, wrap), BLACK, "the children were cleared");
    for class in ["x", ""] {
        row(&mut doc, wrap, "p", class);
    }
    assert_eq!(
        color(&mut doc, wrap),
        RED,
        "a p.x + p appended after the text"
    );
}

/// Swapping an element for one of the same name moves no other child's
/// position (#3591): the position hook looks at no sibling. The anchor still
/// follows the swapped-in child.
#[test]
fn a_same_name_swap_moves_no_position() {
    use rinch_dom::perf::Counter::RelativeInvalidations;
    let css = "div:has(> p:nth-child(2).x) { color: red; }";
    let (mut doc, wrap, ps) = rows(css, &["", "", "", "", ""]);
    assert_eq!(color(&mut doc, wrap), BLACK);
    let p = detached(&mut doc, "p");
    doc.set_attribute(p, "class", "x");
    doc.tree.perf.reset();
    doc.replace_node(ps[1], p);
    // The removal of the old row and the insertion of the new one, each
    // with its side effect on the row before: four. None for the row after,
    // as no `:has()` holds a `+` it could stand behind (#4002), and none for
    // the later rows, whose `:nth-child` index did not move.
    assert_eq!(doc.tree.perf.get(RelativeInvalidations), 4);
    assert_eq!(color(&mut doc, wrap), RED, "the p.x swapped in is second");

    // A swap to another name moves a type index: the later rows are looked
    // at, and `:nth-of-type` follows.
    let css = "div:has(> p:nth-of-type(2).x) { color: red; }";
    let (mut doc, wrap, ps) = rows(css, &["", "", "x"]);
    assert_eq!(color(&mut doc, wrap), BLACK);
    let span = detached(&mut doc, "span");
    doc.replace_node(ps[1], span);
    assert_eq!(color(&mut doc, wrap), RED, "p.x is now the second p");
}
