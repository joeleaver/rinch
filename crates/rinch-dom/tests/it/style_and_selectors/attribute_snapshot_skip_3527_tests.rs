//! A write of an attribute no selector can see takes no invalidation snapshot
//! (#3527), and every attribute a selector or a state bit can see still does.
//!
//! The snapshot copies every attribute of the element, so a reactive
//! `aria-label` or `d` on a styled element paid for one on every changed
//! write, though Stylo's invalidator could find nothing to restyle. The skip
//! asks the stylist whether any rule names the attribute, as Gecko does; the
//! tests here pin both halves: the write it skips, and the writes it must not.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

type Rgb = (u8, u8, u8);
const BLACK: Rgb = (0, 0, 0);
const RED: Rgb = (255, 0, 0);

/// `<div><p/></div>` under `css`, laid out once, so both are styled.
fn page(css: &str, tag: &str) -> (RinchDocument, NodeId, NodeId) {
    let mut doc = RinchDocument::new();
    doc.load_css(&format!("{tag} {{ color: black; }} {css}"));
    let body = doc.body();
    let wrap = doc.create_element("div");
    doc.append_child(body, wrap);
    let el = doc.create_element(tag);
    doc.append_child(wrap, el);
    doc.resolve_layout(800.0, 600.0);
    (doc, wrap, el)
}

fn color(doc: &mut RinchDocument, id: NodeId) -> Rgb {
    doc.resolve_layout(800.0, 600.0);
    let c = doc.tree.get(id.0).unwrap().computed_style.color.unwrap();
    let c = c.to_rgba8();
    (c.r, c.g, c.b)
}

#[test]
fn an_attribute_no_rule_names_takes_no_snapshot() {
    let (mut doc, _, p) = page("[title] { color: red; }", "p");
    doc.set_attribute(p, "aria-label", "one");
    assert!(
        !doc.has_pending_style_snapshot(p),
        "a write of `aria-label`, which no rule names, took a snapshot"
    );
    // The positive control: an attribute a rule names is snapshotted, on the
    // same styled element.
    doc.set_attribute(p, "title", "t");
    assert!(
        doc.has_pending_style_snapshot(p),
        "a write of `title`, which `[title]` names, took no snapshot"
    );
    assert_eq!(color(&mut doc, p), RED);
}

#[test]
fn class_and_id_are_always_snapshotted() {
    let (mut doc, _, p) = page("", "p");
    doc.set_attribute(p, "class", "a");
    assert!(doc.has_pending_style_snapshot(p), "class");
    doc.resolve_layout(800.0, 600.0);
    doc.set_attribute(p, "id", "a");
    assert!(doc.has_pending_style_snapshot(p), "id");
}

/// Every place a selector reads an attribute from puts it in the stylist's
/// dependencies: an ancestor's compound, a negation, a value match. Each
/// still restyles the element it reaches.
#[test]
fn an_attribute_any_selector_reads_still_restyles() {
    for (css, on_wrap) in [
        ("[data-open] p { color: red; }", true),
        ("div:not([data-closed]) p { color: red; }", true),
        ("p[data-state=\"on\" i] { color: red; }", false),
        ("p:not([data-off]) { color: red; }", false),
    ] {
        let (mut doc, wrap, p) = page(css, "p");
        let target = if on_wrap { wrap } else { p };
        let (name, value) = if css.contains("closed") {
            ("data-closed", "")
        } else if css.contains("data-off") {
            ("data-off", "")
        } else if css.contains("state") {
            ("data-state", "ON")
        } else {
            ("data-open", "")
        };
        let before = color(&mut doc, p);
        doc.set_attribute(target, name, value);
        let after = color(&mut doc, p);
        assert_ne!(before, after, "{css}: writing `{name}` changed nothing");
        doc.remove_attribute(target, name);
        assert_eq!(color(&mut doc, p), before, "{css}: removing `{name}`");
    }
}

/// An attribute that decides a state bit is snapshotted though no selector
/// names it: Stylo finds `:checked`, `:required`, `:read-only` and
/// `:placeholder-shown` changes by comparing the snapshot's state with the
/// element's.
#[test]
fn a_state_attribute_is_snapshotted_without_an_attribute_selector() {
    for (css, name, value) in [
        ("input:checked { color: red; }", "checked", ""),
        ("input:required { color: red; }", "required", ""),
        ("input:read-only { color: red; }", "readonly", ""),
        (
            "input:placeholder-shown { color: red; }",
            "placeholder",
            "p",
        ),
    ] {
        let (mut doc, _, input) = page(css, "input");
        assert_eq!(color(&mut doc, input), BLACK, "{css}");
        doc.set_attribute(input, name, value);
        assert!(doc.has_pending_style_snapshot(input), "{css}: no snapshot");
        assert_eq!(color(&mut doc, input), RED, "{css}");
    }
    // `value` hides the placeholder, and `type` decides how `value` reads.
    let (mut doc, _, input) = page("input:placeholder-shown { color: red; }", "input");
    doc.set_attribute(input, "placeholder", "p");
    assert_eq!(color(&mut doc, input), RED);
    doc.set_attribute(input, "value", "x");
    assert_eq!(color(&mut doc, input), BLACK, "value");
    doc.set_attribute(input, "value", "\n");
    assert_eq!(color(&mut doc, input), RED, "a value of only a line break");
    doc.set_attribute(input, "type", "hidden");
    assert!(doc.has_pending_style_snapshot(input), "type");
}

/// `:lang()` reads the `lang` attribute, but only Stylo's invalidation map
/// says so: no attribute selector names it, so the stylist's attribute
/// dependencies do not. A `lang` write is snapshotted all the same, so that
/// Stylo's invalidator sees every `:lang()` dependency it files. (The write
/// also restyles the element, its subtree and its later siblings by force,
/// `PSEUDO_CLASS_ATTRIBUTES`, so the colours alone would not catch the
/// snapshot going; the snapshot assertion does.)
#[test]
fn a_lang_write_is_snapshotted_and_restyles_a_lang_rule() {
    let (mut doc, _, p) = page(":lang(fr) { color: red; }", "p");
    assert_eq!(color(&mut doc, p), BLACK);
    doc.set_attribute(p, "lang", "fr");
    assert!(doc.has_pending_style_snapshot(p), "no snapshot");
    assert_eq!(color(&mut doc, p), RED);
    doc.set_attribute(p, "lang", "en");
    assert_eq!(color(&mut doc, p), BLACK);
}
