//! HTML `disabled` disables only an element HTML lets be disabled (#3874).
//!
//! Measured in Chrome 159 and Firefox 162 with a real mouse: a `<div disabled
//! tabindex=0>`, a `<span disabled tabindex=0>`, an `<a href disabled>` and an
//! `<x-el disabled tabindex=0>` each run their own `onclick` and the card's
//! above, take focus from the press and from Tab, and match no `:disabled`;
//! Chrome's accessibility tree marks none of them disabled. rinch's own
//! `data-disabled` is not HTML's attribute and still disables any element.

use rinch_core::dom::{DomContent, DomTree};
use rinch_dom::RinchDocument;

/// An element of `tag` under `<body>`, with `attr` set to `""` and a
/// `tabindex`; returns it and the span inside it.
fn element(doc: &mut RinchDocument, tag: &str, attr: &str) -> (u64, u64) {
    let el = doc.create_element(tag);
    doc.set_attribute(el, attr, "");
    doc.set_attribute(el, "tabindex", "0");
    let span = doc.create_element("span");
    doc.append_child(el, span);
    let body = doc.body();
    doc.append_child(body, el);
    (el.0, span.0)
}

#[test]
fn disabled_off_a_form_control_disables_nothing() {
    let mut doc = RinchDocument::new();
    for tag in ["div", "span", "a", "li", "x-el", "legend", "label"] {
        let (el, span) = element(&mut doc, tag, "disabled");
        let node = doc.tree.get(el).unwrap();
        assert!(
            !rinch_dom::node_is_disabled(node),
            "<{tag} disabled> is not disabled, as in Chrome"
        );
        assert!(
            !rinch_dom::node_is_disabled_in_tree(&doc.tree, el),
            "<{tag}>"
        );
        assert!(
            !rinch_dom::click_is_kept_from(&doc.tree, span, el),
            "<{tag}>"
        );
    }
}

/// The other half: on each element HTML lets be disabled the attribute
/// disables it, so the gate above is the tag and not the attribute.
#[test]
fn disabled_on_a_form_control_disables_it() {
    let mut doc = RinchDocument::new();
    for tag in [
        "button", "input", "select", "textarea", "optgroup", "option", "fieldset",
    ] {
        let (el, _) = element(&mut doc, tag, "disabled");
        assert!(
            rinch_dom::node_is_disabled(doc.tree.get(el).unwrap()),
            "<{tag} disabled> is disabled"
        );
    }
}

/// rinch's own `data-disabled` is not HTML's, and disables any element.
#[test]
fn data_disabled_still_disables_any_element() {
    let mut doc = RinchDocument::new();
    let (el, _) = element(&mut doc, "div", "data-disabled");
    assert!(rinch_dom::node_is_disabled(doc.tree.get(el).unwrap()));
}
