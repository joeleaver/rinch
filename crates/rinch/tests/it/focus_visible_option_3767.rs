//! `NodeHandle::focus_with(FocusOptions::new().focus_visible(..))`: HTML's
//! `el.focus({ focusVisible })` (#3767). Each answer was measured in Chrome
//! 159 on Linux with trusted input (Playwright), the focus made by a script
//! after the input named:
//!
//! - `focusVisible: false` leaves the element unringed, a text field too,
//!   until it loses the focus: a key press or a click on the element itself
//!   does not ring it. Its next plain focus follows the usual rule again.
//! - `focusVisible: true` rings it, through a click on it, until it loses
//!   the focus, and whatever its `type` becomes meanwhile.
//! - Neither changes what a later plain `focus()` of another element does.
//! - On the element that already has the focus, the option changes nothing.

use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_core::dom::FocusOptions;

const VP: (u32, u32) = (800, 600);

const HTML: &str = r#"
    <button id="b" style="width: 100px; height: 30px">b</button>
    <input id="t" style="width: 150px; height: 20px">
    <div id="d" tabindex="0" style="width: 100px; height: 30px">d</div>
    <div id="p" style="width: 100px; height: 30px">plain</div>
    <button id="b2" style="width: 100px; height: 30px">b2</button>
    <div id="ce" contenteditable="true" tabindex="0" style="width: 100px; height: 30px">ce</div>
"#;

fn mount() -> TestApp {
    TestApp::builder(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        root.set_inner_html(HTML);
        root
    })
    .size(VP.0, VP.1)
    .mount()
}

const HIDDEN: FocusOptions = FocusOptions::new().focus_visible(false);
const SHOWN: FocusOptions = FocusOptions::new().focus_visible(true);

/// `(focused id, whether it matches :focus-visible)`, read the way
/// `el.matches(':focus-visible')` is.
fn state(t: &TestApp) -> (Option<String>, bool) {
    let focused = t.focused();
    let ringed = focused.as_ref().is_some_and(|f| {
        t.query_all(":focus-visible")
            .iter()
            .any(|n| n.node_id() == f.node_id())
    });
    (focused.and_then(|n| n.get_attribute("id")), ringed)
}

#[track_caller]
fn expect(t: &TestApp, id: &str, ringed: bool, case: &str) {
    assert_eq!(state(t), (Some(id.to_owned()), ringed), "{case}");
}

#[test]
fn focus_visible_false_leaves_a_text_field_unringed_until_it_loses_the_focus() {
    let mut t = mount();
    t.click_on("#b");
    t.focus_with("#t", HIDDEN);
    expect(&t, "t", false, "after a click elsewhere (Chrome: false)");
    t.press_key("Escape");
    expect(
        &t,
        "t",
        false,
        "a key press does not ring it (Chrome: false)",
    );
    t.press_key("x");
    expect(&t, "t", false, "nor does typing (Chrome: false)");
    t.click_on("#t");
    expect(&t, "t", false, "nor a click on it (Chrome: false)");

    // Positive control: the plain `focus()` of the same field rings it.
    let mut t = mount();
    t.click_on("#b");
    t.focus("#t");
    expect(
        &t,
        "t",
        true,
        "a plain focus rings a text field (Chrome: true)",
    );
}

#[test]
fn focus_visible_false_holds_before_any_interaction_and_after_tab() {
    let mut t = mount();
    t.focus_with("#t", HIDDEN);
    expect(&t, "t", false, "text field, nothing before (Chrome: false)");

    let mut t = mount();
    t.focus_with("#d", HIDDEN);
    expect(
        &t,
        "d",
        false,
        "tabindex div, nothing before (Chrome: false)",
    );
    t.press_key("Escape");
    expect(&t, "d", false, "then Escape (Chrome: false)");

    let mut t = mount();
    t.press_key("Tab");
    expect(&t, "b", true, "positive control: Tab rings the button");
    t.focus_with("#d", HIDDEN);
    expect(&t, "d", false, "after Tab (Chrome: false)");
    t.press_key("Escape");
    expect(&t, "d", false, "after Tab, then Escape (Chrome: false)");
    t.focus("#b2");
    expect(
        &t,
        "b2",
        true,
        "the next plain focus rings as after Tab (Chrome: true)",
    );

    let mut t = mount();
    t.click_on("#b");
    t.focus_with("#ce", HIDDEN);
    expect(&t, "ce", false, "a contenteditable (Chrome: false)");
}

#[test]
fn focus_visible_true_rings_after_a_click_until_the_focus_leaves() {
    let mut t = mount();
    t.click_on("#b");
    t.focus_with("#d", SHOWN);
    expect(&t, "d", true, "after a click elsewhere (Chrome: true)");
    t.click_on("#d");
    expect(&t, "d", true, "through a click on it (Chrome: true)");

    let mut t = mount();
    t.click_on("#b");
    t.focus_with("#d", SHOWN);
    t.focus("#b2");
    expect(
        &t,
        "b2",
        false,
        "a later plain focus is the pointer's rule (Chrome: false)",
    );

    let mut t = mount();
    t.click_on("#b");
    t.focus_with("#d", SHOWN);
    t.click_on("#p");
    // rinch leaves `:focus` on the plain node a press hits (Chrome blurs to
    // `<body>`); either way `#d` loses the focus.
    assert_ne!(
        state(&t).0.as_deref(),
        Some("d"),
        "a click on the plain div blurs"
    );
    t.focus("#d");
    expect(
        &t,
        "d",
        false,
        "its next plain focus is unforced (Chrome: false)",
    );
}

#[test]
fn the_option_changes_nothing_on_the_element_that_has_the_focus() {
    let mut t = mount();
    t.click_on("#t");
    expect(&t, "t", true, "a clicked text field rings (Chrome: true)");
    t.focus_with("#t", HIDDEN);
    expect(&t, "t", true, "focusVisible: false on it (Chrome: true)");

    let mut t = mount();
    t.click_on("#b");
    expect(&t, "b", false, "a clicked button is unringed");
    t.focus_with("#b", SHOWN);
    expect(&t, "b", false, "focusVisible: true on it (Chrome: false)");
}

#[test]
fn the_forced_state_ends_with_the_focus_and_outlasts_a_type_change() {
    let mut t = mount();
    t.click_on("#b");
    t.focus_with("#t", HIDDEN);
    t.click_on("#p");
    t.focus("#t");
    expect(&t, "t", true, "a blur, then a plain focus (Chrome: true)");

    let mut t = mount();
    t.click_on("#b");
    t.focus_with("#t", HIDDEN);
    t.handle("#t").set_attribute("type", "checkbox");
    t.settle();
    expect(
        &t,
        "t",
        false,
        "forced off, then a checkbox (Chrome: false)",
    );
    t.handle("#t").set_attribute("type", "text");
    t.settle();
    expect(&t, "t", false, "and a text field again (Chrome: false)");

    let mut t = mount();
    t.click_on("#b");
    t.handle("#t").set_attribute("type", "checkbox");
    t.settle();
    t.focus_with("#t", SHOWN);
    expect(&t, "t", true, "a checkbox forced on (Chrome: true)");
    t.handle("#t").set_attribute("type", "text");
    t.handle("#t").set_attribute("type", "checkbox");
    t.settle();
    expect(
        &t,
        "t",
        true,
        "through a type change and back (Chrome: true)",
    );
}

#[test]
fn options_that_ask_for_nothing_are_a_plain_focus() {
    let mut t = mount();
    t.click_on("#b");
    t.focus_with("#d", FocusOptions::new());
    expect(
        &t,
        "d",
        false,
        "a tabindex div after a click (Chrome: false)",
    );

    let mut t = mount();
    t.click_on("#b");
    t.focus_with("#t", FocusOptions::default());
    expect(
        &t,
        "t",
        true,
        "a text field after a click (Chrome `focus({})`: true)",
    );
}
