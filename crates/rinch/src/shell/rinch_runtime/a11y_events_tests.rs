//! A screen reader's actions, through the runtime as the adapter's thread
//! delivers them (`A11yAction` for a window), carried out on the page.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use accesskit::{Action, ActionData, ActionRequest, NodeId, TreeId};
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_macros::rsx;

use super::layer_drain_2829_tests::NoOsLoop;
use super::*;
use crate::app::FocusTarget;

#[derive(Default)]
struct Heard {
    clicks: Cell<u32>,
    card_clicks: Cell<u32>,
    disabled_clicks: Cell<u32>,
    keys: RefCell<Vec<String>>,
    input: RefCell<Vec<String>>,
}

thread_local! {
    static HEARD: Rc<Heard> = Rc::new(Heard::default());
    static NODES: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn component(__scope: &mut RenderScope) -> NodeHandle {
    let heard = HEARD.with(Rc::clone);
    let (h1, h2, h3, h4) = (heard.clone(), heard.clone(), heard.clone(), heard.clone());
    let h5 = heard;
    let root = rsx! {
        div {
            button { onclick: move || h1.clicks.set(h1.clicks.get() + 1), "Save" }
            button {
                disabled: true,
                onclick: move || h2.disabled_clicks.set(h2.disabled_clicks.get() + 1),
                "Gone"
            }
            div {
                role: "slider",
                tabindex: "0",
                aria-label: "Volume",
                style: "width: 100px; height: 20px",
                onkeydown: move |k| {
                    h3.keys.borrow_mut().push(k.key.clone());
                    true
                },
            }
            input {
                aria-label: "Name",
                style: "width: 200px; height: 30px",
                oninput: move |v: String| h4.input.borrow_mut().push(v),
            }
            div {
                onclick: move || h5.card_clicks.set(h5.card_clicks.get() + 1),
                p { "Open the card" }
            }
        }
    };
    NODES.with(|n| *n.borrow_mut() = root.children().iter().map(|c| c.node_id().0).collect());
    root
}

/// A runtime whose window has an assistive technology attached, and the
/// page's button, disabled button, slider, field and clickable card.
fn runtime() -> (RinchRuntime, [u64; 5], Rc<Heard>) {
    let mut runtime = RinchRuntime::new("t", 640, 480, component, &[]);
    runtime.main.app.mount_component(640.0, 480.0);
    runtime.main.app.resolve_and_repaint(640.0, 480.0);
    runtime.main.a11y = Some(crate::a11y::WindowA11y::attached_for_tests(
        1,
        &runtime.main.app,
    ));
    let nodes = NODES.with(|n| n.borrow().clone());
    (runtime, nodes.try_into().unwrap(), HEARD.with(Rc::clone))
}

fn request(action: Action, node: u64, data: Option<ActionData>) -> ActionRequest {
    ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: NodeId(node + 1),
        data,
    }
}

fn act(runtime: &mut RinchRuntime, request: ActionRequest) {
    runtime.apply_a11y_action(WindowRole::Main, request, &NoOsLoop);
}

#[test]
fn a_click_runs_the_buttons_handler_and_a_disabled_one_offers_none() {
    let (mut runtime, [button, disabled, _, _, _], heard) = runtime();
    act(&mut runtime, request(Action::Click, button, None));
    assert_eq!(heard.clicks.get(), 1);
    assert_eq!(runtime.main.app.focus_target, FocusTarget::Node(button));
    act(&mut runtime, request(Action::Click, disabled, None));
    assert_eq!(heard.disabled_clicks.get(), 0);
}

#[test]
fn focus_moves_the_keyboard_focus() {
    let (mut runtime, [_, _, slider, _, _], _) = runtime();
    act(&mut runtime, request(Action::Focus, slider, None));
    assert_eq!(runtime.main.app.focus_target, FocusTarget::Node(slider));
}

#[test]
fn increment_and_decrement_are_arrow_keys_on_the_focused_control() {
    let (mut runtime, [_, _, slider, _, _], heard) = runtime();
    act(&mut runtime, request(Action::Increment, slider, None));
    act(&mut runtime, request(Action::Decrement, slider, None));
    assert_eq!(runtime.main.app.focus_target, FocusTarget::Node(slider));
    assert_eq!(*heard.keys.borrow(), ["ArrowUp", "ArrowDown"]);
}

#[test]
fn set_value_replaces_the_text_as_typing_does() {
    let (mut runtime, [_, _, _, field, _], heard) = runtime();
    act(
        &mut runtime,
        request(
            Action::SetValue,
            field,
            Some(ActionData::Value("Ada".into())),
        ),
    );
    act(
        &mut runtime,
        request(
            Action::SetValue,
            field,
            Some(ActionData::Value("Grace".into())),
        ),
    );
    assert_eq!(*heard.input.borrow(), ["Ada", "Grace"]);
    act(
        &mut runtime,
        request(
            Action::SetValue,
            field,
            Some(ActionData::Value(String::new().into())),
        ),
    );
    assert_eq!(heard.input.borrow().last().map(String::as_str), Some(""));
}

#[test]
fn an_action_a_node_does_not_offer_is_dropped() {
    let (mut runtime, [button, _, slider, _, _], heard) = runtime();
    // A button has no value to set, a slider is not clicked.
    act(
        &mut runtime,
        request(
            Action::SetValue,
            button,
            Some(ActionData::Value("x".into())),
        ),
    );
    act(&mut runtime, request(Action::Click, slider, None));
    assert_eq!(heard.clicks.get(), 0);
    assert!(heard.keys.borrow().is_empty());
    assert_eq!(runtime.main.app.focus_target, FocusTarget::None);
}

#[test]
fn a_control_disabled_since_the_tree_was_sent_is_not_clicked() {
    let (mut runtime, [button, _, _, _, _], heard) = runtime();
    // Its handler (or anything else) disabled it before the next sync.
    {
        let doc = runtime.main.app.doc.clone().unwrap();
        let mut d = doc.borrow_mut();
        rinch_core::dom::DomContent::set_attribute(
            &mut *d,
            rinch_core::dom::NodeId(button),
            "disabled",
            "",
        );
    }
    act(&mut runtime, request(Action::Click, button, None));
    assert_eq!(heard.clicks.get(), 0);
    assert_eq!(runtime.main.app.focus_target, FocusTarget::None);
}

#[test]
fn a_click_on_text_inside_a_clickable_card_runs_the_cards_handler() {
    // Chrome's "click ancestor" (#3683): the text offers `Click`, and the
    // shell carries it to the nearest handler, as Enter on it would.
    let (mut runtime, [_, _, _, _, card], heard) = runtime();
    let text = {
        let doc = runtime.main.app.doc.clone().unwrap();
        let d = doc.borrow();
        let p = d.tree.nodes[card].children[0];
        d.tree.nodes[p].children[0]
    };
    act(&mut runtime, request(Action::Click, text, None));
    assert_eq!(heard.card_clicks.get(), 1);
}

thread_local! {
    static FIELDSET_CLICKS: Rc<Cell<u32>> = Rc::new(Cell::new(0));
    static FIELDSET_NODES: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// A clickable card holding a disabled fieldset: a span in its body, and a
/// button with text inside.
fn fieldset_card(__scope: &mut RenderScope) -> NodeHandle {
    let clicks = FIELDSET_CLICKS.with(Rc::clone);
    let span = rsx! { span { "In the body" } };
    let button = rsx! { button { "Off" } };
    let fieldset = rsx! { fieldset { disabled: true } };
    fieldset.append_child(&span);
    fieldset.append_child(&button);
    let card = rsx! { div { onclick: move || clicks.set(clicks.get() + 1) } };
    card.append_child(&fieldset);
    FIELDSET_NODES.with(|n| n.set((span.node_id().0, button.node_id().0)));
    card
}

/// A disabled fieldset disables its controls only: a click on the text in
/// its body reaches the card's handler, as a mouse click does in Chrome
/// (#3762), and one on the text inside its disabled button does not.
#[test]
fn a_click_inside_a_disabled_fieldset_reaches_the_cards_handler_except_through_its_controls() {
    let mut runtime = RinchRuntime::new("t", 640, 480, fieldset_card, &[]);
    runtime.main.app.mount_component(640.0, 480.0);
    runtime.main.app.resolve_and_repaint(640.0, 480.0);
    runtime.main.a11y = Some(crate::a11y::WindowA11y::attached_for_tests(
        1,
        &runtime.main.app,
    ));
    let (span, button) = FIELDSET_NODES.with(Cell::get);
    let first_text = |runtime: &RinchRuntime, n: u64| {
        let doc = runtime.main.app.doc.clone().unwrap();
        let d = doc.borrow();
        d.tree.nodes[n].children[0]
    };
    let clicks = FIELDSET_CLICKS.with(Rc::clone);
    let in_body = first_text(&runtime, span);
    act(&mut runtime, request(Action::Click, in_body, None));
    assert_eq!(clicks.get(), 1);
    let in_button = first_text(&runtime, button);
    act(&mut runtime, request(Action::Click, in_button, None));
    act(&mut runtime, request(Action::Click, button, None));
    assert_eq!(clicks.get(), 1);
}

thread_local! {
    static SCROLL_NODES: Cell<(u64, u64)> = const { Cell::new((0, 0)) };
}

/// A scroller with a disabled button below its fold.
fn disabled_below_the_fold(__scope: &mut RenderScope) -> NodeHandle {
    let button = rsx! { button { disabled: true, style: "height: 20px", "Off" } };
    let scroller = rsx! {
        div {
            style: "height: 100px; overflow: auto",
            div { style: "height: 1000px" }
        }
    };
    scroller.append_child(&button);
    SCROLL_NODES.with(|n| n.set((scroller.node_id().0, button.node_id().0)));
    scroller
}

/// `ScrollIntoView` does not depend on the disabled state (#3773): the tree
/// offers it on a disabled control, and the shell scrolls it into view, as
/// Chrome does.
#[test]
fn a_disabled_control_is_scrolled_into_view() {
    let mut runtime = RinchRuntime::new("t", 640, 480, disabled_below_the_fold, &[]);
    runtime.main.app.mount_component(640.0, 480.0);
    runtime.main.app.resolve_and_repaint(640.0, 480.0);
    runtime.main.a11y = Some(crate::a11y::WindowA11y::attached_for_tests(
        1,
        &runtime.main.app,
    ));
    let (scroller, button) = SCROLL_NODES.with(Cell::get);
    let offset = |runtime: &RinchRuntime| {
        runtime.main.app.doc.as_ref().unwrap().borrow().tree.nodes[scroller]
            .scroll_offset
            .1
    };
    assert_eq!(offset(&runtime), 0.0);
    act(&mut runtime, request(Action::ScrollIntoView, button, None));
    runtime.main.app.resolve_and_repaint(640.0, 480.0);
    assert!(
        offset(&runtime) > 900.0,
        "scrolled to the button: {}",
        offset(&runtime)
    );
}
