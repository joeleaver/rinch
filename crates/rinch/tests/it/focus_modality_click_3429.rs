//! A pointer press ends the keyboard modality only when it moves the focus
//! (#3429), as in Chrome: Blink clears `HadKeyboardEvent` in
//! `Element::SetFocused` for a focus change of type `kMouse`, so a press on
//! the focused element, on a plain area while nothing is focused, or one
//! whose `mousedown` is prevented (`data-nofocus` here), leaves a script's
//! `focus()` afterwards showing the ring. Each case's answer was measured in
//! Chrome 159 on Linux, with a click handler calling `focus()` on another
//! button.

use rinch::prelude::*;
use rinch::testing::TestApp;

const VP: (u32, u32) = (800, 600);

/// `#one` and `#two` focusable; `#plain` a div that takes no focus and
/// `#nofocus` a `data-nofocus` one. A click on `#one`, `#plain` or
/// `#nofocus` focuses `#two` from its handler while `armed` is set.
fn mount() -> (TestApp, Signal<bool>) {
    let armed = Signal::new(false);
    let t = TestApp::builder(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let two = scope.create_element("button");
        two.set_attribute("id", "two");
        let mut nodes = Vec::new();
        for (id, tag) in [("one", "button"), ("plain", "div"), ("nofocus", "div")] {
            let node = scope.create_element(tag);
            node.set_attribute("id", id);
            node.set_attribute("style", "width: 100px; height: 30px;");
            if id == "nofocus" {
                node.set_attribute("data-nofocus", "");
            }
            let to = two.clone();
            let handler = scope.register_handler(move || {
                if armed.get() {
                    armed.set(false);
                    to.focus();
                }
            });
            node.set_attribute("data-rid", &handler.0.to_string());
            nodes.push(node);
        }
        two.set_attribute("style", "width: 100px; height: 30px;");
        for node in &nodes {
            root.append_child(node);
        }
        root.append_child(&two);
        root
    })
    .size(VP.0, VP.1)
    .mount();
    (t, armed)
}

fn focused_id(t: &TestApp) -> Option<String> {
    t.focused().and_then(|n| n.get_attribute("id"))
}

fn ring_id(t: &TestApp) -> Option<String> {
    t.query(":focus-visible")
        .and_then(|n| n.get_attribute("id"))
}

/// A key, then a click on a plain area with nothing focused: the click
/// moves no focus, and the handler's `focus()` shows the ring. (The issue's
/// case. The pointer focused and blurred `#one` first, so the ring comes
/// from the key, not from there being no pointer focus yet.)
#[test]
fn a_click_that_moves_no_focus_keeps_the_keyboard_modality() {
    let (mut t, armed) = mount();
    t.click_on("#one");
    t.click_on("#plain");
    assert_eq!(focused_id(&t).as_deref(), Some("plain"));
    t.press_key("x");
    armed.set(true);
    t.click_on("#plain");
    assert_eq!(focused_id(&t).as_deref(), Some("two"), "positive control");
    assert_eq!(ring_id(&t).as_deref(), Some("two"), "Chrome: the ring");
}

/// A key, then a click on the element that already has the focus.
#[test]
fn a_click_on_the_focused_element_keeps_the_keyboard_modality() {
    let (mut t, armed) = mount();
    t.click_on("#one");
    assert_eq!(focused_id(&t).as_deref(), Some("one"));
    t.press_key("x");
    armed.set(true);
    t.click_on("#one");
    assert_eq!(focused_id(&t).as_deref(), Some("two"), "positive control");
    assert_eq!(ring_id(&t).as_deref(), Some("two"), "Chrome: the ring");
}

/// A key, then a `data-nofocus` click (Chrome: a prevented `mousedown`),
/// which leaves the focus where it is.
#[test]
fn a_nofocus_click_keeps_the_keyboard_modality() {
    let (mut t, armed) = mount();
    t.click_on("#one");
    t.press_key("x");
    armed.set(true);
    t.click_on("#nofocus");
    assert_eq!(focused_id(&t).as_deref(), Some("two"), "positive control");
    assert_eq!(ring_id(&t).as_deref(), Some("two"), "Chrome: the ring");
}

/// A key, then a click on a plain area that blurs the focused element: the
/// pointer moved the focus, so no ring. And a key, then a click that
/// focuses an element, is the same (`context_menu_2170`'s
/// `a_script_focus_shows_the_ring_only_after_a_key` pins that one too).
#[test]
fn a_click_that_moves_the_focus_ends_the_keyboard_modality() {
    let (mut t, armed) = mount();
    t.click_on("#one");
    t.press_key("x");
    armed.set(true);
    t.click_on("#plain");
    assert_eq!(focused_id(&t).as_deref(), Some("two"), "positive control");
    assert_eq!(ring_id(&t), None, "Chrome: a blur by the pointer, no ring");

    t.click_on("#plain");
    t.press_key("x");
    armed.set(true);
    t.click_on("#one");
    assert_eq!(focused_id(&t).as_deref(), Some("two"));
    assert_eq!(ring_id(&t), None, "Chrome: a focus by the pointer, no ring");
}
