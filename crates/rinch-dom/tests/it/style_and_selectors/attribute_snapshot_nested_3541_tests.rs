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
//! `@scope` preludes, but rinch's Stylo preferences keep all three from
//! parsing (`dom_impl::set_stylo_prefs`), so no rule of theirs reaches the
//! skip. The last test pins that, and fails the day one of them is turned
//! on (`:has()` is #680): that change adds its restyle test here. An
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

/// `:has()`, `:nth-child(… of S)`, `:nth-last-child(… of S)` and `@scope`
/// do not parse in rinch, so a rule using one matches nothing,
/// even in a document built with the attribute in place, and a write of the
/// attribute it names is rightly skipped. When one of them is turned on,
/// this fails: replace its line with a restyle test like the ones above (a
/// write on a descendant restyling the `:has()` anchor; on a sibling, the
/// `of S` index; on a scope root or limit, the scoped element), which the
/// skip then has to pass.
///
/// Each line says whether its rule would match the document below (the
/// parse check) and on which element a `data-x` write would be snapshotted
/// (`Some(true)` the `<div>`, `Some(false)` the `<p>`). `:lang()` inside
/// `:has()` names no attribute the stylist files, so it is checked for
/// parsing only.
#[test]
fn the_nested_forms_rinch_does_not_parse_match_nothing() {
    for (css, would_match, write_on) in [
        ("div:has([data-x]) { color: red; }", true, Some(false)),
        ("div:has(> p:lang(fr)) { color: red; }", true, None),
        (
            "p:nth-child(1 of [data-x]) { color: red; }",
            true,
            Some(false),
        ),
        (
            "p:nth-last-child(1 of [data-x]) { color: red; }",
            true,
            Some(false),
        ),
        ("@scope ([data-x]) { p { color: red; } }", true, Some(true)),
        (
            "@scope (body) to ([data-x]) { div { color: red; } }",
            true,
            Some(false),
        ),
    ] {
        if would_match {
            // Built with every attribute already in place.
            let mut doc = RinchDocument::new();
            doc.load_css(&format!("div, p {{ color: black; }} {css}"));
            let body = doc.body();
            let wrap = doc.create_element("div");
            doc.append_child(body, wrap);
            let p = doc.create_element("p");
            doc.set_attribute(p, "data-x", "");
            doc.set_attribute(p, "lang", "fr");
            doc.append_child(wrap, p);
            assert_eq!(color(&mut doc, wrap), BLACK, "{css} parsed (the <div>)");
            assert_eq!(color(&mut doc, p), BLACK, "{css} parsed (the <p>)");
        }
        if let Some(on_wrap) = write_on {
            let (mut doc, wrap, [p, ..]) = page(css);
            let target = if on_wrap { wrap } else { p };
            doc.set_attribute(target, "data-x", "");
            assert!(
                !doc.has_pending_style_snapshot(target),
                "{css}: a rule that does not parse made `data-x` snapshotted"
            );
        }
    }
}
