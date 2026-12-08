//! A press focuses without the keyboard focus ring: the element rinch focuses
//! for a pointer press does not match `:focus-visible`.
//!
//! A press on a `data-rid` element has its `pointerdown` default prevented, so
//! rinch moves the focus itself (`focus_press_target`, issue #1146). A plain
//! script `focus()` can match `:focus-visible` in Chromium (it gives it the
//! ring when the element that had the focus showed one), so there every
//! button pressed after typing in a field — and, with a real mouse, every
//! pressed button — drew the keyboard outline a native button does not. The
//! press now focuses with `focusVisible: false`.
//!
//! Every fixture first focuses a text field, which matches `:focus-visible`
//! in every engine, so a focus move that inherits the ring would show it. The
//! positive control is [`a_script_focus_from_the_field_draws_the_ring`]: the
//! same move made by a plain `focus()` (as `focus_element`, `focus_into` and
//! the restore after an overlay make it) matches `:focus-visible` in Chromium,
//! so there the press tests fail without the option (checked: all four do).
//! Firefox gives that script focus no ring (measured in Firefox 161), so
//! there they pin only that the press still draws none.
//!
//! A real Tab (the browser's own focus move) cannot be sent from a test here;
//! the keyboard paths are pinned by not coming through `focus_press_target`,
//! and the control above stands for them.
//!
//! **Mount through `rinch_web::mount_into`**: without the owner `mount_tree`
//! pushes, component effects are disposed at once.

use crate::page_frame::page_test;
use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::element::ThemeProviderProps;
use rinch_web::RootHandle;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;

const HOST_MARKER: &str = "data-test-host-press-focus-visible";

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

type Log = Rc<RefCell<Vec<String>>>;

struct Fixture {
    root: RootHandle,
    host: web_sys::Element,
    log: Log,
}

/// A text field `#field`, and three focusables with a handler each: a
/// `<button>` `#btn`, an `<a href>` `#link`, and a `tabindex` row `#row`
/// holding a non-focusable `#chev` (the handler is the chevron's). Every
/// handler logs its element's id.
fn mount() -> Fixture {
    rinch_web::__reset_activation_state();
    if let Ok(stale) = document().query_selector_all(&format!("[{HOST_MARKER}]")) {
        for i in 0..stale.length() {
            if let Some(n) = stale.item(i)
                && let Ok(el) = n.dyn_into::<web_sys::Element>()
            {
                el.remove();
            }
        }
    }
    let host = document().create_element("div").unwrap();
    host.set_attribute(HOST_MARKER, "").unwrap();
    host.set_attribute("style", "width: 300px; margin: 20px")
        .unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let log: Log = Rc::new(RefCell::new(Vec::new()));
    let sink = log.clone();
    let root = rinch_web::mount_into(
        &host,
        ThemeProviderProps::default(),
        move |scope: &mut RenderScope| {
            let root = scope.create_element("div");
            let clickable = |scope: &mut RenderScope, tag: &str, id: &str| -> NodeHandle {
                let el = scope.create_element(tag);
                el.set_attribute("id", id);
                el.append_child(&scope.create_text(id));
                let sink = sink.clone();
                let name = id.to_string();
                let rid = scope.register_handler(move || sink.borrow_mut().push(name.clone()));
                el.set_attribute("data-rid", &rid.0.to_string());
                el
            };
            let field = scope.create_element("input");
            field.set_attribute("id", "field");
            root.append_child(&field);

            root.append_child(&clickable(scope, "button", "btn"));

            let link = clickable(scope, "a", "link");
            link.set_attribute("href", "#press-focus-visible");
            root.append_child(&link);

            let row = scope.create_element("div");
            row.set_attribute("id", "row");
            row.set_attribute("tabindex", "0");
            row.append_child(&clickable(scope, "span", "chev"));
            root.append_child(&row);
            root
        },
    );
    Fixture { root, host, log }
}

impl Fixture {
    /// Focus the text field, which shows the ring in every engine.
    fn focus_field(&self) {
        by_id("field").focus().unwrap();
        assert_eq!(
            active_id(),
            "field",
            "positive control: the field is focused"
        );
        assert!(
            focus_visible("field"),
            "positive control: a focused text field matches :focus-visible"
        );
        self.log.borrow_mut().clear();
    }

    fn log(&self) -> Vec<String> {
        self.log.borrow().clone()
    }

    fn teardown(self) {
        rinch_web::__reset_activation_state();
        self.root.unmount();
        self.host.remove();
    }
}

fn by_id(id: &str) -> web_sys::HtmlElement {
    document()
        .get_element_by_id(id)
        .unwrap_or_else(|| panic!("no element #{id}"))
        .dyn_into()
        .unwrap()
}

fn active_id() -> String {
    document()
        .active_element()
        .map(|a| a.id())
        .unwrap_or_default()
}

fn focus_visible(id: &str) -> bool {
    by_id(id).matches(":focus-visible").unwrap()
}

/// A primary `pointer_type` press at the element's centre: `pointerdown`, then
/// its `pointerup`.
fn press(el: &web_sys::Element, pointer_type: &str) {
    let r = el.get_bounding_client_rect();
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(if pointer_type == "mouse" { 1 } else { 7 });
    init.set_is_primary(true);
    init.set_pointer_type(pointer_type);
    init.set_button(0);
    init.set_buttons(1);
    init.set_client_x((r.x() + r.width() / 2.0) as i32);
    init.set_client_y((r.y() + r.height() / 2.0) as i32);
    let down = web_sys::PointerEvent::new_with_event_init_dict("pointerdown", &init).unwrap();
    el.dispatch_event(&down).unwrap();
    init.set_buttons(0);
    let up = web_sys::PointerEvent::new_with_event_init_dict("pointerup", &init).unwrap();
    el.dispatch_event(&up).unwrap();
}

/// The move the press tests make, made by a plain `focus()`. The browser's own
/// answer, per engine: Chromium carries the field's ring over to it, which is
/// what makes the press tests able to fail there; Firefox does not.
#[page_test]
fn a_script_focus_from_the_field_draws_the_ring() {
    let f = mount();
    f.focus_field();
    by_id("btn").focus().unwrap();
    assert_eq!(active_id(), "btn");
    assert_eq!(
        focus_visible("btn"),
        !crate::engine::is_gecko(),
        "a plain focus() after a focused field matches :focus-visible in \
         Chromium, not in Firefox"
    );
    f.teardown();
}

#[page_test]
fn a_mouse_press_on_a_button_focuses_it_without_the_ring() {
    let f = mount();
    f.focus_field();
    press(&by_id("btn"), "mouse");
    assert_eq!(f.log(), ["btn"], "positive control: the handler ran");
    assert_eq!(active_id(), "btn", "the press focuses the button");
    assert!(
        !focus_visible("btn"),
        "a pointer press does not draw the keyboard focus ring"
    );
    f.teardown();
}

#[page_test]
fn a_mouse_press_on_a_link_focuses_it_without_the_ring() {
    let f = mount();
    f.focus_field();
    press(&by_id("link"), "mouse");
    assert_eq!(f.log(), ["link"], "positive control: the handler ran");
    assert_eq!(active_id(), "link");
    assert!(!focus_visible("link"));
    f.teardown();
}

/// The focus walk's ancestor step (`#chev` takes no focus, the row does) uses
/// the same options.
#[page_test]
fn a_mouse_press_inside_a_tabindex_row_focuses_the_row_without_the_ring() {
    let f = mount();
    f.focus_field();
    press(&by_id("chev"), "mouse");
    assert_eq!(f.log(), ["chev"], "positive control: the handler ran");
    assert_eq!(active_id(), "row");
    assert!(!focus_visible("row"));
    f.teardown();
}

/// A touch tap's focus waits for the release (`PendingPressFocus`) and goes
/// through the same focus walk.
#[page_test]
fn a_touch_tap_on_a_button_focuses_it_without_the_ring() {
    let f = mount();
    f.focus_field();
    press(&by_id("btn"), "touch");
    assert_eq!(f.log(), ["btn"], "positive control: the handler ran");
    assert_eq!(active_id(), "btn", "the tap focuses the button on release");
    assert!(!focus_visible("btn"));
    f.teardown();
}
