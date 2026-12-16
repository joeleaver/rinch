/// Whether a browser `click` should dispatch `data-rid`, given whether a
/// pointer gesture that *acted* is in flight and whether the event is
/// trusted.
///
/// A pointer gesture whose `pointerdown` dispatched (or armed a drag or a
/// deferred tap) has already activated, so its trusted click is a
/// duplicate. One whose press acted on nothing passes its click through
/// (issue #272): that is the only route by which a `<label for>` outside
/// every `data-rid` activates a wrapper around its control. A trusted click with no gesture in flight is a
/// keyboard activation (the browser's synthesised click for Enter on a
/// focused `<button>`) or an assistive-technology activation — AT clicks
/// are *trusted*, with no pointer or key event of their own on
/// Firefox/WebKit — and dispatches. An *untrusted* click (`element.click()`,
/// `dispatchEvent`) has no pointerdown behind it and always dispatches.
/// The gate is about the interaction, not the event's shape: `detail == 0`
/// cannot separate a keyboard click from the trusted, detail-0 click a
/// `<label>` fires at its control after a mouse press.
pub fn click_should_dispatch(acted_gesture: bool, is_trusted: bool) -> bool {
    !is_trusted || !acted_gesture
}

/// Whether `key` (a `KeyboardEvent.key` value) activates a focused
/// element, mirroring desktop's Enter | Space (`"Spacebar"` is the legacy
/// spelling some engines still report).
pub fn key_activates(key: &str) -> bool {
    matches!(key, "Enter" | " " | "Spacebar")
}

/// The elements a keydown may activate at all — a deliberate activation
/// target, as a selector for `Element.matches` on the focused element: a
/// `tabindex` node (desktop's `FocusTarget::Node` rule) or a control the
/// browser activates itself on some key. Anything else the browser
/// focuses on its own — a keyboard-focusable scroll container, `<video
/// controls>` — keeps its keys: Space there scrolls or plays, it does not
/// activate the clickable around it.
pub const ACTIVATABLE_SELECTOR: &str = "[tabindex], button, a[href], summary";

/// Elements the browser activates itself on `key` by synthesising a
/// `click` (which the click listener dispatches), as a selector for
/// `Element.matches` on the focused element. Browser activation is per
/// (element, key): `<a href>` on Enter only — Space scrolls — while
/// `<button>` and `<summary>` take both. The keydown path must stay out of
/// these or they would fire twice; Space on a link therefore goes through
/// the keydown path (desktop parity — no navigation, which Space never
/// did). Inputs never reach this: they are text controls first.
pub fn native_activation_selector(key: &str) -> Option<&'static str> {
    match key {
        "Enter" => Some("button, a[href], summary"),
        " " | "Spacebar" => Some("button, summary"),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
