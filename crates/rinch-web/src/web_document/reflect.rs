//! Attribute writes mirrored into the DOM properties they reflect.

use super::*;

/// `v` with an infinity, which means the end of the range
/// (`DomScroll::set_scroll_top`), made a number past any end: a browser reads
/// a non-finite offset as 0.
pub(super) fn finite_scroll(v: f64) -> f64 {
    if v.is_infinite() {
        f64::from(i32::MAX).copysign(v)
    } else {
        v
    }
}

/// Coerces a scroll offset to whatever `Element::set_scroll_{top,left}` expects.
///
/// web-sys types these setters as `i32` on stable, but as `f64` under
/// `--cfg=web_sys_unstable_apis` (which an OPFS storage backend needs for
/// `FileSystemSyncAccessHandle`). Converting here keeps the call sites clean and
/// preserves sub-pixel scroll offsets on the unstable path.
#[cfg(web_sys_unstable_apis)]
pub(super) fn scroll_px(v: f64) -> f64 {
    finite_scroll(v)
}

#[cfg(not(web_sys_unstable_apis))]
pub(super) fn scroll_px(v: f64) -> i32 {
    v as i32
}

/// Returns true if the tag name is an SVG element.
///
/// SVG elements must be created with `createElementNS` using the SVG namespace,
/// otherwise the browser treats them as unknown HTML elements and won't render them.
pub(super) fn is_svg_tag(tag: &str) -> bool {
    matches!(
        tag,
        "svg"
            | "path"
            | "circle"
            | "ellipse"
            | "line"
            | "polyline"
            | "polygon"
            | "rect"
            | "g"
            | "defs"
            | "use"
            | "text"
            | "tspan"
            | "clipPath"
            | "mask"
            | "pattern"
            | "image"
            | "foreignObject"
            | "animate"
            | "animateTransform"
            | "set"
            | "stop"
            | "linearGradient"
            | "radialGradient"
            | "filter"
            | "feGaussianBlur"
            | "feOffset"
            | "feMerge"
            | "feMergeNode"
            | "feFlood"
            | "feComposite"
            | "feBlend"
            | "symbol"
            | "marker"
            | "title"
            | "desc"
    )
}

/// Mirror an attribute onto the live DOM *property* for the form-control
/// attributes that browsers reflect asymmetrically (`value`, `checked`,
/// `selected`, `indeterminate`).
///
/// For `<input>`/`<textarea>`/`<select>`/`<option>` the attribute only seeds the
/// control's *default* value. Once the user edits the control it becomes "dirty"
/// and the browser no longer mirrors the attribute into the property, so a
/// reactive `value:`/`checked:` binding that writes the attribute would silently
/// stop updating the displayed value. Writing the property keeps the control in
/// sync with the signal even after it has been typed into / toggled (issue #100).
///
/// The property is only written when it actually differs from the requested
/// value. For `value` that avoids resetting the caret to the end on the common
/// echo path (user types → `oninput` → signal → effect re-writes the same
/// string); for the boolean properties it just skips redundant DOM writes.
/// The exception is a `<textarea>`, whose equal write goes through `set_value`
/// anyway: that sets its dirty value flag (it stops following its text
/// children) without moving the cursor (#1222).
///
/// A `value` write to the control that holds focus is the user's live text
/// being rewritten under them (issue #238): the selection is mapped through
/// the rewrite and restored (see [`write_live_text`]) rather than left where
/// `set_value` puts it — at the end — and a write during an IME composition is
/// deferred to `compositionend`.
pub(super) fn sync_reflected_property(node: &web_sys::Node, name: &str, value: &str) {
    match name {
        "value" => {
            // Each control type exposes value()/set_value(); write only when it
            // differs (the `!= value` guard avoids a caret reset on the echo path).
            if let Some(input) = node.dyn_ref::<web_sys::HtmlInputElement>() {
                // A file input's value setter throws `InvalidStateError` for any
                // non-empty string (the browser forbids setting a file path
                // programmatically), and web-sys' `set_value` is not a `catch`
                // binding — the exception would unwind uncaught across the wasm
                // boundary. Only `""` is permitted (it clears the selection), so
                // skip any other value on a file input.
                let settable = input.type_() != "file" || value.is_empty();
                if settable && input.value() != value {
                    write_live_text(&TextControl::Input(input), value);
                }
            } else if let Some(textarea) = node.dyn_ref::<web_sys::HtmlTextAreaElement>() {
                if textarea.value() != value {
                    write_live_text(&TextControl::TextArea(textarea), value);
                } else {
                    // An equal write is still a write: it sets the dirty value
                    // flag, as a script `.value` write does in Chrome 153, so
                    // the field stops following its text children — as on
                    // desktop, where the flag is the attribute's presence
                    // (#1222). The setter moves the cursor only when the value
                    // changes, so the echo path keeps its caret.
                    textarea.set_value(value);
                }
            } else if let Some(select) = node.dyn_ref::<web_sys::HtmlSelectElement>()
                && select.value() != value
            {
                select.set_value(value);
            }
        }
        // `indeterminate` is the one member of the reflected family with **no**
        // content attribute at all — it is a property-only IDL flag, HTML has no
        // `indeterminate` attribute, and `is_boolean_attribute` does not list
        // it. So it has no presence for anyone to read and the string is all
        // there is: truthiness is the only mapping available, and it stays.
        // `checked` and `selected` are real attributes and go through
        // [`sync_presence_property`] instead (issue #622).
        "indeterminate" => {
            if let Some(input) = node.dyn_ref::<web_sys::HtmlInputElement>() {
                let on = attr_is_truthy(value);
                if input.indeterminate() != on {
                    input.set_indeterminate(on);
                }
            }
        }
        _ => {}
    }
}

/// Mirror a **presence** boolean attribute (`checked`, `selected`, `muted`)
/// onto the live IDL property it reflects.
///
/// The content attribute is only the control's *default*: the browser sets a
/// dirty checkedness / selectedness flag on the first user toggle and stops
/// mirroring the attribute into the property from then on. rinch has no such
/// flag: desktop's `:checked` (`stylo_impl.rs`) reads the attribute and nothing
/// else, and an `<option>`'s selectedness (`select.rs`) is *seeded* from the
/// attribute and then moved only by rinch's own writes of it (#692) — never by
/// a user's pick, which the desktop popup records on the `<select>`'s own
/// `value`. So the app's write has to win on both backends, which is why the
/// property is written here at all (issue #100).
///
/// What it is told is the attribute's **presence**, never its string. A present
/// `checked` checks the box whatever it holds, `"false"` included — the
/// browser's own rule for raw markup, measured in
/// `tests/it/document/boolean_attributes.rs::html_reads_a_present_boolean_attribute_as_true_whatever_its_value`
/// — and absence is the only off state (issue #622). The truthiness mapping that
/// used to sit here belongs to the *writer*,
/// [`rinch_core::dom::NodeHandle::write_attribute`], which removes the attribute
/// for a falsey value before the backend sees it (issue #551).
///
/// `muted` (issue #754) is NOT a browser-reflected property — HTML gives the
/// `muted` *content* attribute no dynamic effect at all; it only seeds
/// `defaultMuted` once, at the media element's load algorithm. rinch mirrors it
/// dynamically anyway, deliberately more dynamic than HTML, because a
/// reactive `muted: {|| m.get()}` binding is otherwise unmutable after the
/// first load — the same shape #100 fixed for `checked`/`selected`, chosen as
/// option 1 of the issue's three.
pub(super) fn sync_presence_property(node: &web_sys::Node, name: &str, present: bool) {
    match name {
        "checked" => {
            if let Some(input) = node.dyn_ref::<web_sys::HtmlInputElement>() {
                // From here on rinch owns its checked state: a click running a
                // rinch handler does not toggle it natively (issue #3169).
                crate::event_delegation::mark_checked_owned(input);
                if input.checked() != present {
                    input.set_checked(present);
                }
            }
        }
        "selected" => {
            if let Some(option) = node.dyn_ref::<web_sys::HtmlOptionElement>()
                && option.selected() != present
            {
                option.set_selected(present);
            }
        }
        "muted" => {
            if let Some(media) = node.dyn_ref::<web_sys::HtmlMediaElement>()
                && media.muted() != present
            {
                media.set_muted(present);
            }
        }
        _ => {}
    }
}
