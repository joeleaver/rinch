//! A click on a handler inside an `<svg>` runs it, with the svg's own class in
//! its ancestor chain.
//!
//! Before each click handler runs, rinch publishes the chain of its ancestors
//! (`events::click_ancestors`), class included. `className` is a string on an
//! HTML element but an `SVGAnimatedString` on an SVG one, so reading it there
//! threw, and the handler of anything drawn inside an `<svg>` never ran.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- pointer::svg_click_ancestors::
//! ```

use std::cell::RefCell;
use std::rc::Rc;

use crate::page_frame::page_test;
use rinch::prelude::*;
use rinch_core::element::ThemeProviderProps;
use rinch_core::events::click_ancestors;

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

/// The `(tag, class)` chain each click saw, nearest ancestor first.
type Seen = Rc<RefCell<Vec<Vec<(String, String)>>>>;

/// `div.outer > svg.chart > g > rect#mark`, the handler on the `rect`; and a
/// `button#plain` in the same `div`.
fn build(scope: &mut RenderScope, seen: &Seen) -> rinch_core::dom::NodeHandle {
    let handler = |scope: &mut RenderScope| {
        let seen = seen.clone();
        scope.register_handler(move || {
            let chain = click_ancestors().into_iter().map(|a| (a.tag, a.class));
            seen.borrow_mut().push(chain.collect());
        })
    };
    let outer = scope.create_element("div");
    outer.set_attribute("class", "outer");
    let svg = scope.create_element("svg");
    svg.set_attribute("class", "chart wide");
    svg.set_attribute("width", "100");
    svg.set_attribute("height", "100");
    let group = scope.create_element("g");
    let mark = scope.create_element("rect");
    mark.set_attribute("id", "mark");
    mark.set_attribute("width", "50");
    mark.set_attribute("height", "50");
    let rid = handler(scope);
    mark.set_attribute("data-rid", &rid.0.to_string());
    group.append_child(&mark);
    svg.append_child(&group);
    outer.append_child(&svg);
    let plain = scope.create_element("button");
    plain.set_attribute("id", "plain");
    let rid = handler(scope);
    plain.set_attribute("data-rid", &rid.0.to_string());
    outer.append_child(&plain);
    outer
}

/// A primary press on `id`.
fn press(id: &str) {
    let el = document().get_element_by_id(id).unwrap();
    let r = el.get_bounding_client_rect();
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type("mouse");
    init.set_button(0);
    init.set_buttons(1);
    init.set_client_x((r.x() + r.width() / 2.0) as i32);
    init.set_client_y((r.y() + r.height() / 2.0) as i32);
    let ev = web_sys::PointerEvent::new_with_event_init_dict("pointerdown", &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

#[page_test]
fn a_click_inside_an_svg_runs_its_handler_with_the_svgs_classes() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let seen = Seen::default();
    let root = rinch_web::mount_into(&host, ThemeProviderProps::default(), {
        let seen = seen.clone();
        move |scope| build(scope, &seen)
    });

    // The control: the same handler, on an HTML element.
    press("plain");
    assert_eq!(seen.borrow().len(), 1, "the button's handler runs");

    press("mark");
    let seen = seen.borrow();
    assert_eq!(seen.len(), 2, "the rect's handler runs");
    let chain: Vec<(&str, &str)> = seen[1]
        .iter()
        .take(3)
        .map(|(t, c)| (t.as_str(), c.as_str()))
        .collect();
    assert_eq!(
        chain,
        [("g", ""), ("svg", "chart wide"), ("div", "outer")],
        "an element with no class has an empty one"
    );
    root.unmount();
    host.remove();
}
