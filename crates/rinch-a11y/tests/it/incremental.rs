//! Incremental updates (design 3): each turn sends what changed, and the
//! result always equals a tree built from nothing (`Harness::sync` checks).

use accesskit::{Role, Toggled};
use rinch_a11y::A11yTree;
use rinch_core::dom::{DomContent, DomTree, NodeId as DomId};
use rinch_dom::RinchDocument;

use crate::support::Harness;

#[test]
fn a_turn_with_no_change_sends_nothing() {
    let mut h = Harness::new("<button>a</button>");
    assert_eq!(h.sync(), None);
}

#[test]
fn an_attribute_write_resends_the_one_node() {
    let mut h = Harness::new(r#"<button id="b">a</button><p>other</p>"#);
    h.set_attr("#b", "aria-label", "Renamed");
    assert_eq!(h.sync(), Some(1));
    assert_eq!(h.node("#b").label().as_deref(), Some("Renamed"));
}

#[test]
fn a_write_that_changes_nothing_a_screen_reader_sees_sends_nothing() {
    let mut h = Harness::new(r#"<button id="b">a</button>"#);
    h.set_attr("#b", "data-hovered", "true");
    assert_eq!(h.sync(), None);
}

#[test]
fn a_checkbox_toggle_resends_the_checkbox() {
    let mut h = Harness::new(r#"<label><input id="c" type="checkbox"> Wi-Fi</label>"#);
    assert_eq!(h.node("#c").toggled(), Some(Toggled::False));
    h.set_attr("#c", "checked", "");
    assert_eq!(h.sync(), Some(1));
    assert_eq!(h.node("#c").toggled(), Some(Toggled::True));
}

#[test]
fn text_deep_inside_a_button_renames_the_button() {
    // A fixed size, so only the dependency walk (not a moved box) can tell
    // the button its name changed.
    let mut h = Harness::new(
        r#"<button id="b" style="width:100px;height:30px"><span><em id="t">Old</em></span></button>"#,
    );
    h.set_text("#t", "New");
    // The text node and the button, and the two inline boxes whose width
    // the new text changed.
    assert_eq!(h.sync(), Some(4));
    assert_eq!(h.node("#b").label().as_deref(), Some("New"));
}

#[test]
fn a_label_edit_renames_its_control() {
    // The label's box is fixed, so the field does not move.
    let mut h = Harness::new(
        r#"<label id="l" for="i" style="display:inline-block;width:200px">Name</label><input id="i">"#,
    );
    h.set_text("#l", "Full name");
    h.sync();
    assert_eq!(h.node("#i").label().as_deref(), Some("Full name"));
}

#[test]
fn a_labelledby_target_that_arrives_later_names_its_referrer() {
    let mut h =
        Harness::new(r#"<div id="host"></div><button id="b" aria-labelledby="lbl">x</button>"#);
    assert_eq!(h.node("#b").label().as_deref(), Some("x"));
    let host = h.dom("#host");
    let span = h.doc.create_element("span");
    h.doc.set_attribute(span, "id", "lbl");
    let text = h.doc.create_text("Later");
    h.doc.append_child(span, text);
    h.doc.append_child(host, span);
    h.sync();
    assert_eq!(h.node("#b").label().as_deref(), Some("Later"));
    // And it goes again with its target.
    h.doc.remove_child(host, span);
    h.sync();
    assert_eq!(h.node("#b").label().as_deref(), Some("x"));
}

#[test]
fn a_typed_value_resends_the_field() {
    let mut h = Harness::new(r#"<input id="i" value="a">"#);
    h.set_attr("#i", "value", "ab");
    assert_eq!(h.sync(), Some(1));
    assert_eq!(h.node("#i").value().as_deref(), Some("ab"));
}

#[test]
fn hiding_a_subtree_by_style_resends_one_node() {
    let mut h = Harness::new(r#"<div id="d"><button>a</button><button>b</button></div>"#);
    h.set_attr("#d", "style", "display: none");
    assert_eq!(h.sync(), Some(1));
    assert!(h.node("#d").is_hidden());
    assert!(h.with_role(Role::Button).is_empty());
    h.set_attr("#d", "style", "");
    h.sync();
    assert_eq!(h.with_role(Role::Button).len(), 2);
}

#[test]
fn structure_changes_send_the_parent_and_the_arrivals() {
    let mut h = Harness::new(r#"<ul id="u"><li>one</li></ul>"#);
    let ul = h.dom("#u");
    let li = h.doc.create_element("li");
    let t = h.doc.create_text("two");
    h.doc.append_child(li, t);
    h.doc.append_child(ul, li);
    // The list, the item, its text, and its marker box with the marker's
    // text.
    assert_eq!(h.sync(), Some(5));
    assert_eq!(h.with_role(Role::ListItem).len(), 2);
    h.doc.remove_child(ul, li);
    assert_eq!(h.sync(), Some(1));
    assert_eq!(h.with_role(Role::ListItem).len(), 1);
}

#[test]
fn a_freed_id_reused_in_one_turn_is_a_new_node() {
    let mut h = Harness::new(r#"<div id="host"><button id="old">Old</button></div>"#);
    let host = h.dom("#host");
    let old = h.dom("#old");
    h.doc.remove_node(old);
    h.doc.discard_node(old);
    // The slab hands the freed slot out again.
    let new = h.doc.create_element("h3");
    assert_eq!(new.index(), old.index(), "the slab reuses the freed slot");
    assert_ne!(new, old, "under a new generation");
    let t = h.doc.create_text("Fresh");
    h.doc.append_child(new, t);
    h.doc.append_child(host, new);
    h.sync();
    let headings = h.with_role(Role::Heading);
    assert_eq!(headings.len(), 1);
    assert_eq!(headings[0].label().as_deref(), Some("Fresh"));
    assert!(h.with_role(Role::Button).is_empty());
}

#[test]
fn set_inner_html_replaces_a_subtree() {
    let mut h = Harness::new(r#"<div id="d"><p>a</p></div>"#);
    let d = h.dom("#d");
    h.doc.set_inner_html(
        d,
        r#"<button id="n" aria-label="Go">x</button><input type="checkbox" checked>"#,
    );
    h.sync();
    assert_eq!(h.node("#n").label().as_deref(), Some("Go"));
    assert_eq!(h.with_role(Role::CheckBox).len(), 1);
    assert!(h.with_role(Role::Paragraph).is_empty());
}

#[test]
fn focus_moves_with_one_update_and_falls_back_to_an_emitted_ancestor() {
    let mut h = Harness::new(r#"<button id="a">a</button><button id="b">b</button>"#);
    h.focus = Some(h.by_selector("#b"));
    assert_eq!(h.sync(), Some(0));
    assert_eq!(
        h.consumer.state().focus().unwrap().label().as_deref(),
        Some("b")
    );
    // A comment is never emitted: its parent takes the focus.
    let a = h.dom("#a");
    let c = h.doc.create_comment("c");
    h.doc.append_child(a, c);
    h.focus = Some(c.0);
    h.sync();
    assert_eq!(
        h.consumer.state().focus().unwrap().label().as_deref(),
        Some("a")
    );
    h.focus = None;
    h.sync();
    assert_eq!(h.focus_id(), Some(rinch_a11y::ROOT));
}

#[test]
fn a_window_title_change_renames_the_root() {
    let mut h = Harness::new("<p>x</p>");
    h.set_title("Other");
    assert_eq!(h.sync(), Some(1));
    assert_eq!(h.consumer.state().root().label().as_deref(), Some("Other"));
}

#[test]
fn a_moved_box_resends_its_bounds() {
    let mut h = Harness::new(
        r#"<div id="b" role="button" style="position:absolute; left:0; top:0; width:10px; height:10px">x</div>"#,
    );
    h.set_attr(
        "#b",
        "style",
        "position:absolute; left:50px; top:0; width:10px; height:10px",
    );
    h.sync();
    assert_eq!(h.node("#b").data().bounds().unwrap().x0, 50.0);
}

#[test]
fn with_no_assistive_technology_the_recorder_is_off_and_records_nothing() {
    let mut doc = RinchDocument::new();
    let body = doc.body();
    doc.set_inner_html(body, r#"<button id="b">a</button>"#);
    assert!(doc.tree.a11y_changes.is_none());
    let b = doc.query_selector("#b").unwrap();
    doc.set_attribute(b, "aria-label", "x");
    let t = doc.create_text("y");
    doc.append_child(b, t);
    assert!(doc.tree.a11y_changes.is_none(), "nothing turned it on");
    // Turned on and off again, it is gone, and a new tree starts full.
    doc.tree.enable_a11y_changes();
    doc.set_attribute(b, "aria-label", "z");
    assert!(!doc.tree.a11y_changes.as_ref().unwrap().is_empty());
    doc.tree.disable_a11y_changes();
    assert!(doc.tree.a11y_changes.is_none());
    let mut a11y = A11yTree::new(&doc.tree);
    let first = a11y.update(&mut doc.tree, None).unwrap();
    assert!(first.tree.is_some());
    let _ = DomId(0);
}

#[test]
fn a_generated_box_arriving_and_leaving_with_a_class_is_sent() {
    let mut h = Harness::new(
        r#"<style>.busy::before { content: "Saving "; }</style>
           <button id="b" style="width:100px;height:30px">Save</button>"#,
    );
    assert_eq!(h.node("#b").label().as_deref(), Some("Save"));
    h.set_attr("#b", "class", "busy");
    // The button (renamed, its child list grown), the box and its text.
    assert_eq!(h.sync(), Some(3));
    assert_eq!(h.node("#b").label().as_deref(), Some("Saving Save"));
    assert_eq!(h.node("#b").children().count(), 2);
    h.set_attr("#b", "class", "");
    // The button: renamed, the box gone from its list.
    assert_eq!(h.sync(), Some(1));
    assert_eq!(h.node("#b").label().as_deref(), Some("Save"));
    assert_eq!(h.node("#b").children().count(), 1);
}

#[test]
fn a_write_to_a_textareas_text_node_resends_its_value() {
    let mut h = Harness::new(r#"<textarea id="t">Old</textarea>"#);
    let ta = h.dom("#t");
    let text = h.doc.tree.nodes[ta.to_raw()].children[0];
    h.doc
        .set_text_content(rinch_core::dom::NodeId::from_raw(text), "New");
    assert_eq!(h.sync(), Some(1));
    assert_eq!(h.node("#t").value().as_deref(), Some("New"));
}
