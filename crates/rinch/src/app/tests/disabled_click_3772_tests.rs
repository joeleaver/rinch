//! A click on, or inside, a disabled form control stops at the control: its
//! own handler and those above it do not run (#3772), those inside it do
//! (#3945).
//!
//! Measured in Chrome 159 with a real mouse and touch: a click on a disabled
//! `<button>`, or on a span inside one, runs neither the button's own `onclick`
//! nor the card's above it, and does run the span's own and a link's inside
//! the button; a press on one child released on another runs nothing. A click
//! on a disabled `<input>` in a disabled fieldset runs nothing. A click
//! on the text in a disabled fieldset's body, on its first legend's button,
//! or inside a `<div disabled>` or a `data-disabled` element (neither is a
//! form control) reaches the handlers. The rule is
//! `rinch_dom::click_handler_from`'s, which keyboard activation and the
//! accessibility tree's `Click` follow too.

use super::*;
use std::cell::{Cell, RefCell};

#[derive(Default)]
struct Ids {
    in_button: u64,
    button: u64,
    in_body: u64,
    body_input: u64,
    legend_button: u64,
    in_div_disabled: u64,
    in_data_disabled: u64,
    focusable_in_button: u64,
    /// A focusable span inside a link with a handler inside the disabled
    /// button.
    in_inner_handler: u64,
}

/// What ran, by name, in order.
type Log = Rc<RefCell<Vec<&'static str>>>;

fn handler(log: &Log, name: &'static str) -> String {
    let log = log.clone();
    rinch_core::events::register_handler(Rc::new(move || log.borrow_mut().push(name))).to_string()
}

fn mount() -> (RinchApp, Ids, Log) {
    let log: Log = Rc::default();
    let ids: Rc<Cell<Option<Ids>>> = Rc::default();
    let (log_in, ids_in) = (log.clone(), ids.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let block = "display: block; width: 200px; height: 24px";
        let el = |scope: &mut RenderScope, tag: &str| {
            let e = scope.create_element(tag);
            e.set_attribute("style", block);
            e
        };
        let card = scope.create_element("div");
        card.set_attribute("data-rid", &handler(&log_in, "card"));

        let button = scope.create_element("button");
        // Its height is its three children's, so each is hit inside it.
        button.set_attribute("style", "display: block; width: 200px; padding: 0");
        button.set_attribute("disabled", "");
        button.set_attribute("data-rid", &handler(&log_in, "button"));
        let in_button = el(scope, "span");
        in_button.append_child(&scope.create_text("Off"));
        button.append_child(&in_button);
        let focusable_in_button = el(scope, "span");
        focusable_in_button.set_attribute("tabindex", "0");
        button.append_child(&focusable_in_button);
        let inner_handler = el(scope, "a");
        inner_handler.set_attribute("href", "#x");
        let log_link = log_in.clone();
        let inner = rinch_core::events::register_handler(Rc::new(move || {
            assert_eq!(rinch_core::events::click_link().as_deref(), Some("#x"));
            log_link.borrow_mut().push("inner");
        }));
        inner_handler.set_attribute("data-rid", &inner.to_string());
        let in_inner_handler = el(scope, "span");
        in_inner_handler.set_attribute("tabindex", "0");
        inner_handler.append_child(&in_inner_handler);
        button.append_child(&inner_handler);
        card.append_child(&button);

        let fieldset = scope.create_element("fieldset");
        fieldset.set_attribute("disabled", "");
        let legend = scope.create_element("legend");
        let legend_button = el(scope, "button");
        legend_button.set_attribute("data-rid", &handler(&log_in, "legend"));
        legend.append_child(&legend_button);
        fieldset.append_child(&legend);
        let in_body = el(scope, "span");
        in_body.append_child(&scope.create_text("Body"));
        fieldset.append_child(&in_body);
        let body_input = el(scope, "input");
        fieldset.append_child(&body_input);
        card.append_child(&fieldset);

        let div_disabled = el(scope, "div");
        div_disabled.set_attribute("disabled", "");
        let in_div_disabled = el(scope, "span");
        div_disabled.append_child(&in_div_disabled);
        card.append_child(&div_disabled);

        let data_disabled = el(scope, "div");
        data_disabled.set_attribute("data-disabled", "");
        let in_data_disabled = el(scope, "span");
        data_disabled.append_child(&in_data_disabled);
        card.append_child(&data_disabled);

        ids_in.set(Some(Ids {
            in_button: in_button.node_id().0,
            button: button.node_id().0,
            in_body: in_body.node_id().0,
            body_input: body_input.node_id().0,
            legend_button: legend_button.node_id().0,
            in_div_disabled: in_div_disabled.node_id().0,
            in_data_disabled: in_data_disabled.node_id().0,
            focusable_in_button: focusable_in_button.node_id().0,
            in_inner_handler: in_inner_handler.node_id().0,
        }));
        card
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let ids = ids.take().expect("mounted");
    (app, ids, log)
}

fn click_center(app: &mut RinchApp, id: u64) {
    let (x, y) = {
        let d = app.doc.as_ref().unwrap().borrow();
        let (ax, ay, w, h) = painted_element_box(&d.tree, id);
        (ax + w / 2.0, ay + h / 2.0)
    };
    for event in [
        PlatformEvent::MouseDown {
            x,
            y,
            button: MouseButton::Left,
        },
        PlatformEvent::MouseUp {
            x,
            y,
            button: MouseButton::Left,
        },
    ] {
        app.handle_event(event, (800, 600), 1.0);
    }
}

/// What a click on `id` ran.
fn clicked(id: impl Fn(&Ids) -> u64) -> Vec<&'static str> {
    let (mut app, ids, log) = mount();
    click_center(&mut app, id(&ids));
    log.take()
}

#[test]
fn a_click_on_or_inside_a_disabled_control_stops_at_the_control() {
    assert_eq!(
        clicked(|i| i.in_button),
        Vec::<&str>::new(),
        "a span in a disabled button"
    );
    assert_eq!(
        clicked(|i| i.button),
        Vec::<&str>::new(),
        "the disabled button"
    );
    assert_eq!(
        clicked(|i| i.body_input),
        Vec::<&str>::new(),
        "an input a disabled fieldset disables"
    );
    assert_eq!(
        clicked(|i| i.in_inner_handler),
        ["inner"],
        "a link's handler inside the disabled button"
    );
}

#[test]
fn a_click_elsewhere_in_a_disabled_fieldset_or_a_non_control_reaches_the_handlers() {
    assert_eq!(
        clicked(|i| i.in_body),
        ["card"],
        "the text in a fieldset's body"
    );
    assert_eq!(
        clicked(|i| i.legend_button),
        ["legend"],
        "the first legend's button"
    );
    assert_eq!(
        clicked(|i| i.in_div_disabled),
        ["card"],
        "inside a <div disabled>"
    );
    assert_eq!(
        clicked(|i| i.in_data_disabled),
        ["card"],
        "inside a data-disabled div"
    );
}

/// Enter on a focused node inside a disabled button does what a click there
/// does: the keyboard walk stops at the control too.
#[test]
fn keyboard_activation_inside_a_disabled_control_stops_at_the_control() {
    let (mut app, ids, log) = mount();
    app.activate_focused_node(ids.focusable_in_button, 800.0, 600.0);
    assert!(log.borrow().is_empty(), "ran {:?}", log.borrow());
    // One with a handler between it and the control runs that.
    app.activate_focused_node(ids.in_inner_handler, 800.0, 600.0);
    assert_eq!(log.take(), ["inner"]);
    // Positive control: the same walk from the fieldset's body text reaches
    // the card.
    app.activate_focused_node(ids.in_body, 800.0, 600.0);
    assert_eq!(*log.borrow(), ["card"]);
}

/// A control disabled by the press's own focus change (a blurred field's
/// `onchange` disabling the submit button) is not clicked: the claim is
/// checked again on the tree after the commit, from the node pressed, so a
/// handler above the button is refused as well as the button's own, and one
/// on the label pressed inside it runs. `with_handler` names the element that
/// has one.
fn commit_disables_the_pressed_button(with_handler: &'static str) -> Vec<&'static str> {
    let log: Log = Rc::default();
    let ids: Rc<Cell<(u64, u64)>> = Rc::default();
    let (log_in, ids_in) = (log.clone(), ids.clone());
    let mut app = RinchApp::new(move |scope: &mut RenderScope| {
        let root = scope.create_element("div");
        if with_handler == "card" {
            root.set_attribute("data-rid", &handler(&log_in, "card"));
        }
        let field = scope.create_element("input");
        field.set_attribute("style", "display: block; width: 200px; height: 30px");
        let submit = scope.create_element("button");
        submit.set_attribute("style", "display: block; width: 200px; padding: 0");
        let inside = scope.create_element("span");
        inside.set_attribute("style", "display: block; height: 30px");
        submit.append_child(&inside);
        for (name, el) in [("submit", &submit), ("inside", &inside)] {
            if with_handler == name {
                el.set_attribute("data-rid", &handler(&log_in, name));
            }
        }
        let oninput = rinch_core::events::register_input_handler(
            rinch_core::events::InputCallback::new(|_: String| {}),
        );
        field.set_attribute("data-oninput", &oninput.to_string());
        let (log_c, submit_c) = (log_in.clone(), submit.clone());
        let onchange = rinch_core::events::register_input_handler(
            rinch_core::events::InputCallback::new(move |_: String| {
                log_c.borrow_mut().push("change");
                submit_c.set_attribute("disabled", "");
            }),
        );
        field.set_attribute("data-onchange", &onchange.to_string());
        root.append_child(&field);
        root.append_child(&submit);
        ids_in.set((field.node_id().0, submit.node_id().0));
        root
    });
    app.mount_component(800.0, 600.0);
    app.resolve_and_repaint(800.0, 600.0);
    let (field, submit) = ids.get();
    click_center(&mut app, field);
    app.handle_event(
        PlatformEvent::KeyDown {
            key: KeyCode::KeyA,
            logical_key: None,
            text: Some("a".into()),
            modifiers: Modifiers::default(),
            repeat: KeyRepeat::Unknown,
        },
        (800, 600),
        1.0,
    );
    // The press on the field ran the card's handler, if there is one.
    log.borrow_mut().clear();
    click_center(&mut app, submit);
    log.take()
}

#[test]
fn a_button_the_blurred_fields_commit_disables_is_not_clicked() {
    assert_eq!(
        commit_disables_the_pressed_button("submit"),
        ["change"],
        "the commit ran, the button's own handler did not"
    );
    assert_eq!(
        commit_disables_the_pressed_button("card"),
        ["change"],
        "the commit ran, the card's handler above the button did not"
    );
    assert_eq!(
        commit_disables_the_pressed_button("inside"),
        ["change", "inside"],
        "the commit ran, and so did the handler below the button"
    );
}
