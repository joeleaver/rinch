//! The pointer-gesture state the `click` gate reads (issues #240, #272,
//! #2033), the `data-rid` dispatch that records it, and the capture-phase
//! observers that keep it.

use super::*;

thread_local! {
    /// Whether a pointer *gesture* is in flight — from its `pointerdown` until
    /// the trusted `click` that ends it has been consumed, or a grace period
    /// after release if none comes — the gate for the `click` listener (issue
    /// #240). `data-rid` dispatches from `pointerdown`, so every trusted
    /// `click` that belongs to a gesture whose press acted (`GESTURE_ACTED`,
    /// issue #272) is a duplicate: the browser's own
    /// click after the press, the deferred touch click, and the trusted,
    /// `detail == 0` click a `<label>` fires at its control — unless that one
    /// reaches a handler the press did not run (issue #2033, `GESTURE_RAN`).
    ///
    /// The flag is scoped to the gesture, never latched: assistive technology
    /// activates through a *trusted* click with no pointer or key event of its
    /// own (Firefox/WebKit; Chromium's AT click carries its own pointerdown),
    /// so a flag that stayed set after the gesture would drop every AT
    /// activation from the user's first pointer press until some key reached
    /// the page. Transitions, all in the capture phase (ahead of
    /// `editor_input`, which stops an in-editor pointerdown/keydown from
    /// propagating): `pointerdown` sets it; `pointerup`/`pointercancel` re-arm
    /// it — a key pressed while the button is held (Escape to cancel a drag, a
    /// Shift auto-repeat through a Shift+click) must not un-mark the press
    /// whose click is still to come — and start [`GESTURE_GRACE_MS`]; a
    /// non-repeat `keydown` clears it (a keyboard interaction has begun, and
    /// the browser's synthesised click for Enter on a focused `<button>` must
    /// dispatch); the suppressed trailing click clears it on the next task
    /// (the `<label>` forward arrives synchronously, still inside this one).
    pub(super) static POINTER_GESTURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// Generation of the current pointer gesture. A scheduled clear captures
    /// it and is a no-op once a newer `pointerdown` has started another.
    static GESTURE_GEN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };

    /// Whether the current pointer gesture's `pointerdown` *acted*: dispatched
    /// a `data-rid` click, or armed something that will (an element drag, a
    /// touch tap deferred to `pointerup`). Only then is a trusted click inside
    /// the gesture its duplicate (issue #272). A press that acted on nothing
    /// has nothing to duplicate — and the click a `<label for>` outside every
    /// `data-rid` forwards to a control *inside* one is that interaction's only
    /// activation. So is the click after a press that never reached the
    /// bubble listener — a widget inside a `data-rid` card that stops its own
    /// `pointerdown` now lets the release's `click` activate the card, as a
    /// browser would (stopping `pointerdown` never stopped `click`).
    /// Reset by each `pointerdown` (capture phase) and set by the
    /// bubble listener; no key touches it, so a drag cancelled with Escape
    /// while the button is held still suppresses its trailing click.
    pub(super) static GESTURE_ACTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };

    /// The `data-rid` handlers the current pointer gesture's press ran (the
    /// eager `pointerdown` dispatch, or the deferred one at `pointerup`).
    /// Reset by each `pointerdown`. What the click a `<label>` forwards to its
    /// control is checked against (issue #2033): it is the press's duplicate
    /// only when it resolves to one of these — desktop's rule, "a handler the
    /// press already ran is not run again" (#866).
    static GESTURE_RAN: std::cell::RefCell<Vec<events::EventHandlerId>> =
        const { std::cell::RefCell::new(Vec::new()) };

    /// The control a `<label>` is about to forward its click to: recorded when
    /// an acted gesture's trailing click on (or inside) the label is
    /// suppressed and not `preventDefault`ed (a prevented label forwards
    /// nothing), and consumed by the forwarded click, which the browser
    /// dispatches synchronously after that click's listeners, still inside
    /// the same task. An unconsumed record is cleared by a `setTimeout(0)`
    /// scheduled with it — one task later, not at the end of this one: on a
    /// real click a microtask checkpoint runs after each listener, before the
    /// label's forward, so a microtask clear would come too early. The next
    /// `pointerdown` also clears it.
    static GESTURE_LABEL_CONTROL: std::cell::RefCell<Option<web_sys::Element>> =
        const { std::cell::RefCell::new(None) };

    /// `data-rid` handlers currently dispatching (innermost last). A handler
    /// that raises a click itself (`hidden_input.click()` to open a file
    /// picker) has that untrusted click bubble to the document listener while
    /// it is still running, and the nearest live `data-rid` above the input is
    /// the handler in progress — see [`dispatch_rid`].
    static DISPATCHING: std::cell::RefCell<Vec<events::EventHandlerId>> =
        const { std::cell::RefCell::new(Vec::new()) };

    /// The `data-rid` a pointer-less click *inside a `<label>`* dispatched in
    /// the current task. A label's activation behaviour then forwards a
    /// click to its control — trusted, `detail == 0`, bubbling back through
    /// the label to the same `data-rid` — after every listener has returned,
    /// so neither the gesture flag (no pointer: AT on Firefox/WebKit,
    /// `label.click()`) nor the in-flight stack sees it. That click is the
    /// same interaction, not a second one; cleared at the end of the task.
    pub(super) static LABEL_FORWARD: std::cell::Cell<Option<events::EventHandlerId>> =
        const { std::cell::Cell::new(None) };

    /// Test-only: make the `click` gate read every click as trusted (see
    /// [`__force_trusted_clicks`]).
    pub(super) static FORCE_TRUSTED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The elements a `<label>` can forward its activation click to.
pub(super) const LABELABLE_SELECTOR: &str =
    "input, button, select, textarea, meter, output, progress";

/// Run `f` after `delay_ms` on a fresh task. `0` is "once the current task
/// ends" — a macrotask, not a microtask: microtask checkpoints run between
/// event listeners, but activation behaviour (a `<label>` forwarding its
/// click) runs after all of them, still inside the task.
pub(super) fn after_task(delay_ms: i32, f: impl FnOnce() + 'static) {
    let Some(window) = web_sys::window() else {
        return;
    };
    let callback = Closure::once_into_js(f);
    let _ = window
        .set_timeout_with_callback_and_timeout_and_arguments_0(callback.unchecked_ref(), delay_ms);
}

/// Grace period after a pointer release during which the gesture's trailing
/// `click` may still arrive. A mouse's click is dispatched in the same task as
/// its `pointerup`, but a touch tap's click can lag it by up to ~300 ms
/// (double-tap-to-zoom detection), so this must comfortably exceed that. Its
/// only cost is that an assistive-technology click inside the window after a
/// release whose click never came (let go outside the window) is dropped.
const GESTURE_GRACE_MS: i32 = 1000;

/// A `pointerdown`: a new gesture begins, and every clear scheduled for the
/// previous one is invalidated.
fn begin_pointer_gesture() {
    GESTURE_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    POINTER_GESTURE.with(|p| p.set(true));
    GESTURE_ACTED.with(|a| a.set(false));
    GESTURE_RAN.with(|r| r.borrow_mut().clear());
    GESTURE_LABEL_CONTROL.with(|c| c.borrow_mut().take());
}

/// The current gesture's press dispatched or armed something (see
/// `GESTURE_ACTED`).
pub(super) fn mark_gesture_acted() {
    GESTURE_ACTED.with(|a| a.set(true));
}

/// The current gesture's press is running `data-rid` handler `rid` (see
/// `GESTURE_RAN`).
pub(super) fn note_gesture_ran(rid: events::EventHandlerId) {
    GESTURE_RAN.with(|r| r.borrow_mut().push(rid));
}

/// An acted gesture's trailing click on `target` is being suppressed. If it is
/// a click on a `<label>` (or on content inside one) that the label will
/// forward to a control, remember that control until the next task
/// (`setTimeout(0)`; see `GESTURE_LABEL_CONTROL`). The caller skips a click
/// whose default was prevented: its label forwards nothing. A click on the control itself is not forwarded,
/// and no click follows to consume its record.
pub(super) fn note_gesture_label_forward(target: &web_sys::Element) {
    let Some(label) = target.closest("label").ok().flatten() else {
        return;
    };
    let Some(control) = js_sys::Reflect::get(&label, &"control".into())
        .ok()
        .and_then(|c| c.dyn_into::<web_sys::Element>().ok())
    else {
        return;
    };
    GESTURE_LABEL_CONTROL.with(|c| *c.borrow_mut() = Some(control));
    after_task(0, || {
        GESTURE_LABEL_CONTROL.with(|c| c.borrow_mut().take());
    });
}

/// Whether a click at `target`, inside an acted gesture, is the click a
/// `<label>` forwarded to its control *and* resolves to a handler the press
/// did not run (issue #2033) — Chrome's `click@label | focus@control |
/// click@control` reaching a different `onclick` above the control. Consumes
/// the record, so only that one forward is let through. A gesture whose press
/// ran nothing (an activated drag) lets none through.
pub(super) fn is_new_label_forward(target: &web_sys::Element) -> bool {
    let recorded = GESTURE_LABEL_CONTROL.with(|c| {
        let mut c = c.borrow_mut();
        if c.as_ref().is_some_and(|ctl| ctl.is_same_node(Some(target))) {
            c.take()
        } else {
            None
        }
    });
    recorded.is_some()
        && nearest_live_rid(target).is_some_and(|(_, rid)| {
            GESTURE_RAN.with(|r| {
                let ran = r.borrow();
                !ran.is_empty() && !ran.contains(&rid)
            })
        })
}

/// Clear the gesture flag after `delay_ms`, unless a newer gesture has begun
/// by then. `0` is "at the end of the current task" (see [`after_task`]),
/// which still covers the `<label>` forward.
pub(super) fn schedule_gesture_end(delay_ms: i32) {
    let generation = GESTURE_GEN.with(|g| g.get());
    after_task(delay_ms, move || {
        if GESTURE_GEN.with(|g| g.get()) == generation {
            POINTER_GESTURE.with(|p| p.set(false));
        }
    });
}

/// Run `data-rid` handler `rid` unless it is already on the stack. Returns
/// whether it ran. A handler that synchronously raises a click (`element
/// .click()`) has the document `click` listener resolve back to the handler in
/// progress; without this it would run twice — and, with `dispatchEvent(new
/// MouseEvent("click"))`, which has no in-progress guard of its own, recurse
/// without bound. A programmatic click on some *other* control still
/// dispatches that control's handler.
pub(super) fn dispatch_rid(rid: events::EventHandlerId) -> bool {
    if rid_in_flight(rid) {
        return false;
    }
    struct InFlight;
    impl Drop for InFlight {
        fn drop(&mut self) {
            DISPATCHING.with(|d| {
                d.borrow_mut().pop();
            });
        }
    }
    DISPATCHING.with(|d| d.borrow_mut().push(rid));
    let _guard = InFlight;
    events::dispatch_event(rid)
}

/// After a panic (`rinch_core::leftovers`): no handler is dispatching.
pub(crate) fn reset_leftovers() {
    DISPATCHING.with(|d| d.borrow_mut().clear());
}

/// Whether `rid` is currently dispatching (see [`dispatch_rid`]).
pub(super) fn rid_in_flight(rid: events::EventHandlerId) -> bool {
    DISPATCHING.with(|d| d.borrow().contains(&rid))
}

/// **Test-only.** Make the `click` gate treat every click as trusted instead
/// of reading `Event.isTrusted`. A browser test can only dispatch untrusted
/// events, which the gate always lets through, so the double-dispatch
/// suppression cases are unreachable without this seam.
#[doc(hidden)]
pub fn __force_trusted_clicks(on: bool) {
    FORCE_TRUSTED.with(|t| t.set(on));
}

/// **Test-only.** Reset the page-global activation state — the pointer-gesture
/// flag (and any clear scheduled for it), the in-flight handler stack and the
/// trust override — so one test's leftovers cannot leak into the next: a test
/// that fails mid-gesture never reaches its own teardown.
#[doc(hidden)]
pub fn __reset_activation_state() {
    GESTURE_GEN.with(|g| g.set(g.get().wrapping_add(1)));
    POINTER_GESTURE.with(|p| p.set(false));
    GESTURE_ACTED.with(|a| a.set(false));
    GESTURE_RAN.with(|r| r.borrow_mut().clear());
    GESTURE_LABEL_CONTROL.with(|c| c.borrow_mut().take());
    DISPATCHING.with(|d| d.borrow_mut().clear());
    LABEL_FORWARD.with(|l| l.set(None));
    FORCE_TRUSTED.with(|t| t.set(false));
    clear_pending_press_focus();
}

/// Install the capture-phase observers of the pointer-gesture flag.
pub(super) fn install_gesture_observers(browser_doc: &web_sys::Document) {
    // The pointer-gesture flag (issue #240, see POINTER_GESTURE) observes the
    // raw input stream in the capture phase, ahead of every consumer:
    // `editor_input` stops an in-editor pointerdown/keydown from propagating
    // to the bubble listeners below, and the flag must still see both —
    // otherwise a mouse click inside an editor nested in a clickable card
    // would pass its trusted `click` through to the card, and typing in the
    // editor after a mouse click would leave the flag stuck and swallow the
    // next keyboard activation.
    add_capture(browser_doc, "pointerdown", |_: web_sys::PointerEvent| {
        begin_pointer_gesture();
    });
    for release in ["pointerup", "pointercancel"] {
        add_capture(browser_doc, release, |_: web_sys::PointerEvent| {
            // Re-arm: a key pressed while the button was held cleared the
            // flag, but this press's trailing click is still to come. Then
            // the grace period, for a release whose click never arrives.
            POINTER_GESTURE.with(|p| p.set(true));
            schedule_gesture_end(GESTURE_GRACE_MS);
        });
    }
    // On `window`, not `document`, unlike its pointer siblings above: the
    // shared `window` capture key listener (`keys::ensure_window_key_capture`:
    // the menu bar's chords, then the interceptor) stops a consumed key before
    // it reaches `document` at all, the way the desktop shell returns before a
    // matched chord becomes a `PlatformEvent`. Same-node listeners all still
    // run, so observing from `window` too is what keeps this flag seeing every
    // key — including a chord — while `editor_input` and the bubble delegate
    // correctly see none.
    let window: web_sys::EventTarget = match web_sys::window() {
        Some(w) => w.into(),
        None => browser_doc.clone().into(),
    };
    add_capture_on(&window, "keydown", |event: web_sys::KeyboardEvent| {
        // A repeat never begins a keyboard interaction — its first press
        // already did — and one landing inside a pointer gesture (a held
        // Shift auto-repeating through a Shift+click) must not un-mark it.
        if !event.repeat() {
            POINTER_GESTURE.with(|p| p.set(false));
        }
    });
}
