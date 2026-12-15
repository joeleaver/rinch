//! A right press delivered again past a closed overlay, on the web (#3488,
//! after #2170 and #3386).
//!
//! A right press outside an open `ContextMenu` lands on its overlay, whose
//! `data-oncontextmenu` closes the menu and asks for the press again
//! (`rinch_core::events::repeat_press`). The desktop lays out and delivers the
//! whole press once more. The web does the same, in the order the browser
//! itself runs a press:
//!
//! 1. **`pointerdown`** (a `window` capture listener, ahead of rinch's
//!    `document` ones), or the `pointermove` of a press made while another
//!    button was held (#3509; its button's bit newly set in `buttons`, #3516):
//!    a context press of a mouse or a pen (the right button, a pen's barrel
//!    button, or a macOS Control-click, which is a `button` 0 press in Chrome;
//!    `editor_input::is_context_press`) whose nearest live
//!    `data-oncontextmenu` is a backdrop's (`events::BACKDROP_ATTRIBUTE`) runs
//!    that handler here, on the press, as the desktop takes a right press's
//!    `contextmenu` first. If it asked for a repeat, the overlay is already
//!    out of the document's hit test (the handler's effects have flushed and the browser lays out on
//!    demand). The press's propagation stops (the overlay has had its share),
//!    and a copy of it is dispatched to the element now under the point, so
//!    rinch's own delegation (`data-onmousedown`, `data-nofocus`, a backdrop
//!    under it) and the page's listeners see a press there.
//! 2. **`mousedown`**: the browser sends it to the press's original target,
//!    the overlay, whatever is under the point now (measured in Chrome 159 and
//!    Firefox 162), and its default would move the focus for the overlay. So
//!    it is stopped and its default prevented, and a copy goes to the element
//!    under the point: the editor's right-press rule runs there and parks its
//!    capture textarea (`editor_input/context_menu.rs`). Unless a listener
//!    prevented that copy, the browser's own default is then done here: the
//!    focus goes to the nearest focusable at the point, or leaves the focused
//!    element when there is none, and a text field or editable content gets
//!    its caret at the point (kept when the press is inside the selection of
//!    the field that already had the focus), as Chrome and Firefox do for a
//!    right press on Linux and Windows. A `pointerdown` copy whose default was
//!    prevented sends no `mousedown`, as a browser sends none then.
//! 3. **`contextmenu`**: the browser hit-tests the point again for it (both
//!    engines, measured, whether the menu follows the press or, on Windows,
//!    the release), so it reaches what was under the overlay as a real event:
//!    that element's handler runs, and where there is none the browser opens
//!    its own menu for the link, image, field or parked textarea there.
//!
//! When the overlay's handler asks for no repeat (`reopen_on_context_click:
//! false`), the press only closes the menu, and the `contextmenu` that follows
//! it, now landing on what was under the overlay, is taken and does nothing
//! ([`take_press_answered`]). The mark is dropped by the next press or key.
//!
//! A press rinch never saw (a page's earlier `window` capture listener stopped
//! it) still reaches the overlay's handler through `contextmenu`, and then the
//! older repeat in `context_menu.rs` runs the handler under the point.
//!
//! On macOS Chrome selects the word under a context press when it opens its
//! own menu (`ContextMenuController::ShowContextMenu` calls
//! `UpdateSelectionForContextMenuEvent`, Mac and ChromeOS only, by reading).
//! That is the `contextmenu`'s default, and the event stays real here, so
//! Chrome selects the word itself after the caret step 2 places; nothing in
//! rinch does it. Firefox has no such step in its sources. Not verified on a
//! Mac.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use wasm_bindgen::JsCast;

use rinch_core::events;

use super::press_focus::{PRESS_FOCUSABLE_SELECTOR, focus_press_target};
use super::{element_from_point, modifiers_from_event, nearest_handler, set_click_context_for};
use crate::editor_input::add_capture_on;

thread_local! {
    /// The repeated press whose `mousedown` is still to come (step 2).
    static PENDING: RefCell<Option<Pending>> = const { RefCell::new(None) };
    /// The overlay's handler answered this press on its `pointerdown` and asked
    /// for no repeat: the `contextmenu` that follows is taken.
    static PRESS_ANSWERED: Cell<bool> = const { Cell::new(false) };
    /// A copy is being dispatched: these listeners leave it alone.
    static REDELIVERING: Cell<bool> = const { Cell::new(false) };
    /// Each pointer's `buttons` at its last pointer event, for the pointers
    /// holding a button ([`record_buttons`]).
    static HELD_BUTTONS: RefCell<HashMap<i32, u16>> = RefCell::new(HashMap::new());
}

/// A press delivered again on its `pointerdown`, waiting for its `mousedown`.
struct Pending {
    /// What was under the point once the overlay had gone.
    under: web_sys::Element,
    /// The `pointerdown` copy's default was prevented (`data-nofocus`, a page
    /// listener): no `mousedown`, and no focus move.
    prevented: bool,
    /// The focused element when the press landed.
    active: Option<web_sys::Element>,
}

/// Whether the overlay's handler already answered the pointer press behind
/// this `contextmenu`, asking for no repeat. Spends the mark.
pub(super) fn take_press_answered() -> bool {
    PRESS_ANSWERED.with(|c| c.replace(false))
}

/// Install the `window` capture listeners, once. Called with the
/// `contextmenu` delegation.
pub(super) fn install(window: &web_sys::EventTarget) {
    add_capture_on(window, "pointerdown", |event: web_sys::PointerEvent| {
        record_buttons(&event);
        on_press(event);
    });
    // A press of a second button while one is held sends no `pointerdown`:
    // the Pointer Events spec makes it a `pointermove` whose `button` names
    // the button that changed (-1 on a plain move), and `mousedown` follows.
    add_capture_on(window, "pointermove", |event: web_sys::PointerEvent| {
        let before = record_buttons(&event);
        // Only a context press: another button's chorded press must not
        // spend the marks a right press left (its `contextmenu` may still
        // follow, on the release).
        if chorded_press(event.button(), event.buttons(), before)
            && crate::editor_input::is_context_press(&event)
        {
            on_press(event);
        }
    });
    for release in ["pointerup", "pointercancel"] {
        add_capture_on(window, release, |event: web_sys::PointerEvent| {
            record_buttons(&event);
        });
    }
    add_capture_on(window, "mousedown", on_mousedown);
    add_capture_on(window, "keydown", |_: web_sys::KeyboardEvent| {
        PRESS_ANSWERED.with(|c| c.set(false));
        PENDING.with(|p| p.borrow_mut().take());
    });
}

/// Keep `event`'s `buttons` as its pointer's held buttons, and answer the
/// ones held before it (0 for a pointer seen with none held). Only a mouse or
/// a pen, the pointers with a context press, and only while they hold a
/// button, so the map holds a few entries at most (a touch's ids are not
/// reused, and one whose release the page never saw would stay).
///
/// A pointer whose press the page never saw (a drag that began outside the
/// window) has no entry, so on an engine that names a button on a plain move
/// its first move in still reads as a press; every later one is right.
fn record_buttons(event: &web_sys::PointerEvent) -> u16 {
    let pointer = event.pointer_type();
    if !(pointer == "mouse" || pointer == "pen") {
        return 0;
    }
    let (id, now) = (event.pointer_id(), event.buttons());
    HELD_BUTTONS.with(|held| {
        let mut held = held.borrow_mut();
        let before = held.get(&id).copied().unwrap_or(0);
        if now == 0 {
            held.remove(&id);
        } else {
            held.insert(id, now);
        }
        before
    })
}

/// Whether a `pointermove` whose `button` and `buttons` are `button` and
/// `buttons` is a press made while another button was held: it names a
/// button (-1 on a plain move), and that button's bit is set in `buttons`
/// (`button` 1 is bit 4 and 2 is bit 2, the spec's one swap) and was not in
/// `before`, the pointer's buttons at its previous event. That last test is
/// the one Chrome and Firefox need none of, since they name a button on a
/// move only when it changed. WebKit before its September 2023 change
/// (commit 18348e5, "PointerEvent.button should be -1 when mouse buttons are
/// in released state"; read, not measured) did not send -1 on every plain
/// move, and a plain move naming `button` 0 with the left held and Control
/// down would have read, on a Mac, as a Control-click on every move of a
/// left drag (#3516).
fn chorded_press(button: i16, buttons: u16, before: u16) -> bool {
    let bit = match button {
        1 => 4,
        2 => 2,
        b @ (0 | 3 | 4) => 1 << b,
        _ => 0,
    };
    buttons & bit != 0 && before & bit == 0
}

/// A press: a `pointerdown`, or the `pointermove` of a press made while
/// another button was held (step 1).
fn on_press(event: web_sys::PointerEvent) {
    if REDELIVERING.with(Cell::get) {
        return;
    }
    PRESS_ANSWERED.with(|c| c.set(false));
    PENDING.with(|p| p.borrow_mut().take());
    // A context press (the right button, or a macOS Control-click) of a mouse
    // or a pen: a pen's barrel button is a right press, and the browser sends
    // its `mousedown` on contact as for a mouse, so it moves the focus on
    // contact too. A touch has no right press (its menu is a long press, a
    // `contextmenu` with no press behind it, which `context_menu.rs` repeats).
    let pointer = event.pointer_type();
    if !crate::editor_input::is_context_press(&event) || !(pointer == "mouse" || pointer == "pen") {
        return;
    }
    let Some(target) = event
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };
    let Some((carrier, id)) = nearest_handler(&target, "data-oncontextmenu")
        .filter(|(_, id)| events::has_click_handler(*id))
    else {
        return;
    };
    let is_backdrop = carrier
        .get_attribute(events::BACKDROP_ATTRIBUTE)
        .is_some_and(|v| rinch_core::dom::data_attr_is_on(&v));
    if !is_backdrop {
        return;
    }
    let _root = crate::mark_event_root(&event);
    let (x, y) = (event.client_x() as f32, event.client_y() as f32);
    let active = target.owner_document().and_then(|d| d.active_element());
    set_click_context_for(
        &carrier,
        Some((x, y)),
        Default::default(),
        events::MouseButton::Right,
        modifiers_from_event(&event),
    );
    events::take_repeat_press();
    events::set_context_menu_from_keyboard(false);
    events::dispatch_event(id);
    let repeat = events::take_repeat_press();
    // An overlay that is still under the point after its handler (an app kept
    // a controlled menu open) gets the press once, not again and again.
    let under = element_from_point(x, y).filter(|u| !u.is_same_node(Some(&target)));
    let Some(under) = under.filter(|_| repeat) else {
        PRESS_ANSWERED.with(|c| c.set(true));
        return;
    };
    event.stop_immediate_propagation();
    let copy = copy_pointer_event(&event);
    REDELIVERING.with(|c| c.set(true));
    let _ = under.dispatch_event(&copy);
    REDELIVERING.with(|c| c.set(false));
    PENDING.with(|p| {
        *p.borrow_mut() = Some(Pending {
            under,
            prevented: copy.default_prevented() || event.default_prevented(),
            active,
        });
    });
}

fn on_mousedown(event: web_sys::MouseEvent) {
    if REDELIVERING.with(Cell::get) {
        return;
    }
    let Some(pending) = PENDING.with(|p| p.borrow_mut().take()) else {
        return;
    };
    if !crate::editor_input::is_context_press(&event) {
        return;
    }
    // The overlay's `mousedown`: its focus move is the overlay's, not the
    // press's, and the page has the copy instead.
    event.prevent_default();
    event.stop_immediate_propagation();
    if pending.prevented {
        return;
    }
    let copy = copy_mouse_event(&event);
    REDELIVERING.with(|c| c.set(true));
    let _ = pending.under.dispatch_event(&copy);
    REDELIVERING.with(|c| c.set(false));
    if !copy.default_prevented() {
        let (x, y) = (event.client_x() as f32, event.client_y() as f32);
        focus_like_a_press(&pending.under, x, y, pending.active.as_ref());
    }
}

/// The browser's `mousedown` default for a right press at `(x, y)` on `under`
/// (module docs, step 2).
fn focus_like_a_press(
    under: &web_sys::Element,
    x: f32,
    y: f32,
    active_before: Option<&web_sys::Element>,
) {
    let Some(doc) = under.owner_document() else {
        return;
    };
    match under.closest(PRESS_FOCUSABLE_SELECTOR).ok().flatten() {
        Some(focusable) => focus_press_target(&focusable),
        None => {
            // Nothing focusable: the press takes the focus from what had it,
            // as a press on plain content does.
            if let Some(active) = doc.active_element()
                && let Some(html) = active.dyn_ref::<web_sys::HtmlElement>()
                && doc.body().is_none_or(|b| !b.is_same_node(Some(&active)))
            {
                html.blur().ok();
            }
            return;
        }
    }
    let Some(focused) = doc.active_element() else {
        return;
    };
    if !focused.contains(Some(under)) && !under.contains(Some(&focused)) {
        return;
    }
    let was_focused = active_before.is_some_and(|a| a.is_same_node(Some(&focused)));
    place_caret_at(&doc, &focused, x, y, was_focused);
}

/// Put the caret of `focused`, a text field or editable content, at `(x, y)`,
/// unless `was_focused` and the point is inside its selection, which a right
/// press keeps. Nothing where the browser cannot say which offset is there
/// (`caretPositionFromPoint` is missing in older Safari).
fn place_caret_at(
    doc: &web_sys::Document,
    focused: &web_sys::Element,
    x: f32,
    y: f32,
    was_focused: bool,
) {
    let has_api = js_sys::Reflect::has(doc, &"caretPositionFromPoint".into()).unwrap_or(false);
    if !has_api {
        return;
    }
    let Some(pos) = doc.caret_position_from_point(x, y) else {
        return;
    };
    let Some(node) = pos.offset_node() else {
        return;
    };
    let offset = pos.offset();
    if let Some(input) = focused.dyn_ref::<web_sys::HtmlInputElement>() {
        if node.is_same_node(Some(focused)) {
            let (start, end) = (input.selection_start(), input.selection_end());
            set_field_caret(was_focused, start, end, offset, |o| {
                input.set_selection_range(o, o)
            });
        }
        return;
    }
    if let Some(area) = focused.dyn_ref::<web_sys::HtmlTextAreaElement>() {
        if node.is_same_node(Some(focused)) {
            let (start, end) = (area.selection_start(), area.selection_end());
            set_field_caret(was_focused, start, end, offset, |o| {
                area.set_selection_range(o, o)
            });
        }
        return;
    }
    if !super::in_content_editable(focused) || !focused.contains(Some(&node)) {
        return;
    }
    let Ok(Some(selection)) = doc.get_selection() else {
        return;
    };
    let inside = was_focused
        && !selection.is_collapsed()
        && selection.range_count() > 0
        && selection
            .get_range_at(0)
            .and_then(|r| r.is_point_in_range(&node, offset))
            .unwrap_or(false);
    if !inside {
        let _ = selection.collapse_with_offset(Some(&node), offset);
    }
}

/// A field's caret at `offset`, unless the field had the focus and `offset`
/// is inside its selection. A field type with no selection (`number`,
/// `email`) answers `None` and refuses `set`.
fn set_field_caret(
    was_focused: bool,
    start: Result<Option<u32>, wasm_bindgen::JsValue>,
    end: Result<Option<u32>, wasm_bindgen::JsValue>,
    offset: u32,
    set: impl FnOnce(u32) -> Result<(), wasm_bindgen::JsValue>,
) {
    if let (Ok(Some(start)), Ok(Some(end))) = (start, end)
        && was_focused
        && start < end
        && (start..=end).contains(&offset)
    {
        return;
    }
    let _ = set(offset);
}

/// Sets on `$init` (a `MouseEventInit` or a `PointerEventInit`, which share
/// these setters but no type) the fields every copy carries over from `$event`.
macro_rules! copy_mouse_fields {
    ($event:expr, $init:expr) => {{
        let (event, init) = ($event, $init);
        init.set_bubbles(true);
        init.set_cancelable(true);
        init.set_composed(true);
        init.set_view(event.view().as_ref());
        init.set_detail(event.detail());
        init.set_button(event.button());
        init.set_buttons(event.buttons());
        init.set_client_x(event.client_x());
        init.set_client_y(event.client_y());
        init.set_screen_x(event.screen_x());
        init.set_screen_y(event.screen_y());
        init.set_ctrl_key(event.ctrl_key());
        init.set_shift_key(event.shift_key());
        init.set_alt_key(event.alt_key());
        init.set_meta_key(event.meta_key());
    }};
}

fn copy_mouse_event(event: &web_sys::MouseEvent) -> web_sys::MouseEvent {
    let init = web_sys::MouseEventInit::new();
    copy_mouse_fields!(event, &init);
    web_sys::MouseEvent::new_with_mouse_event_init_dict(&event.type_(), &init)
        .expect("a MouseEvent is constructible")
}

fn copy_pointer_event(event: &web_sys::PointerEvent) -> web_sys::PointerEvent {
    let init = web_sys::PointerEventInit::new();
    copy_mouse_fields!(event, &init);
    init.set_pointer_id(event.pointer_id());
    init.set_pointer_type(&event.pointer_type());
    init.set_is_primary(event.is_primary());
    init.set_width(event.width());
    init.set_height(event.height());
    init.set_pressure(event.pressure());
    web_sys::PointerEvent::new_with_event_init_dict(&event.type_(), &init)
        .expect("a PointerEvent is constructible")
}
