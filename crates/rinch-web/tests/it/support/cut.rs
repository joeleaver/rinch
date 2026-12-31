//! A panic as the page meets one: in an event's listener.

use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;

/// Run `f`, which must panic, in a listener of an event of its own. The browser takes
/// the listener's frames away and goes on after the dispatch, so this returns.
pub fn cut(f: impl FnOnce() + 'static) {
    let returned = Rc::new(Cell::new(false));
    let end = returned.clone();
    let listener = Closure::once_into_js(move || {
        f();
        end.set(true);
    });
    let target = web_sys::EventTarget::new().unwrap();
    target
        .add_event_listener_with_callback("cut", listener.unchecked_ref())
        .unwrap();
    target
        .dispatch_event(&web_sys::Event::new("cut").unwrap())
        .unwrap();
    assert!(!returned.get(), "the closure was to panic");
}
