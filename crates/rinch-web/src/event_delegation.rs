//! Global browser event delegation for the browser-native DOM backend.
//!
//! Installs document-level listeners (pointerdown/pointermove/pointerup/
//! pointercancel/click/keydown/input/focusin/change) that delegate to rinch's
//! event-handler registry,
//! drag system, and render-surface focus routing. Using Pointer Events (instead
//! of raw mouse events) means the same code path covers mouse, touch, and pen —
//! so the element drag-and-drop suite works on touch devices, where no synthetic
//! mouse-move stream arrives during a finger drag. Pointer events resolve
//! text-hit positions via `caret_point_from_point` (`caretRangeFromPoint`, or the
//! standard `caretPositionFromPoint` where a browser lacks it: Firefox) so
//! contenteditable apps get accurate caret placement (a no-op for apps without
//! `data-block-index` blocks).
//!
//! This file wires the listeners ([`setup_event_delegation`]); the listeners
//! themselves and the state they share are split by responsibility under
//! `event_delegation/`: `gesture.rs` (the pointer-gesture flag the `click` gate
//! reads), `pointer_down.rs`, `pointer_tracking.rs` (move/out/up/cancel),
//! `click_listeners.rs`, `form_and_focus.rs` and `clipboard.rs` (the
//! delegates), `attr_dispatch.rs` (event conversion and the `data-on*`
//! dispatch they share), `click.rs` (`data-rid` click and keyboard
//! activation), `web_drag.rs` and `auto_scroll.rs` (element drag-and-drop),
//! `text_hit.rs`, `targets.rs`, `file_drop.rs` and `wheel.rs`, besides the
//! smaller ones (`keys.rs`, `context_menu.rs`, `press_focus.rs`, …).

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use rinch_core::events;

use crate::editor_input::{add_capture, add_capture_on};

mod attr_dispatch;
mod auto_scroll;
mod checkable;
mod click;
mod click_listeners;
pub(crate) mod clipboard;
mod context_menu;
mod dblclick;
mod file_drop;
mod form_and_focus;
mod gesture;
mod keys;
mod outside_press;
mod pointer_down;
mod pointer_tracking;
mod press_focus;
mod repeat_press;
mod scroll_snap;
mod tab_containment;
mod targets;
mod text_hit;
pub(crate) mod unfocused_press;
mod web_drag;
mod wheel;
use crate::web_document::{COMPOSING_PROP, WebDocument, flush_deferred_value};
use attr_dispatch::{
    COMMITTED_VALUE_PROP, dispatch_focus_attr, dispatch_form_value_attr, dispatch_mouse_attr,
    form_control_value, modifiers_from_event, mouse_button_from_event, same_element,
    update_hover_chain, viewport_dims,
};
pub(crate) use attr_dispatch::{FOCUS_VALUE_PROP, get_expando_string, set_expando};
pub use auto_scroll::__drag_auto_scroll_running;
pub(crate) use auto_scroll::restart_drag_auto_scroll_if_dragging;
use auto_scroll::{ensure_drag_auto_scroll, stop_drag_auto_scroll};
pub(crate) use checkable::mark_checked_owned;
use click::{
    claimed_link, claimed_link_menu_blocked, dispatch_activation, dispatch_click_at, link_in,
    try_keyboard_activation,
};
pub(crate) use click::{modifiers_from_key_event, set_click_context_for};
pub use context_menu::{set_suppress_native_context_menu, suppresses_native_context_menu};
use file_drop::install_file_drop;
pub(crate) use file_drop::{dispatch_dropped_files, dropped_files};
pub(crate) use gesture::reset_leftovers;
pub use gesture::{__force_trusted_clicks, __reset_activation_state};
use gesture::{
    FORCE_TRUSTED, GESTURE_ACTED, LABEL_FORWARD, LABELABLE_SELECTOR, POINTER_GESTURE, after_task,
    dispatch_rid, is_new_label_forward, mark_gesture_acted, note_gesture_label_forward,
    note_gesture_ran, rid_in_flight, schedule_gesture_end,
};
pub(crate) use keys::{ensure_window_key_capture, offer_popup_and_app_keys, surface_canvas};
pub(crate) use press_focus::PRESS_FOCUSABLE_SELECTOR;
use press_focus::{
    PressFocus, active_in, apply_pending_press_focus, clear_pending_press_focus, defer_press_focus,
    focus_press_target, is_left_to_browser, nofocus_region, pending_press_focus_origin,
    press_focus_for,
};
use tab_containment::handle_trapped_tab;
pub(crate) use tab_containment::{
    element_is_visible, focus_landed_on, tab_from_editor, trap_focusables,
};
use targets::{
    closest_composed, contains_composed, deep_target, in_content_editable, nearest_drop_zone,
    nearest_live_rid,
};
pub(crate) use targets::{
    editor_owning, in_text_control, nearest_handler, node_view_around, takes_typing,
};
use text_hit::resolve_text_hit;
pub(crate) use text_hit::{caret_point_from_point, utf16_offset_to_utf8_bytes};
use web_drag::{
    DRAG_POINTER_CAPTURE, PENDING_CLICK, PendingClick, WEB_DRAG, WebDragState, activate_web_drag,
    cancel_web_drag, clear_long_press_timer, clear_pending_click, element_from_point,
    finish_active_drag, handle_web_pointer_move, has_scrollable_ancestor, pointer_hit_element,
    process_drag_target, release_capture_and_scroll, release_click_target,
    release_drag_pointer_capture,
};
use wheel::install_wheel;

/// The pure activation state machine, kept free of `web_sys` so it can be
/// unit-tested on the host target (`cargo test --workspace`).
pub(crate) mod drag_machine;

use drag_machine::{PendingMove, PointerKind, pending_move_decision};

/// The keyboard-activation gates (issue #240), kept free of `web_sys` so they
/// can be unit-tested on the host target like `drag_machine`.
mod activation;

/// Set up global event listeners that delegate to rinch's event handler registry.
///
/// Wires `pointerdown`/`pointermove`/`pointerup`/`pointercancel` (click dispatch,
/// `data-onmousedown`/`up`/`move`, slider drag tracking, text-hit resolution,
/// hover `data-onenter`/`data-onleave`, and the element drag-and-drop
/// `data-ondrag*` suite — which now works on touch/pen as well as mouse),
/// `click` (keyboard / AT activation of `data-rid`, gated on the pointer
/// interaction flag — issue #240), `keydown` / `keyup` (the order of issue
/// #3062, in `keys`: on `window` the menu chords, Escape drag-cancel and the
/// keyboard interceptor; on `document` the element's key handlers, the key
/// entries and dismiss stack, render-surface routing, the app-wide listeners,
/// Enter/Space activation of a focused `tabindex` element, the Enter
/// change-before-submit commit + `data-onsubmit`),
/// `input`
/// (`data-oninput`), `focusin` (the issue #226 commit baseline), `change`
/// (`data-onchange`, deduplicated against the Enter commit), `contextmenu`
/// (`data-oncontextmenu`, plus [`set_suppress_native_context_menu`]), and
/// capture-phase `scroll` (`data-onscroll`).
///
/// Pointer Events are used (rather than raw mouse events) so a single code path
/// covers mouse, touch, and pen. `web_sys::PointerEvent` derefs to `MouseEvent`,
/// so `client_x/y`, `button`, `buttons`, and the modifier getters keep working;
/// the mouse listeners are *replaced* (not supplemented) to avoid the double
/// dispatch that would occur from the browser's compatibility mouse events.
///
/// Listeners are leaked via `Closure::forget` and live for the lifetime of the
/// page.
pub fn setup_event_delegation(doc: &WebDocument) {
    let browser_doc = doc.browser_document().clone();

    gesture::install_gesture_observers(&browser_doc);
    pointer_down::install_pointerdown(&browser_doc);
    pointer_tracking::install_pointer_tracking(&browser_doc);
    click_listeners::install_click(&browser_doc);

    // The browser's double click (issue #3341).
    dblclick::install(&browser_doc);

    click_listeners::install_auxclick(&browser_doc);
    click_listeners::install_dragstart(&browser_doc);

    // Keyboard delegation (#3062): the `window` capture listener (menu chords,
    // drag-Escape, the interceptor) and the bubble delegates. See `keys`.
    keys::ensure_window_key_capture();
    keys::install_key_delegation(&browser_doc);

    form_and_focus::install_form_and_focus(&browser_doc);

    // Contextmenu delegation: `event_delegation/context_menu.rs`.
    context_menu::install(&browser_doc);
    // Light dismiss (#2168): `event_delegation/outside_press.rs`.
    outside_press::install();

    clipboard::install_clipboard(&browser_doc);

    // Files dropped from outside the page on an `ondropfiles` element (#1771).
    install_file_drop(&browser_doc);

    // `onwheel`: the element under the pointer, then its ancestors.
    install_wheel(&browser_doc);

    // Scroll delegation: the native `scroll` event fires on the scrolled element
    // and does NOT bubble, so register in the capture phase to catch all
    // descendants with a single document-level listener.
    let scroll_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        if let Some(target) = event.target()
            && let Ok(el) = target.dyn_into::<web_sys::Element>()
            && let Some(id_str) = el.get_attribute("data-onscroll")
            && let Ok(id) = id_str.parse::<usize>()
        {
            // Both axes: the browser fires one `scroll` for a gesture that moved
            // the element either way, and a horizontal-only scroller has nothing
            // to say in `scroll_top` alone (#177).
            events::dispatch_scroll_event(
                events::EventHandlerId(id),
                events::ScrollEvent::new(el.scroll_top() as f64, el.scroll_left() as f64),
            );
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback_and_bool(
            "scroll",
            scroll_closure.as_ref().unchecked_ref(),
            true, // capture phase
        )
        .unwrap();
    scroll_closure.forget();

    // `onscrollsnapchange` / `onscrollsnapchanging` (#3694), the browser's own.
    scroll_snap::install(&browser_doc);

    // `onerror` (`data-onerror`, issues #2202/#2203): a picture that failed
    // to load. The browser's `error` event fires at the `<img>` and does not
    // bubble, so, like `scroll`, it is caught in the capture phase. Only the
    // element it was fired at runs its handler; an `error` from anything
    // without one (a `<script>`, a `<link>`) passes through.
    add_capture(&browser_doc, "error", |event: web_sys::Event| {
        let _root = crate::mark_event_root(&event);
        if let Some(target) = event.target()
            && let Ok(el) = target.dyn_into::<web_sys::Element>()
            && let Some(id_str) = el.get_attribute("data-onerror")
            && let Ok(id) = id_str.parse::<usize>()
        {
            events::dispatch_event(events::EventHandlerId(id));
        }
    });
}
