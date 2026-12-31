//! `:has()` after the tree is edited (#4002, #4005): one case per way an edit left
//! an anchor with a style it had lost, or without one it had gained. Each
//! ends with the color of `#x` checked against a document built fresh from
//! the same end state.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const RED: (u8, u8, u8) = (255, 0, 0);
const BLACK: (u8, u8, u8) = (0, 0, 0);

fn color(doc: &mut RinchDocument) -> (u8, u8, u8) {
    doc.resolve_layout(800.0, 600.0);
    let x = by_id(doc, "x");
    let c = doc.tree.get(x.0).unwrap().computed_style.color.unwrap();
    let c = c.to_rgba8();
    (c.r, c.g, c.b)
}

fn by_id(doc: &RinchDocument, id: &str) -> NodeId {
    doc.query_selector(&format!("#{id}")).expect(id)
}

fn doc(rules: &str, html: &str) -> RinchDocument {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!("div, p, i {{ color: black }} {rules}"));
    let body = doc.body();
    doc.set_inner_html(body, html);
    doc.resolve_layout(800.0, 600.0);
    doc
}

/// `rules` over `html`; `edits` in one frame lead to `end`, where
/// `#x` has the color `want`.
fn check(rules: &str, html: &str, edits: fn(&mut RinchDocument), end: &str, want: (u8, u8, u8)) {
    let mut edited = doc(rules, html);
    let before = color(&mut edited);
    assert_ne!(before, want, "{rules} over {html}: the edits change it");
    edits(&mut edited);
    assert_eq!(color(&mut doc(rules, end)), want, "{rules}: fresh");
    assert_eq!(color(&mut edited), want, "{rules}: edited");
}

fn remove(doc: &mut RinchDocument, id: &str) {
    let n = by_id(doc, id);
    doc.remove_node(n);
}

fn element(doc: &mut RinchDocument, class: &str) -> NodeId {
    let e = doc.create_element("p");
    doc.set_attribute(e, "class", class);
    e
}

/// Two siblings become neighbours when the one between them leaves, and the
/// `:has()` behind a `+` goes on past the second: along its siblings, below
/// it, or to its position.
#[test]
fn neighbours_by_a_removal() {
    for (rule, end) in [
        (
            ".a:has(+ .b ~ .c) { color: red }",
            r#"<p class="a" id="x"></p><div class="b"><i class="c"></i></div><p class="c"></p>"#,
        ),
        (
            ".a:has(+ .b .c) { color: red }",
            r#"<p class="a" id="x"></p><div class="b"><i class="c"></i></div><p class="c"></p>"#,
        ),
        (
            ".a:has(+ :last-child) { color: red }",
            r#"<p class="a" id="x"></p><div class="b"></div>"#,
        ),
    ] {
        let start = end.replacen("</p>", r#"</p><p id="gone"></p>"#, 1);
        check(rule, &start, |d| remove(d, "gone"), end, RED);
    }
}

/// Both elements between two siblings leave in one frame. The search had
/// stopped at the first, so the second carried no trace of it.
#[test]
fn neighbours_by_two_removals_in_a_frame() {
    check(
        ".a:has(+ .b) { color: red }",
        r#"<p class="a" id="x"></p><p id="one"></p><p id="two"></p><p class="b"></p>"#,
        |d| {
            remove(d, "one");
            remove(d, "two");
        },
        r#"<p class="a" id="x"></p><p class="b"></p>"#,
        RED,
    );
}

/// The anchor itself moves among its siblings, which keeps its style (#914),
/// to where its `:has()` matches. Where it was, nothing matched, so no flag
/// on the parent says a sibling selector reads the list.
#[test]
fn an_anchor_moved_within_its_parent() {
    for rule in [
        ".a:has(~ .b) { color: red }",
        ".a:has(+ .b .c) { color: red }",
    ] {
        check(
            rule,
            r#"<div class="b" id="b"><i class="c"></i></div><p class="a" id="x"></p>"#,
            |d| {
                let (body, b, x) = (d.body(), by_id(d, "b"), by_id(d, "x"));
                d.insert_before(body, x, b);
            },
            r#"<p class="a" id="x"></p><div class="b"><i class="c"></i></div>"#,
            RED,
        );
    }
}

/// Two `:has()` on one element: the second used to be ruled out by a filter,
/// without the search that leaves the way back to the anchor.
#[test]
fn a_second_has_on_the_same_element() {
    check(
        ".a:has(.b) { margin: 1px } .a:has(.c) { color: red }",
        r#"<div class="a" id="x"><i class="b"></i><div id="in"></div></div>"#,
        |d| {
            let (at, c) = (by_id(d, "in"), element(d, "c"));
            d.append_child(at, c);
        },
        r#"<div class="a" id="x"><i class="b"></i><div id="in"><p class="c"></p></div></div>"#,
        RED,
    );
}

/// An element arrives with a child and loses it in the same frame, before
/// anything matched `:empty` against it.
#[test]
fn an_element_emptied_in_the_frame_it_arrived() {
    check(
        ".a:has(+ :empty) { color: red }",
        r#"<p class="a" id="x"></p>"#,
        |d| {
            let (body, e, c) = (d.body(), element(d, ""), element(d, ""));
            d.append_child(e, c);
            d.append_child(body, e);
            d.remove_child(e, c);
        },
        r#"<p class="a" id="x"></p><p></p>"#,
        RED,
    );
}

/// An element is put into one that itself arrived after the anchor: the
/// search below the anchor's siblings goes through it.
#[test]
fn an_element_put_into_a_new_sibling() {
    for rule in [
        ".a:has(+ .b .c) { color: red }",
        ".a:has(~ .b > .c) { color: red }",
    ] {
        check(
            rule,
            r#"<p class="a" id="x"></p>"#,
            |d| {
                let (body, b) = (d.body(), element(d, "b"));
                d.append_child(body, b);
                d.resolve_layout(800.0, 600.0);
                let c = element(d, "c");
                d.append_child(b, c);
            },
            r#"<p class="a" id="x"></p><div class="b"><p class="c"></p></div>"#,
            RED,
        );
    }
}

/// A subtree whose top matches the same compound as an element in it: the
/// one in it completes the anchor before the top.
#[test]
fn a_subtree_whose_top_matches_what_is_inside() {
    for rule in [
        ".a:has(+ .b .c) { color: red }",
        ".a:has(~ .b .c) { color: red }",
    ] {
        check(
            rule,
            r#"<p class="a" id="x"></p>"#,
            |d| {
                let (body, b, c) = (d.body(), element(d, "b c"), element(d, "c"));
                d.append_child(b, c);
                d.append_child(body, b);
            },
            r#"<p class="a" id="x"></p><div class="b c"><p class="c"></p></div>"#,
            RED,
        );
    }
}

/// The same with the top a `.b` too, around an element that needs one above
/// it: only the one inside completes the anchor.
#[test]
fn a_subtree_whose_top_is_all_of_what_is_inside() {
    for rule in [
        ".a:has(.b .c) { color: red }",
        ".a:has(.b > .c) { color: red }",
    ] {
        check(
            rule,
            r#"<div class="a" id="x"><div class="b"></div></div>"#,
            |d| {
                let (x, top, inner) = (by_id(d, "x"), element(d, "b c"), element(d, "b c"));
                d.append_child(top, inner);
                d.append_child(x, top);
            },
            r#"<div class="a" id="x"><div class="b"></div><div class="b c"><div class="b c"></div></div></div>"#,
            RED,
        );
    }
}

/// The same with an argument of one compound that the top matches only in
/// part, for a subtree that arrives and for one that leaves.
#[test]
fn a_subtree_whose_top_matches_a_part() {
    for (rule, outer, inner) in [
        (".a:has(.b:empty) { color: red }", "b", "b"),
        (".a:has(.b.c) { color: red }", "c", "b c"),
        (".a:has(p:not(.c)) { color: red }", "c", "b"),
    ] {
        let grow = |d: &mut RinchDocument| {
            let (x, top, below) = (by_id(d, "x"), element(d, outer), element(d, inner));
            d.append_child(top, below);
            d.append_child(x, top);
            top
        };
        // Beside another element: Stylo judges the top of an only child by
        // nothing, and restyles the anchor.
        let anchor = r#"<div class="a" id="x"><i></i></div>"#;
        let mut edited = doc(rule, anchor);
        assert_eq!(color(&mut edited), BLACK, "{rule}: before");
        let top = grow(&mut edited);
        assert_eq!(color(&mut edited), RED, "{rule}: inserted");
        edited.remove_node(top);
        assert_eq!(color(&mut edited), BLACK, "{rule}: removed");
    }
}

/// A class changes and the tree is edited in one frame: the change is run
/// where the element was, not where the edit left it.
#[test]
fn a_class_change_then_an_edit() {
    check(
        ".a:has(+ .b) { color: red }",
        r#"<p class="a" id="x"></p><p class="b" id="b"></p>"#,
        |d| {
            let (body, b, e) = (d.body(), by_id(d, "b"), element(d, ""));
            d.set_attribute(b, "class", "");
            d.insert_before(body, e, b);
        },
        r#"<p class="a" id="x"></p><p></p><p></p>"#,
        BLACK,
    );
    // Taken off and put back around the edit: the element's snapshot, from
    // the start of the frame, reads as no change.
    check(
        ".a:has(+ .b) { color: red }",
        r#"<p class="a" id="x"></p><p id="gone"></p><p class="b" id="b"></p>"#,
        |d| {
            let b = by_id(d, "b");
            d.set_attribute(b, "class", "");
            remove(d, "gone");
            d.set_attribute(b, "class", "b");
        },
        r#"<p class="a" id="x"></p><p class="b"></p>"#,
        RED,
    );
}

/// What the rule styles is under a `display: none` element below the anchor.
#[test]
fn a_hidden_descendant_of_the_anchor() {
    check(
        "body:has(> .a:last-child) .b { color: red }",
        r#"<div style="display:none"><p class="b" id="x"></p></div><p class="a"></p>"#,
        |d| {
            let (body, e) = (d.body(), element(d, ""));
            d.append_child(body, e);
        },
        r#"<div style="display:none"><p class="b" id="x"></p></div><p class="a"></p><p></p>"#,
        BLACK,
    );
}

/// No `:has()`, the same fault: a row moved last in its list in the frame it
/// arrived, under a selector that counts from the end. The sweep over the
/// list stopped at a row the arrival had already swept, before the moved one.
#[test]
fn a_row_moved_last_in_the_frame_it_arrived() {
    let mut d = doc(
        ".b:nth-last-child(2) { color: red }",
        "<p></p><p id=\"last\"></p>",
    );
    let (body, last, x) = (d.body(), by_id(&d, "last"), element(&mut d, "b"));
    d.set_attribute(x, "id", "x");
    d.insert_before(body, x, last);
    d.append_child(body, x);
    assert_eq!(color(&mut d), BLACK, "it is the last child");
}

/// An element arrives deep in a later sibling, and an ancestor of it there has
/// a sibling before it that no search went to as a sibling, having come in a
/// frame before. The way back to the anchor goes on above the two.
#[test]
fn an_element_put_behind_a_sibling_no_search_visited() {
    check(
        ".a:has(~ .b .c) { color: red }",
        r#"<p class="a" id="x"></p><div class="b" id="b"><div id="in"></div></div>"#,
        |d| {
            let (first, b, to) = (element(d, ""), by_id(d, "b"), by_id(d, "in"));
            d.insert_before(b, first, to);
            assert_eq!(color(d), BLACK);
            let c = element(d, "c");
            d.append_child(to, c);
        },
        r#"<p class="a" id="x"></p><div class="b"><p></p><div><p class="c"></p></div></div>"#,
        RED,
    );
}

/// `#x` gets the class a rule is filed under while the rest of the rule does
/// not match, so it is not restyled. In a later frame an edit completes the
/// rule: the document has to know that it was tried.
#[test]
fn a_rule_first_tried_by_a_class_change() {
    fn becomes_c(d: &mut RinchDocument) {
        let x = by_id(d, "x");
        d.set_attribute(x, "class", "b c");
        assert_eq!(color(d), BLACK);
    }
    for rule in [".a:has(+ .b) + .c", ".a + .c", ".a ~ .c"] {
        check(
            &format!("{rule} {{ color: red }}"),
            r#"<p id="x"></p>"#,
            |d| {
                becomes_c(d);
                let (a, x) = (element(d, "a"), by_id(d, "x"));
                let body = d.body();
                d.insert_before(body, a, x);
            },
            r#"<p class="a"></p><p class="b c" id="x"></p>"#,
            RED,
        );
    }
    check(
        ".c:not(:empty) { color: red }",
        r#"<p id="x"></p>"#,
        |d| {
            becomes_c(d);
            let (i, x) = (element(d, ""), by_id(d, "x"));
            d.append_child(x, i);
        },
        r#"<div class="b c" id="x"><p></p></div>"#,
        RED,
    );
}

/// The same for the rest of a rule behind a `:has()`: matching stopped at the
/// `:has()` while it did not match, before it came to the `+`.
#[test]
fn the_rest_of_a_rule_first_tried_when_its_has_matches() {
    for rule in [".a + .b:has(.c)", ".a ~ .b:has(.c)"] {
        check(
            &format!("{rule} {{ color: red }}"),
            r#"<div class="b" id="x"></div>"#,
            |d| {
                let (c, x) = (element(d, "c"), by_id(d, "x"));
                d.append_child(x, c);
                assert_eq!(color(d), BLACK);
                let (a, body) = (element(d, "a"), d.body());
                d.insert_before(body, a, x);
            },
            r#"<p class="a"></p><div class="b" id="x"><p class="c"></p></div>"#,
            RED,
        );
    }
}

/// The search stopped at the anchor's first child, a match, and the next one
/// matches too. Both leave, in one frame or in two.
#[test]
fn the_first_child_leaves_then_the_next() {
    let edits: [fn(&mut RinchDocument); 2] = [
        |d| {
            remove(d, "one");
            remove(d, "two");
        },
        |d| {
            remove(d, "one");
            assert_eq!(color(d), RED);
            remove(d, "two");
        },
    ];
    for rule in [".a:has(:not(.b + .c))", ".a:has(.b)", ".a:has(> .b)"] {
        for edits in edits {
            check(
                &format!("{rule} {{ color: red }}"),
                r#"<div class="a" id="x"><p class="b" id="one"></p><p class="b" id="two"></p></div>"#,
                edits,
                r#"<div class="a" id="x"></div>"#,
                BLACK,
            );
        }
    }
}

/// The class the anchor's selector needs is off while the child leaves, and
/// back before the frame ends: on the anchor, above it, or before it.
#[test]
fn a_class_off_the_anchor_during_an_edit() {
    for (rule, html) in [
        (
            ".r:has(.b)",
            r#"<div class="r" id="r"><p class="b" id="gone"></p></div>"#,
        ),
        (
            ".r .a:has(.b)",
            r#"<div class="r" id="r"><div class="a" id="x"><p class="b" id="gone"></p></div></div>"#,
        ),
        (
            ".r + .a:has(.b)",
            r#"<p class="r" id="r"></p><div class="a" id="x"><p class="b" id="gone"></p></div>"#,
        ),
        (
            ".r:has(.b) + .c",
            r#"<div class="r" id="r"><p class="b" id="gone"></p></div><p class="c" id="x"></p>"#,
        ),
    ] {
        // The first rule styles the anchor itself: `#x` inherits from it.
        let html = if html.contains(r#"id="x""#) {
            html.to_string()
        } else {
            html.replace("</div>", r#"<span id="x"></span></div>"#)
        };
        check(
            &format!("{rule} {{ color: red }}"),
            &html,
            |d| {
                let r = by_id(d, "r");
                d.set_attribute(r, "class", "");
                remove(d, "gone");
                d.set_attribute(r, "class", "r");
            },
            &html.replace(r#"<p class="b" id="gone"></p>"#, ""),
            BLACK,
        );
    }
}

/// Every row of a list loses its class, a child, and gets the class back, in
/// one frame: each element is looked at once, though every row's later
/// siblings can hold anchors it decides on.
#[test]
fn a_class_off_every_row_during_its_edit_is_linear() {
    fn looked_at(rows: usize, backwards: bool) -> u64 {
        let row = r#"<div class="row"><p class="z"></p></div>"#;
        let mut d = doc(
            ".row:has(.z) { color: red } .q + .row { color: red }",
            &format!(r#"{}<i id="x"></i>"#, row.repeat(rows)),
        );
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
        }
        d.resolve_layout(800.0, 600.0);
        for &row in &list {
            let c = d.tree.get(row.0).unwrap().computed_style.color.unwrap();
            assert_eq!(c.to_rgba8().r, 0, "no row has a child");
        }
        d.tree
            .perf
            .get(rinch_dom::perf::Counter::RelativeInvalidations)
    }
    for backwards in [false, true] {
        let (one, two) = (looked_at(40, backwards), looked_at(80, backwards));
        assert!(one >= 40, "the rows were looked at: {one}");
        assert!(two <= 2 * one + 10, "{one} for 40 rows, {two} for 80");
    }
}

/// A selector nested in the `:has()` reads an element above the anchor, or
/// before one: no search visits it, and its change decides all the same.
#[test]
fn a_change_above_the_anchor() {
    let inside = r#"<div class="a" id="x"><p class="c"></p></div>"#;
    let above = format!(r#"<div class="b" id="b" title="t">{inside}</div>"#);
    let before = format!(r#"<p class="b" id="b" title="t"></p><div class="d">{inside}</div>"#);
    for (rule, html) in [
        (".a:has(:is(.b .c))", &above),
        (".a:has(:is(#b .c))", &above),
        (".a:has(:is([title] .c))", &above),
        (".a:has(:is(.b > .a > .c))", &above),
        (".a:has(:is(:is(.b, .q) .c))", &above),
        (".a:has(:is(.b + .d .c))", &before),
        (".a:has(:is(.b ~ .d .c))", &before),
    ] {
        let gone = html.replace(r#"class="b" id="b" title="t""#, "");
        // Alone in its frame, and before an edit in the same one.
        let edits: [fn(&mut RinchDocument); 2] = [
            |d| {
                let b = by_id(d, "b");
                for name in ["class", "id", "title"] {
                    d.remove_attribute(b, name);
                }
            },
            |d| {
                let b = by_id(d, "b");
                for name in ["class", "id", "title"] {
                    d.remove_attribute(b, name);
                }
                let (body, e) = (d.body(), element(d, ""));
                d.append_child(body, e);
            },
        ];
        for (edits, more) in edits.into_iter().zip(["", "<p></p>"]) {
            check(
                &format!("{rule} {{ color: red }}"),
                html,
                edits,
                &format!("{gone}{more}"),
                BLACK,
            );
        }
        // And back on: the negation loses what the rule gains.
        let not = rule.replacen(":is(", ".c:not(", 1);
        check(
            &format!("{not} {{ color: red }}"),
            html,
            edits[0],
            &gone,
            RED,
        );
    }
}
