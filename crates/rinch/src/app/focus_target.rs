//! The focus arbiter's types: what holds keyboard focus, and what a press
//! does to it.

/// What currently owns keyboard / IME input. Exactly one target is focused at a
/// time — the [`RinchApp::set_focus_target`](super::RinchApp::set_focus_target) choke-point tears the previous one
/// down before installing the next, so focus is **mutually exclusive by
/// construction** (design A10). The runtime routes `KeyDown`/`KeyUp` (and `Ime`)
/// by matching on this single field instead of the old order-dependent
/// interceptor-then-fallback chain that caused the dual-arm routing bugs.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) enum FocusTarget {
    /// Nothing focused — keys fall through to the global handlers (DevTools,
    /// inspect mode, Tab navigation, read-only text-selection caret motion).
    #[default]
    None,
    /// A render surface (game viewport / custom renderer), by surface id.
    Surface(usize),
    /// An `<input>`/`<textarea>` (the rinch-editable engine), by DOM node id.
    Input(u64),
    /// A native `<select>` whose popup is open, by the select's DOM node id. The
    /// popup nodes and highlight live in [`RinchApp::open_select`](super::RinchApp::open_select) (issue #121).
    Select(u64),
    /// A rich-text editor (`rinch-editor-core`) instance, by container node id.
    #[cfg(feature = "windowing")]
    Editor(u64),
    /// A generic focusable DOM node (`tabindex >= 0`, no text engine), by DOM
    /// node id — a custom control reached via Tab or `request_focus`
    /// (issue #228). Enter/Space dispatch its click handler; it drives no IME.
    Node(u64),
}

/// What a pointer press does to the keyboard claim — the answer
/// [`RinchApp::resolve_click_focus`](super::RinchApp::resolve_click_focus) gives, and the one both the mousedown
/// claim and `handle_click`'s release check act on.
///
/// Distinct from [`FocusTarget`] because "focus nothing" and "leave focus
/// alone" are different instructions, and telling them apart is the whole of
/// issue #312: without a `Preserve`, a toolbar button over an editor had no
/// way to take the click without taking the keyboard.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum PressFocus {
    /// The press focuses this node.
    Node(u64),
    /// The press is on this enabled text field or `<select>`, which has focus
    /// machinery of its own: the click path claims it, so a generic node's claim
    /// is released.
    Control(u64),
    /// The press focuses nothing, so a generic node's claim is released.
    Release,
    /// The press declines to move focus at all (`data-nofocus`): whatever holds
    /// the keyboard keeps it — editor, input, surface or node — and the click
    /// still fires.
    Preserve,
}
