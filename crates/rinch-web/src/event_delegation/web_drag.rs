//! Element-to-element drag-and-drop: the pointer-driven drag state and the
//! `data-ondrag*` dispatch.

use super::*;

// ── Element-to-element drag-and-drop (the data-ondrag* attribute suite) ───────
//
// Synthesized from Pointer Events to mirror the desktop backend's DOM drag system
// (NOT the browser's native HTML5 drag events). A `draggable="true"` element
// under pointerdown becomes a *pending* source; once it *activates* the drag
// fires data-ondragstart. While active, each move tracks the [data-ondrop] target
// under the cursor (data-ondragenter/leave), fires data-ondragover on it and
// data-ondragmove on the source; pointerup fires data-ondrop + data-ondragend
// (Escape / pointercancel cancels). Typed payloads flow through the
// backend-agnostic `DragContext<T>` in the app's handlers — nothing here.
//
// Unlike desktop there is no drag ghost (the browser owns paint); apps render
// their own visual feedback by positioning an element from data-ondragmove.
//
// Activation policy (differs by pointer kind, so a mouse stays snappy while a
// touch does not hijack scrolling):
//   * **Mouse:** activates immediately once the pointer moves past
//     `WEB_DRAG_THRESHOLD` (5 CSS px) — unchanged from the old mouse-only code.
//   * **Touch / pen:** activates on a short *long-press* hold
//     (`TOUCH_LONG_PRESS_MS`) while the contact stays within `TOUCH_MOVE_SLOP`.
//     If the contact moves past the slop *before* the hold completes, the gesture
//     is a scroll/pan — the pending drag is abandoned and the browser scrolls
//     normally. This is why touch does NOT use the bare movement threshold: doing
//     so would turn every swipe over a list of draggable rows into a drag.
// Once a touch/pen drag activates it grabs pointer capture and suppresses
// scrolling (preventDefault + `touch-action: none` on the source) so tracking is
// reliable even if the finger leaves the source element.

pub(super) struct WebDragState {
    /// The `draggable="true"` source element.
    pub(super) source: web_sys::Element,
    /// The element the press landed on: the source or a descendant. What a
    /// press that never becomes a drag clicks, a child's own `data-rid`
    /// included (#2133), follows from it and the release
    /// ([`release_click_target`]).
    pub(super) pressed: web_sys::Element,
    /// The `PointerEvent.pointerId` that owns this drag. Only events carrying this
    /// id drive it (the multi-touch guard — secondary contacts are ignored).
    pub(super) pointer_id: i32,
    /// Which physical input started the drag (activation policy + capture).
    pub(super) kind: PointerKind,
    /// Pointer position at pointerdown (for the activation threshold / slop).
    pub(super) start_x: f32,
    pub(super) start_y: f32,
    /// Last known pointer position (used by Escape-cancel and long-press activate).
    pub(super) cursor: (f32, f32),
    /// Whether the drag has activated (past threshold / long-press).
    pub(super) active: bool,
    /// The current [data-ondrop] target under the pointer.
    pub(super) over_target: Option<web_sys::Element>,
    /// Whether we hold pointer capture on the source (touch/pen only).
    pub(super) captured: bool,
    /// `setTimeout` handle for the long-press timer (touch/pen), while pending.
    pub(super) long_press_timer: Option<i32>,
    /// Keeps the long-press timer callback alive until it fires or is cleared.
    pub(super) _long_press_closure: Option<Closure<dyn FnMut()>>,
    /// The source's inline `touch-action` before we forced it to `none`, restored
    /// on drag end/cancel (touch/pen only).
    pub(super) saved_touch_action: Option<String>,
}

/// A tap on a scrollable-contained, non-draggable element whose click we deferred
/// from pointerdown to pointerup — so a scroll drag over it pans the container
/// instead of firing the click on contact. rinch normally dispatches clicks on
/// pointerdown (for immediate drag arming); that makes lists of clickable rows
/// inside an `overflow: auto` container un-scrollable on touch, because the first
/// contact selects a row before the pan is recognised. Deferring these clicks to
/// pointerup (and abandoning on a scroll) matches the browser's own `click`
/// timing. Fired by pointerup if the contact never crossed the scroll slop;
/// abandoned by pointermove (past slop) or pointercancel (the browser took over).
pub(super) struct PendingClick {
    /// The pointerdown target; what is clicked follows from it and the
    /// release ([`release_click_target`]).
    pub(super) target: web_sys::Element,
    /// The owning pointer id — secondary contacts don't drive or fire it.
    pub(super) pointer_id: i32,
    /// Press point, for the scroll-slop test in pointermove.
    pub(super) start_x: f32,
    pub(super) start_y: f32,
}

thread_local! {
    pub(super) static WEB_DRAG: std::cell::RefCell<Option<WebDragState>> =
        const { std::cell::RefCell::new(None) };

    /// A click deferred from pointerdown to pointerup for a touch/pen tap on a
    /// scrollable-contained element, so a scroll doesn't fire it. See PendingClick.
    pub(super) static PENDING_CLICK: std::cell::RefCell<Option<PendingClick>> =
        const { std::cell::RefCell::new(None) };

    /// Pointer capture taken for an active pointer-capture `Drag` (slider, panel,
    /// resize handle). Held as `(element, pointer_id)` so touch/pen moves keep
    /// tracking on the element (and the pointermove handler can `preventDefault`
    /// the scroll) instead of the browser panning the page. Released on
    /// pointerup/pointercancel. Independent of `WEB_DRAG` (the element-DnD suite).
    pub(super) static DRAG_POINTER_CAPTURE: std::cell::RefCell<Option<(web_sys::Element, i32)>> =
        const { std::cell::RefCell::new(None) };
}

/// Release any pointer capture taken for an active `Drag` (slider/panel/resize).
/// Idempotent; safe to call when none was taken.
pub(super) fn release_drag_pointer_capture() {
    DRAG_POINTER_CAPTURE.with(|c| {
        if let Some((el, pointer_id)) = c.borrow_mut().take() {
            let _ = el.release_pointer_capture(pointer_id);
        }
    });
}

/// Discard any deferred click candidate. Idempotent.
pub(super) fn clear_pending_click() {
    PENDING_CLICK.with(|c| *c.borrow_mut() = None);
}

/// True if a finger landing on `el` may start a pan: `el` or one of its
/// ancestors can actually scroll — a computed `overflow-x`/`overflow-y` of
/// `auto`/`scroll` with content overflowing its box — or the page itself does
/// (#1582). Decides whether a touch/pen tap is deferred to pointerup so a scroll
/// drag over the element pans instead of firing its click on contact.
///
/// The page is its own case: `<html>` computes `overflow: visible` while the
/// document scrolls, so the walk asks the scrolling element's size, under the
/// viewport's `overflow` (`<html>`'s, or `<body>`'s when `<html>`'s is
/// `visible`, as the body's is propagated): `hidden`/`clip` there (a scroll
/// lock) is a page no finger can pan.
///
/// A `touch-action: none` on `el` or an ancestor below the first scroller found
/// means the browser pans nothing from this press (a `Slider`, a drag handle),
/// so its click stays on contact, where a handler can arm a `Drag`. A `none`
/// above that scroller is not read: the press waits for the release, which
/// costs a tap nothing.
pub(super) fn has_scrollable_ancestor(el: &web_sys::Element) -> bool {
    let Some(win) = web_sys::window() else {
        return false;
    };
    let mut node = Some(el.clone());
    while let Some(cur) = node {
        let is_root = cur.tag_name().eq_ignore_ascii_case("html");
        if let Ok(Some(style)) = win.get_computed_style(&cur) {
            if style.get_property_value("touch-action").unwrap_or_default() == "none" {
                return false;
            }
            let overflow_y = style.get_property_value("overflow-y").unwrap_or_default();
            let overflow_x = style.get_property_value("overflow-x").unwrap_or_default();
            let scrolls_y = matches!(overflow_y.as_str(), "auto" | "scroll")
                && cur.scroll_height() > cur.client_height();
            let scrolls_x = matches!(overflow_x.as_str(), "auto" | "scroll")
                && cur.scroll_width() > cur.client_width();
            if scrolls_y || scrolls_x {
                return true;
            }
            if is_root {
                return page_scrolls(&win, &cur, &style);
            }
        }
        if is_root {
            break;
        }
        node = cur.parent_element();
    }
    false
}

/// Whether the viewport scrolls: the scrolling element overflows on an axis
/// whose viewport `overflow` is not `hidden`/`clip` (see
/// [`has_scrollable_ancestor`]). `html` and `html_style` are `<html>` and its
/// computed style.
fn page_scrolls(
    win: &web_sys::Window,
    html: &web_sys::Element,
    html_style: &web_sys::CssStyleDeclaration,
) -> bool {
    let Some(doc) = html.owner_document() else {
        return false;
    };
    let Some(scroller) = doc.scrolling_element() else {
        return false;
    };
    let body_style = doc
        .body()
        .and_then(|b| win.get_computed_style(&b).ok().flatten());
    let viewport = |axis: &str| -> bool {
        let prop = format!("overflow-{axis}");
        let mut v = html_style.get_property_value(&prop).unwrap_or_default();
        if v == "visible"
            && let Some(b) = &body_style
        {
            v = b.get_property_value(&prop).unwrap_or_default();
        }
        !matches!(v.as_str(), "hidden" | "clip")
    };
    (viewport("y") && scroller.scroll_height() > scroller.client_height())
        || (viewport("x") && scroller.scroll_width() > scroller.client_width())
}

/// Clear a pending long-press timer (if any) on the given state, dropping the
/// closure so it never fires. Safe to call when no timer is armed.
pub(super) fn clear_long_press_timer(state: &mut WebDragState) {
    if let Some(handle) = state.long_press_timer.take()
        && let Some(win) = web_sys::window()
    {
        win.clear_timeout_with_handle(handle);
    }
    state._long_press_closure = None;
}

/// Release pointer capture and restore the source's `touch-action`. Undoes the
/// scroll-suppression applied at activation. Idempotent.
pub(super) fn release_capture_and_scroll(state: &mut WebDragState) {
    if state.captured {
        let _ = state.source.release_pointer_capture(state.pointer_id);
        state.captured = false;
    }
    if let Some(prev) = state.saved_touch_action.take()
        && let Some(html) = state.source.dyn_ref::<web_sys::HtmlElement>()
    {
        let style = html.style();
        if prev.is_empty() {
            let _ = style.remove_property("touch-action");
        } else {
            let _ = style.set_property("touch-action", &prev);
        }
    }
}

/// Walk up from `el` for the nearest ancestor with `attr` and dispatch its
/// handler with no ClickContext (data-ondragstart/enter/leave/drop).
fn dispatch_plain_attr(el: &web_sys::Element, attr: &str) {
    if let Some((_, id)) = nearest_handler(el, attr) {
        events::dispatch_event(id);
    }
}

/// Dispatch `attr` with a ClickContext set to the cursor position and the
/// resolved element's bounds (data-ondragover).
fn dispatch_drag_with_bounds(el: &web_sys::Element, attr: &str, x: f32, y: f32) {
    if let Some((t, id)) = nearest_handler(el, attr) {
        let rect = t.get_bounding_client_rect();
        events::set_click_context(events::ClickContext {
            mouse_x: x,
            mouse_y: y,
            element_x: rect.x() as f32,
            element_y: rect.y() as f32,
            element_width: rect.width() as f32,
            element_height: rect.height() as f32,
            text_hit: Default::default(),
            viewport_width: 0.0,
            viewport_height: 0.0,
            button: events::MouseButton::Left,
            modifiers: events::ModifierState::default(),
        });
        events::dispatch_event(id);
    }
}

/// Dispatch `attr` with a ClickContext set to the cursor position and zero
/// element bounds (data-ondragmove / data-ondragend), matching desktop.
fn dispatch_drag_cursor_only(el: &web_sys::Element, attr: &str, x: f32, y: f32) {
    if let Some((_, id)) = nearest_handler(el, attr) {
        events::set_click_context(events::ClickContext {
            mouse_x: x,
            mouse_y: y,
            element_x: 0.0,
            element_y: 0.0,
            element_width: 0.0,
            element_height: 0.0,
            text_hit: Default::default(),
            viewport_width: 0.0,
            viewport_height: 0.0,
            button: events::MouseButton::Left,
            modifiers: events::ModifierState::default(),
        });
        events::dispatch_event(id);
    }
}

/// Resolve the topmost element under `(x, y)` for an *active* drag, then track
/// the [data-ondrop] target: fire data-ondragenter/leave when it changes,
/// data-ondragover on the target, and data-ondragmove on the source. `hit` is the
/// topmost element under the cursor — for a captured (touch/pen) drag this must
/// come from `elementFromPoint` (pointer capture retargets the raw event to the
/// source), for a mouse drag it is the raw `event.target()`. All WEB_DRAG borrows
/// are released before dispatching handlers.
pub(super) fn process_drag_target(
    source: &web_sys::Element,
    hit: Option<web_sys::Element>,
    x: f32,
    y: f32,
) {
    let old_target = WEB_DRAG.with(|d| d.borrow().as_ref().and_then(|s| s.over_target.clone()));

    let new_target = hit.and_then(|el| el.closest("[data-ondrop]").ok().flatten());

    let changed = match (&old_target, &new_target) {
        (Some(o), Some(n)) => !same_element(o, n),
        (None, None) => false,
        _ => true,
    };
    if changed {
        if let Some(o) = &old_target {
            dispatch_plain_attr(o, "data-ondragleave");
        }
        if let Some(n) = &new_target {
            dispatch_plain_attr(n, "data-ondragenter");
        }
        WEB_DRAG.with(|d| {
            if let Some(s) = d.borrow_mut().as_mut() {
                s.over_target = new_target.clone();
            }
        });
    }

    if let Some(t) = &new_target {
        dispatch_drag_with_bounds(t, "data-ondragover", x, y);
    }
    dispatch_drag_cursor_only(source, "data-ondragmove", x, y);
}

/// Topmost element under `(x, y)` via `document.elementFromPoint`. Used to resolve
/// the drop target for captured (touch/pen) drags, where the raw pointer event is
/// retargeted to the capturing source element.
pub(super) fn element_from_point(x: f32, y: f32) -> Option<web_sys::Element> {
    web_sys::window()?.document()?.element_from_point(x, y)
}

/// The element the release `event` of a press on `pressed` clicks, where the
/// click waited for the release; `None` when it is no click. Chrome 158's
/// rule, as on desktop (`rinch/src/app/click_target.rs`):
///
/// - Mouse and pen: the nearest common ancestor of the element pressed and
///   the one released on, and no click once the pressed element has left the
///   document.
/// - Touch: the element under the finger as it lifts, whatever was pressed.
///
/// Chrome also sends no click for a pressed element that was moved, or taken
/// out and put back. That leaves no trace to ask for here, so it still clicks.
pub(super) fn release_click_target(
    pressed: &web_sys::Element,
    event: &web_sys::PointerEvent,
) -> Option<web_sys::Element> {
    // Not `event.target()`: a finger's pointer events all go to what it
    // landed on.
    let released = element_from_point(event.client_x() as f32, event.client_y() as f32);
    if PointerKind::from_type(&event.pointer_type()) == PointerKind::Touch {
        return released;
    }
    if !pressed.is_connected() {
        return None;
    }
    let released = released?;
    let mut common = Some(pressed.clone());
    while let Some(el) = common {
        if el.contains(Some(&released)) {
            return Some(el);
        }
        common = el.parent_element();
    }
    None
}

/// The element under the pointer for `data-onmouse*` dispatch. While a captured
/// (touch/pen) element drag owns this pointer, the raw `event.target()` is the
/// capturing source, so resolve the real element under the finger via
/// `elementFromPoint`; otherwise use the raw target (mouse — unchanged).
pub(super) fn pointer_hit_element(event: &web_sys::PointerEvent) -> Option<web_sys::Element> {
    let captured = WEB_DRAG.with(|d| {
        d.borrow()
            .as_ref()
            .is_some_and(|s| s.captured && s.pointer_id == event.pointer_id())
    });
    if captured {
        element_from_point(event.client_x() as f32, event.client_y() as f32)
    } else {
        event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    }
}

/// Transition the current *pending* drag to *active*: fire data-ondragstart, and
/// for touch/pen grab pointer capture + suppress scrolling on the source, then
/// process the drop target under the current cursor. No-op if there is no pending
/// drag or it is already active. Called from the movement-threshold path (mouse)
/// and from the long-press timer (touch/pen).
///
/// A source rebuilt since the press is replaced by the draggable now at the
/// press point, as in Chrome and on desktop; with none there, no drag starts.
pub(super) fn activate_web_drag() {
    let gone = WEB_DRAG.with(|d| {
        let b = d.borrow();
        let s = b.as_ref().filter(|s| !s.active)?;
        (!s.source.is_connected()).then_some((s.start_x, s.start_y))
    });
    if let Some((x, y)) = gone {
        let now = element_from_point(x, y)
            .and_then(|el| el.closest("[draggable=\"true\"]").ok().flatten());
        let Some(now) = now else {
            cancel_web_drag();
            return;
        };
        WEB_DRAG.with(|d| {
            if let Some(s) = d.borrow_mut().as_mut() {
                s.source = now;
            }
        });
    }
    let Some((source, kind, pointer_id, cursor, press)) = WEB_DRAG.with(|d| {
        let mut b = d.borrow_mut();
        let s = b.as_mut()?;
        if s.active {
            return None;
        }
        s.active = true;
        clear_long_press_timer(s);
        Some((
            s.source.clone(),
            s.kind,
            s.pointer_id,
            s.cursor,
            (s.start_x, s.start_y),
        ))
    }) else {
        return;
    };

    // Touch/pen: capture the pointer and stop the browser from scrolling/panning
    // for the rest of the gesture. Scoped to the source element, so nothing else
    // on the page loses its scrollability.
    if kind.uses_long_press() {
        let captured = source.set_pointer_capture(pointer_id).is_ok();
        let saved_touch_action = source.dyn_ref::<web_sys::HtmlElement>().map(|html| {
            let style = html.style();
            let prev = style.get_property_value("touch-action").unwrap_or_default();
            let _ = style.set_property("touch-action", "none");
            prev
        });
        WEB_DRAG.with(|d| {
            if let Some(s) = d.borrow_mut().as_mut() {
                s.captured = captured;
                s.saved_touch_action = saved_touch_action;
            }
        });
    }

    // The press point and the source's box, as desktop gives them (#2154): a
    // source that draws its own ghost keeps the grabbed point under the pointer.
    dispatch_drag_with_bounds(&source, "data-ondragstart", press.0, press.1);
    // Process the target at the current cursor on this same frame so a coarse
    // drag (few moves) still fires enter/over and can drop. (Desktop splits
    // dragstart and the first target frame to render a drag ghost first; web has
    // no ghost, so doing both here is fine.)
    let hit = element_from_point(cursor.0, cursor.1);
    process_drag_target(&source, hit, cursor.0, cursor.1);
    ensure_drag_auto_scroll();
}

/// Advance an in-progress element drag on pointer move. Only the pointer that
/// owns the drag drives it (multi-touch guard). Handles the self-heal for a
/// missed release, the pending→active transition (mouse threshold; touch/pen
/// abandons to scroll on real movement, activation is timer-driven), and target
/// tracking while active. Returns whether the browser default should be
/// suppressed (true while a captured touch/pen drag is active, to block scroll).
pub(super) fn handle_web_pointer_move(event: &web_sys::PointerEvent) -> bool {
    let x = event.client_x() as f32;
    let y = event.client_y() as f32;

    // Snapshot; ignore events from a non-owning pointer (secondary touch). The
    // source Element is fetched lazily in the active branch below, so a jittery
    // long-press hold (many Ignore moves) and secondary-finger moves don't clone
    // it each frame.
    let Some((kind, was_active, captured, start, owns)) = WEB_DRAG.with(|d| {
        d.borrow().as_ref().map(|s| {
            (
                s.kind,
                s.active,
                s.captured,
                (s.start_x, s.start_y),
                s.pointer_id == event.pointer_id(),
            )
        })
    }) else {
        return false;
    };
    if !owns {
        return false;
    }

    // Self-heal: primary contact no longer down means a release was missed (e.g.
    // outside the window) — cancel rather than leave the drag stuck.
    if drag_machine::primary_released(event.buttons()) {
        cancel_web_drag();
        return false;
    }

    // Record the latest cursor (used by Escape-cancel and long-press activate).
    WEB_DRAG.with(|d| {
        if let Some(s) = d.borrow_mut().as_mut() {
            s.cursor = (x, y);
        }
    });

    if !was_active {
        match pending_move_decision(kind, x - start.0, y - start.1) {
            PendingMove::Ignore => return false,
            PendingMove::AbortScroll => {
                // Touch/pen swipe before the long-press fired → it's a scroll.
                cancel_web_drag();
                return false;
            }
            PendingMove::Activate => {
                // Mouse crossed the threshold; activate and process this frame.
                activate_web_drag();
                return false;
            }
        }
    }

    // Active: resolve the target. A captured (touch/pen) drag retargets the raw
    // event to the source, so use elementFromPoint; a mouse drag uses the raw hit.
    let hit = if captured {
        element_from_point(x, y)
    } else {
        event
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
    };
    let Some(source) = WEB_DRAG.with(|d| d.borrow().as_ref().map(|s| s.source.clone())) else {
        return false;
    };
    process_drag_target(&source, hit, x, y);
    ensure_drag_auto_scroll();

    // While a captured touch/pen drag is live, block the browser from scrolling.
    captured
}

/// Cancel an in-progress element drag (Escape, pointercancel, or a release missed
/// outside the window). An *active* drag fires data-ondragleave on the target and
/// data-ondragend on the source (using the last known cursor); a merely *pending*
/// drag is just cleared. Always releases pointer capture, clears the long-press
/// timer, and restores `touch-action`. Returns true if any drag — pending or
/// active — was in progress, so the caller can consume the key, matching the
/// desktop backend (which swallows Escape for both pending and active drags).
pub(super) fn cancel_web_drag() -> bool {
    let Some(mut state) = WEB_DRAG.with(|d| d.borrow_mut().take()) else {
        return false;
    };
    clear_long_press_timer(&mut state);
    release_capture_and_scroll(&mut state);
    if state.active {
        let (x, y) = state.cursor;
        finish_active_drag(&state, x, y, false);
    }
    true
}

/// Fire the terminal events for an *active* drag at `(x, y)`: `data-ondrop` (only
/// when `do_drop`) then `data-ondragleave` on the current target, then
/// `data-ondragend` on the source. Shared by the pointerup (drop) and
/// cancel/Escape (no drop) paths so the teardown stays in one place.
pub(super) fn finish_active_drag(state: &WebDragState, x: f32, y: f32, do_drop: bool) {
    stop_drag_auto_scroll();
    if let Some(t) = &state.over_target {
        if do_drop {
            dispatch_plain_attr(t, "data-ondrop");
        }
        dispatch_plain_attr(t, "data-ondragleave");
    }
    dispatch_drag_cursor_only(&state.source, "data-ondragend", x, y);
    // The runtime's end, whatever happened to the source node (#2091).
    events::notify_element_drag_ended();
}
