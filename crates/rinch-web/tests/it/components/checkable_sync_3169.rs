//! Issue #3169: a checkbox, switch or radio whose checked state the app renders
//! keeps its native `.checked` equal to that state through every way of
//! toggling it, and runs the app's handler once per toggle.
//!
//! The bug: the press ran the label's `onchange` on `pointerdown`, the effect
//! wrote the new state onto `.checked`, and the gesture's trailing click — on
//! the input, or forwarded to it by the wrapping `<label>` — toggled it back.
//! The class (the visible box) was right, `.checked` and `:checked` inverted.
//!
//! As in `focus/label_onclick_2033.rs`, a test can only dispatch untrusted
//! events, and `__force_trusted_clicks(true)` makes the click gate read them as
//! trusted. A dispatched click toggles a checkbox and is forwarded by a label in
//! Chrome and Firefox alike; each press asserts, as a positive control, that a
//! click reached the input (so the browser's own toggle really happened).

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::Closure;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

const HOST_MARKER: &str = "data-test-host-3169";

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    /// How many clicks reached an `<input>` (the browser's toggle ran).
    input_clicks: Rc<Cell<u32>>,
    listener: Closure<dyn FnMut(web_sys::Event)>,
}

impl Fixture {
    fn mount(build: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) -> Self {
        rinch_web::__reset_activation_state();
        if let Ok(stale) = document().query_selector_all(&format!("[{HOST_MARKER}]")) {
            for i in 0..stale.length() {
                if let Some(el) = stale
                    .item(i)
                    .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
                {
                    el.remove();
                }
            }
        }
        let host = document().create_element("div").unwrap();
        host.set_attribute(HOST_MARKER, "").unwrap();
        document().body().unwrap().append_child(&host).unwrap();
        let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), build);
        let input_clicks = Rc::new(Cell::new(0));
        let count = input_clicks.clone();
        let listener = Closure::<dyn FnMut(web_sys::Event)>::new(move |e: web_sys::Event| {
            if e.target()
                .is_some_and(|t| t.dyn_ref::<web_sys::HtmlInputElement>().is_some())
            {
                count.set(count.get() + 1);
            }
        });
        document()
            .add_event_listener_with_callback_and_bool(
                "click",
                listener.as_ref().unchecked_ref(),
                true,
            )
            .unwrap();
        rinch_web::__force_trusted_clicks(true);
        Self {
            root,
            host,
            input_clicks,
            listener,
        }
    }

    fn query(&self, selector: &str) -> web_sys::HtmlElement {
        self.host
            .query_selector(selector)
            .unwrap()
            .unwrap_or_else(|| panic!("no {selector}"))
            .dyn_into()
            .unwrap()
    }

    fn input(&self, selector: &str) -> web_sys::HtmlInputElement {
        self.query(selector).dyn_into().unwrap()
    }

    /// A mouse press on `selector`, then the next task (the gesture is over),
    /// asserting that a click reached an input.
    async fn press(&self, selector: &str) {
        let before = self.input_clicks.get();
        mouse_press(&self.query(selector));
        assert_eq!(
            self.input_clicks.get(),
            before + 1,
            "positive control: the press on {selector} clicked the input once"
        );
        next_task().await;
    }

    /// What Space on the focused input (or assistive technology) produces: a
    /// pointer-less click on the input itself.
    async fn keyboard_click(&self, selector: &str) {
        self.query(selector).click();
        next_task().await;
    }

    fn teardown(self) {
        let _ = document().remove_event_listener_with_callback_and_bool(
            "click",
            self.listener.as_ref().unchecked_ref(),
            true,
        );
        rinch_web::__reset_activation_state();
        self.root.unmount();
        self.host.remove();
    }
}

fn pointer_event(el: &web_sys::Element, name: &str) {
    let r = el.get_bounding_client_rect();
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type("mouse");
    init.set_button(0);
    init.set_buttons(if name == "pointerdown" { 1 } else { 0 });
    init.set_client_x((r.x() + r.width() / 2.0) as i32);
    init.set_client_y((r.y() + r.height() / 2.0) as i32);
    let ev = web_sys::PointerEvent::new_with_event_init_dict(name, &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

/// A mouse press on `el` as the browser delivers it: `pointerdown`,
/// `pointerup`, then the detail-1 `click` (which toggles a checkbox it lands
/// on, and which a label forwards to its control).
fn mouse_press(el: &web_sys::Element) {
    pointer_event(el, "pointerdown");
    pointer_event(el, "pointerup");
    let r = el.get_bounding_client_rect();
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_detail(1);
    init.set_client_x((r.x() + r.width() / 2.0) as i32);
    init.set_client_y((r.y() + r.height() / 2.0) as i32);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("click", &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

async fn next_task() {
    let promise = js_sys::Promise::new(&mut |resolve, _reject| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 0)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(promise).await.unwrap();
}

/// The rendered state of a checkable input: the live property, what CSS
/// matches, and the content attribute rinch wrote.
fn rendered(input: &web_sys::HtmlInputElement) -> (bool, bool, bool) {
    (
        input.checked(),
        input.matches(":checked").unwrap(),
        input.has_attribute("checked"),
    )
}

fn assert_state(input: &web_sys::HtmlInputElement, want: bool, what: &str) {
    assert_eq!(
        rendered(input),
        (want, want, want),
        "{what}: (.checked, :checked, [checked]) follow the app's state {want}"
    );
}

/// An app-controlled toggle: `(state, handler runs)`.
type Toggle = (Signal<bool>, Rc<Cell<u32>>);

/// What a mounted app hands back to the test.
type Slot<T> = Rc<RefCell<Option<T>>>;

/// Mount a `Checkbox` (`switch == false`) or a `Switch` bound to a signal.
/// `toggles` false makes a handler that refuses the change.
fn mount_toggle(switch: bool, toggles: bool) -> (Fixture, Toggle) {
    let out: Slot<Toggle> = Rc::default();
    let o = out.clone();
    let f = Fixture::mount(move |__scope| {
        let on = Signal::new(false);
        let runs = Rc::new(Cell::new(0u32));
        *o.borrow_mut() = Some((on, runs.clone()));
        let onchange = move || {
            runs.set(runs.get() + 1);
            if toggles {
                on.update(|v| *v = !*v);
            }
        };
        if switch {
            rsx! {
                Switch {
                    label: "Wi-Fi",
                    description: "Wireless",
                    checked_fn: move || on.get(),
                    onchange: onchange,
                }
            }
        } else {
            rsx! {
                Checkbox {
                    label: "News",
                    description: "Weekly",
                    checked_fn: move || on.get(),
                    onchange: onchange,
                }
            }
        }
    });
    let toggle = out.borrow().clone().unwrap();
    (f, toggle)
}

/// Every place a press can land on a checkbox or switch, each pressed twice
/// (on, then off), then two keyboard activations.
async fn presses_follow_the_state(switch: bool) {
    let kind = if switch { "switch" } else { "checkbox" };
    let (f, (on, runs)) = mount_toggle(switch, true);
    let input_sel = format!(".rinch-{kind}__input");
    let input = f.input(&input_sel);
    assert_state(&input, false, "initially");
    let parts = [
        format!(".rinch-{kind}__label"),
        format!(".rinch-{kind}__description"),
        input_sel.clone(),
        format!("label.rinch-{kind}"),
    ];
    let mut expected_runs = 0;
    for part in &parts {
        for _ in 0..2 {
            let want = !on.get();
            f.press(part).await;
            expected_runs += 1;
            assert_eq!(on.get(), want, "a press on {part} toggled the state");
            assert_eq!(
                runs.get(),
                expected_runs,
                "onchange ran once for the press on {part}"
            );
            assert_state(&input, want, &format!("after a press on {part}"));
        }
    }
    for _ in 0..2 {
        let want = !on.get();
        f.keyboard_click(&input_sel).await;
        expected_runs += 1;
        assert_eq!(on.get(), want, "a keyboard activation toggled the state");
        assert_eq!(
            runs.get(),
            expected_runs,
            "onchange ran once for the keyboard activation"
        );
        assert_state(&input, want, "after a keyboard activation");
    }
    f.teardown();
}

#[page_test]
async fn a_checkbox_input_follows_its_state_through_every_press() {
    presses_follow_the_state(false).await;
}

#[page_test]
async fn a_switch_input_follows_its_state_through_every_press() {
    presses_follow_the_state(true).await;
}

/// A handler that refuses the change leaves the control unchanged, by mouse or
/// by keyboard: the browser's own toggle does not stand in for the app.
async fn a_refused_toggle_changes_nothing(switch: bool) {
    let kind = if switch { "switch" } else { "checkbox" };
    let (f, (on, runs)) = mount_toggle(switch, false);
    let input_sel = format!(".rinch-{kind}__input");
    let input = f.input(&input_sel);
    f.press(&format!(".rinch-{kind}__label")).await;
    f.press(&input_sel).await;
    f.keyboard_click(&input_sel).await;
    assert_eq!(runs.get(), 3, "the handler ran for each activation");
    assert!(!on.get());
    assert_state(&input, false, "after refused activations");
    f.teardown();
}

#[page_test]
async fn a_refused_checkbox_toggle_leaves_the_input_unchecked() {
    a_refused_toggle_changes_nothing(false).await;
}

#[page_test]
async fn a_refused_switch_toggle_leaves_the_input_unchecked() {
    a_refused_toggle_changes_nothing(true).await;
}

/// Two radios bound to one selection. `selects` false refuses every change.
fn mount_radios(selects: bool) -> (Fixture, Signal<&'static str>, Rc<Cell<u32>>) {
    let out: Slot<(Signal<&'static str>, Rc<Cell<u32>>)> = Rc::default();
    let o = out.clone();
    let f = Fixture::mount(move |__scope| {
        let sel = Signal::new("a");
        let runs = Rc::new(Cell::new(0u32));
        *o.borrow_mut() = Some((sel, runs.clone()));
        let (ra, rb) = (runs.clone(), runs);
        rsx! {
            RadioGroup {
                label: "Size",
                div {
                    id: "ra",
                    Radio {
                        name: "size3169",
                        value: "a",
                        label: "Small",
                        checked_fn: move || sel.get() == "a",
                        onchange: move || { ra.set(ra.get() + 1); if selects { sel.set("a") } },
                    }
                }
                div {
                    id: "rb",
                    Radio {
                        name: "size3169",
                        value: "b",
                        label: "Large",
                        checked_fn: move || sel.get() == "b",
                        onchange: move || { rb.set(rb.get() + 1); if selects { sel.set("b") } },
                    }
                }
            }
        }
    });
    let (sel, runs) = out.borrow().clone().unwrap();
    (f, sel, runs)
}

fn assert_radios(f: &Fixture, sel: &str, what: &str) {
    assert_state(
        &f.input("#ra input"),
        sel == "a",
        &format!("radio a {what}"),
    );
    assert_state(
        &f.input("#rb input"),
        sel == "b",
        &format!("radio b {what}"),
    );
}

#[page_test]
async fn radio_inputs_follow_the_selection_through_presses_and_keys() {
    let (f, sel, runs) = mount_radios(true);
    assert_radios(&f, "a", "initially");
    f.press("#rb .rinch-radio__label").await;
    assert_eq!((sel.get(), runs.get()), ("b", 1));
    assert_radios(&f, "b", "after a press on b's label");
    f.press("#ra input").await;
    assert_eq!((sel.get(), runs.get()), ("a", 2));
    assert_radios(&f, "a", "after a press on a's input");
    f.keyboard_click("#rb input").await;
    assert_eq!((sel.get(), runs.get()), ("b", 3));
    assert_radios(&f, "b", "after a keyboard activation of b");
    f.teardown();
}

#[page_test]
async fn a_refused_radio_selection_keeps_the_group_as_the_app_has_it() {
    let (f, sel, runs) = mount_radios(false);
    f.press("#rb .rinch-radio__label").await;
    f.press("#rb input").await;
    f.keyboard_click("#rb input").await;
    assert_eq!((sel.get(), runs.get()), ("a", 3));
    assert_radios(&f, "a", "after refused selections of b");
    f.teardown();
}

#[page_test]
async fn a_raw_checkbox_bound_to_state_inside_a_clickable_label_follows_it() {
    // The same shape in raw markup: `checked:` bound, the handler on the label.
    let out: Slot<Signal<bool>> = Rc::default();
    let o = out.clone();
    let f = Fixture::mount(move |__scope| {
        let on = Signal::new(false);
        *o.borrow_mut() = Some(on);
        rsx! {
            label {
                onclick: move || on.update(|v| *v = !*v),
                input { r#type: "checkbox", checked: {move || on.get()} }
                span { class: "text", "Raw" }
            }
        }
    });
    let on = out.borrow().unwrap();
    let input = f.input("input");
    f.press(".text").await;
    assert!(on.get());
    assert_state(&input, true, "after a press on the text");
    f.press("input").await;
    assert!(!on.get());
    assert_state(&input, false, "after a press on the input");
    f.teardown();
}

#[page_test]
async fn a_raw_checkbox_with_no_checked_binding_still_toggles_natively() {
    // Nothing writes its `checked`, so the browser's toggle is all there is.
    let runs = Rc::new(Cell::new(0u32));
    let r = runs.clone();
    let f = Fixture::mount(move |__scope| {
        rsx! {
            label {
                onclick: move || r.set(r.get() + 1),
                input { r#type: "checkbox" }
                span { class: "text", "Free" }
            }
        }
    });
    let input = f.input("input");
    f.press(".text").await;
    assert_eq!(runs.get(), 1);
    assert!(input.checked(), "the label's forward toggled it");
    f.keyboard_click("input").await;
    assert_eq!(runs.get(), 2);
    assert!(!input.checked(), "the keyboard click toggled it back");
    f.teardown();
}

#[page_test]
async fn a_checkbox_change_repeating_its_last_report_is_still_delivered() {
    // The `change` listener skips a value equal to the last one it committed
    // (the Enter duplicate of #226). A checkbox reports "true"/"false", so a
    // toggle after the app moved the box repeats its last report: checked by
    // the user ("true"), unchecked by the app, checked by the user ("true").
    let out: Slot<Toggle> = Rc::default();
    let o = out.clone();
    let f = Fixture::mount(move |__scope| {
        let on = Signal::new(false);
        let changes = Rc::new(Cell::new(0u32));
        *o.borrow_mut() = Some((on, changes.clone()));
        rsx! {
            input {
                r#type: "checkbox",
                checked: {move || on.get()},
                onchange: move |v: String| { changes.set(changes.get() + 1); on.set(v == "true") },
            }
        }
    });
    let (on, changes) = out.borrow().clone().unwrap();
    let input = f.input("input");
    f.keyboard_click("input").await;
    assert_eq!((changes.get(), on.get()), (1, true), "the user checked it");
    on.set(false);
    assert_state(&input, false, "after the app unchecked it");
    f.keyboard_click("input").await;
    assert_eq!(
        (changes.get(), on.get()),
        (2, true),
        "the user's second check is delivered, though it reports \"true\" again"
    );
    assert_state(&input, true, "after the user checked it again");
    f.teardown();
}

#[page_test]
async fn a_self_reporting_checkbox_in_a_clickable_row_keeps_the_native_toggle() {
    // The checkbox reports its own state through `onchange`, which reads
    // `.checked` after the browser's toggle; the row's `onclick` is another
    // handler. Undoing the toggle would make every check report "false".
    let out: Slot<Toggle> = Rc::default();
    let o = out.clone();
    let f = Fixture::mount(move |__scope| {
        let on = Signal::new(false);
        let rows = Rc::new(Cell::new(0u32));
        *o.borrow_mut() = Some((on, rows.clone()));
        rsx! {
            div {
                class: "row",
                onclick: move || rows.set(rows.get() + 1),
                input {
                    r#type: "checkbox",
                    checked: {move || on.get()},
                    onchange: move |v: String| on.set(v == "true"),
                }
            }
        }
    });
    let (on, rows) = out.borrow().clone().unwrap();
    let input = f.input("input");
    f.press("input").await;
    assert_eq!((on.get(), rows.get()), (true, 1));
    assert_state(&input, true, "after a press on the row's checkbox");
    f.keyboard_click("input").await;
    assert_eq!((on.get(), rows.get()), (false, 2));
    assert_state(&input, false, "after a keyboard activation");
    f.teardown();
}

#[page_test]
async fn a_static_checked_with_an_onclick_stays_as_written() {
    // A static `checked:` is a write too: the box is the app's, and it never
    // moves, as on desktop, where nothing toggles natively. Both literals reach
    // the backend (`false` as a removal).
    let runs = Rc::new(Cell::new(0u32));
    let r = runs.clone();
    let f = Fixture::mount(move |__scope| {
        let (r1, r2) = (r.clone(), r);
        rsx! {
            div {
                label {
                    id: "on",
                    onclick: move || r1.set(r1.get() + 1),
                    input { r#type: "checkbox", checked: true }
                    span { class: "t1", "On" }
                }
                label {
                    id: "off",
                    onclick: move || r2.set(r2.get() + 1),
                    input { r#type: "checkbox", checked: false }
                    span { class: "t2", "Off" }
                }
            }
        }
    });
    f.press(".t1").await;
    f.press("#off input").await;
    f.keyboard_click("#on input").await;
    f.keyboard_click("#off input").await;
    assert_eq!(runs.get(), 4, "each activation ran its handler");
    assert_state(&f.input("#on input"), true, "a static checked: true");
    assert_state(&f.input("#off input"), false, "a static checked: false");
    f.teardown();
}
