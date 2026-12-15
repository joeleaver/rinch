//! A script's `focus()` shows the `:focus-visible` ring unless the last focus
//! the user moved was the pointer's, or a key was pressed since (#3440), as in
//! Chrome: Blink's `MatchesFocusVisiblePseudoClass` is `!last_focus_from_mouse
//! || HadKeyboardEvent`, and `Document::SetFocusedElement` records the type of
//! a user's focus only when an element gains it. Each answer was measured in
//! Chrome 159 on Linux, with `focus()` on a button afterwards.
//!
//! `App::startup_focus_ring(false)` (`set_startup_focus_ring_default`, which
//! `App::run` calls before it makes the window's app) turns the ring off for
//! a script focus made before the user first moves the focus.

use rinch::prelude::*;
use rinch::testing::TestApp;
use rinch_core::dom::FocusIntoPolicy;

const VP: (u32, u32) = (800, 600);

/// How the app focuses `#two` as it starts, if it does.
#[derive(Clone, Copy, PartialEq)]
enum Startup {
    Nothing,
    /// `focus()` while the component is built.
    Focus,
    /// `autofocus` on `#two`.
    Autofocus,
}

/// `#one`, `#open` and `#two` buttons and `#plain`, a div that takes no
/// focus, then `#panel` holding the `#inside` button. A click on `#open`
/// moves the focus into `#panel` (`focus_into`, an opening overlay's
/// focusing steps).
fn mount(startup: Startup) -> TestApp {
    TestApp::builder(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let panel = scope.create_element("div");
        panel.set_attribute("id", "panel");
        let inside = scope.create_element("button");
        inside.set_attribute("id", "inside");
        inside.set_attribute("style", "width: 100px; height: 30px;");
        panel.append_child(&inside);
        for (id, tag) in [
            ("one", "button"),
            ("open", "button"),
            ("plain", "div"),
            ("two", "button"),
        ] {
            let node = scope.create_element(tag);
            node.set_attribute("id", id);
            node.set_attribute("style", "width: 100px; height: 30px;");
            root.append_child(&node);
            if id == "open" {
                let panel = panel.clone();
                let handler = scope
                    .register_handler(move || panel.focus_into(FocusIntoPolicy::FirstFocusable));
                node.set_attribute("data-rid", &handler.0.to_string());
            }
            if id == "two" {
                match startup {
                    Startup::Nothing => {}
                    Startup::Focus => node.focus(),
                    Startup::Autofocus => node.set_attribute("autofocus", ""),
                }
            }
        }
        root.append_child(&panel);
        root
    })
    .size(VP.0, VP.1)
    .mount()
}

fn focused_id(t: &TestApp) -> Option<String> {
    t.focused().and_then(|n| n.get_attribute("id"))
}

fn ring_id(t: &TestApp) -> Option<String> {
    t.query(":focus-visible")
        .and_then(|n| n.get_attribute("id"))
}

/// The script focus the tests make, on `#two`.
fn script_focus(t: &mut TestApp) {
    t.focus("#two");
    assert_eq!(focused_id(t).as_deref(), Some("two"), "positive control");
}

/// Turns the startup ring off for apps made on this thread, and back on (the
/// default) when dropped, so a failing test leaves it on for the next.
struct StartupRingOff;

impl StartupRingOff {
    fn new() -> Self {
        rinch::app::set_startup_focus_ring_default(false);
        Self
    }
}

impl Drop for StartupRingOff {
    fn drop(&mut self) {
        rinch::app::set_startup_focus_ring_default(true);
    }
}

/// No interaction at all: Chrome rings a script focus, made after the first
/// frame or as the component is built, and an `autofocus` element.
#[test]
fn a_script_focus_before_any_interaction_shows_the_ring() {
    let mut t = mount(Startup::Nothing);
    script_focus(&mut t);
    assert_eq!(ring_id(&t).as_deref(), Some("two"), "Chrome: the ring");

    for startup in [Startup::Focus, Startup::Autofocus] {
        let t = mount(startup);
        assert_eq!(focused_id(&t).as_deref(), Some("two"), "positive control");
        assert_eq!(ring_id(&t).as_deref(), Some("two"), "Chrome: the ring");
    }
}

/// A click on a plain area that gives nothing the focus moves no user focus,
/// so the ring still shows.
#[test]
fn a_click_that_focuses_nothing_leaves_the_ring() {
    let mut t = mount(Startup::Nothing);
    t.click_on("#plain");
    script_focus(&mut t);
    assert_eq!(ring_id(&t).as_deref(), Some("two"), "Chrome: the ring");
}

/// A click that focuses `#two`, Tab, then a click on a plain area that
/// blurs the tabbed-to button: the click ends the keyboard modality, but a
/// blur records no focus type, so the last user focus is still Tab's (not
/// the first click's).
#[test]
fn tab_then_a_blurring_click_leaves_the_ring() {
    let mut t = mount(Startup::Nothing);
    t.click_on("#two");
    t.press_key("Tab");
    assert_eq!(
        focused_id(&t).as_deref(),
        Some("inside"),
        "positive control"
    );
    t.click_on("#plain");
    assert_ne!(
        focused_id(&t).as_deref(),
        Some("inside"),
        "the click blurred it"
    );
    script_focus(&mut t);
    assert_eq!(ring_id(&t).as_deref(), Some("two"), "Chrome: the ring");
}

/// A click that focuses a button, then one that blurs it: the last user
/// focus is the pointer's, and no key came after it, so no ring. (Passes
/// before #3440 too: the control for the three above.)
#[test]
fn a_pointer_focus_then_a_blurring_click_shows_no_ring() {
    let mut t = mount(Startup::Nothing);
    t.click_on("#one");
    assert_eq!(focused_id(&t).as_deref(), Some("one"), "positive control");
    t.click_on("#plain");
    script_focus(&mut t);
    assert_eq!(ring_id(&t), None, "Chrome: no ring");
}

/// `startup_focus_ring(false)`: a script focus before the user moves the
/// focus, after the first frame or as the component is built, shows no ring;
/// a key press still lights it.
#[test]
fn startup_focus_ring_off_rings_no_startup_focus() {
    let _off = StartupRingOff::new();
    let mut t = mount(Startup::Nothing);
    script_focus(&mut t);
    assert_eq!(ring_id(&t), None, "turned off: no ring");

    let t = mount(Startup::Autofocus);
    assert_eq!(focused_id(&t).as_deref(), Some("two"), "positive control");
    assert_eq!(ring_id(&t), None, "turned off: no ring on autofocus");

    let mut t = mount(Startup::Focus);
    assert_eq!(focused_id(&t).as_deref(), Some("two"), "positive control");
    assert_eq!(ring_id(&t), None, "turned off: no ring");

    t.press_key("x");
    t.focus("#one");
    assert_eq!(focused_id(&t).as_deref(), Some("one"), "positive control");
    assert_eq!(ring_id(&t).as_deref(), Some("one"), "after a key: the ring");
}

/// `startup_focus_ring(false)` covers only the time before the user moves the
/// focus: after Tab, a blurring click leaves the ring, as by default.
#[test]
fn startup_focus_ring_off_ends_with_the_first_user_focus() {
    let _off = StartupRingOff::new();
    let mut t = mount(Startup::Nothing);
    t.press_key("Tab");
    assert_eq!(focused_id(&t).as_deref(), Some("one"), "positive control");
    t.click_on("#plain");
    script_focus(&mut t);
    assert_eq!(
        ring_id(&t).as_deref(),
        Some("two"),
        "the ring, as by default"
    );
}

/// A focus moved into a subtree (`focus_into`, as an opening overlay does)
/// follows the same rule as `focus()`: from a click, no ring; from Enter on
/// the focused button, the ring. (Blink's dialog focusing steps call
/// `Focus()` with no user focus type, so `MatchesFocusVisiblePseudoClass`
/// decides as for a script's focus.)
#[test]
fn a_focus_into_follows_the_script_focus_rule() {
    let mut t = mount(Startup::Nothing);
    t.click_on("#open");
    assert_eq!(
        focused_id(&t).as_deref(),
        Some("inside"),
        "positive control"
    );
    assert_eq!(ring_id(&t), None, "from a click: no ring");

    let mut t = mount(Startup::Nothing);
    t.press_key("Tab");
    t.press_key("Tab");
    assert_eq!(focused_id(&t).as_deref(), Some("open"), "positive control");
    t.press_key("Enter");
    assert_eq!(
        focused_id(&t).as_deref(),
        Some("inside"),
        "positive control"
    );
    assert_eq!(
        ring_id(&t).as_deref(),
        Some("inside"),
        "from a key: the ring"
    );
}

/// `#one`, a rich-text editor (`#ed`), `#plain` and `#two`, in that order.
fn mount_with_editor() -> TestApp {
    TestApp::builder(|scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let one = scope.create_element("button");
        one.set_attribute("id", "one");
        one.set_attribute("style", "width: 100px; height: 30px;");
        root.append_child(&one);
        let handle = rinch::editor::create_editor();
        assert!(handle.load_html("<p>text</p>"));
        let ed = handle.mount(scope);
        ed.set_attribute("id", "ed");
        // A Tab stop only with a `tabindex`, on desktop.
        ed.set_attribute("tabindex", "0");
        ed.set_attribute("style", "width: 200px; height: 60px;");
        root.append_child(&ed);
        for (id, tag) in [("plain", "div"), ("two", "button")] {
            let node = scope.create_element(tag);
            node.set_attribute("id", id);
            node.set_attribute("style", "width: 100px; height: 30px;");
            root.append_child(&node);
        }
        root
    })
    .size(VP.0, VP.1)
    .mount()
}

/// Tab onto a rich-text editor is the keyboard's focus too (#3455), though
/// the editor's claim sets no DOM focused node: a click on `#one`, Tab into
/// the editor, then a click on a plain area that blurs it leaves the last
/// user focus Tab's, so a script focus shows the ring. Without the click on
/// `#one` first, the ring would show for the startup rule alone.
#[test]
fn tab_onto_an_editor_then_a_blurring_click_leaves_the_ring() {
    let mut t = mount_with_editor();
    t.click_on("#one");
    assert_eq!(focused_id(&t).as_deref(), Some("one"), "positive control");
    t.press_key("Tab");
    assert_eq!(
        focused_id(&t).as_deref(),
        Some("ed"),
        "Tab reached the editor"
    );
    t.click_on("#plain");
    assert_ne!(
        focused_id(&t).as_deref(),
        Some("ed"),
        "the click blurred the editor"
    );
    script_focus(&mut t);
    assert_eq!(ring_id(&t).as_deref(), Some("two"), "Chrome: the ring");
}

/// The control for the test above: the same steps with a click into the
/// editor in place of Tab leave the pointer's focus last, so no ring.
#[test]
fn a_click_into_an_editor_then_a_blurring_click_shows_no_ring() {
    let mut t = mount_with_editor();
    t.click_on("#one");
    t.click_on("#ed");
    assert_eq!(focused_id(&t).as_deref(), Some("ed"), "positive control");
    t.click_on("#plain");
    assert_ne!(focused_id(&t).as_deref(), Some("ed"));
    script_focus(&mut t);
    assert_eq!(ring_id(&t), None, "Chrome: no ring");
}
