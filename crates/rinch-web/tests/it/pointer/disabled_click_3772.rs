//! A press on, or inside, a disabled form control runs no `data-rid` (#3772),
//! as on the desktop (`rinch/src/app/tests/disabled_click_3772_tests.rs`).
//!
//! Measured in Chrome 159 with a real mouse: a click on a span inside a
//! disabled `<button>`, or on a disabled `<input>` in a disabled fieldset,
//! sends no `click` to anyone; it does send `pointerdown` and `pointerup`,
//! and `pointerdown` is where rinch-web runs a `data-rid`. A click on the
//! text in a disabled fieldset's body, or on its first legend's button,
//! reaches the handlers. These tests dispatch the pointer events the
//! browser sends.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- pointer::disabled_click_3772::
//! ```

use std::cell::RefCell;
use std::rc::Rc;

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::dom::NodeHandle;
use rinch_core::element::ThemeProviderProps;

const HOST_ATTR: &str = "data-test-host-3772";

thread_local! {
    static PREVIOUS: RefCell<Option<rinch_web::RootHandle>> = const { RefCell::new(None) };
}

type Log = Rc<RefCell<Vec<&'static str>>>;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// Mount `build` into a fresh host, unmounting the previous test's.
fn mount(build: impl FnOnce(&mut RenderScope) -> NodeHandle + 'static) {
    PREVIOUS.with(|p| {
        if let Some(h) = p.borrow_mut().take() {
            h.unmount();
        }
    });
    while let Ok(Some(el)) = document().query_selector(&format!("[{HOST_ATTR}]")) {
        el.remove();
    }
    rinch_web::__reset_activation_state();
    let host = document().create_element("div").unwrap();
    host.set_attribute(HOST_ATTR, "true").unwrap();
    host.set_attribute(
        "style",
        "position: fixed; left: 0px; top: 0px; width: 300px",
    )
    .unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let handle = rinch_web::mount_into(&host, ThemeProviderProps::default(), build);
    PREVIOUS.with(|p| *p.borrow_mut() = Some(handle));
}

fn el(id: &str) -> web_sys::Element {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("no element #{id}"))
}

/// A card (a handler) holding a disabled button with its own handler, and a
/// disabled fieldset with a handled button in its first legend, text and an
/// input in its body.
fn card() -> Log {
    let log: Log = Rc::default();
    let l = log.clone();
    mount(move |__scope: &mut RenderScope| {
        let push = move |what: &'static str| {
            let l = l.clone();
            move || l.borrow_mut().push(what)
        };
        let (card, button, legend) = (push("card"), push("button"), push("legend"));
        rsx! {
            div { onclick: card,
                button { id: "b", disabled: true, onclick: button,
                    span { id: "bs", "Off" }
                }
                fieldset { disabled: true,
                    legend { button { id: "lb", onclick: legend, "On" } }
                    span { id: "fss", "Body" }
                    input { id: "fi" }
                }
            }
        }
    });
    log
}

fn pointer(el: &web_sys::Element, name: &str) {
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

/// What a mouse press on `#id` ran.
fn pressed(id: &str) -> Vec<&'static str> {
    let log = card();
    let target = el(id);
    pointer(&target, "pointerdown");
    pointer(&target, "pointerup");
    log.take()
}

#[page_test]
fn a_press_on_or_inside_a_disabled_control_runs_no_handler() {
    assert_eq!(
        pressed("bs"),
        Vec::<&str>::new(),
        "a span in a disabled button"
    );
    assert_eq!(pressed("b"), Vec::<&str>::new(), "the disabled button");
    assert_eq!(
        pressed("fi"),
        Vec::<&str>::new(),
        "an input a disabled fieldset disables"
    );
}

#[page_test]
fn a_press_elsewhere_in_a_disabled_fieldset_reaches_the_handlers() {
    assert_eq!(pressed("fss"), ["card"], "the text in its body");
    assert_eq!(pressed("lb"), ["legend"], "its first legend's button");
}
