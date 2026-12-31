//! Textarea component.
//!
//! Multi-line text input with label and description support.

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::{Component, InputCallback};
use std::rc::Rc;

pub type ReactiveString = Rc<dyn Fn() -> String>;

/// A multi-line text input field.
#[derive(Default)]
pub struct Textarea {
    /// Label displayed above the textarea.
    pub label: String,
    /// The field's `id` (Mantine's `id`): its label's `for` names it, and the
    /// description and error are `{id}-description` / `{id}-error`. Empty
    /// generates a unique one per render (issue #2034).
    pub id: String,
    /// Description displayed below the textarea.
    pub description: String,
    /// Error message to display.
    pub error: String,
    /// Placeholder text.
    pub placeholder: String,
    /// Size (xs, sm, md, lg, xl).
    pub size: String,
    /// Whether the textarea is disabled.
    pub disabled: bool,
    /// Whether the textarea is required.
    pub required: bool,
    /// Whether the textarea should grow with its content, up to `max_rows`.
    ///
    /// Chrome's own `<textarea>` keeps its `rows` height whatever it holds
    /// unless CSS says `field-sizing: content`; this turns that on (#3203).
    /// The control is then as tall as its text's lines as laid out —
    /// **wrapped lines included** — at least `min_rows` lines (default 2;
    /// it replaces the size step's 60–120px floor) and at most `max_rows`
    /// (past it the text scrolls inside). It follows every value change,
    /// typed or set, and every width change, in rinch and in a browser that
    /// has `field-sizing` (Chrome and Edge 123+).
    ///
    /// The floor and the cap are lines of the control's own line height
    /// inside its **real** padding and border, under either `box-sizing`
    /// (#3264): a restyled field is `min_rows` lines tall, not the default
    /// padding's height. An app's own `min-height` and `max-height` still
    /// apply on top: the field is at least the larger of the app's
    /// `min-height` and `min_rows` lines, at most the smaller of its
    /// `max-height` and `max_rows` lines.
    ///
    /// For a browser without `field-sizing` (Firefox, Safari), the `rows`
    /// attribute is also kept at the value's `\n`-separated line count,
    /// clamped to `min_rows` and `max_rows`, so the control still grows by
    /// explicit lines there; wrapped lines do not grow it in those browsers.
    /// `rows` tracks a controlled value ([`Self::value_fn`]) on every change
    /// and an uncontrolled `value` once, at mount. Under `field-sizing:
    /// content` `rows` is ignored.
    pub autosize: bool,
    /// Minimum number of visible text rows.
    ///
    /// Renders as the `rows` attribute, which sizes the control to that many
    /// lines (plus padding and border). Defaults to 2 rows when unset, matching
    /// HTML. A larger CSS `min-height` still wins. With [`Self::autosize`] on,
    /// this is the floor the control never shrinks below (that many lines of
    /// its text inside its own padding and border, no more than `max_rows`)
    /// rather than the fixed value.
    pub min_rows: Option<u32>,
    /// Maximum number of visible text rows.
    ///
    /// Caps the control at that many lines of its own line height, inside
    /// its own padding and border under either `box-sizing` (#3264; before,
    /// a `max-height` in the stylesheet's default padding, issue #715). The
    /// cap is written as a line bound (`rinch_core::dom::line_bounds`):
    /// rinch clamps the control's content height to it, and in a browser
    /// rinch-web writes the matching `max-height`, the smaller of the app's
    /// own and the cap. A `min-height` still wins over it, as an author's
    /// `min-height` beats `max-height` on any element: the stylesheet's own
    /// 60–120px floor when it is taller, so a `max_rows` under about 3 lines
    /// is unreachable at every size step. With [`Self::autosize`] on, that
    /// floor is replaced by `min_rows` lines (no more than `max_rows`), so
    /// every `max_rows` binds.
    pub max_rows: Option<u32>,
    /// Current value.
    pub value: String,
    /// Reactive value getter for fine-grained updates.
    pub value_fn: Option<ReactiveString>,
    /// Callback when textarea content changes.
    pub oninput: Option<InputCallback>,
    /// Callback when the typed gesture commits (focus leaves the textarea
    /// after a modification) — HTML `change` semantics, receives the final
    /// value. Fires only if the value changed since focus (issue #226).
    pub onchange: Option<InputCallback>,
    /// Spellchecking for this field (#2862): `Some(false)` turns it off,
    /// `Some(true)` turns it on inside a subtree that turned it off, `None`
    /// (the default) inherits the nearest ancestor's `spellcheck`, which is
    /// on unless something above says otherwise.
    pub spellcheck: Option<bool>,
    /// The field's HTML `autocomplete` attribute (#3028): a token list such as
    /// `"username"`, `"current-password"`, `"new-password"`, `"email"` or
    /// `"one-time-code"`, which password managers and the browser's autofill
    /// read. Empty (the default) writes no attribute, the browser's default.
    /// On desktop the attribute is kept on the element for the DOM; there is
    /// no autofill there.
    pub autocomplete: String,
    /// The field's HTML `inputmode` attribute (#3048): which on-screen
    /// keyboard a touch device shows, one of `"none"`, `"text"`, `"decimal"`,
    /// `"numeric"`, `"tel"`, `"search"`, `"email"` or `"url"` (`"numeric"`
    /// brings up a digit pad for a one-time code). Empty (the default) writes
    /// no attribute, the browser's default. On desktop the attribute is kept
    /// on the element for the DOM; it changes nothing there.
    pub inputmode: String,
}

impl std::fmt::Debug for Textarea {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Textarea")
            .field("label", &self.label)
            .field("id", &self.id)
            .field("description", &self.description)
            .field("error", &self.error)
            .field("placeholder", &self.placeholder)
            .field("size", &self.size)
            .field("disabled", &self.disabled)
            .field("required", &self.required)
            .field("autosize", &self.autosize)
            .field("min_rows", &self.min_rows)
            .field("max_rows", &self.max_rows)
            .field("value", &self.value)
            .field("value_fn", &self.value_fn.as_ref().map(|_| "<reactive>"))
            .field("oninput", &self.oninput.as_ref().map(|_| "<callback>"))
            .field("onchange", &self.onchange.as_ref().map(|_| "<callback>"))
            .field("spellcheck", &self.spellcheck)
            .field("autocomplete", &self.autocomplete)
            .field("inputmode", &self.inputmode)
            .finish()
    }
}

impl Textarea {
    /// Generate the CSS class string for this textarea.
    pub fn class_string(&self) -> String {
        let mut classes = vec!["rinch-textarea"];

        // Size
        if !self.size.is_empty() {
            match self.size.as_str() {
                "xs" => classes.push("rinch-textarea--xs"),
                "sm" => classes.push("rinch-textarea--sm"),
                "md" => classes.push("rinch-textarea--md"),
                "lg" => classes.push("rinch-textarea--lg"),
                "xl" => classes.push("rinch-textarea--xl"),
                _ => {}
            }
        }

        // Error state
        if !self.error.is_empty() {
            classes.push("rinch-textarea--error");
        }

        // Autosize
        if self.autosize {
            classes.push("rinch-textarea--autosize");
        }

        classes.join(" ")
    }
}

impl Component for Textarea {
    fn render(&self, __scope: &mut RenderScope, _children: &[NodeHandle]) -> NodeHandle {
        let container = rinch_macros::rsx! { div { class: "rinch-textarea" } };
        container.set_attribute("class", &self.class_string());

        // Label
        let ids = crate::field_ids::FieldIds::new(&self.id);
        let mut label_node = None;
        if !self.label.is_empty() {
            let label_text = &self.label;
            let label =
                rinch_macros::rsx! { label { class: "rinch-textarea__label", {label_text} } };

            if self.required {
                let required_span =
                    rinch_macros::rsx! { span { class: "rinch-textarea__required", "*" } };
                // The asterisk is drawn for the eye; the field says it is required
                // itself (`required`), so a screen reader does not read "star".
                required_span.set_attribute("aria-hidden", "true");
                label.append_child(&required_span);
            }

            container.append_child(&label);
            label_node = Some(label);
        }

        // Textarea element
        let textarea = rinch_macros::rsx! { textarea { class: "rinch-textarea__input" } };
        if let Some(on) = self.spellcheck {
            textarea.set_attribute("spellcheck", if on { "true" } else { "false" });
        }
        crate::entry_attrs::write_entry_hints(&textarea, &self.autocomplete, &self.inputmode);

        if !self.placeholder.is_empty() {
            textarea.set_attribute("placeholder", &self.placeholder);
        }
        if self.disabled {
            textarea.set_attribute("disabled", "");
        }
        if self.required {
            textarea.set_attribute("required", "");
        }

        // `max_rows` caps the control at that many lines of its own text, and
        // under `autosize` `min_rows` floors it: line bounds both backends
        // read (#3264, `rinch_core::dom::line_bounds`), not a `min-height` or
        // `max-height` written here. Those were in the stylesheet's default
        // padding and border, so a restyled field was the wrong height, and
        // inline they beat the app's own `min-height`. rinch-dom clamps the
        // content height to them, so the field's real padding, border and
        // `box-sizing` surround it and the app's `min-height`/`max-height`
        // clamp the result; rinch-web works them out from the computed style
        // and combines them with the app's values.
        use rinch_core::dom::line_bounds::{MAX_LINES_ATTR, MIN_LINES_ATTR};
        if let Some(rows) = self.max_rows {
            textarea.set_attribute(MAX_LINES_ATTR, &rows.max(1).to_string());
        }

        let min_rows = self.min_rows.unwrap_or(2).max(1);
        if self.autosize {
            // The control is sized by its text, wrapped lines and all
            // (#3203), between `min_rows` and `max_rows` lines. The floor
            // replaces the size step's stylesheet floor (60–120px, more than
            // one line), which leaves out `--autosize` fields, so `min_rows: 1`
            // is one line. It never exceeds the cap.
            let floor = self
                .max_rows
                .map_or(min_rows, |max| min_rows.min(max.max(1)));
            textarea.set_style("field-sizing", "content");
            textarea.set_attribute(MIN_LINES_ATTR, &floor.to_string());
            let max_rows = self.max_rows;
            let rows_for = move |value: &str| -> u32 {
                let lines = (value.lines().count().max(1) as u32).max(min_rows);
                match max_rows {
                    Some(max) => lines.min(max.max(min_rows)),
                    None => lines,
                }
            };
            if let Some(ref value_fn) = self.value_fn {
                let value_fn = value_fn.clone();
                textarea.set_attribute("rows", &rows_for(&value_fn()).to_string());
                let field = textarea.clone();
                __scope.create_effect(rinch_core::leftovers::runs_again(move || {
                    field.set_attribute("rows", &rows_for(&value_fn()).to_string());
                }));
            } else {
                textarea.set_attribute("rows", &rows_for(&self.value).to_string());
            }
        } else if let Some(rows) = self.min_rows {
            textarea.set_attribute("rows", &rows.to_string());
        }

        // Reactive value binding
        if let Some(ref value_fn) = self.value_fn {
            // Written now and on every change — minus the echo of the user's
            // own keystroke, which the field already shows (#238).
            crate::value_binding::bind_value_fn(__scope, &textarea, value_fn);
        } else if !self.value.is_empty() {
            textarea.set_attribute("value", &self.value);
        }

        // Input handler — always register so the runtime can route text input
        // to this element, even without an explicit oninput callback.
        {
            let callback = self.oninput.clone();
            let handler_id = __scope.register_input_handler(move |value| {
                if let Some(cb) = &callback {
                    cb.invoke(value);
                }
            });
            textarea.set_attribute("data-oninput", &handler_id.to_string());
        }

        // Change handler — the commit boundary (issue #226)
        if let Some(callback) = &self.onchange {
            let callback = callback.clone();
            let handler_id = __scope.register_input_handler(move |value| {
                callback.invoke(value);
            });
            textarea.set_attribute("data-onchange", &handler_id.to_string());
        }

        container.append_child(&textarea);

        // Description
        let mut desc_node = None;
        if !self.description.is_empty() {
            let desc = &self.description;
            let desc_div =
                rinch_macros::rsx! { div { class: "rinch-textarea__description", {desc} } };
            container.append_child(&desc_div);
            desc_node = Some(desc_div);
        }

        // Error
        let mut err_node = None;
        if !self.error.is_empty() {
            let err = &self.error;
            let err_div = rinch_macros::rsx! { div { class: "rinch-textarea__error", {err} } };
            container.append_child(&err_div);
            err_node = Some(err_div);
        }

        // The label names the field (#2034).
        ids.wire(
            &textarea,
            true,
            label_node.as_ref(),
            desc_node.as_ref(),
            err_node.as_ref(),
        );

        container
    }
}
