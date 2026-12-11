//! `ondblclick` on the web (#3341): the browser's own `dblclick` runs the
//! nearest live `data-ondblclick` from its target up, once, with the event's
//! position in the click context. The browser counts the clicks; these tests
//! dispatch the `dblclick` it would fire.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- pointer::dblclick_3341::
//! ```

use std::cell::RefCell;
use std::rc::Rc;

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::dom::NodeHandle;
use rinch_core::element::ThemeProviderProps;
use wasm_bindgen::JsCast;

const HOST_ATTR: &str = "data-test-host-3341";

thread_local! {
    static PREVIOUS: RefCell<Option<rinch_web::RootHandle>> = const { RefCell::new(None) };
}

type Log = Rc<RefCell<Vec<(&'static str, f32, f32)>>>;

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
    let host = document().create_element("div").unwrap();
    host.set_attribute(HOST_ATTR, "true").unwrap();
    host.set_attribute(
        "style",
        "position: fixed; left: 0px; top: 0px; width: 200px",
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

/// `#outer` (a handler) holds `#inner` (none) and `#own` (its own).
fn rows() -> Log {
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let l = log.clone();
    mount(move |__scope: &mut RenderScope| {
        let push = move |what: &'static str| {
            let l = l.clone();
            move || {
                let ctx = get_click_context();
                l.borrow_mut().push((what, ctx.mouse_x, ctx.mouse_y));
            }
        };
        let (outer, own) = (push("outer"), push("own"));
        rsx! {
            div { id: "outer", ondblclick: outer,
                div { id: "inner", style: "height: 40px" }
                div { id: "own", style: "height: 40px", ondblclick: own }
            }
        }
    });
    log
}

fn dblclick(target: &web_sys::Element, (x, y): (i32, i32)) {
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_detail(2);
    init.set_client_x(x);
    init.set_client_y(y);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("dblclick", &init).unwrap();
    target.dispatch_event(&ev).unwrap();
}

#[page_test]
fn a_dblclick_runs_the_nearest_handler_up_from_its_target() {
    let log = rows();
    dblclick(&el("inner"), (10, 20));
    assert_eq!(*log.borrow(), [("outer", 10.0, 20.0)]);
}

#[page_test]
fn the_nearest_handler_takes_it_and_no_ancestor_hears_it_again() {
    let log = rows();
    dblclick(&el("own"), (10, 60));
    assert_eq!(*log.borrow(), [("own", 10.0, 60.0)]);
}

#[page_test]
fn a_click_is_not_a_dblclick() {
    let log = rows();
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_detail(2);
    let ev = web_sys::MouseEvent::new_with_mouse_event_init_dict("click", &init).unwrap();
    el("inner").dispatch_event(&ev).unwrap();
    assert!(log.borrow().is_empty());
}

/// A page script's plain `Event("dblclick")` has no position: it runs
/// nothing, and reading one does not throw (#811).
#[page_test]
fn a_plain_event_named_dblclick_runs_nothing() {
    let log = rows();
    let init = web_sys::EventInit::new();
    init.set_bubbles(true);
    let ev = web_sys::Event::new_with_event_init_dict("dblclick", &init).unwrap();
    el("inner")
        .dyn_ref::<web_sys::EventTarget>()
        .unwrap()
        .dispatch_event(&ev)
        .unwrap();
    assert!(log.borrow().is_empty());
}
