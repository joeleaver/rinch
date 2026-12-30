//! Which element was pressed when the press left nothing focused (#3996):
//! [`DomFocus::unfocused_press`](rinch_core::dom::DomFocus::unfocused_press).
//!
//! The browser blurs in the `mousedown` default action, and its `focusout`
//! names no reason. A popup's key entry has to tell its own padding from the
//! page around it, so the press is noted before the blur. A disabled control
//! fires no `mousedown` in Chrome, only the `pointerdown`, so that one is kept
//! too, until the pointer is up.

use std::cell::RefCell;

use wasm_bindgen::JsCast;

use super::add_capture;
use super::press_focus::nofocus_region;

#[derive(Default)]
struct Press {
    /// The element of the last `mousedown`, or of the press that blurred.
    pressed: Option<web_sys::Element>,
    /// The element of a `pointerdown` whose pointer is still down.
    down: Option<web_sys::Element>,
}

thread_local! {
    static PRESS: RefCell<Press> = RefCell::default();
}

/// Whether the focus is on nothing: the document itself.
fn nothing_focused(doc: &web_sys::Document) -> bool {
    crate::editor_input::effective_active_element(doc)
        .is_none_or(|a| matches!(a.tag_name().to_ascii_lowercase().as_str(), "body" | "html"))
}

/// The pressed element, while nothing has the focus.
pub(crate) fn pressed(doc: &web_sys::Document) -> Option<web_sys::Element> {
    let el = PRESS.with(|p| p.borrow().pressed.clone())?;
    (el.is_connected() && nothing_focused(doc)).then_some(el)
}

/// Something took the focus: no press counts any more.
pub(super) fn focus_taken() {
    PRESS.with(|p| p.take());
}

/// The focus fell to the document. During a press, that press did it.
pub(super) fn focus_fell() {
    PRESS.with(|p| {
        let mut p = p.borrow_mut();
        if let Some(down) = p.down.take() {
            p.pressed = Some(down);
        }
    });
}

fn target_of(event: &web_sys::Event) -> Option<web_sys::Element> {
    event.target()?.dyn_into().ok()
}

/// The pressed element of a press that may move the focus.
fn press_of(event: &web_sys::Event) -> Option<web_sys::Element> {
    target_of(event).filter(|el| nofocus_region(el).is_none())
}

/// Install the press listeners.
pub(super) fn install(browser_doc: &web_sys::Document) {
    add_capture(browser_doc, "pointerdown", |e: web_sys::PointerEvent| {
        let down = press_of(&e);
        PRESS.with(|p| p.borrow_mut().down = down);
    });
    add_capture(browser_doc, "mousedown", |e: web_sys::MouseEvent| {
        let Some(el) = press_of(&e) else { return };
        let before = PRESS.with(|p| {
            let mut p = p.borrow_mut();
            p.down = None;
            p.pressed.replace(el.clone())
        });
        // Nothing is focused already, so no `focusout` tells a popup pressed
        // before that this press is outside it.
        if before.is_some_and(|b| b != el)
            && el.owner_document().is_some_and(|d| nothing_focused(&d))
        {
            rinch_core::notify_focus_moved(0);
        }
    });
    // The press is over. One that left the focus where it was says nothing
    // about a blur that comes later.
    for name in ["pointerup", "pointercancel", "mouseup"] {
        add_capture(browser_doc, name, |e: web_sys::Event| {
            let kept = target_of(&e)
                .and_then(|el| el.owner_document())
                .is_some_and(|d| !nothing_focused(&d));
            PRESS.with(|p| {
                let mut p = p.borrow_mut();
                p.down = None;
                if kept {
                    p.pressed = None;
                }
            });
        });
    }
}
