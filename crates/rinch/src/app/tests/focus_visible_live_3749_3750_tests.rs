//! `:focus-visible` on the element that already has the focus follows
//! Chrome's live predicate (#3749, #3750).
//!
//! Blink matches `:focus-visible` on the focused element as
//! `!last_focus_from_mouse || had_keyboard_event`, evaluated each time, and
//! only a focus change of type `kMouse` resets either half (see
//! `focus_modality.rs`). So a key press after a pointer focus rings the
//! focused element, and a press that moves no focus keeps a ring that is
//! there. Every expectation below is Chrome 159's, measured with trusted
//! input (Playwright) on the same markup:
//!
//! - click a checkbox, then Shift (its keydown alone), Space, ArrowDown, `a`,
//!   Escape or CapsLock: `:focus-visible`; Control, Alt or Meta alone, or
//!   Ctrl+C or Alt+A: not;
//! - click a button, Shift: ringed; click it again: still ringed; click a
//!   checkbox, Shift, click a plain `<div>` (blur), click the checkbox: not;
//! - Tab to a button, then a left, right or middle press on it, or a press on
//!   a span inside it, or on a `<div>` whose `mousedown` is prevented: still
//!   focused and ringed; Tab to a checkbox and click it: ringed; Tab to it
//!   and click its label: focused, not ringed.

use super::*;
use std::cell::Cell;

const VP: (u32, u32) = (800, 600);

/// The fixture's nodes.
struct Ids {
    button: u64,
    span: u64,
    checkbox: u64,
    label: u64,
    plain: u64,
    nofocus: u64,
}

/// A `<button>` with a span inside, a checkbox and its label, a plain
/// `<div>` and a `data-nofocus` one, each on its own line.
fn mount() -> (RinchApp, Ids) {
    let ids: Rc<Cell<Option<[u64; 6]>>> = Rc::new(Cell::new(None));
    let ids_in = ids.clone();
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        let line = "display: block; width: 200px; height: 30px";
        let button = scope.create_element("button");
        button.set_attribute("style", line);
        let span = scope.create_element("span");
        span.set_attribute("style", "display: inline-block; width: 60px; height: 20px");
        button.append_child(&span);
        let checkbox = scope.create_element("input");
        checkbox.set_attribute("type", "checkbox");
        checkbox.set_attribute("id", "c");
        checkbox.set_attribute("style", "display: block; width: 20px; height: 20px");
        let label = scope.create_element("label");
        label.set_attribute("for", "c");
        label.set_attribute("style", line);
        let plain = scope.create_element("div");
        plain.set_attribute("style", line);
        let nofocus = scope.create_element("div");
        nofocus.set_attribute("style", line);
        nofocus.set_attribute("data-nofocus", "");
        for node in [&button, &checkbox, &label, &plain, &nofocus] {
            root.append_child(node);
        }
        ids_in.set(Some(
            [&button, &span, &checkbox, &label, &plain, &nofocus].map(|n| n.node_id().0),
        ));
        root
    });
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    let [button, span, checkbox, label, plain, nofocus] = ids.get().expect("ids at mount");
    let ids = Ids {
        button,
        span,
        checkbox,
        label,
        plain,
        nofocus,
    };
    (app, ids)
}

fn event(app: &mut RinchApp, event: PlatformEvent) {
    app.handle_event(event, VP, 1.0);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
}

fn press_with(app: &mut RinchApp, node: u64, button: MouseButton) {
    let (x, y) = {
        let d = app.doc.as_ref().unwrap().borrow();
        let (x, y, w, h) = super::hit_testing::painted_element_box(&d.tree, node);
        assert!(w > 0.0 && h > 0.0, "node {node} has a box");
        (x + w / 2.0, y + h / 2.0)
    };
    event(app, PlatformEvent::MouseDown { x, y, button });
    event(app, PlatformEvent::MouseUp { x, y, button });
}

fn press(app: &mut RinchApp, node: u64) {
    press_with(app, node, MouseButton::Left);
}

/// A key's press and release: `logical` is the DOM key string.
fn key(app: &mut RinchApp, code: KeyCode, logical: &str, modifiers: Modifiers) {
    let text = (logical.chars().count() == 1).then(|| logical.to_string());
    event(
        app,
        PlatformEvent::KeyDown {
            key: code,
            logical_key: Some(logical.to_string()),
            text,
            modifiers,
            repeat: KeyRepeat::Fresh,
        },
    );
    event(
        app,
        PlatformEvent::KeyUp {
            key: code,
            logical_key: Some(logical.to_string()),
            modifiers,
        },
    );
}

fn tab(app: &mut RinchApp) {
    key(app, KeyCode::Tab, "Tab", Modifiers::default());
}

/// Tab until `node` has the focus.
fn tab_to(app: &mut RinchApp, node: u64) {
    for _ in 0..6 {
        tab(app);
        if bits(app, node).0 {
            return;
        }
    }
    panic!("Tab never reached node {node}");
}

/// `(is_focused, is_focus_visible)` for a node.
fn bits(app: &RinchApp, node: u64) -> (bool, bool) {
    let d = app.doc.as_ref().unwrap().borrow();
    let n = d.tree.get(node).unwrap();
    (n.is_focused, n.is_focus_visible)
}

/// #3749: after a click focus, a key that counts as the keyboard rings the
/// focused checkbox; Control, Alt or Meta alone, or a chord with one, does
/// not. Shift is pressed and released alone.
#[test]
fn a_key_after_a_click_rings_the_focused_checkbox_as_chrome_does() {
    let none = Modifiers::default();
    let ctrl = Modifiers { ctrl: true, ..none };
    let alt = Modifiers { alt: true, ..none };
    let cases: [(KeyCode, &str, Modifiers, bool); 12] = [
        (KeyCode::ShiftLeft, "Shift", none, true),
        (KeyCode::Space, " ", none, true),
        (KeyCode::ArrowDown, "ArrowDown", none, true),
        (KeyCode::KeyA, "a", none, true),
        (KeyCode::Escape, "Escape", none, true),
        (KeyCode::Other, "CapsLock", none, true),
        (
            KeyCode::KeyA,
            "A",
            Modifiers {
                shift: true,
                ..none
            },
            true,
        ),
        (KeyCode::ControlLeft, "Control", none, false),
        (KeyCode::AltLeft, "Alt", none, false),
        (KeyCode::Other, "Meta", none, false),
        (KeyCode::KeyC, "c", ctrl, false),
        (KeyCode::KeyA, "a", alt, false),
    ];
    for (code, logical, modifiers, ringed) in cases {
        let (mut app, ids) = mount();
        press(&mut app, ids.checkbox);
        assert_eq!(
            bits(&app, ids.checkbox),
            (true, false),
            "the click: {logical}"
        );
        key(&mut app, code, logical, modifiers);
        assert_eq!(
            bits(&app, ids.checkbox),
            (true, ringed),
            "{logical} with {modifiers:?}"
        );
    }
}

/// #3749 and #3750 together: a clicked button rings on Shift and keeps the
/// ring through another click on it; a blur and a new click start over.
#[test]
fn a_rung_click_focus_lasts_until_the_focus_moves() {
    let (mut app, ids) = mount();
    press(&mut app, ids.button);
    assert_eq!(bits(&app, ids.button), (true, false));
    key(&mut app, KeyCode::ShiftLeft, "Shift", Modifiers::default());
    assert_eq!(bits(&app, ids.button), (true, true), "Shift rings it");
    press(&mut app, ids.button);
    assert_eq!(
        bits(&app, ids.button),
        (true, true),
        "a second click keeps it"
    );

    let (mut app, ids) = mount();
    press(&mut app, ids.checkbox);
    key(&mut app, KeyCode::ShiftLeft, "Shift", Modifiers::default());
    assert_eq!(bits(&app, ids.checkbox), (true, true));
    press(&mut app, ids.plain);
    assert_eq!(
        bits(&app, ids.checkbox),
        (false, false),
        "the blur drops it"
    );
    press(&mut app, ids.checkbox);
    assert_eq!(
        bits(&app, ids.checkbox),
        (true, false),
        "a new click focus starts unringed"
    );
}

/// #3750: after Tab, a press that moves no focus keeps the ring: any
/// button on the focused element, a press on a child of it, or a prevented
/// (`data-nofocus`) press elsewhere.
#[test]
fn a_press_that_moves_no_focus_keeps_the_ring() {
    for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
        let (mut app, ids) = mount();
        tab_to(&mut app, ids.button);
        assert_eq!(bits(&app, ids.button), (true, true));
        press_with(&mut app, ids.button, button);
        assert_eq!(bits(&app, ids.button), (true, true), "{button:?}");
    }

    let (mut app, ids) = mount();
    tab_to(&mut app, ids.button);
    press(&mut app, ids.span);
    assert_eq!(bits(&app, ids.button), (true, true), "a press on its span");

    let (mut app, ids) = mount();
    tab_to(&mut app, ids.button);
    press(&mut app, ids.nofocus);
    assert_eq!(bits(&app, ids.button), (true, true), "a data-nofocus press");

    let (mut app, ids) = mount();
    tab_to(&mut app, ids.checkbox);
    press(&mut app, ids.checkbox);
    assert_eq!(
        bits(&app, ids.checkbox),
        (true, true),
        "a press on the checkbox"
    );
}

/// #3750's other half: a press that moves the focus drops the ring. A
/// press on the focused checkbox's label moves it off the input before the
/// label's activation focuses it again, so it ends focused and unringed.
#[test]
fn a_press_that_moves_the_focus_drops_the_ring() {
    let (mut app, ids) = mount();
    tab_to(&mut app, ids.checkbox);
    press(&mut app, ids.label);
    assert_eq!(bits(&app, ids.checkbox), (true, false), "the label press");

    let (mut app, ids) = mount();
    tab_to(&mut app, ids.button);
    press(&mut app, ids.plain);
    assert_eq!(bits(&app, ids.button), (false, false), "the blur");

    let (mut app, ids) = mount();
    tab_to(&mut app, ids.button);
    press(&mut app, ids.checkbox);
    assert_eq!(bits(&app, ids.button), (false, false));
    assert_eq!(
        bits(&app, ids.checkbox),
        (true, false),
        "a press on another control"
    );
}
