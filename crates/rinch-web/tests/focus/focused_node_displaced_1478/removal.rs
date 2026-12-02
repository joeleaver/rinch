//! The focused owner removed, replaced or moved.

use super::*;

#[page_test]
fn removing_the_focused_owner() {
    let f = fixture("button", "rm");
    f.trigger.remove();
    assert!(gone("trigger-rm"), "it is out of the document");
    f.assert_left_once();
    f.assert_usable();
    // A removed node comes back (#719), unfocused.
    f.wrap.append_child(&f.trigger);
    assert!(!gone("trigger-rm"));
    assert_ne!(active_id(), "trigger-rm");
    f.done();
}

#[page_test]
fn removing_an_ancestor_of_the_focused_owner() {
    let f = fixture("button", "rma");
    f.wrap.remove();
    assert!(gone("trigger-rma"));
    f.assert_left_once();
    f.assert_usable();
    f.done();
}

#[page_test]
fn remove_child_of_the_focused_owner() {
    let f = fixture("button", "rmc");
    f.page.remove_child(&f.wrap);
    assert!(gone("trigger-rmc"));
    f.assert_left_once();
    f.assert_usable();
    f.done();
}

/// A discard retires the node. The listener ran before that, so its handle
/// still worked.
#[page_test]
fn discarding_the_focused_owner() {
    let f = fixture("button", "dis");
    f.trigger.discard();
    assert!(gone("trigger-dis"));
    f.assert_left_once();
    f.assert_usable();
    f.done();
}

#[page_test]
fn inner_html_over_the_focused_owner() {
    let f = fixture("button", "html");
    f.wrap.set_inner_html("<p id=\"fresh-html\">gone</p>");
    assert!(gone("trigger-html"));
    assert!(!gone("fresh-html"), "the new markup is in");
    f.assert_left_once();
    f.assert_usable();
    f.done();
}

/// `set_text` on an element replaces its children.
#[page_test]
fn text_written_over_the_focused_owner() {
    let f = fixture("button", "txt");
    f.wrap.set_text("gone");
    assert!(gone("trigger-txt"));
    assert_eq!(by_id("wrap-txt").text_content().as_deref(), Some("gone"));
    f.assert_left_once();
    f.assert_usable();
    f.done();
}

/// `set_inner_html` and `set_text` on the focused element itself take nothing
/// out of place: it keeps the focus.
#[page_test]
fn content_written_into_the_focused_owner_keeps_its_focus() {
    let f = fixture("button", "self");
    f.trigger.set_text("label");
    f.trigger.set_inner_html("<b>label</b>");
    assert_eq!(active_id(), "trigger-self", "still focused");
    assert_eq!(f.seen.left.get(), 0, "focus did not leave");
    f.assert_usable();
    f.done();
}

#[page_test]
fn replacing_the_focused_owner() {
    let f = fixture("button", "rep");
    let fresh = f.other.clone();
    f.wrap.replace_with(&fresh);
    assert!(gone("trigger-rep"));
    assert!(!gone("other-rep"));
    f.assert_left_once();
    f.assert_usable();
    f.done();
}

/// The replacement is the node that moves.
#[page_test]
fn replacing_another_node_with_the_focused_owner() {
    let f = fixture("button", "repby");
    f.other.replace_with(&f.wrap);
    assert!(gone("other-repby"));
    assert!(!gone("trigger-repby"), "the trigger is where `other` was");
    f.assert_left_once();
    f.trigger.set_attribute("data-after", "1");
    f.done();
}

/// A move: `append_child` of a node that is already in the document. With
/// `insertBefore` a browser drops the focus of a node it moves; with
/// `moveBefore` (#1483) it keeps it and no listener runs.
#[page_test]
fn appending_the_focused_owner_somewhere_else() {
    let f = fixture("button", "mv");
    f.page.append_child(&f.wrap);
    let last = by_id("wrap-mv")
        .parent_element()
        .unwrap()
        .last_element_child()
        .unwrap();
    assert_eq!(last.id(), "wrap-mv", "it moved to the end");
    if engine::has_move_before() {
        assert_eq!(active_id(), "trigger-mv", "moved in place: focus kept");
        assert_eq!(f.seen.left.get(), 0, "and the entry heard nothing");
    } else {
        assert_ne!(active_id(), "trigger-mv", "a moved node loses the focus");
        f.assert_left_once();
    }
    f.assert_usable();
    f.done();
}

/// The keyed `for` reorder's verbs.
#[page_test]
fn inserting_the_focused_owner_before_and_after_a_sibling() {
    let f = fixture("button", "ins");
    // [wrap, other] -> [other, wrap]
    f.other.insert_after(&f.wrap);
    assert_eq!(
        by_id("other-ins").next_element_sibling().unwrap().id(),
        "wrap-ins"
    );
    let in_place = engine::has_move_before();
    if in_place {
        assert_eq!(active_id(), "trigger-ins", "moved in place: focus kept");
        assert_eq!(f.seen.left.get(), 0, "and the entry heard nothing");
    } else {
        f.assert_left_once();
    }
    // Focus it again and move it back: [wrap, other].
    by_id("trigger-ins").focus().unwrap();
    assert_eq!(
        active_id(),
        "trigger-ins",
        "positive control: focused again"
    );
    f.page.insert_before(&f.wrap, &f.other);
    assert_eq!(
        by_id("wrap-ins").next_element_sibling().unwrap().id(),
        "other-ins"
    );
    if in_place {
        assert_eq!(active_id(), "trigger-ins", "kept across the second move");
        assert_eq!(f.seen.left.get(), 0);
    } else {
        assert_eq!(f.seen.left.get(), 2, "the second move was heard too");
    }
    f.assert_usable();
    f.done();
}

/// An unfocused node moves with no focus event at all.
#[page_test]
fn moving_a_node_that_does_not_hold_the_focus_leaves_focus_alone() {
    let f = fixture("button", "calm");
    f.page.insert_before(&f.other, &f.wrap);
    f.other.remove();
    f.page.append_child(&f.other);
    assert_eq!(active_id(), "trigger-calm", "the trigger kept the focus");
    assert_eq!(f.seen.left.get(), 0);
    f.done();
}
