//! Mounting a document, patching text and blocks in place, and the caret blink.

use super::*;

#[test]
fn builds_initial_dom_from_doc() {
    let h = harness();
    let s = schema();
    let st = state(
        s.clone(),
        doc_node(&s, vec![para(&s, "hello"), para(&s, "world")]),
    );
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let blocks = children(&h, h.container_id);
    assert_eq!(blocks.len(), 2);
    assert_eq!(tag(&h, blocks[0]).as_deref(), Some("p"));
    assert_eq!(pm_type(&h, blocks[0]).as_deref(), Some("paragraph"));
    assert_eq!(text(&h, blocks[0]).as_deref(), Some("hello"));
    assert_eq!(text(&h, blocks[1]).as_deref(), Some("world"));
    assert_eq!(pm_type(&h, h.container_id).as_deref(), Some("doc"));
}

#[test]
fn blink_toggles_caret_visibility_and_guards_redundant_writes() {
    let h = harness();
    let s = schema();
    let st = state(s.clone(), doc_node(&s, vec![para(&s, "hi")]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    // No caret present yet → nothing to blink.
    assert_eq!(view.set_caret_blink_visible(false), None);
    assert_eq!(view.set_caret_blink_visible(true), None);

    // Placing the caret leaves it in the shown phase (and resets the clock).
    view.position_caret(1.0, 2.0, 18.0);
    assert_eq!(view.blink_shown, Some(true));

    // Hiding it for the off-phase writes once...
    assert_eq!(view.set_caret_blink_visible(false), Some(true));
    // ...and a repeated off-phase is a no-op (so a tick never re-dirties).
    assert_eq!(view.set_caret_blink_visible(false), Some(false));
    // Back to the on-phase writes again, then is idempotent.
    assert_eq!(view.set_caret_blink_visible(true), Some(true));
    assert_eq!(view.set_caret_blink_visible(true), Some(false));

    // A re-position always returns the caret to the shown phase, so a moved
    // caret is never left mid-blink (hidden).
    view.set_caret_blink_visible(false);
    view.position_caret(5.0, 2.0, 18.0);
    assert_eq!(view.blink_shown, Some(true));

    // Removing the caret (selection/blur) clears the blink state.
    view.hide_caret();
    assert_eq!(view.blink_shown, None);
    assert_eq!(view.set_caret_blink_visible(true), None);
}

/// The inline `style` attribute of an overlay node.
fn style_of(h: &Harness, node: &NodeHandle) -> String {
    h.doc
        .borrow()
        .get_attribute(node.node_id(), "style")
        .unwrap_or_default()
}

/// Showing, blinking and hiding the caret and the node outline never write
/// `display`: on the desktop that is a structural change that reshapes every
/// text block in the window (see `set_caret_blink_visible`).
#[test]
fn overlays_hide_with_visibility_never_display() {
    let h = harness();
    let s = schema();
    let st = state(s.clone(), doc_node(&s, vec![para(&s, "hi")]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    view.position_caret(1.0, 2.0, 18.0);
    let caret = view.caret.clone().expect("positioning creates the caret");
    assert!(style_of(&h, &caret).contains("visibility: visible"));

    view.set_caret_blink_visible(false);
    assert!(style_of(&h, &caret).contains("visibility: hidden"));
    view.set_caret_blink_visible(true);
    assert!(style_of(&h, &caret).contains("visibility: visible"));

    view.hide_caret();
    let caret_style = style_of(&h, &caret);
    assert!(caret_style.contains("visibility: hidden"));
    assert!(
        !caret_style.contains("display"),
        "caret style: {caret_style}"
    );

    view.position_node_outline(1.0, 2.0, 30.0, 20.0);
    let outline = view.node_outline.clone().expect("the outline is created");
    view.clear_node_selection();
    let outline_style = style_of(&h, &outline);
    assert!(outline_style.contains("visibility: hidden"));
    assert!(
        !outline_style.contains("display"),
        "outline style: {outline_style}"
    );

    // A cleared outline comes back when a node is selected
    // again (and so does a hidden caret). Kills: `position_node_outline`
    // not writing `visibility: visible`, which left every node selection
    // after the first one invisible.
    view.position_node_outline(40.0, 50.0, 30.0, 20.0);
    assert!(style_of(&h, &outline).contains("visibility: visible"));
    view.position_caret(9.0, 2.0, 18.0);
    assert!(style_of(&h, &caret).contains("visibility: visible"));
}

#[test]
fn blink_reset_is_scoped_to_the_focused_editor() {
    // Two editors share one host doc so they get distinct container ids.
    let h = harness();
    let s = schema();
    let container_b_id = h.doc.borrow_mut().create_element("div");
    let container_b = NodeHandle::new(container_b_id, Rc::downgrade(&h.doc));

    let st_a = state(s.clone(), doc_node(&s, vec![para(&s, "aaa")]));
    let st_b = state(s.clone(), doc_node(&s, vec![para(&s, "bbb")]));
    let mut view_a = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st_a);
    let mut view_b = RinchDomEditorView::new(container_b, doc_ref(&h), &st_b);

    // Editor A is the focused / blink-target editor.
    let dk = view_a.doc_key();
    crate::blink::set_target(dk, Some(view_a.container_id()));
    crate::blink::reset(dk);
    let anchor0 = crate::blink::anchor_for_test(dk);

    // A caret move in the UNFOCUSED editor B must NOT re-anchor the clock.
    view_b.position_caret(1.0, 2.0, 18.0);
    assert_eq!(
        crate::blink::anchor_for_test(dk),
        anchor0,
        "an unfocused editor's caret move stomped the focused editor's blink phase",
    );

    // A caret move in the FOCUSED editor A re-anchors it (caret back to solid).
    view_a.position_caret(1.0, 2.0, 18.0);
    assert_ne!(
        crate::blink::anchor_for_test(dk),
        anchor0,
        "the focused editor's caret move failed to reset its own blink phase",
    );

    crate::blink::set_target(dk, None);
}

#[test]
fn heading_uses_level_tag() {
    let h = harness();
    let s = schema();
    let heading = s
        .create_node(
            "heading",
            rinch_editor_core::Attrs::from_iter([(
                "level",
                rinch_editor_core::AttrValue::from(3_i64),
            )]),
            Fragment::from_node(s.text("Title").unwrap()),
        )
        .unwrap();
    let st = state(s.clone(), doc_node(&s, vec![heading]));
    let _view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let blocks = children(&h, h.container_id);
    assert_eq!(tag(&h, blocks[0]).as_deref(), Some("h3"));
}

#[test]
fn insert_text_patches_text_node_in_place() {
    let h = harness();
    let s = schema();
    let st = state(s.clone(), doc_node(&s, vec![para(&s, "ab")]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let p_id = children(&h, h.container_id)[0];
    let text_id_before = children(&h, p_id)[0];

    // Type "X" at the end of "ab".
    let mut tr = st.tr();
    tr.set_selection(Selection::cursor(rinch_editor_core::Pos(3)));
    tr.insert_text("X").unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);

    let p_id_after = children(&h, h.container_id)[0];
    let text_id_after = children(&h, p_id_after)[0];
    assert_eq!(p_id, p_id_after, "the paragraph element is reused");
    assert_eq!(
        text_id_before, text_id_after,
        "the text node is patched in place"
    );
    assert_eq!(text(&h, p_id_after).as_deref(), Some("abX"));
}

/// A block the `ViewDesc` diff drops is **discarded**, not merely removed
/// (issue #719).
///
/// Every removal in this file is a discard, and the reason is churn rate:
/// this diff runs on every keystroke and every selection change, and on the
/// browser backend a merely-removed node keeps a strong `web_sys::Node` in
/// two page-global maps for the life of the module (issue #184). `remove`
/// here would leak one entry per block the user ever deletes.
///
/// The mock retires a discarded subtree and keeps a removed one, so the two
/// verbs are distinguishable on the host: `tag_name` answers `None` only for
/// the discard.
#[test]
fn a_dropped_block_is_discarded_not_merely_removed() {
    let h = harness();
    let s = schema();
    let st = state(
        s.clone(),
        doc_node(&s, vec![para(&s, "keep"), para(&s, "drop")]),
    );
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let blocks = children(&h, h.container_id);
    assert_eq!(blocks.len(), 2, "precondition: two blocks are mounted");
    let doomed = blocks[1];
    let doomed_text = children(&h, doomed)[0];

    // Delete the whole second block, so `diff_children` pops its ViewDesc.
    let mut tr = st.tr();
    tr.delete(6, 12).unwrap();
    let next = st.apply(tr);
    view.update_dom(&st, &next);

    assert_eq!(
        children(&h, h.container_id).len(),
        1,
        "precondition: one block is left"
    );
    assert_eq!(
        tag(&h, doomed),
        None,
        "#719: the dropped block must be discarded, so the backend can release it"
    );
    assert_eq!(
        tag(&h, doomed_text),
        None,
        "#184: and its whole subtree with it"
    );
}

/// A block whose **kind** changes goes through `replace_with`, and the
/// `ViewDesc` it displaces must be discarded (issue #719).
///
/// This is the other editor removal route, and the one with no `remove()`
/// in it at all: `replace_with` *detaches* the node it displaces, so
/// without a following `discard` the old block and its whole subtree stay
/// in the browser backend's two maps forever. It fires once per
/// kind-changed block per keystroke.
#[test]
fn a_block_whose_kind_changes_discards_the_one_it_replaced() {
    let h = harness();
    let s = schema();
    let mut st = state(s.clone(), doc_node(&s, vec![para(&s, "title")]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);

    let before = children(&h, h.container_id)[0];
    assert_eq!(tag(&h, before).as_deref(), Some("p"), "precondition");

    st.selection = Selection::cursor(rinch_editor_core::Pos(2));
    let next = st.run("setHeading1").expect("setHeading1 applies");
    view.update_dom(&st, &next);

    let after = children(&h, h.container_id)[0];
    assert_eq!(
        tag(&h, after).as_deref(),
        Some("h1"),
        "precondition: the block is a heading now"
    );
    assert_ne!(before, after, "precondition: it was rebuilt, not patched");
    assert_eq!(
        tag(&h, before),
        None,
        "#719: the displaced block must be discarded, not left detached"
    );
}

#[test]
fn split_block_adds_a_paragraph_and_keeps_the_first() {
    let h = harness();
    let s = schema();
    let mut st = state(s.clone(), doc_node(&s, vec![para(&s, "ab")]));
    let mut view = RinchDomEditorView::new(h.container.clone(), doc_ref(&h), &st);
    let first_p_before = children(&h, h.container_id)[0];

    // Split between "a" and "b".
    st.selection = Selection::cursor(rinch_editor_core::Pos(2));
    let next = st.run("splitBlock").expect("split applies");
    view.update_dom(&st, &next);

    let blocks = children(&h, h.container_id);
    assert_eq!(blocks.len(), 2);
    assert_eq!(
        blocks[0], first_p_before,
        "the first paragraph is reused, not rebuilt"
    );
    assert_eq!(text(&h, blocks[0]).as_deref(), Some("a"));
    assert_eq!(text(&h, blocks[1]).as_deref(), Some("b"));
}
