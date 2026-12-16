//! #3768: whether a focused element is editable for `:focus-visible` is its
//! computed `-webkit-user-modify`, as in Chrome (Blink's
//! `MayTriggerVirtualKeyboard` reads `IsEditable`, which reads the style).
//! `contenteditable` reaches it through the UA sheet. These focus with
//! `update_focus` alone, the pointer's path, which sets no ring flag.
//!
//! Measured in Chrome 159 on Linux with trusted clicks (Playwright), the
//! answer of `el.matches(':focus-visible')`:
//!
//! - A `tabindex` div styled `read-write`, `READ-WRITE` or
//!   `read-write-plaintext-only` matches; `write-only` does not parse.
//! - A `tabindex` span inside a div styled `read-write` matches (inherited).
//! - A `contenteditable` styled `read-only` does not match, inline or by an
//!   author `[contenteditable]` rule, and a span styled `read-only` inside
//!   one does not. A `contenteditable="false"` styled `read-write` matches.
//! - A class adding or removing `read-write` on the focused element, or on
//!   its parent, moves the match with no focus move.
//! - `#c:focus-visible { -webkit-user-modify: read-write }` on a clicked
//!   `tabindex` div leaves it unringed and `read-only`.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

const RING: &str = "*:focus-visible { outline-width: 3px; outline-style: solid; } \
                    .um { -webkit-user-modify: read-write; }";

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

/// An element to focus: its attributes, and its parent's, if it has one.
type Case = (
    &'static [(&'static str, &'static str)],
    Option<&'static [(&'static str, &'static str)]>,
    bool,
);

#[test]
fn a_pointer_focus_reads_the_computed_user_modify() {
    const TAB: (&str, &str) = ("tabindex", "0");
    let cases: &[Case] = &[
        (
            &[TAB, ("style", "-webkit-user-modify: read-write")],
            None,
            true,
        ),
        (
            &[TAB, ("style", "-webkit-user-modify: READ-WRITE")],
            None,
            true,
        ),
        (
            &[
                TAB,
                ("style", "-webkit-user-modify: read-write-plaintext-only"),
            ],
            None,
            true,
        ),
        (
            &[TAB, ("style", "-webkit-user-modify: write-only")],
            None,
            false,
        ),
        (
            &[TAB, ("style", "-webkit-user-modify: read-only")],
            None,
            false,
        ),
        (
            &[TAB],
            Some(&[("style", "-webkit-user-modify: read-write")]),
            true,
        ),
        (
            &[
                TAB,
                ("contenteditable", ""),
                ("style", "-webkit-user-modify: read-only"),
            ],
            None,
            false,
        ),
        (
            &[
                TAB,
                ("contenteditable", "false"),
                ("style", "-webkit-user-modify: read-write"),
            ],
            None,
            true,
        ),
        (
            &[TAB, ("style", "-webkit-user-modify: read-only")],
            Some(&[("contenteditable", "true")]),
            false,
        ),
        // Positive controls: the attribute alone, and no editability at all.
        (&[TAB, ("contenteditable", "")], None, true),
        (&[TAB], None, false),
    ];
    for &(attrs, parent, want) in cases {
        let mut doc = RinchDocument::new();
        doc.load_css(RING);
        let body = doc.body();
        let host = match parent {
            Some(p) => element(&mut doc, body, "div", p),
            None => body,
        };
        let id = element(&mut doc, host, "span", attrs);
        assert!(!ringed(&mut doc, id), "unfocused {attrs:?} in {parent:?}");
        doc.update_focus(Some(id.0));
        assert_eq!(
            ringed(&mut doc, id),
            want,
            "pointer focus on {attrs:?} in {parent:?}"
        );
    }
}

/// An author rule outranks the attribute's mapping, both ways.
#[test]
fn an_author_rule_outranks_contenteditable() {
    let mut doc = RinchDocument::new();
    doc.load_css(RING);
    doc.load_css("[contenteditable] { -webkit-user-modify: read-only; }");
    let body = doc.body();
    let id = element(
        &mut doc,
        body,
        "div",
        &[("contenteditable", ""), ("tabindex", "0")],
    );
    doc.update_focus(Some(id.0));
    assert!(
        !ringed(&mut doc, id),
        "an author read-only on a contenteditable"
    );
}

/// A style change moves the focused element's ring with no focus move, on
/// the element and through an inherited value.
#[test]
fn a_user_modify_change_moves_the_focused_elements_ring() {
    let mut doc = RinchDocument::new();
    doc.load_css(RING);
    let body = doc.body();
    let host = element(&mut doc, body, "div", &[]);
    let id = element(&mut doc, host, "div", &[("tabindex", "0")]);
    doc.update_focus(Some(id.0));
    assert!(!ringed(&mut doc, id), "a clicked tabindex div");
    doc.set_attribute(id, "class", "um");
    assert!(ringed(&mut doc, id), "read-write on the element");
    doc.set_attribute(id, "class", "");
    assert!(!ringed(&mut doc, id), "and off again");
    doc.set_attribute(host, "class", "um");
    assert!(ringed(&mut doc, id), "read-write on its parent");
    doc.set_attribute(host, "style", "-webkit-user-modify: read-only");
    assert!(!ringed(&mut doc, id), "the parent's inline read-only wins");
    doc.remove_attribute(host, "style");
    assert!(ringed(&mut doc, id), "the parent's class again");
}

/// A rule that makes the property depend on the ring settles where Chrome
/// does: unringed, with nothing left dirty.
#[test]
fn a_user_modify_keyed_on_the_ring_settles() {
    let mut doc = RinchDocument::new();
    doc.load_css(RING);
    doc.load_css(":focus-visible { -webkit-user-modify: read-write; }");
    let body = doc.body();
    let id = element(&mut doc, body, "div", &[("tabindex", "0")]);
    doc.update_focus(Some(id.0));
    assert!(!ringed(&mut doc, id), "unringed after the first layout");
    assert!(!ringed(&mut doc, id), "and after the next");
    assert!(
        !doc.tree.invalidation.styles_dirty,
        "no restyle left pending"
    );
}
