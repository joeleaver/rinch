//! The context presses that are not a mouse's plain right button, outside an
//! open `ContextMenu` (#3509, after #3488): a macOS Control-click, a pen's
//! barrel button, and a right press made while another button is held. Each
//! is taken apart past the overlay as a right press is
//! (`event_delegation/repeat_press.rs`).
//!
//! What each sends is read from the engines' sources and the Pointer Events
//! spec, not measured on a Mac or with a pen (`navigator.platform` stands in
//! for a Mac, through `rinch_web::__set_mac_platform`):
//!
//! - **macOS Control-click, Chrome:** a `button` 0 press with `ctrlKey`, then
//!   `contextmenu`, and no `click` (`MouseEventManager::
//!   DispatchMouseClickIfNeeded`).
//! - **macOS Control-click, Firefox:** a right press, `button` 2 with `ctrlKey`
//!   and `buttons` 1 (the physical left button; `ChildView`'s `mouseDown:`).
//! - **A pen's barrel button:** `button` 2, `pointerType` `"pen"`, with its
//!   `mousedown` on contact.
//! - **A right press while the left is held:** no `pointerdown`; a
//!   `pointermove` with `button` 2 and `buttons` 3, then `mousedown`.

use super::repeat_press_fixture::{
    Fixture, Press, active_id, by_id, centre, document, is_overlay, offset_at, open_a, press,
};
use crate::page_frame::page_test;
use wasm_bindgen::JsCast;

const CHROME_MAC_CONTROL_CLICK: Press = Press {
    pointer_type: "mouse",
    button: 0,
    buttons: 1,
    ctrl: true,
    chorded: false,
};

const FIREFOX_MAC_CONTROL_CLICK: Press = Press {
    pointer_type: "mouse",
    button: 2,
    buttons: 1,
    ctrl: true,
    chorded: false,
};

const PEN_BARREL: Press = Press {
    pointer_type: "pen",
    button: 2,
    buttons: 2,
    ctrl: false,
    chorded: false,
};

const RIGHT_WHILE_LEFT_HELD: Press = Press {
    pointer_type: "mouse",
    button: 2,
    buttons: 3,
    ctrl: false,
    chorded: true,
};

/// Takes the page as macOS (or not) until dropped, so a failed assertion
/// does not leave the next test on a Mac.
struct Platform;

impl Platform {
    fn mac(mac: bool) -> Self {
        rinch_web::__set_mac_platform(Some(mac));
        Platform
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        rinch_web::__set_mac_platform(None);
    }
}

/// A point inside `#field`'s text, off its start, and the offset there.
fn field_point() -> (i32, i32, u32) {
    let field = by_id("field");
    let r = field.get_bounding_client_rect();
    let (x, y) = ((r.x() + 120.0) as i32, (r.y() + r.height() / 2.0) as i32);
    let offset = offset_at(&field, x, y);
    assert!(
        offset > 2,
        "positive control: off the field's start, {offset}"
    );
    (x, y, offset)
}

/// `p` on `#field` behind open menu `a`: `a` closes, the field takes the
/// focus with its caret at the point, and the `contextmenu` reaches the field
/// unprevented (the browser's own menu opens there).
fn press_on_field_behind_a(p: Press, what: &str) {
    let f = Fixture::mount(true);
    let (x, y, expected) = field_point();
    by_id("target-a").focus().unwrap();
    open_a(&f);
    let (pressed, menu) = press(x, y, p);
    assert!(
        is_overlay(&pressed),
        "{what}: positive control: on a's overlay"
    );
    assert!(!f.a.get(), "{what}: a closed");
    assert_eq!(active_id(), "field", "{what}: the field took the focus");
    let input: web_sys::HtmlInputElement = by_id("field").dyn_into().unwrap();
    assert_eq!(
        (
            input.selection_start().unwrap(),
            input.selection_end().unwrap()
        ),
        (Some(expected), Some(expected)),
        "{what}: the caret is at the point"
    );
    assert!(
        menu.target().is_some_and(|t| t
            .dyn_ref::<web_sys::Element>()
            .is_some_and(|e| e.id() == "field")),
        "{what}: the contextmenu reached the field"
    );
    assert!(!menu.default_prevented(), "{what}: unprevented");
    f.teardown();
}

/// A macOS Control-click behind an open menu is a right press, in either
/// engine's shape. Before #3509 Chrome's (`button` 0) ran the overlay's
/// left-press close on its `pointerdown`, and the field took no focus.
/// Firefox's shape is a right press already, pinned here. Kills: a `button` 0
/// Control-click not taken as a context press in `repeat_press`.
#[page_test]
fn a_mac_control_click_behind_a_menu_is_taken_apart_like_a_right_press() {
    let _mac = Platform::mac(true);
    press_on_field_behind_a(CHROME_MAC_CONTROL_CLICK, "Chrome's Control-click");
    press_on_field_behind_a(FIREFOX_MAC_CONTROL_CLICK, "Firefox's Control-click");
}

/// `reopen_on_context_click: false` holds for a macOS Control-click: the press
/// only closes, and its `contextmenu`, landing on menu `b`'s field, opens
/// nothing. Before #3509 the overlay's left-press close ran instead and `b`
/// opened.
#[page_test]
fn a_mac_control_click_with_no_reopen_only_closes() {
    let _mac = Platform::mac(true);
    let f = Fixture::mount(false);
    open_a(&f);
    let (x, y) = centre(&by_id("menu-field"));
    let (pressed, menu) = press(x, y, CHROME_MAC_CONTROL_CLICK);
    assert!(is_overlay(&pressed), "positive control: on a's overlay");
    assert!(!f.a.get(), "a closed");
    assert!(!f.b.get(), "b did not open");
    assert!(menu.default_prevented(), "nor the browser's menu");
    f.teardown();
}

/// A macOS Control-click clicks nothing: Chrome sends no `click` for it, so a
/// `data-rid` does not run. Off the Mac the same press is a Ctrl-click, which
/// clicks. Before #3509 rinch clicked on the Mac too.
#[page_test]
fn a_mac_control_click_runs_no_onclick() {
    let f = Fixture::mount(true);
    let (x, y) = centre(&by_id("clicker"));
    {
        let _mac = Platform::mac(true);
        press(x, y, CHROME_MAC_CONTROL_CLICK);
        assert_eq!(f.clicks.get(), 0, "no click on the Mac");
    }
    {
        let _linux = Platform::mac(false);
        press(x, y, CHROME_MAC_CONTROL_CLICK);
        assert_eq!(
            f.clicks.get(),
            1,
            "positive control: a Ctrl-click elsewhere"
        );
    }
    f.teardown();
}

/// Off the Mac a Control-click on an open menu's overlay is a left press: it
/// closes the menu and goes no further. The gate on the platform.
#[page_test]
fn a_control_click_off_the_mac_only_closes_the_menu() {
    let _linux = Platform::mac(false);
    let f = Fixture::mount(true);
    let (x, y, _) = field_point();
    by_id("target-a").focus().unwrap();
    open_a(&f);
    let (pressed, _) = press(x, y, CHROME_MAC_CONTROL_CLICK);
    assert!(is_overlay(&pressed), "positive control: on a's overlay");
    assert!(!f.a.get(), "a closed");
    assert_ne!(active_id(), "field", "the field took no focus");
    f.teardown();
}

/// A pen's barrel button behind an open menu is taken apart as a mouse's
/// right press is: the focus and caret move on contact, as the browser's own
/// `mousedown` moves them for a pen, and `onmousedown` runs where it lands.
/// Before #3509 only the overlay's `contextmenu` ran.
#[page_test]
fn a_pen_barrel_press_behind_a_menu_is_taken_apart() {
    press_on_field_behind_a(PEN_BARREL, "a pen's barrel button");
    let f = Fixture::mount(true);
    open_a(&f);
    let (x, y) = centre(&by_id("downer"));
    let (pressed, _) = press(x, y, PEN_BARREL);
    assert!(is_overlay(&pressed), "positive control: on a's overlay");
    assert_eq!(f.downs.get(), 1, "onmousedown ran where the pen pressed");
    f.teardown();
}

/// A right press made while the left button is held sends no `pointerdown`,
/// only a `pointermove` naming the button; it is taken apart from that. The
/// release of the right button while the left is still held is a
/// `pointermove` too, with the bit gone, and is no press: the menu stays open.
#[page_test]
fn a_right_press_while_another_button_is_held_is_taken_apart() {
    press_on_field_behind_a(RIGHT_WHILE_LEFT_HELD, "a chorded right press");

    let f = Fixture::mount(true);
    open_a(&f);
    let (x, y) = centre(&by_id("field"));
    let over = document()
        .element_from_point(x as f32, y as f32)
        .expect("something under the point");
    assert!(is_overlay(&over), "positive control: a's overlay is up");
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type("mouse");
    init.set_button(2);
    init.set_buttons(1);
    init.set_client_x(x);
    init.set_client_y(y);
    let release = web_sys::PointerEvent::new_with_event_init_dict("pointermove", &init).unwrap();
    over.dispatch_event(&release).unwrap();
    assert!(f.a.get(), "a chorded release closes nothing");
    f.teardown();
}
