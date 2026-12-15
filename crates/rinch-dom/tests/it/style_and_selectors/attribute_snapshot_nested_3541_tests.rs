//! The snapshot skip (#3527) against the nested places a selector can read
//! an attribute from (#3541).
//!
//! `snapshot_attribute_change` takes no invalidation snapshot for an
//! attribute the stylist's attribute dependencies do not name. Stylo's
//! visitor files an attribute there from inside `:is()`, `:where()` and
//! `:not()`, at any depth and behind any combinator. Each test writes a
//! `data-*` attribute, which nothing restyles by force, so the restyle comes
//! from Stylo's invalidator alone, and that runs only on a snapshot: a skip
//! that missed one of these leaves the style stale. Each also asserts the
//! snapshot itself, and a `data-unused` write on the same element as the
//! control that the skip is live in that sheet.
//!
//! The visitor also files attributes from `:has()`, `:nth-child(… of S)` and
//! `@scope` preludes, which rinch's Stylo preferences turn on since #3551
//! (`dom_impl::set_stylo_prefs`); the last three tests write one in each,
//! where the restyle also needs the host's own half: the `:has()` anchors
//! (`relative_invalidation.rs`) and the `of S` siblings
//! (`nth_of_invalidation.rs`). An
//! `attr()` in a container query is filed too, but `@container` is off as a
//! whole (`layout.container-queries.enabled`); measured with it and
//! `style()` queries turned on, a `style(--v: attr(data-x))` condition still
//! made no `data-x` write snapshotted, so turning container queries on needs
//! its own look at the skip.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

type Rgb = (u8, u8, u8);
const BLACK: Rgb = (0, 0, 0);
const RED: Rgb = (255, 0, 0);

/// `<div class=wrap><p/><p/><p/></div>` under `css`, styled once.
fn page(css: &str) -> (RinchDocument, NodeId, [NodeId; 3]) {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!("div, p {{ color: black; }} {css}"));
    let body = doc.body();
    let wrap = doc.create_element("div");
    doc.append_child(body, wrap);
    let ps = [(); 3].map(|_| {
        let p = doc.create_element("p");
        doc.append_child(wrap, p);
        p
    });
    doc.resolve_layout(800.0, 600.0);
    (doc, wrap, ps)
}

fn color(doc: &mut RinchDocument, id: NodeId) -> Rgb {
    doc.resolve_layout(800.0, 600.0);
    let c = doc.tree.get(id.0).unwrap().computed_style.color.unwrap();
    let c = c.to_rgba8();
    (c.r, c.g, c.b)
}

/// Writes `name` on `target`, which must be snapshotted and turn `watched`
/// from `before` to `after`; then removes it, which must turn it back. A
/// `data-unused` write on `target` first must take no snapshot.
fn check(
    css: &str,
    doc: &mut RinchDocument,
    target: NodeId,
    name: &str,
    watched: NodeId,
    before: Rgb,
    after: Rgb,
) {
    assert_eq!(color(doc, watched), before, "{css}: before the write");
    doc.set_attribute(target, "data-unused", "");
    assert!(
        !doc.has_pending_style_snapshot(target),
        "{css}: `data-unused`, which no rule names, took a snapshot"
    );
    doc.set_attribute(target, name, "");
    assert!(
        doc.has_pending_style_snapshot(target),
        "{css}: a write of `{name}` took no snapshot"
    );
    assert_eq!(color(doc, watched), after, "{css}: writing `{name}`");
    doc.remove_attribute(target, name);
    assert!(
        doc.has_pending_style_snapshot(target),
        "{css}: removing `{name}` took no snapshot"
    );
    assert_eq!(color(doc, watched), before, "{css}: removing `{name}`");
}

/// `:is()`, `:where()` and `:not()`, in the subject's compound and in an
/// ancestor's.
#[test]
fn an_attribute_in_is_where_or_not_restyles() {
    for css in [
        "p:is([data-x]) { color: red; }",
        "p:where([data-x]) { color: red; }",
        "p:is(:not(:not([data-x]))) { color: red; }",
        "p:is(.never, [data-x]) { color: red; }",
    ] {
        let (mut doc, _, [p, ..]) = page(css);
        check(css, &mut doc, p, "data-x", p, BLACK, RED);
    }
    for css in [
        "div:is([data-x]) > p { color: red; }",
        "div:where([data-x]) p { color: red; }",
    ] {
        let (mut doc, wrap, [p, ..]) = page(css);
        check(css, &mut doc, wrap, "data-x", p, BLACK, RED);
    }
    let css = "div:not(:is([data-x])) p { color: red; }";
    let (mut doc, wrap, [p, ..]) = page(css);
    check(css, &mut doc, wrap, "data-x", p, RED, BLACK);
}

/// A combinator inside `:is()` or `:not()`: a write on one `<p>` restyles
/// the next.
#[test]
fn an_attribute_behind_a_combinator_inside_is_or_not_restyles_a_sibling() {
    for css in [
        "p:is([data-x] + p) { color: red; }",
        "p:where(:is([data-x]) ~ p) { color: red; }",
    ] {
        let (mut doc, _, [first, second, _]) = page(css);
        check(css, &mut doc, first, "data-x", second, BLACK, RED);
    }
    let css = "p:not([data-x] + p) { color: red; }";
    let (mut doc, _, [first, second, _]) = page(css);
    check(css, &mut doc, first, "data-x", second, RED, BLACK);
}

/// `:has()` (#3551): a write on a descendant or a later sibling restyles the
/// anchor above or before it, in the subject and outside it.
#[test]
fn an_attribute_inside_has_restyles_the_anchor() {
    for css in [
        "div:has([data-x]) { color: red; }",
        "div:has(> p[data-x]) { color: red; }",
        "div:has(p:is(.never, [data-x])) { color: red; }",
    ] {
        let (mut doc, wrap, [_, p, _]) = page(css);
        check(css, &mut doc, p, "data-x", wrap, BLACK, RED);
    }
    // Not the subject: the anchor's descendants follow.
    let css = "div:has(p[data-x]) > p { color: red; }";
    let (mut doc, _, [first, _, last]) = page(css);
    check(css, &mut doc, last, "data-x", first, BLACK, RED);
    // A later sibling: the anchor is before the changed element.
    let css = "p:has(+ p[data-x]) { color: red; }";
    let (mut doc, _, [first, second, _]) = page(css);
    check(css, &mut doc, second, "data-x", first, BLACK, RED);
    let css = "p:has(~ p[data-x]) { color: red; }";
    let (mut doc, _, [first, _, last]) = page(css);
    check(css, &mut doc, last, "data-x", first, BLACK, RED);
    let css = "div:not(:has([data-x])) { color: red; }";
    let (mut doc, wrap, [p, ..]) = page(css);
    check(css, &mut doc, p, "data-x", wrap, RED, BLACK);
}

/// `:nth-child(… of S)` and `:nth-last-child(… of S)` (#3551): a write on
/// one `<p>` moves the `of S` index of a sibling after it (or, counting from
/// the end, before it), which no dependency names.
#[test]
fn an_attribute_inside_nth_of_restyles_the_siblings_it_counts() {
    let css = "p:nth-child(2 of [data-x]) { color: red; }";
    let (mut doc, _, [first, _, last]) = page(css);
    doc.set_attribute(last, "data-x", "");
    check(css, &mut doc, first, "data-x", last, BLACK, RED);
    let css = "p:nth-last-child(2 of [data-x]) { color: red; }";
    let (mut doc, _, [first, _, last]) = page(css);
    doc.set_attribute(first, "data-x", "");
    check(css, &mut doc, last, "data-x", first, BLACK, RED);
    // In an ancestor's compound: the counted sibling's subtree follows.
    let css = "div:nth-child(odd of [data-x]) > p { color: red; }";
    let (mut doc, wrap, [p, ..]) = page(css);
    let body = doc.body();
    let before = doc.create_element("div");
    doc.insert_before(body, before, wrap);
    doc.set_attribute(wrap, "data-x", "");
    check(css, &mut doc, before, "data-x", p, RED, BLACK);
}

/// `@scope` (#3551): a write on a scope root brings its subtree into scope,
/// and one on a scope limit takes what is under it out.
#[test]
fn an_attribute_in_a_scope_prelude_restyles_the_scoped_elements() {
    let css = "@scope ([data-x]) { p { color: red; } }";
    let (mut doc, wrap, [p, ..]) = page(css);
    check(css, &mut doc, wrap, "data-x", p, BLACK, RED);
    let css = "@scope (body) to ([data-x]) { p { color: red; } }";
    let (mut doc, wrap, [p, ..]) = page(css);
    check(css, &mut doc, wrap, "data-x", p, RED, BLACK);
    let css = "@scope (div) { :scope:is([data-x]) > p { color: red; } }";
    let (mut doc, wrap, [p, ..]) = page(css);
    check(css, &mut doc, wrap, "data-x", p, BLACK, RED);
}

/// `querySelectorAll` parses the three forms too (#3551), with the stylesheet
/// parser's preferences: a selector using one used to answer nothing.
#[test]
fn query_selector_all_answers_the_three_forms() {
    let (mut doc, wrap, [first, second, last]) = page("p { color: black; }");
    doc.set_attribute(second, "data-x", "");
    doc.set_attribute(last, "data-x", "");
    assert_eq!(doc.query_selector_all("div:has(> [data-x])"), vec![wrap]);
    assert_eq!(
        doc.query_selector_all("p:has(+ [data-x])"),
        vec![first, second]
    );
    assert_eq!(
        doc.query_selector_all("p:nth-child(2 of [data-x])"),
        vec![last]
    );
    assert_eq!(
        doc.query_selector_all("p:nth-last-child(1 of :not([data-x]))"),
        vec![first]
    );
}
