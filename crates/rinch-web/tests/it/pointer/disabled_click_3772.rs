//! A press on, or inside, a disabled form control runs neither its `data-rid`
//! nor one above it (#3772), and does run one inside it (#3945), as on the
//! desktop (`rinch/src/app/tests/disabled_click_3772_tests.rs`).
//!
//! Measured in Chrome 159 with a real mouse and touch: a click on a span
//! inside a disabled `<button>`, or on a disabled `<input>` in a disabled
//! fieldset, sends the control and what is above it no `click`, and what is
//! below the control does get it; all of them get `pointerdown` and
//! `pointerup`, and `pointerdown` is where rinch-web runs a `data-rid`
//! (`pointerup` for a finger in a scroller). A click on the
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
        let (inner, scrolled) = (push("inner"), push("scrolled"));
        rsx! {
            div { onclick: card,
                button { id: "b", disabled: true, onclick: button,
                    span { id: "bs", "Off" }
                    span { id: "bi", onclick: inner, b { id: "bib", "In" } }
                }
                div { style: "height: 40px; overflow-y: auto",
                    button { disabled: true, style: "display: block",
                        span { id: "ts", "Off" }
                        span { id: "ti", onclick: scrolled, "In" }
                    }
                    div { style: "height: 200px" }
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

fn pointer(el: &web_sys::Element, name: &str, kind: &str) {
    let r = el.get_bounding_client_rect();
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type(kind);
    init.set_button(0);
    init.set_buttons(if name == "pointerdown" { 1 } else { 0 });
    init.set_client_x((r.x() + r.width() / 2.0) as i32);
    init.set_client_y((r.y() + r.height() / 2.0) as i32);
    let ev = web_sys::PointerEvent::new_with_event_init_dict(name, &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

/// What a mouse press on `#id` ran.
fn pressed(id: &str) -> Vec<&'static str> {
    pressed_by(id, "mouse")
}

/// What a press and release of a `kind` of pointer on `#id` ran.
fn pressed_by(id: &str, kind: &str) -> Vec<&'static str> {
    let log = card();
    let target = el(id);
    pointer(&target, "pointerdown", kind);
    pointer(&target, "pointerup", kind);
    log.take()
}

#[page_test]
fn a_press_on_or_inside_a_disabled_control_stops_at_the_control() {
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
    for (id, ran) in [("bi", "inner"), ("bib", "inner")] {
        for kind in ["mouse", "touch"] {
            assert_eq!(pressed_by(id, kind), [ran], "#{id}, {kind}");
        }
    }
    // A finger's tap in a scroller clicks on its release.
    assert_eq!(pressed_by("ts", "touch"), Vec::<&str>::new());
    assert_eq!(pressed_by("ti", "touch"), ["scrolled"]);
}

#[page_test]
fn a_press_elsewhere_in_a_disabled_fieldset_reaches_the_handlers() {
    assert_eq!(pressed("fss"), ["card"], "the text in its body");
    assert_eq!(pressed("lb"), ["legend"], "its first legend's button");
}
