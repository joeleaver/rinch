//! A `pointermove` starts the take-apart of a context press past an open
//! `ContextMenu` only when the button it names went down at that move (#3516,
//! after #3509): its bit is set in `buttons` and was not at the pointer's
//! previous event.
//!
//! Chrome and Firefox name a button on a move (`button` other than -1) only
//! when that button changed, so in them the check changes nothing. WebKit
//! before September 2023 did not send -1 on every plain move; the moves here
//! are that shape: a left drag with Control held, on a Mac, whose moves name
//! `button` 0 with the left button held. Each move read as a macOS
//! Control-click before #3516, and the first one over the overlay closed the
//! menu. The events are synthetic, so the same test runs in both engines.

use super::repeat_press_fixture::{Fixture, by_id, centre, document, is_overlay, open_a};
use crate::page_frame::page_test;

/// Takes the page as macOS until dropped, so a failed assertion does not
/// leave the next test on a Mac.
struct Mac;

impl Mac {
    fn new() -> Self {
        rinch_web::__set_mac_platform(Some(true));
        Mac
    }
}

impl Drop for Mac {
    fn drop(&mut self) {
        rinch_web::__set_mac_platform(None);
    }
}

/// Dispatch a mouse pointer event `kind` on what is at `(x, y)`, with
/// `button`, `buttons` and Control as given. Returns where it went.
fn pointer(
    kind: &str,
    (x, y): (i32, i32),
    button: i16,
    buttons: u16,
    ctrl: bool,
) -> web_sys::Element {
    let init = web_sys::PointerEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_composed(true);
    init.set_pointer_id(1);
    init.set_is_primary(true);
    init.set_pointer_type("mouse");
    init.set_button(button);
    init.set_buttons(buttons);
    init.set_ctrl_key(ctrl);
    init.set_client_x(x);
    init.set_client_y(y);
    let event = web_sys::PointerEvent::new_with_event_init_dict(kind, &init).unwrap();
    let at = document()
        .element_from_point(x as f32, y as f32)
        .expect("something under the point");
    at.dispatch_event(&event).unwrap();
    at
}

/// The `mousedown` a chorded press sends after its `pointermove`.
fn mousedown((x, y): (i32, i32), button: i16, buttons: u16, ctrl: bool) {
    let init = web_sys::MouseEventInit::new();
    init.set_bubbles(true);
    init.set_cancelable(true);
    init.set_composed(true);
    init.set_button(button);
    init.set_buttons(buttons);
    init.set_ctrl_key(ctrl);
    init.set_client_x(x);
    init.set_client_y(y);
    let event = web_sys::MouseEvent::new_with_mouse_event_init_dict("mousedown", &init).unwrap();
    document()
        .element_from_point(x as f32, y as f32)
        .expect("something under the point")
        .dispatch_event(&event)
        .unwrap();
}

/// A left drag from menu `a`'s item out over its overlay, Control held, on a
/// Mac, whose moves name `button` 0 (the older WebKit shape): no move is a
/// Control-click, and the menu stays open. Then the positive control: a real
/// chorded Control-click (the left pressed while the middle is held) over the
/// same overlay closes it, through the same listener. Kills: a chorded press
/// read from `button` and `buttons` alone, without the bit having been clear
/// at the pointer's previous event; and the `pointerdown` left unrecorded (the
/// first move, Control already down, is then the one that closes `a`).
#[page_test]
fn a_control_drag_on_the_mac_is_no_control_click_on_each_move() {
    let _mac = Mac::new();
    let f = Fixture::mount(true);
    open_a(&f);
    let item = centre(&by_id("a-1"));
    let off = centre(&by_id("plain"));

    let pressed = pointer("pointerdown", item, 0, 1, false);
    assert_eq!(
        pressed.id(),
        "a-1",
        "positive control: the press is on a's item"
    );
    assert!(
        f.a.get(),
        "positive control: a press on the item leaves a open"
    );
    for (step, ctrl) in [(0, true), (1, true), (2, false), (3, true)] {
        let at = (off.0 + step * 5, off.1);
        let over = pointer("pointermove", at, 0, 1, ctrl);
        assert!(
            is_overlay(&over),
            "positive control: move {step} is over a's overlay"
        );
        assert!(
            f.a.get(),
            "move {step} of a left drag is no Control-click: a stays open"
        );
    }
    pointer("pointerup", off, 0, 0, true);
    assert!(f.a.get(), "a is open after the drag");

    pointer("pointerdown", item, 1, 4, false);
    assert!(
        f.a.get(),
        "positive control: a middle press on the item leaves a open"
    );
    pointer("pointermove", off, -1, 4, false);
    let over = pointer("pointermove", off, 0, 5, true);
    assert!(
        is_overlay(&over),
        "positive control: the chorded press is on a's overlay"
    );
    mousedown(off, 0, 5, true);
    assert!(
        !f.a.get(),
        "positive control: a chorded Control-click closes a"
    );
    pointer("pointerup", off, 1, 0, false);
    f.teardown();
}
