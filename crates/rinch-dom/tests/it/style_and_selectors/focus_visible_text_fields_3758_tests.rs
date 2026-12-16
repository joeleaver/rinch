//! #3758: a focused text field, `<select>` or editable element matches
//! `:focus-visible` however the focus came, as in Chrome (Blink's
//! `MayTriggerVirtualKeyboard`). These focus with `update_focus` alone, the
//! pointer's path, which sets no ring flag. The cases are Chrome 159's
//! answers, measured with trusted clicks (`rinch_dom::node::rings_on_any_focus`).

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

/// The theme's form (a bare rule) and a tag-keyed one, which Stylo files in
/// different invalidation buckets.
const SHEETS: &[&str] = &[
    ":focus-visible { outline-width: 3px; outline-style: solid; }",
    "input:focus-visible, textarea:focus-visible, select:focus-visible, \
     div:focus-visible, span:focus-visible, button:focus-visible \
     { outline-width: 3px; outline-style: solid; }",
];

/// An element to focus: its tag, its attributes, and the `contenteditable`
/// value of a host `<div>` around it, if any.
type Case = (
    &'static str,
    Vec<(&'static str, &'static str)>,
    Option<&'static str>,
);

fn element(doc: &mut RinchDocument, parent: NodeId, tag: &str, attrs: &[(&str, &str)]) -> NodeId {
    let id = doc.create_element(tag);
    for &(name, value) in attrs {
        doc.set_attribute(id, name, value);
    }
    doc.append_child(parent, id);
    id
}

fn ringed(doc: &mut RinchDocument, id: NodeId) -> bool {
    doc.resolve_layout(800.0, 600.0);
    doc.tree.get(id.0).unwrap().computed_style.outline_width == 3.0
}

/// A pointer focus on each element: ringed exactly where Chrome rings it.
#[test]
fn a_pointer_focus_rings_text_fields_and_editable_content_only() {
    let input = |ty: &'static str| -> Case { ("input", vec![("type", ty)], None) };
    let mut cases: Vec<Case> = Vec::new();
    for ty in [
        "text",
        "search",
        "email",
        "password",
        "number",
        "tel",
        "url",
        "date",
        "time",
        "datetime-local",
        "month",
        "week",
        "bogus",
        "TEXT",
    ] {
        cases.push(input(ty));
    }
    cases.push(("input", vec![], None));
    cases.push(("input", vec![("readonly", "")], None));
    cases.push(("input", vec![("type", "number"), ("readonly", "")], None));
    cases.push(("textarea", vec![], None));
    cases.push(("textarea", vec![("readonly", "")], None));
    cases.push(("select", vec![], None));
    cases.push(("select", vec![("multiple", "")], None));
    for value in ["", "true", "TRUE", "plaintext-only"] {
        cases.push(("div", vec![("contenteditable", value)], None));
    }
    // Inside an editing host: the host's value decides.
    cases.push(("span", vec![("tabindex", "0")], Some("true")));
    cases.push(("span", vec![("tabindex", "0")], Some("plaintext-only")));
    let mut expected: Vec<bool> = vec![true; cases.len()];

    let mut unringed: Vec<Case> = Vec::new();
    for ty in [
        "range", "checkbox", "radio", "button", "submit", "reset", "image", "color", "file",
    ] {
        unringed.push(input(ty));
    }
    unringed.push(("button", vec![], None));
    unringed.push(("div", vec![("tabindex", "0")], None));
    unringed.push((
        "div",
        vec![("tabindex", "0"), ("contenteditable", "false")],
        None,
    ));
    unringed.push((
        "div",
        vec![("tabindex", "0"), ("contenteditable", "bogus")],
        None,
    ));
    // Form controls inside an editing host answer for themselves.
    unringed.push(("button", vec![], Some("true")));
    unringed.push(("input", vec![("type", "checkbox")], Some("true")));
    // A `contenteditable="false"` island, and a non-editable host.
    unringed.push(("span", vec![("tabindex", "0")], Some("false")));
    expected.extend(std::iter::repeat_n(false, unringed.len()));
    cases.extend(unringed);

    for sheet in SHEETS {
        for ((tag, attrs, host), &want) in cases.iter().zip(&expected) {
            let mut doc = RinchDocument::new();
            doc.load_css(sheet);
            let body = doc.body();
            let parent = match host {
                Some(value) => element(&mut doc, body, "div", &[("contenteditable", value)]),
                None => body,
            };
            let id = element(&mut doc, parent, tag, attrs);
            assert!(!ringed(&mut doc, id), "unfocused {tag} {attrs:?}");
            doc.update_focus(Some(id.0));
            assert_eq!(
                ringed(&mut doc, id),
                want,
                "pointer focus on {tag} {attrs:?} in host {host:?} ({sheet})"
            );
            doc.update_focus(None);
            assert!(!ringed(&mut doc, id), "blurred {tag} {attrs:?}");
        }
    }
}

/// Blink evaluates the term live: a focused field whose `type` becomes
/// `checkbox` stops matching (measured in Chrome 159), and matches again as
/// a text field.
#[test]
fn a_type_change_on_the_focused_field_moves_the_ring() {
    for sheet in SHEETS {
        let mut doc = RinchDocument::new();
        doc.load_css(sheet);
        let body = doc.body();
        let id = element(&mut doc, body, "input", &[("type", "text")]);
        doc.update_focus(Some(id.0));
        assert!(ringed(&mut doc, id), "text field ({sheet})");
        doc.set_attribute(id, "type", "checkbox");
        assert!(!ringed(&mut doc, id), "now a checkbox ({sheet})");
        doc.set_attribute(id, "type", "search");
        assert!(ringed(&mut doc, id), "a text field again ({sheet})");
    }
}

/// A `contenteditable` write on the focused element or on an ancestor
/// changes whether it is editable with none of its own attributes moving
/// in the ancestor's case.
#[test]
fn a_contenteditable_change_moves_the_focused_elements_ring() {
    for sheet in SHEETS {
        let mut doc = RinchDocument::new();
        doc.load_css(sheet);
        let body = doc.body();
        let host = element(&mut doc, body, "div", &[("contenteditable", "true")]);
        let span = element(&mut doc, host, "span", &[("tabindex", "0")]);
        doc.update_focus(Some(span.0));
        assert!(ringed(&mut doc, span), "inside an editing host ({sheet})");
        doc.set_attribute(host, "contenteditable", "false");
        assert!(!ringed(&mut doc, span), "the host turned off ({sheet})");
        doc.set_attribute(host, "contenteditable", "");
        assert!(ringed(&mut doc, span), "the host back on ({sheet})");
        doc.remove_attribute(host, "contenteditable");
        assert!(
            !ringed(&mut doc, span),
            "the host's attribute gone ({sheet})"
        );
        doc.set_attribute(host, "contenteditable", "true");
        assert!(ringed(&mut doc, span), "the host editable again ({sheet})");
        doc.set_attribute(span, "contenteditable", "false");
        assert!(!ringed(&mut doc, span), "an island of its own ({sheet})");
        doc.remove_attribute(span, "contenteditable");
        assert!(ringed(&mut doc, span), "the island gone ({sheet})");
    }
}

/// The runtime's ring flag still rings what the term does not, and a blur
/// drops both.
#[test]
fn the_ring_flag_still_rings_other_elements() {
    let mut doc = RinchDocument::new();
    doc.load_css(SHEETS[0]);
    let body = doc.body();
    let button = element(&mut doc, body, "button", &[]);
    doc.update_focus(Some(button.0));
    assert!(!ringed(&mut doc, button), "a clicked button");
    doc.set_focus_visible(button.0, true);
    assert!(ringed(&mut doc, button), "a Tab-focused button");
    doc.update_focus(None);
    assert!(!ringed(&mut doc, button), "blurred");
}
