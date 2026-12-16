//! A screen reader stepping and setting native range and number inputs
//! (#3714): `Increment`/`Decrement` are their arrow keys, `SetValue` sets a
//! range as Chrome's slider takes it and types into a number.

use std::cell::RefCell;
use std::rc::Rc;

use accesskit::{Action, ActionData, ActionRequest, NodeId, TreeId};
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_macros::rsx;

use super::layer_drain_2829_tests::NoOsLoop;
use super::*;

thread_local! {
    static HEARD: Rc<RefCell<Vec<String>>> = Rc::default();
    static NODES: RefCell<Vec<u64>> = const { RefCell::new(Vec::new()) };
}

fn component(__scope: &mut RenderScope) -> NodeHandle {
    let heard = HEARD.with(Rc::clone);
    let log = move |what: &'static str| {
        let heard = heard.clone();
        move |v: String| heard.borrow_mut().push(format!("{what}:{v}"))
    };
    let root = rsx! {
        div {
            input {
                r#type: "range",
                aria-label: "Volume",
                style: "width: 200px; height: 20px",
                oninput: log("input"),
                onchange: log("change"),
            }
            input {
                r#type: "number",
                aria-label: "Count",
                style: "width: 200px; height: 30px",
                oninput: log("input"),
                onchange: log("change"),
            }
        }
    };
    NODES.with(|n| *n.borrow_mut() = root.children().iter().map(|c| c.node_id().0).collect());
    root
}

fn runtime() -> (RinchRuntime, [u64; 2], Rc<RefCell<Vec<String>>>) {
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

fn act(runtime: &mut RinchRuntime, action: Action, node: u64, data: Option<ActionData>) {
    let request = ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node: NodeId(node + 1),
        data,
    };
    runtime.apply_a11y_action(WindowRole::Main, request, &NoOsLoop);
}

fn value(runtime: &RinchRuntime, node: u64) -> Option<String> {
    let doc = runtime.main.app.doc.clone().unwrap();
    let d = doc.borrow();
    d.tree
        .get(node)
        .and_then(|n| n.attributes().get("value").map(str::to_owned))
}

fn take(heard: &RefCell<Vec<String>>) -> Vec<String> {
    std::mem::take(&mut *heard.borrow_mut())
}

#[test]
fn increment_and_decrement_step_a_native_range() {
    let (mut runtime, [range, _], heard) = runtime();
    act(&mut runtime, Action::Increment, range, None);
    assert_eq!(value(&runtime, range).as_deref(), Some("51"));
    act(&mut runtime, Action::Decrement, range, None);
    act(&mut runtime, Action::Decrement, range, None);
    assert_eq!(value(&runtime, range).as_deref(), Some("49"));
    assert_eq!(
        take(&heard),
        [
            "input:51",
            "change:51",
            "input:50",
            "change:50",
            "input:49",
            "change:49"
        ]
    );
}

#[test]
fn set_value_puts_a_range_on_its_step() {
    let (mut runtime, [range, _], heard) = runtime();
    // AT-SPI's `Value` sends a number.
    act(
        &mut runtime,
        Action::SetValue,
        range,
        Some(ActionData::NumericValue(33.3)),
    );
    assert_eq!(value(&runtime, range).as_deref(), Some("33"));
    act(
        &mut runtime,
        Action::SetValue,
        range,
        Some(ActionData::Value("150".into())),
    );
    assert_eq!(value(&runtime, range).as_deref(), Some("100"));
    // The same value again changes nothing, and fires nothing.
    act(
        &mut runtime,
        Action::SetValue,
        range,
        Some(ActionData::NumericValue(100.0)),
    );
    assert_eq!(
        take(&heard),
        ["input:33", "change:33", "input:100", "change:100"]
    );
    // Chrome sets a slider's value without moving the focus.
    assert_eq!(runtime.main.app.focus_target, crate::app::FocusTarget::None);
}

#[test]
fn increment_spins_a_number_and_set_value_types_a_numeric_value() {
    let (mut runtime, [_, number], heard) = runtime();
    act(&mut runtime, Action::Increment, number, None);
    act(&mut runtime, Action::Increment, number, None);
    assert_eq!(value(&runtime, number).as_deref(), Some("2"));
    assert_eq!(take(&heard), ["input:1", "change:1", "input:2", "change:2"]);
    act(
        &mut runtime,
        Action::SetValue,
        number,
        Some(ActionData::NumericValue(2.5)),
    );
    assert_eq!(value(&runtime, number).as_deref(), Some("2.5"));
    // Committed at once, as Chrome sets a field's value: input and change.
    assert_eq!(take(&heard), ["input:2.5", "change:2.5"]);
}
