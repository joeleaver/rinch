//! What a pointer press focuses on the web (issue #1146).
//!
//! rinch dispatches a `data-rid` click on the `pointerdown` and prevents its
//! default, which also cancels the browser's own focus change, so the press
//! resolves focus itself, as desktop's `claim_press_focus` does: a form control
//! or editable content is left to the browser ([`PressFocus::Browser`]), any
//! other focusable is focused here ([`focus_press_target`]), at once for a
//! mouse and on release for a touch or pen tap ([`PendingPressFocus`]).
//! `docs/internals/focus-and-keyboard.md` has the rules and their history.

use wasm_bindgen::JsCast;

use super::in_content_editable;

thread_local! {
    /// A touch/pen press's focus move, waiting for the press to turn out a tap.
    /// See [`PendingPressFocus`].
    static PENDING_PRESS_FOCUS: std::cell::RefCell<Option<PendingPressFocus>> =
        const { std::cell::RefCell::new(None) };
}

/// The focus move of a touch or pen press on a `data-rid` element (issue
/// #1146), held until the press is known to be a tap. A finger that lands on a
/// button and pans the page has not pressed it, and Chrome moves no focus for
/// it; focusing on contact blurred the field being typed in, which dismisses a
/// phone's soft keyboard on every scroll that starts over a button. Applied on
/// the owning pointer's `pointerup`; dropped by a `pointercancel` (Chrome sends
/// one when it starts the pan), by a move past the scroll slop, and by the next
/// primary press. A mouse press focuses at once, as before.
///
/// The same record shape as [`PendingClick`](super::PendingClick); only the
/// focus waits here — the click itself still fires on contact outside a
/// scroller (#1582).
struct PendingPressFocus {
    /// Where the focus walk starts ([`focus_press_target`]).
    target: web_sys::Element,
    pointer_id: i32,
    start_x: f32,
    start_y: f32,
    /// The focused element when the press landed, before its handler ran: a
    /// focus move made since — by the handler (an overlay's `focus_into`) or
    /// anything else before the release — is not overruled.
    active: Option<web_sys::Element>,
}

/// Discard a pending touch focus. Idempotent.
pub(super) fn clear_pending_press_focus() {
    PENDING_PRESS_FOCUS.with(|c| *c.borrow_mut() = None);
}

/// The pending touch focus's pointer and where it landed, for the scroll-slop
/// test in `pointermove`: a move past it is a pan, which drops the focus.
pub(super) fn pending_press_focus_origin() -> Option<(i32, f32, f32)> {
    PENDING_PRESS_FOCUS.with(|c| {
        c.borrow()
            .as_ref()
            .map(|p| (p.pointer_id, p.start_x, p.start_y))
    })
}

/// The element holding the focus in `el`'s document.
pub(super) fn active_in(el: &web_sys::Element) -> Option<web_sys::Element> {
    el.owner_document().and_then(|d| d.active_element())
}

/// Hold `target`'s focus move until `event`'s pointer is released. `active` is
/// the focused element when the press landed.
pub(super) fn defer_press_focus(
    target: web_sys::Element,
    active: Option<web_sys::Element>,
    event: &web_sys::MouseEvent,
) {
    let pointer_id = event
        .dyn_ref::<web_sys::PointerEvent>()
        .map_or(0, |p| p.pointer_id());
    PENDING_PRESS_FOCUS.with(|c| {
        *c.borrow_mut() = Some(PendingPressFocus {
            target,
            pointer_id,
            start_x: event.client_x() as f32,
            start_y: event.client_y() as f32,
            active,
        })
    });
}

/// The owning pointer's release: the press was a tap, so make its focus move —
/// unless something else moved the focus since it was recorded.
pub(super) fn apply_pending_press_focus(event: &web_sys::PointerEvent) {
    let pending = PENDING_PRESS_FOCUS.with(|c| {
        let mut b = c.borrow_mut();
        match b.as_ref() {
            Some(p) if p.pointer_id == event.pointer_id() => b.take(),
            _ => None,
        }
    });
    let Some(p) = pending else { return };
    if !p.target.is_connected() {
        return;
    }
    let now = active_in(&p.target);
    let unchanged = match (&now, &p.active) {
        (Some(a), Some(b)) => a.is_same_node(Some(b)),
        (None, None) => true,
        _ => false,
    };
    if unchanged {
        focus_press_target(&p.target);
    }
}

/// The elements a press may move focus to: a browser focuses the nearest
/// ancestor-or-self that can take focus, and every such element is one of
/// these. It is a superset — a `disabled` button, a `contenteditable="false"`
/// island and a `display: contents` link match and take no focus — so a match
/// is where the walk *tries*, not where it stops: [`focus_press_target`] asks
/// the browser and goes on to the next match when `focus()` is refused, as
/// Chrome focuses the `tabindex` row around a disabled button. `editor_input`
/// asks whether a press has any match at all.
pub(crate) const PRESS_FOCUSABLE_SELECTOR: &str = "button, a[href], input, select, textarea, \
     [tabindex], [contenteditable], summary, iframe, audio[controls], video[controls]";

/// How a `pointerdown` that dispatches a `data-rid` click moves focus (issue
/// #1146). Before it, every such press was `preventDefault`ed and so moved no
/// focus at all: a `Button` took none, the field that had it kept it with its
/// `change` uncommitted, and a text field inside a clickable (`ColorInput`'s,
/// inside its input group) could not be focused by a click.
#[derive(Clone)]
pub(super) enum PressFocus {
    /// Moves no focus: nothing focusable on the press's chain, or a default
    /// already prevented (`data-nofocus` on the chain, an app's own listener),
    /// or not a `pointerdown` press. With nothing focusable on the chain a
    /// browser (and desktop) would release the focus; this keeps it, as it
    /// always has — an editor relies on it (`editor_input`).
    Untouched,
    /// A form control or editable content is the nearest focusable: the
    /// default is not prevented, so the browser focuses it, places the caret
    /// at the press and starts a selection drag.
    Browser,
    /// Any other focusable (a `<button>`, an `<a href>`, a `tabindex` row):
    /// rinch focuses it — or the next match above it that the browser accepts
    /// ([`focus_press_target`]) — since the prevented default cannot.
    Focus(web_sys::Element),
}

/// Where a press at `el` puts the focus. Not asked of a press whose default
/// is already prevented — a `data-nofocus` one is, by the same listener, before
/// the click is dispatched.
///
/// A rich-text editor's container is a focusable (a Tab stop while it is
/// editable, #3474), and a press inside it that reaches here is on a node
/// view's own content. When that editor already holds the keyboard the press
/// moves nothing, as it did when the container was no focusable: focusing the
/// container would only blur the capture textarea and focus it again (a
/// composition ended, the editor's blur and focus heard). Otherwise the
/// container is focused, which gives the editor the keyboard, as a press in a
/// Chrome `contenteditable` focuses it.
pub(super) fn press_focus_for(el: &web_sys::Element) -> PressFocus {
    let Some(target) = el.closest(PRESS_FOCUSABLE_SELECTOR).ok().flatten() else {
        return PressFocus::Untouched;
    };
    if is_left_to_browser(&target) {
        return PressFocus::Browser;
    }
    if let Some(doc) = target.owner_document()
        && crate::editor_input::keyboard_is_with(&doc, &target)
    {
        return PressFocus::Untouched;
    }
    PressFocus::Focus(target)
}

/// A form control, or an element in editable content: the browser focuses it
/// itself (caret at the press, selection drag), so its press is not prevented.
pub(super) fn is_left_to_browser(target: &web_sys::Element) -> bool {
    target.matches("input, textarea, select").unwrap_or(false) || in_content_editable(target)
}

/// The `data-nofocus` region `el` is in: a press there moves no focus.
pub(super) fn nofocus_region(el: &web_sys::Element) -> Option<web_sys::Element> {
    el.closest("[data-nofocus]:not([data-nofocus=\"false\" i])")
        .ok()
        .flatten()
}

/// Focus the first element from `start` up that takes focus: `start`, then
/// each [`PRESS_FOCUSABLE_SELECTOR`] match above it, asking the browser at each
/// step whether it took it — the browser is the authority on focusability, as
/// in `handle_trapped_tab`. Stops at a form control or editable content above
/// a refusal (the browser's own business) and when no match is left, moving no
/// focus. Never scrolls: a press is on something already on screen.
///
/// Draws no focus ring either: the focus is the one the browser's own
/// `mousedown` default would have moved (the press's default is prevented),
/// and a pointer focus does not match `:focus-visible`. A script `focus()` can
/// match it in Chromium, so a button pressed with a real mouse showed the
/// keyboard outline where a native button shows none; with
/// `focusVisible: false` it does not. A browser that does not know the
/// option ignores it and falls back to its own heuristic. Keyboard-driven
/// moves (Tab, `focus_into`, the restore after an overlay) do not come
/// through here and keep the ring.
pub(super) fn focus_press_target(start: &web_sys::Element) {
    let opts = web_sys::FocusOptions::new();
    opts.set_prevent_scroll(true);
    opts.set_focus_visible(false);
    let mut next = Some(start.clone());
    while let Some(target) = next {
        if !target.is_same_node(Some(start)) && is_left_to_browser(&target) {
            return;
        }
        // Climbed to the container of the editor that holds the keyboard
        // (past a match that refused, such as a node view's `disabled`
        // button): the focus is already where focusing it would put it.
        if target
            .owner_document()
            .is_some_and(|d| crate::editor_input::keyboard_is_with(&d, &target))
        {
            return;
        }
        if let Some(html) = target.dyn_ref::<web_sys::HtmlElement>() {
            let _ = html.focus_with_options(&opts);
            // An editor's container hands its focus on to the capture
            // textarea at once (#3474): that is a focus taken, too.
            if target.matches(":focus").unwrap_or(false)
                || target
                    .owner_document()
                    .is_some_and(|d| crate::editor_input::keyboard_is_with(&d, &target))
            {
                return;
            }
        }
        next = target
            .parent_element()
            .and_then(|p| p.closest(PRESS_FOCUSABLE_SELECTOR).ok().flatten());
    }
}
