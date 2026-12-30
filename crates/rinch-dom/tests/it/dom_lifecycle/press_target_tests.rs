//! `Interaction::press_target` is forgotten when the pressed element, or one
//! it is in, leaves its parent, whichever way (#3873): Chrome 158 makes no
//! click with a mouse then, even if the element is put straight back.

use rinch_core::dom::{DomContent, DomTree, NodeId};
use rinch_dom::RinchDocument;

struct Page {
    doc: RinchDocument,
    list: NodeId,
    row: NodeId,
    /// In `row`: the element pressed.
    label: NodeId,
    other: NodeId,
    fresh: NodeId,
}

fn page() -> Page {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    let list = doc.create_element("div");
    let row = doc.create_element("div");
    let label = doc.create_element("span");
    let other = doc.create_element("div");
    let fresh = doc.create_element("div");
    let text = doc.create_text("label");
    doc.append_child(label, text);
    doc.append_child(row, label);
    doc.append_child(list, row);
    doc.append_child(list, other);
    doc.append_child(body, list);
    doc.resolve_layout(400.0, 200.0);
    doc.tree.interaction.press_target = Some(label.0);
    Page {
        doc,
        list,
        row,
        label,
        other,
        fresh,
    }
}

type Change = fn(&mut Page);

#[test]
fn every_way_out_of_its_parent_forgets_the_press() {
    let ways: &[(&str, Change)] = &[
        ("append_child", |p| p.doc.append_child(p.list, p.row)),
        ("insert_before", |p| {
            p.doc.append_child(p.list, p.fresh);
            p.doc.insert_before(p.list, p.row, p.fresh)
        }),
        ("insert_child", |p| p.doc.insert_child(p.list, p.row, 1)),
        ("remove_child", |p| p.doc.remove_child(p.list, p.row)),
        ("remove_node", |p| p.doc.remove_node(p.row)),
        ("replace_node, replaced", |p| {
            p.doc.replace_node(p.row, p.fresh)
        }),
        ("replace_node, moved in", |p| {
            p.doc.replace_node(p.other, p.row)
        }),
        ("set_inner_html", |p| p.doc.set_inner_html(p.list, "<p>x")),
        ("set_text_content", |p| p.doc.set_text_content(p.list, "x")),
        ("the element itself", |p| p.doc.remove_child(p.row, p.label)),
    ];
    for (way, change) in ways {
        let mut p = page();
        change(&mut p);
        assert_eq!(p.doc.tree.interaction.press_target, None, "{way}");
    }
}

#[test]
fn a_change_around_or_inside_it_keeps_the_press() {
    let changes: &[(&str, Change)] = &[
        ("its text", |p| p.doc.set_text_content(p.label, "x")),
        ("its markup", |p| p.doc.set_inner_html(p.label, "<b>x</b>")),
        ("a sibling of its row", |p| p.doc.remove_node(p.other)),
        // Neither takes the row out (#4000).
        ("insert_before where it is", |p| {
            p.doc.insert_before(p.list, p.row, p.other)
        }),
        ("insert_child where it is", |p| {
            p.doc.insert_child(p.list, p.row, 0)
        }),
        ("a new sibling", |p| {
            p.doc.insert_before(p.list, p.fresh, p.row)
        }),
        ("a style", |p| {
            p.doc.set_attribute(p.row, "style", "color: red");
            p.doc.resolve_layout(400.0, 200.0);
        }),
    ];
    for (what, change) in changes {
        let mut p = page();
        change(&mut p);
        assert_eq!(
            p.doc.tree.interaction.press_target,
            Some(p.label.0),
            "{what}"
        );
    }
}
