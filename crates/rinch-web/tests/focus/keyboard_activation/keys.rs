//! Enter and Space.

use super::*;

// ── The keydown path (non-native activatables) ──────────────────────────────

#[page_test]
fn enter_on_a_focused_tabindex_element_dispatches_once() {
    // The `Tree` node shape: a <div tabindex="0" data-rid>. The browser never
    // synthesises a click for it, so keydown is the only activation route.
    let f =
        Fixture::mount(|scope, rid| rid_element(scope, "div", "node", rid, &[("tabindex", "0")]));
    let node = f.el("node");
    node.focus().unwrap();
    keydown(&node, "Enter", false);
    assert_eq!(
        f.dispatches(),
        1,
        "Enter must activate a focused tabindex element"
    );
    f.teardown();
}

#[page_test]
fn space_on_a_focused_tabindex_element_dispatches_and_does_not_scroll() {
    let f =
        Fixture::mount(|scope, rid| rid_element(scope, "div", "node", rid, &[("tabindex", "0")]));
    let node = f.el("node");
    node.focus().unwrap();
    let ev = keydown(&node, " ", false);
    assert_eq!(
        f.dispatches(),
        1,
        "Space must activate a focused tabindex element"
    );
    assert!(
        ev.default_prevented(),
        "the activating Space must be consumed so the page does not scroll"
    );
    f.teardown();
}

#[page_test]
fn a_held_key_activates_once_and_is_consumed_for_the_whole_press() {
    let f =
        Fixture::mount(|scope, rid| rid_element(scope, "div", "node", rid, &[("tabindex", "0")]));
    let node = f.el("node");
    node.focus().unwrap();
    keydown(&node, " ", false);
    let repeat = keydown(&node, " ", true);
    assert_eq!(
        f.dispatches(),
        1,
        "auto-repeat keydowns must not re-activate"
    );
    assert!(
        repeat.default_prevented(),
        "an auto-repeat of the activating Space must be consumed too, or the page scrolls"
    );
    f.teardown();
}

#[page_test]
fn space_on_a_tabindex_element_with_no_live_handler_falls_through() {
    // Nothing to activate: the key must not be consumed (Tab, scrolling and
    // the rest of the page's keyboard behaviour stay the browser's) — on the
    // press and on its repeats alike.
    let f = Fixture::mount(|scope, rid| {
        let wrapper = rid_element(scope, "div", "owner", rid, &[]);
        let node = scope.create_element("div");
        node.set_attribute("id", "node");
        node.set_attribute("tabindex", "0");
        // A sibling, not a descendant, of the handler element.
        let parent = scope.create_element("div");
        parent.append_child(&wrapper);
        parent.append_child(&node);
        parent
    });
    let node = f.el("node");
    node.focus().unwrap();
    let ev = keydown(&node, " ", false);
    let repeat = keydown(&node, " ", true);
    assert_eq!(f.dispatches(), 0);
    assert!(
        !ev.default_prevented() && !repeat.default_prevented(),
        "an unhandled Space must not be consumed"
    );
    f.teardown();
}

#[page_test]
fn a_focusable_without_tabindex_under_a_handler_falls_through() {
    // A keyboard-focusable scroll container inside a clickable card: the
    // browser focuses it on its own, and Space there is a page-down, not an
    // activation of the card (desktop's `tabindex`-only rule).
    let f = Fixture::mount(|scope, rid| {
        let card = rid_element(scope, "div", "card", rid, &[]);
        let scroller = scope.create_element("div");
        scroller.set_attribute("id", "scroller");
        scroller.set_attribute("style", "overflow: auto; height: 20px");
        let filler = scope.create_element("div");
        filler.set_attribute("style", "height: 200px");
        scroller.append_child(&filler);
        card.append_child(&scroller);
        card
    });
    let scroller = f.el("scroller");
    let ev = keydown(&scroller, " ", false);
    assert_eq!(
        f.dispatches(),
        0,
        "Space on a focusable without tabindex must not activate the card"
    );
    assert!(!ev.default_prevented(), "and must be left to the browser");
    f.teardown();
}

#[page_test]
fn enter_in_a_text_input_under_a_handler_does_not_activate_it() {
    // Enter in a text field is a submit gesture (the `data-onsubmit` path),
    // never an activation of the surrounding clickable.
    let f = Fixture::mount(|scope, rid| {
        let wrapper = rid_element(scope, "div", "wrap", rid, &[]);
        let input = scope.create_element("input");
        input.set_attribute("id", "inp");
        input.set_attribute("type", "text");
        wrapper.append_child(&input);
        wrapper
    });
    let input = f.el("inp");
    input.focus().unwrap();
    keydown(&input, "Enter", false);
    assert_eq!(
        f.dispatches(),
        0,
        "Enter in a text field must not activate its ancestor"
    );
    f.teardown();
}

#[page_test]
fn a_tabindex_node_inside_an_editable_host_does_not_activate() {
    // Keys inside an editing host are the editor's, whatever sits inside it.
    let f = Fixture::mount(|scope, rid| {
        let host = scope.create_element("div");
        host.set_attribute("contenteditable", "true");
        let node = rid_element(scope, "div", "node", rid, &[("tabindex", "0")]);
        host.append_child(&node);
        host
    });
    let node = f.el("node");
    keydown(&node, "Enter", false);
    assert_eq!(f.dispatches(), 0);
    f.teardown();
}

#[page_test]
fn a_contenteditable_false_node_still_activates() {
    // `contenteditable="false"` is an opt-out of editing, not a text control.
    let f = Fixture::mount(|scope, rid| {
        rid_element(
            scope,
            "div",
            "node",
            rid,
            &[("tabindex", "0"), ("contenteditable", "false")],
        )
    });
    let node = f.el("node");
    node.focus().unwrap();
    keydown(&node, "Enter", false);
    assert_eq!(
        f.dispatches(),
        1,
        "a non-editable tabindex node must activate by keyboard"
    );
    f.teardown();
}

#[page_test]
fn enter_on_a_native_button_is_left_to_the_browser() {
    // The browser synthesises the click for a <button>; the keydown path must
    // stay out of it or the button would fire twice. Dispatching the keydown
    // alone (no click) must therefore dispatch nothing.
    let f = Fixture::mount(|scope, rid| rid_element(scope, "button", "btn", rid, &[]));
    let btn = f.el("btn");
    btn.focus().unwrap();
    let enter = keydown(&btn, "Enter", false);
    let space = keydown(&btn, " ", false);
    assert_eq!(
        f.dispatches(),
        0,
        "the keydown path must not activate a natively activatable element"
    );
    assert!(!enter.default_prevented() && !space.default_prevented());
    f.teardown();
}

#[page_test]
fn space_on_a_link_dispatches_through_rinch_and_enter_is_left_to_the_browser() {
    // Browser activation is per (element, key): <a href> activates on Enter
    // only, so Space on a focused NavLink goes through the keydown path
    // (desktop parity), consumed so the page does not scroll.
    let f = Fixture::mount(|scope, rid| {
        rid_element(scope, "a", "link", rid, &[("href", "#somewhere")])
    });
    let link = f.el("link");
    link.focus().unwrap();
    let space = keydown(&link, " ", false);
    assert_eq!(f.dispatches(), 1, "Space on a link must activate it");
    assert!(space.default_prevented(), "and must not scroll the page");
    let enter = keydown(&link, "Enter", false);
    assert_eq!(
        f.dispatches(),
        1,
        "Enter on a link is the browser's: its synthesised click dispatches, the keydown does not"
    );
    assert!(
        !enter.default_prevented(),
        "so that the link still navigates"
    );
    f.teardown();
}
