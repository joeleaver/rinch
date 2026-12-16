//! [`STATE_ATTRIBUTES`] names exactly the attributes [`element_state`] reads
//! (#3541).
//!
//! A write of an attribute in the list is snapshotted whether or not a
//! selector names it (`RinchDocument::snapshot_attribute_change`, #3527), so
//! that Stylo can find a `:checked` or `:placeholder-shown` that changed by
//! comparing state bits. An attribute `element_state` reads that is missing
//! from the list loses that restyle whenever no attribute selector names it;
//! an entry `element_state` does not read costs a snapshot for nothing. The
//! first test fails for an entry with no witness, the second for an attribute
//! of its `NAMES` (the form-control and global attributes) that moves a state
//! bit while not listed; an attribute missing from `NAMES` goes unchecked.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use stylo_dom::ElementState;

use super::{STATE_ATTRIBUTES, element_state};
use crate::RinchDocument;

/// Attributes written on an element before the attribute under test.
type Attrs<'a> = &'a [(&'a str, &'a str)];

fn state(doc: &RinchDocument, id: NodeId) -> ElementState {
    element_state(&doc.tree, id.0)
}

fn element(doc: &mut RinchDocument, tag: &str, attrs: Attrs) -> NodeId {
    let id = doc.create_element(tag);
    for &(name, value) in attrs {
        doc.set_attribute(id, name, value);
    }
    let body = doc.body();
    doc.append_child(body, id);
    id
}

/// For each entry, an element and a value whose write moves a state bit.
#[test]
fn every_state_attribute_moves_a_state_bit() {
    let p = ("placeholder", "p");
    let witnesses: &[(&str, &str, Attrs, &str)] = &[
        ("checked", "input", &[], ""),
        ("required", "input", &[], ""),
        ("readonly", "textarea", &[], ""),
        ("placeholder", "input", &[], "p"),
        ("value", "input", &[p], "x"),
        // A text field strips line breaks from its value, so `\n` reads
        // empty; a hidden one keeps them.
        ("type", "input", &[p, ("value", "\n")], "hidden"),
    ];
    // Read only for the focused element: whether its focus matches
    // `:focus-visible` on any focus (#3758).
    let focused: &[(&str, &str, Attrs, &str)] =
        &[("contenteditable", "div", &[("tabindex", "0")], "")];
    let mut named: Vec<&str> = witnesses.iter().chain(focused).map(|w| w.0).collect();
    named.sort_unstable();
    let mut listed = STATE_ATTRIBUTES.to_vec();
    listed.sort_unstable();
    assert_eq!(named, listed, "each STATE_ATTRIBUTES entry needs a witness");

    let mut doc = RinchDocument::new();
    for &(name, tag, attrs, value) in witnesses {
        let id = element(&mut doc, tag, attrs);
        let before = state(&doc, id);
        doc.set_attribute(id, name, value);
        assert_ne!(state(&doc, id), before, "`{name}` on {tag} {attrs:?}");
    }
    for &(name, tag, attrs, value) in focused {
        let id = element(&mut doc, tag, attrs);
        doc.update_focus(Some(id.0));
        let before = state(&doc, id);
        doc.set_attribute(id, name, value);
        assert_ne!(
            state(&doc, id),
            before,
            "`{name}` on focused {tag} {attrs:?}"
        );
    }
}

/// Every other attribute of the elements `element_state` looks at, on each
/// of them in the states its reads branch on, moves no state bit.
/// `multiple` is among them: an email field's value is read per address
/// with it, but trimmed either way, so it is empty with `multiple` exactly
/// when it is empty without.
#[test]
fn no_other_attribute_moves_a_state_bit() {
    const NAMES: &[&str] = &[
        "accept",
        "accesskey",
        "alt",
        "autocapitalize",
        "autocomplete",
        "autofocus",
        "class",
        "cols",
        "dir",
        "dirname",
        "disabled",
        "draggable",
        "enterkeyhint",
        "form",
        "formaction",
        "formenctype",
        "formmethod",
        "formnovalidate",
        "formtarget",
        "height",
        "hidden",
        "href",
        "id",
        "indeterminate",
        "inert",
        "inputmode",
        "is",
        "label",
        "lang",
        "list",
        "max",
        "maxlength",
        "min",
        "minlength",
        "multiple",
        "name",
        "novalidate",
        "open",
        "pattern",
        "popover",
        "popovertarget",
        "rows",
        "selected",
        "size",
        "spellcheck",
        "src",
        "step",
        "style",
        "tabindex",
        "title",
        "translate",
        "width",
        "wrap",
        "aria-checked",
        "aria-disabled",
        "aria-readonly",
        "aria-required",
        "data-value",
        "data-cursor-pos",
        "data-cursor-affinity",
        "rinch-list-marker",
    ];
    const VALUES: &[&str] = &["", "x", "true", "email", "hidden", " , ", "\n"];
    let p = ("placeholder", "p");
    let configs: &[(&str, Attrs)] = &[
        ("input", &[]),
        ("input", &[p]),
        ("input", &[p, ("value", " ")]),
        ("input", &[p, ("value", "\n")]),
        ("input", &[p, ("value", " , ")]),
        ("input", &[p, ("type", "email"), ("value", " ")]),
        ("input", &[p, ("type", "email"), ("value", " , ")]),
        ("input", &[p, ("type", "url"), ("value", "\n")]),
        ("input", &[("type", "checkbox"), ("checked", "")]),
        ("input", &[("required", ""), ("readonly", "")]),
        ("textarea", &[p]),
        ("textarea", &[p, ("value", " ")]),
        ("select", &[]),
        ("button", &[]),
        ("div", &[p]),
    ];
    let mut doc = RinchDocument::new();
    for &name in NAMES {
        assert!(!STATE_ATTRIBUTES.contains(&name), "{name} is listed");
        for &(tag, attrs) in configs {
            if attrs.iter().any(|a| a.0 == name) {
                continue;
            }
            let id = element(&mut doc, tag, attrs);
            let before = state(&doc, id);
            for &value in VALUES {
                doc.set_attribute(id, name, value);
                assert_eq!(
                    state(&doc, id),
                    before,
                    "`{name}={value:?}` on {tag} {attrs:?} moved a state bit"
                );
            }
        }
    }
}
