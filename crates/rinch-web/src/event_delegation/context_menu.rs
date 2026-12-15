//! `contextmenu` delegation: the nearest live `data-oncontextmenu` runs, the
//! browser's own menu is suppressed where rinch answers for it
//! ([`set_suppress_native_context_menu`]), and a handler can tell a menu the
//! keyboard opened from one a pointer press did (#2170, #3386).
//!
//! **Which `contextmenu` is the keyboard's** (#3386, #3491). The menu key and
//! Shift+F10 send `contextmenu` to the focused element as the key's default
//! action. What the engines send for it (Chrome 159 measured with trusted
//! input; Firefox and WebKit read from their sources,
//! `KeymapWrapper::MaybeDispatchContextMenuEvent` and
//! `EventHandler::sendContextMenuEventForKey`):
//!
//! | source | Chrome | Firefox | WebKit |
//! |---|---|---|---|
//! | menu key, Shift+F10 | `button` -1, `buttons` 0 | `button` 0, `buttons` 0 | `button` 2, `buttons` 0 |
//! | right press (Linux, macOS) | `button` 2, `buttons` 2 | the same | the same |
//!
//! Chrome and Firefox make it a `PointerEvent` with `pointerType` `"mouse"`
//! either way (an older WebKit, and a page script, a plain `MouseEvent`), so
//! the source is not in the event's type. In order:
//!
//! 1. **A button held (`buttons` not 0) is the pointer's**, whatever the mark
//!    says: where the menu follows the press (Linux, macOS) the button is
//!    still down, and no engine reports one for a key. A mark can stay armed
//!    by a chord that sends no menu (Shift+ContextMenu in Chrome,
//!    Ctrl+Shift+F10 in Firefox), and the right-click after it is still a
//!    right-click even when a page hid its press. On Windows the menu follows
//!    the release, with nothing held, and the mark decides.
//! 2. **`button` -1 or an empty `pointerType` is the keyboard's**: Chrome's
//!    key, and what the Pointer Events spec asks of every engine (Chrome 159
//!    and Firefox send `"mouse"`). No pointer sends either.
//! 3. **Otherwise the press of the key just before it decides.** A `keydown`
//!    of the menu key or of F10 with Shift, or the `keyup` of such a press
//!    (where Windows sends the menu, on the release) when no `contextmenu`
//!    came since its `keydown`, marks the next `contextmenu` as the
//!    keyboard's.
//!
//! The mark is spent by that `contextmenu`, and dropped by any pointer press
//! (`pointerdown`, `mousedown`) and by the press of any other key: after
//! either the user has moved on. A `keydown` whose default was prevented marks
//! nothing, since the browser sends no menu for it (its release still marks:
//! not measured on Windows). There is no timeout: the menu can arrive in a later task than the
//! key (Windows routes it through `WM_CONTEXTMENU`). The listeners are `window`
//! capture ones, so a page listener that stops the key's or the press's
//! propagation does not hide it; only a page's own `window` capture listener
//! added before rinch's can, as can a script that dispatches its own
//! `contextmenu` after a key that sent none.
//!
//! Desktop (`app/keyboard_context_menu.rs`) knows the source because it sends
//! the event itself; both set `rinch_core::events::context_menu_from_keyboard`
//! around the handler.

use std::cell::{Cell, RefCell};

use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;

use rinch_core::events;

use super::repeat_press;
use super::{
    claimed_link_menu_blocked, deep_target, element_from_point, in_content_editable,
    modifiers_from_event, nearest_handler, set_click_context_for,
};
use crate::editor_input::add_capture_on;

thread_local! {
    /// Whether a right-click outside an editing context suppresses the
    /// browser's own menu, whether or not rinch has a handler for it. See
    /// [`set_suppress_native_context_menu`] for what counts as an editing
    /// context.
    static SUPPRESS_NATIVE_CONTEXT_MENU: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
    /// The key press that marks the next `contextmenu` as the keyboard's (see
    /// the module docs), until that event, a pointer press or another key.
    static KEY_MARK: RefCell<Option<web_sys::KeyboardEvent>> = const { RefCell::new(None) };
    /// The last `keydown`, when it was a menu key's ([`is_menu_key_press`]):
    /// its release is matched against it by key alone.
    static MENU_KEYDOWN: RefCell<Option<web_sys::KeyboardEvent>> = const { RefCell::new(None) };
    /// The `window` listeners that keep [`KEY_MARK`] are page-global.
    static KEY_TRACKING_INSTALLED: Cell<bool> = const { Cell::new(false) };
    /// Whether a `contextmenu` came since the last `keydown`: the menu key's
    /// press already sent its menu (Linux, macOS), so its release marks
    /// nothing.
    static MENU_SINCE_KEYDOWN: Cell<bool> = const { Cell::new(false) };
}

/// Suppress the browser's native context menu on every right-click outside an
/// editing context, not only on an element carrying a `data-oncontextmenu`
/// handler.
///
/// **Default off, and opt-in on purpose.** `mount_into` / `mount_selector`
/// hydrate an island into a page somebody else wrote, and a widget that took the
/// right-click away from the rest of that page — links, images, selected text,
/// the browser's own inspect — would be a bug. A whole-page rinch app that
/// renders its own menus is the case where the answer flips, so it is the app
/// that says so.
///
/// Turning it on is what makes an in-app context menu look native rather than
/// wearing the browser's menu on top of it. Rinch's own `ContextMenu` portals
/// its overlay to `body`, outside the subtree the handler lives on, so a
/// right-click *inside the open menu* finds no `data-oncontextmenu` at all —
/// that overlay is precisely where the page's default was still firing.
///
/// **What it leaves alone: text fields and editable content** (issue #812). A
/// right-click on a `<textarea>`, on an `<input>` of type `text`, `search`,
/// `url`, `tel`, `email`, `password` or `number` (a missing or unknown `type`
/// is `text`), or on content whose `isContentEditable` is true keeps the
/// browser's menu, `readonly` and `disabled` fields included. That menu is the
/// user's cut, copy and paste, spelling suggestions, autofill and password
/// manager, and a page cannot rebuild it: reading the clipboard asks the user
/// for permission first, and spelling suggestions and autofill entries are not
/// offered to page script. The carve-out is for editing, not for text: outside
/// editable content, selected text, a checkbox, a `<select>` and a label beside
/// a field are still suppressed, and so is a `contenteditable="false"` island.
/// *Inside* editable content the browser reports a checkbox, a `<select>` or a
/// label as editable too (`isContentEditable`), so they keep its menu there.
///
/// **A live `data-oncontextmenu` handler still wins**, in a field as anywhere
/// else: it is dispatched and the browser's menu is suppressed, whether this
/// flag is on or not. An app that wants its own menu inside a field attaches
/// one there.
///
/// Page-global and immediate: it applies to every mounted root on the page, and
/// can be flipped at any time (an app that suppresses only while its own menu is
/// open, say).
pub fn set_suppress_native_context_menu(suppress: bool) {
    SUPPRESS_NATIVE_CONTEXT_MENU.with(|f| f.set(suppress));
}

/// Whether [`set_suppress_native_context_menu`] is currently on.
pub fn suppresses_native_context_menu() -> bool {
    SUPPRESS_NATIVE_CONTEXT_MENU.with(|f| f.get())
}

/// Whether `event` is a press of a key whose default sends `contextmenu`: the
/// menu key, or F10 with Shift. Other modifiers are not read: whether the
/// browser sends a menu for the chord is its own business, and a `contextmenu`
/// that does follow the press is the key's either way.
fn is_menu_key_press(event: &web_sys::KeyboardEvent) -> bool {
    let key = event.key();
    key == "ContextMenu" || (key == "F10" && event.shift_key())
}

/// Install the `window` capture listeners that keep [`KEY_MARK`], once.
fn ensure_key_tracking() {
    if KEY_TRACKING_INSTALLED.with(|f| f.replace(true)) {
        return;
    }
    let Some(window) = web_sys::window() else {
        return;
    };
    let window: web_sys::EventTarget = window.into();
    add_capture_on(&window, "keydown", |event: web_sys::KeyboardEvent| {
        MENU_SINCE_KEYDOWN.with(|c| c.set(false));
        let mark = is_menu_key_press(&event).then_some(event);
        MENU_KEYDOWN.with(|k| *k.borrow_mut() = mark.clone());
        KEY_MARK.with(|m| *m.borrow_mut() = mark);
    });
    // The release of the menu key or of Shift+F10, where its press sent no
    // menu (Windows sends it on the release): matched by the key alone, as
    // Shift may already be up when F10 is released.
    add_capture_on(&window, "keyup", |event: web_sys::KeyboardEvent| {
        let pressed = MENU_KEYDOWN.with(|k| {
            k.borrow()
                .as_ref()
                .is_some_and(|down| down.key() == event.key())
        });
        if pressed && !MENU_SINCE_KEYDOWN.with(Cell::get) {
            KEY_MARK.with(|m| *m.borrow_mut() = Some(event));
        }
    });
    for press in ["pointerdown", "mousedown"] {
        add_capture_on(&window, press, |_: web_sys::Event| {
            KEY_MARK.with(|m| m.borrow_mut().take());
        });
    }
    repeat_press::install(&window);
}

/// Spend the key mark: whether a menu-key press, not prevented, came since the
/// last pointer press, other key or `contextmenu`.
fn take_key_mark() -> bool {
    MENU_SINCE_KEYDOWN.with(|c| c.set(true));
    KEY_MARK
        .with(|m| m.borrow_mut().take())
        .is_some_and(|press| !press.default_prevented())
}

/// Whether `event`, a `contextmenu`, came from the keyboard (module docs).
/// Spends the key mark, so call it once per event.
fn opened_by_keyboard(event: &web_sys::Event) -> bool {
    let marked = take_key_mark();
    let mouse = event.dyn_ref::<web_sys::MouseEvent>();
    if mouse.is_some_and(|m| m.buttons() != 0) {
        return false;
    }
    let keyboard_shaped = mouse.is_some_and(|m| m.button() == -1)
        || event
            .dyn_ref::<web_sys::PointerEvent>()
            .is_some_and(|p| p.pointer_type().is_empty());
    keyboard_shaped || marked
}

/// The `<input>` types whose native context menu is an editing menu (issue
/// #812). Compared against the `type` IDL property, which the browser has
/// already normalised: a missing, unknown or wrongly-cased `type` reads `"text"`.
const TEXT_LIKE_INPUT_TYPES: &[&str] = &[
    "text", "search", "url", "tel", "email", "password", "number",
];

/// Whether a right-click at `el` opens the browser's **editing** menu — cut,
/// copy, paste, spelling suggestions, autofill — which
/// [`set_suppress_native_context_menu`] leaves alone (issue #812): a
/// `<textarea>`, a text-like `<input>`, or editable content.
///
/// The control is the target or an ancestor of it, never a sibling: a label or
/// an icon beside a field in its wrapper is not the field. `readonly` and
/// `disabled` are deliberately not read: a read-only field's menu still offers
/// Copy, and a disabled one's is the browser's business. `<select>` and the
/// rich-text editor's container are not here — neither has an editing menu to
/// keep — but the editor's hidden capture `<textarea>` is, whenever it is the
/// target.
fn in_native_editing_context(el: &web_sys::Element) -> bool {
    if el.closest("textarea").ok().flatten().is_some() {
        return true;
    }
    let text_like_input = el
        .closest("input")
        .ok()
        .flatten()
        .and_then(|input| input.dyn_into::<web_sys::HtmlInputElement>().ok())
        .is_some_and(|input| TEXT_LIKE_INPUT_TYPES.contains(&input.type_().as_str()));
    text_like_input || in_content_editable(el)
}

/// Listen for `contextmenu` on `browser_doc`, for the whole page.
pub(super) fn install(browser_doc: &web_sys::Document) {
    ensure_key_tracking();
    // Contextmenu delegation: dispatch `data-oncontextmenu`, and suppress the
    // browser's own menu.
    //
    // Those are two questions, and this listener used to answer them with one
    // `if let`: the default was prevented only on the branch that found a
    // handler. So a right-click anywhere else still opened the browser's menu —
    // including on `ContextMenu`'s own overlay, which is portalled to `body`,
    // outside the subtree the handler is on, so it carries no
    // `data-oncontextmenu` and the native menu landed on top of rinch's. They
    // are separated here: prevent the default when a handler was found **or**
    // [`set_suppress_native_context_menu`] is on and the target is not in an
    // editing context (issue #812), dispatch only when one was found.
    let contextmenu_closure = Closure::wrap(Box::new(move |event: web_sys::Event| {
        // This root's code (#2811): see `crate::mark_event_root`.
        let _root = crate::mark_event_root(&event);
        // Read for every `contextmenu`, handled or not, so the key mark is
        // spent by the menu it announced (#2170: a menu the keyboard opened
        // selects its first item; #3386: the signals).
        let from_keyboard = opened_by_keyboard(&event);
        // The pointer press behind it was answered on its `pointerdown` by an
        // overlay that closed and asked for no repeat (`repeat_press`): the
        // menu it would have opened on what was under the overlay is taken.
        if !from_keyboard && repeat_press::take_press_answered() {
            event.prevent_default();
            return;
        }
        // Like `click`, not narrowed (issue #811): a `contextmenu` that is no
        // `MouseEvent` still runs a live handler, at the element's centre with
        // nothing held, rather than reading `undefined` positions.
        let mouse = event.dyn_ref::<web_sys::MouseEvent>();
        let target = event
            .target()
            .and_then(|target| target.dyn_into::<web_sys::Element>().ok());
        // "Open link in new tab" on a claimed link would open it.
        // (The link itself: it may be in an `HtmlView`'s shadow root, #2357.)
        if deep_target(&event).is_some_and(|d| claimed_link_menu_blocked(&d)) {
            event.prevent_default();
        }
        // A stale `data-oncontextmenu` — its scope disposed, the attribute
        // outliving the handler (issue #141) — is not a handler. Without this
        // check it both swallowed the browser's menu and dispatched nothing,
        // leaving the right-click doing precisely nothing; the desktop's
        // `dispatch_oncontextmenu` has always filtered on `has_click_handler`,
        // and answering `false` there is what lets the click path run instead.
        // Only the nearest carrier is considered, on both backends: the walk
        // stops at the first element wearing the attribute.
        let handler = target
            .as_ref()
            .and_then(|el| nearest_handler(el, "data-oncontextmenu"))
            .filter(|(_, id)| events::has_click_handler(*id));

        // The flag is for the menus an app draws itself. In a text field there
        // usually is none, and the browser's menu there is the user's cut, copy,
        // paste and spelling, which a page cannot rebuild — so the flag leaves
        // an editing context alone. A live handler is checked first and still
        // wins: an app that wants its own menu inside a field attaches one.
        if handler.is_some()
            || (suppresses_native_context_menu()
                && !target.as_ref().is_some_and(in_native_editing_context))
        {
            event.prevent_default();
        }

        if let Some((menu_el, id)) = handler {
            let point = mouse.map(|m| (m.client_x() as f32, m.client_y() as f32));
            let modifiers = mouse.map(modifiers_from_event).unwrap_or_default();
            set_click_context_for(
                &menu_el,
                point,
                Default::default(),
                events::MouseButton::Right,
                modifiers,
            );
            events::take_repeat_press();
            events::set_context_menu_from_keyboard(from_keyboard);
            events::dispatch_event(id);
            events::set_context_menu_from_keyboard(false);
            // A handler that took its overlay down asked for the press again
            // (`events::repeat_press`: a right press outside an open
            // `ContextMenu` re-opens one on what is under the point). The
            // browser lays out on demand, so the point already hits what the
            // overlay covered; that element's own handler runs here, once.
            // A press rinch saw was repeated on its `pointerdown` already
            // (`repeat_press`), and its `contextmenu` reaches what was under
            // the overlay by itself; this is for a press it did not see (a
            // page's earlier `window` capture listener stopped it), or a
            // `contextmenu` with no press (a long press on a touch screen).
            if events::take_repeat_press()
                && !from_keyboard
                && let Some((x, y)) = point
                && let Some(under) = element_from_point(x, y)
                && let Some((under_el, under_id)) = nearest_handler(&under, "data-oncontextmenu")
                    .filter(|(_, id)| events::has_click_handler(*id))
            {
                set_click_context_for(
                    &under_el,
                    Some((x, y)),
                    Default::default(),
                    events::MouseButton::Right,
                    modifiers,
                );
                events::dispatch_event(under_id);
                events::take_repeat_press();
            }
        }
    }) as Box<dyn FnMut(_)>);
    browser_doc
        .add_event_listener_with_callback(
            "contextmenu",
            contextmenu_closure.as_ref().unchecked_ref(),
        )
        .unwrap();
    contextmenu_closure.forget();
}
