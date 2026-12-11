//! A `set_selection_range` made in a key handler applies before the next key
//! (issue #3347). The keys of one platform batch are routed with no frame
//! between them, as a fast typist's or `type_text`'s are; a selection a
//! handler set used to wait for the frame, behind them, and the caret jumped
//! back once they had been typed. A browser's `setSelectionRange` applies at
//! once.

use super::*;
use rinch_core::dom::SelectionDirection;
use rinch_core::events::KeyEventData;
use rinch_core::reactive::Signal;
use rinch_macros::rsx;

const VP: (u32, u32) = (800, 600);

/// One key's press, with its text, and no frame after it.
fn press(app: &mut RinchApp, key: KeyCode, text: &str) {
    app.handle_event(
        PlatformEvent::KeyDown {
            key,
            logical_key: None,
            text: Some(text.to_string()),
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Unknown,
        },
        VP,
        1.0,
    );
}

/// The field's text and caret (the selection's head), in bytes.
fn text_and_caret(app: &RinchApp, field: u64) -> (String, usize) {
    assert_eq!(
        app.focused_input_node_id,
        Some(field),
        "the field is focused"
    );
    let state = app.focused_input_state.as_ref().expect("focused field");
    (state.document.to_text(), state.selection.head.0)
}

fn mount(f: impl Fn(&mut RenderScope) -> NodeHandle + 'static) -> RinchApp {
    let mut app = RinchApp::new(f);
    app.mount_component(VP.0 as f32, VP.1 as f32);
    app.resolve_and_repaint(VP.0 as f32, VP.1 as f32);
    app
}

/// The issue's panel: a key typed in the section starts the field's text,
/// focuses the field and puts its caret at the end. Typing "cargo" in one
/// batch leaves the caret at 5, so the next key is appended.
#[test]
fn a_handlers_selection_applies_before_the_next_queued_key() {
    let ids: Rc<RefCell<Option<(NodeHandle, u64)>>> = Rc::new(RefCell::new(None));
    let ids_in = ids.clone();
    let mut app = mount(move |__scope: &mut RenderScope| {
        let text = Signal::new(String::new());
        let field = rsx! {
            input {
                style: "width: 200px; height: 30px",
                value: {move || text.get()},
                oninput: move |v: String| text.set(v),
            }
        };
        let handle = field.clone();
        let field_id = field.node_id();
        let section = rsx! {
            section {
                tabindex: "-1",
                onkeydown: move |key: &KeyEventData| {
                    if !key.is_down()
                        || key.target == Some(handle.node_id())
                        || key.key.chars().count() != 1
                    {
                        return false;
                    }
                    text.update(|t| t.push_str(&key.key));
                    handle.focus();
                    let end = text.with(|t| t.encode_utf16().count());
                    handle.set_selection_range(end, end, SelectionDirection::Forward);
                    true
                },
                p { "Click here, then type" }
                {field}
            }
        };
        *ids_in.borrow_mut() = Some((section.clone(), field_id.0));
        section
    });
    let (section, field) = ids.borrow_mut().take().expect("ids");
    section.focus();
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
    assert_eq!(app.focus_target, FocusTarget::Node(section.node_id().0));

    for (code, ch) in [
        (KeyCode::KeyC, "c"),
        (KeyCode::KeyA, "a"),
        (KeyCode::KeyR, "r"),
        (KeyCode::KeyG, "g"),
        (KeyCode::KeyO, "o"),
    ] {
        press(&mut app, code, ch);
    }
    assert_eq!(text_and_caret(&app, field), ("cargo".to_string(), 5));

    // The frame the batch ends with leaves the caret where it is.
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
    press(&mut app, KeyCode::KeyZ, "Z");
    assert_eq!(text_and_caret(&app, field), ("cargoZ".to_string(), 6));
}

/// A focused field's own `onkeydown` that moves the caret and lets the key
/// through: the key's text goes in at the new caret, as in a browser, where
/// `setSelectionRange` in a keydown listener moves the caret before the key's
/// default inserts.
#[test]
fn a_selection_set_in_the_fields_own_keydown_applies_to_that_key() {
    let ids: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let ids_in = ids.clone();
    let mut app = mount(move |__scope: &mut RenderScope| {
        let text = Signal::new(String::from("abc"));
        let field = rsx! {
            input {
                style: "width: 200px; height: 30px",
                value: {move || text.get()},
                oninput: move |v: String| text.set(v),
            }
        };
        let handle = field.clone();
        // Every "!" goes in at the start of the field.
        let field_in = field.clone();
        let root = rsx! {
            div {
                onkeydown: move |key: &KeyEventData| {
                    if key.is_down() && key.key == "!" {
                        handle.set_selection_range(0, 0, SelectionDirection::Forward);
                    }
                    false
                },
                {field_in}
            }
        };
        *ids_in.borrow_mut() = Some(field);
        root
    });
    let field = ids.borrow_mut().take().expect("field");
    let id = field.node_id().0;
    field.focus();
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
    assert_eq!(text_and_caret(&app, id), ("abc".to_string(), 3));

    press(&mut app, KeyCode::Digit1, "!");
    assert_eq!(text_and_caret(&app, id), ("!abc".to_string(), 1));
    press(&mut app, KeyCode::KeyX, "x");
    assert_eq!(text_and_caret(&app, id), ("!xabc".to_string(), 2));
}

/// A handler that writes the field's value and then places the caret in it
/// (a snippet inserted with the caret inside its `()`): the selection indexes
/// the new value, and the new value stays. The drain after the handler runs
/// before the frame adopts the write, so applying the selection there must
/// adopt it first (review of #3347).
#[test]
fn a_selection_set_after_a_value_write_in_the_same_handler_keeps_the_write() {
    let ids: Rc<RefCell<Option<NodeHandle>>> = Rc::new(RefCell::new(None));
    let ids_in = ids.clone();
    let mut app = mount(move |__scope: &mut RenderScope| {
        let text = Signal::new(String::from("foo"));
        let field = rsx! {
            input {
                style: "width: 200px; height: 30px",
                value: {move || text.get()},
                oninput: move |v: String| text.set(v),
            }
        };
        let handle = field.clone();
        let field_in = field.clone();
        let root = rsx! {
            div {
                onkeydown: move |key: &KeyEventData| {
                    if key.is_down() && key.key == "(" {
                        text.set(String::from("foo()"));
                        handle.set_selection_range(4, 4, SelectionDirection::Forward);
                        return true;
                    }
                    false
                },
                {field_in}
            }
        };
        *ids_in.borrow_mut() = Some(field);
        root
    });
    let field = ids.borrow_mut().take().expect("field");
    let id = field.node_id().0;
    field.focus();
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
    assert_eq!(text_and_caret(&app, id), ("foo".to_string(), 3));

    press(&mut app, KeyCode::Digit9, "(");
    assert_eq!(text_and_caret(&app, id), ("foo()".to_string(), 4));
    app.handle_event(PlatformEvent::AboutToWait, VP, 1.0);
    assert_eq!(text_and_caret(&app, id), ("foo()".to_string(), 4));
    press(&mut app, KeyCode::KeyX, "x");
    assert_eq!(text_and_caret(&app, id), ("foo(x)".to_string(), 5));
}
