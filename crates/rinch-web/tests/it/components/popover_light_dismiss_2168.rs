//! #2168 in a real browser: a `Popover` closes on a press outside it and the
//! press still reaches what it landed on (light dismiss, as `popover="auto"`
//! and Mantine's `Popover`); a press inside, on its target or on a `Select`
//! inside it does not close it; `outside_press_passthrough: false` keeps the
//! backdrop that takes the press; an `autofocus` field takes the keyboard on
//! open without `trap_focus` and the trigger gets it back on close. Twin of
//! `rinch/src/app/tests/popover_light_dismiss_2168_tests.rs`.
//!
//! Presses are dispatched at what `elementFromPoint` answers for a point, so
//! a backdrop over the page is what they land on when there is one.
//!
//! ```text
//! CHROMEDRIVER=/path/to/chromedriver \
//!   cargo test -p rinch-web --target wasm32-unknown-unknown --test it -- components::popover_light_dismiss_2168::
//! ```

use crate::page_frame::page_test;
use rinch::components::{Popover, PopoverDropdown, PopoverTarget, Select, SelectOption};
use rinch_core::element::ThemeProviderProps;
use rinch_core::{Component, Signal};
use rinch_web::RootHandle;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::JsCast;

const HOST_ATTR: &str = "data-test-host-2168";

thread_local! {
    static PREVIOUS: RefCell<Option<RootHandle>> = const { RefCell::new(None) };
}

fn bdoc() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn one(selector: &str) -> web_sys::Element {
    bdoc()
        .query_selector(selector)
        .unwrap()
        .unwrap_or_else(|| panic!("nothing matches `{selector}`"))
}

fn button(s: &mut rinch_core::dom::RenderScope, id: &str) -> rinch_core::dom::NodeHandle {
    let b = s.create_element("button");
    b.set_attribute("id", id);
    b.set_attribute("style", "display: block; width: 100px; height: 24px");
    b
}

struct Page {
    open: Signal<bool>,
    outside_clicks: Rc<Cell<u32>>,
}

/// `#outside` beside a `Popover` whose `#trigger` toggles it; its dropdown
/// holds `#first`, an `autofocus` `#auto` field and a `Select`.
fn mount(passthrough: bool) -> Page {
    let doc = bdoc();
    PREVIOUS.with(|p| {
        if let Some(h) = p.borrow_mut().take() {
            h.unmount();
        }
    });
    while let Ok(Some(el)) = doc.query_selector(&format!("[{HOST_ATTR}]")) {
        el.remove();
    }
    let host = doc.create_element("div").unwrap();
    host.set_attribute(HOST_ATTR, "true").unwrap();
    doc.body().unwrap().append_child(&host).unwrap();
    let open = Signal::new(false);
    let outside_clicks = Rc::new(Cell::new(0));
    let clicks = outside_clicks.clone();
    let handle = rinch_web::mount_into(&host, ThemeProviderProps::default(), move |s| {
        let wrap = s.create_element("div");
        wrap.set_attribute("style", "padding: 40px; display: flex; gap: 300px");
        let trigger = button(s, "trigger");
        let toggle = s.register_handler(move || open.update(|v| *v = !*v));
        trigger.set_attribute("data-rid", &toggle.0.to_string());
        let target = PopoverTarget.render(s, &[trigger]);
        let first = button(s, "first");
        let field = s.create_element("input");
        field.set_attribute("id", "auto");
        field.set_attribute("autofocus", "");
        let value = Signal::new("a".to_string());
        let select = Select {
            data: vec![
                SelectOption::new("a", "Any time"),
                SelectOption::new("7d", "Past week"),
            ],
            value_fn: Some(Rc::new(move || value.get())),
            ..Default::default()
        }
        .render(s, &[]);
        let dropdown = PopoverDropdown.render(s, &[first, field, select]);
        let popover = Popover {
            opened_fn: Some(Rc::new(move || open.get())),
            onclose: Some(rinch_core::Callback::new(move || open.set(false))),
            position: "bottom-start".into(),
            width: "240px".into(),
            outside_press_passthrough: passthrough,
            ..Default::default()
        }
        .render(s, &[target, dropdown]);
        wrap.append_child(&popover);
        let outside = button(s, "outside");
        let clicks = clicks.clone();
        let h = s.register_handler(move || clicks.set(clicks.get() + 1));
        outside.set_attribute("data-rid", &h.0.to_string());
        wrap.append_child(&outside);
        wrap
    });
    PREVIOUS.with(|p| *p.borrow_mut() = Some(handle));
    Page {
        open,
        outside_clicks,
    }
}

fn centre(el: &web_sys::Element) -> (i32, i32) {
    let r = el.get_bounding_client_rect();
    (
        (r.left() + r.width() / 2.0) as i32,
        (r.top() + r.height() / 2.0) as i32,
    )
}

fn pointer(el: &web_sys::Element, name: &str, x: i32, y: i32) {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type("mouse");
    init.set_button(0);
    init.set_buttons(if name == "pointerup" { 0 } else { 1 });
    init.set_client_x(x);
    init.set_client_y(y);
    let ev = web_sys::PointerEvent::new_with_event_init_dict(name, &init).unwrap();
    el.dispatch_event(&ev).unwrap();
}

/// A press and release at `(x, y)`, on what is there.
fn press_at((x, y): (i32, i32)) {
    let el = bdoc()
        .element_from_point(x as f32, y as f32)
        .expect("something is at the point");
    pointer(&el, "pointerdown", x, y);
    pointer(&el, "pointerup", x, y);
}

fn press(selector: &str) {
    press_at(centre(&one(selector)));
}

fn active_id() -> String {
    bdoc().active_element().map(|e| e.id()).unwrap_or_default()
}

#[page_test]
fn an_outside_press_closes_the_popover_and_still_reaches_its_target() {
    let p = mount(true);
    press("#trigger");
    assert!(p.open.get(), "the trigger opens it");
    press("#outside");
    assert!(!p.open.get(), "the outside press closes it");
    assert_eq!(
        p.outside_clicks.get(),
        1,
        "and the button under it hears it"
    );
    assert!(
        bdoc()
            .query_selector(".rinch-popover__backdrop")
            .unwrap()
            .is_none(),
        "nothing covers the page"
    );
}

#[page_test]
fn without_passthrough_the_backdrop_takes_the_press() {
    let p = mount(false);
    press("#trigger");
    assert!(p.open.get());
    press("#outside");
    assert!(!p.open.get());
    assert_eq!(p.outside_clicks.get(), 0, "the backdrop took the press");
}

#[page_test]
fn a_press_inside_on_the_trigger_or_on_a_select_inside_is_not_outside() {
    let p = mount(true);
    press("#trigger");
    press("#first");
    assert!(p.open.get(), "a press inside keeps it open");
    press(".rinch-select__input");
    assert!(p.open.get(), "so does one on the Select inside it");
    let list = one(".rinch-select__dropdown");
    assert!(
        list.get_bounding_client_rect().height() > 0.0,
        "positive control: the list is open"
    );
    // The open list's own backdrop, inside the popover, takes the next press
    // and closes only the list, as a native `<select>` popup does.
    press("#trigger");
    assert!(p.open.get(), "the press that closes the list is inside");
    assert!(
        list.get_bounding_client_rect().height() == 0.0,
        "and the list is closed"
    );
    press("#trigger");
    assert!(!p.open.get(), "the trigger toggles it shut, once");
}

#[page_test]
fn an_autofocus_field_takes_the_keyboard_and_the_trigger_gets_it_back() {
    let p = mount(true);
    one("#trigger")
        .dyn_ref::<web_sys::HtmlElement>()
        .unwrap()
        .focus()
        .unwrap();
    p.open.set(true);
    assert_eq!(active_id(), "auto", "the autofocus field has the keyboard");
    p.open.set(false);
    assert_eq!(active_id(), "trigger", "and the trigger has it back");
}
