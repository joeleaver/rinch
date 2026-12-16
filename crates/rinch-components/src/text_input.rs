//! TextInput component.
//!
//! A single-line text input field with label and error support.

use rinch_core::dom::{NodeHandle, RenderScope};
use rinch_core::{Callback, Component, InputCallback};
use std::rc::Rc;

/// Reactive callback type for string state.
pub type ReactiveString = Rc<dyn Fn() -> String>;

/// TextInput size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextInputSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
    Xl,
}

impl TextInputSize {
    /// Get the CSS class name for this size.
    pub fn class_name(&self) -> &'static str {
        match self {
            TextInputSize::Xs => "rinch-text-input--xs",
            TextInputSize::Sm => "rinch-text-input--sm",
            TextInputSize::Md => "rinch-text-input--md",
            TextInputSize::Lg => "rinch-text-input--lg",
            TextInputSize::Xl => "rinch-text-input--xl",
        }
    }
}

impl std::str::FromStr for TextInputSize {
    type Err = ();

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_lowercase().as_str() {
            "xs" => Ok(TextInputSize::Xs),
            "sm" => Ok(TextInputSize::Sm),
            "md" => Ok(TextInputSize::Md),
            "lg" => Ok(TextInputSize::Lg),
            "xl" => Ok(TextInputSize::Xl),
            _ => Err(()),
        }
    }
}

/// A single-line text input field.
#[derive(Default)]
pub struct TextInput {
    /// Input label.
    pub label: String,
    /// The field's `id` (Mantine's `id`): its label's `for` names it, and the
    /// description and error are `{id}-description` / `{id}-error`. Empty
    /// generates a unique one per render (issue #2034).
    pub id: String,
    /// Placeholder text.
    pub placeholder: String,
    /// Description text below the input.
    pub description: String,
    /// Error message (shows error styling when present).
    pub error: String,
    /// Input size (xs, sm, md, lg, xl).
    pub size: String,
    /// Whether the input is disabled.
    pub disabled: bool,
    /// Whether the input is required.
    pub required: bool,
    /// Override border radius.
    pub radius: String,
    /// Input type (text, password, email, etc.).
    pub input_type: String,
    /// Current value.
    pub value: String,
    /// Reactive value getter - use this for fine-grained updates.
    /// When provided, the input value updates automatically when the signal changes.
    pub value_fn: Option<ReactiveString>,
    /// Callback when input value changes.
    pub oninput: Option<InputCallback>,
    /// Callback when the typed gesture commits (focus leaves the input after a
    /// modification, or Enter) — HTML `change` semantics, receives the final
    /// value. Fires only if the value changed since focus (issue #226).
    pub onchange: Option<InputCallback>,
    /// Callback when Enter is pressed (form submission).
    pub onsubmit: Option<Callback>,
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
    /// The field's `autofocus` attribute: the field an opening `Popover`,
    /// `Modal` or `Drawer` moves the keyboard to (#2168), as `autofocus` does
    /// for a browser's `popover` and `<dialog>`. Mantine's `data-autofocus`.
    pub autofocus: bool,
}

impl std::fmt::Debug for TextInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextInput")
            .field("label", &self.label)
            .field("id", &self.id)
            .field("placeholder", &self.placeholder)
            .field("description", &self.description)
            .field("error", &self.error)
            .field("size", &self.size)
            .field("disabled", &self.disabled)
            .field("required", &self.required)
            .field("radius", &self.radius)
            .field("input_type", &self.input_type)
            .field("value", &self.value)
            .field("value_fn", &self.value_fn.as_ref().map(|_| "<reactive>"))
            .field("oninput", &self.oninput.as_ref().map(|_| "<callback>"))
            .field("onchange", &self.onchange.as_ref().map(|_| "<callback>"))
            .field("spellcheck", &self.spellcheck)
            .field("autocomplete", &self.autocomplete)
            .field("inputmode", &self.inputmode)
            .field("autofocus", &self.autofocus)
            .field("onsubmit", &self.onsubmit.as_ref().map(|_| "<callback>"))
            .finish()
    }
}

impl TextInput {
    /// Generate the CSS class string for this text input.
    pub fn class_string(&self) -> String {
        let mut classes = vec!["rinch-text-input"];

        // Size class
        let size: TextInputSize = if self.size.is_empty() {
            TextInputSize::default()
        } else {
            self.size.parse().unwrap_or_default()
        };
        classes.push(size.class_name());

        // Error state
        if !self.error.is_empty() {
            classes.push("rinch-text-input--error");
        }

        // Radius class (#457): lands on the wrapper, and the stylesheet carries
        // it down to the field — which is the box with the border.
        let radius_cls = crate::class_utils::radius_class("rinch-text-input", &self.radius);
        classes.extend(radius_cls.as_deref());

        classes.join(" ")
    }
}

impl Component for TextInput {
    fn render(&self, __scope: &mut RenderScope, _children: &[NodeHandle]) -> NodeHandle {
        let container = rinch_macros::rsx! { div { class: "rinch-text-input" } };
        container.set_attribute("class", &self.class_string());

        // Label element
        let ids = crate::field_ids::FieldIds::new(&self.id);
        let mut label_node = None;
        if !self.label.is_empty() {
            let label_text = &self.label;
            let label =
                rinch_macros::rsx! { label { class: "rinch-text-input__label", {label_text} } };

            if self.required {
                let required_span =
                    rinch_macros::rsx! { span { class: "rinch-text-input__required", "*" } };
                // The asterisk is drawn for the eye; the field says it is required
                // itself (`required`), so a screen reader does not read "star".
                required_span.set_attribute("aria-hidden", "true");
                label.append_child(&required_span);
            }

            container.append_child(&label);
            label_node = Some(label);
        }

        // Input element
        let input_type = if self.input_type.is_empty() {
            "text"
        } else {
            &self.input_type
        };
        let input = rinch_macros::rsx! { input { class: "rinch-text-input__input" } };
        if let Some(on) = self.spellcheck {
            input.set_attribute("spellcheck", if on { "true" } else { "false" });
        }
        input.set_attribute("type", input_type);
        crate::entry_attrs::write_entry_hints(&input, &self.autocomplete, &self.inputmode);

        if !self.placeholder.is_empty() {
            input.set_attribute("placeholder", &self.placeholder);
        }

        // Reactive value binding
        if let Some(ref value_fn) = self.value_fn {
            // Written now and on every change — minus the echo of the user's
            // own keystroke, which the field already shows (#238).
            crate::value_binding::bind_value_fn(__scope, &input, value_fn);
        } else if !self.value.is_empty() {
            input.set_attribute("value", &self.value);
        }

        if self.disabled {
            input.set_attribute("disabled", "");
        }
        if self.autofocus {
            input.set_attribute("autofocus", "");
        }
        if self.required {
            input.set_attribute("required", "");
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
            input.set_attribute("data-oninput", &handler_id.to_string());
        }

        // Change handler — the commit boundary (issue #226)
        if let Some(callback) = &self.onchange {
            let callback = callback.clone();
            let handler_id = __scope.register_input_handler(move |value| {
                callback.invoke(value);
            });
            input.set_attribute("data-onchange", &handler_id.to_string());
        }

        // Submit handler (Enter key)
        crate::entry_attrs::bind_submit(__scope, &input, &self.onsubmit);

        container.append_child(&input);

        // Description element
        let mut desc_node = None;
        if !self.description.is_empty() {
            let desc = &self.description;
            let desc_div =
                rinch_macros::rsx! { div { class: "rinch-text-input__description", {desc} } };
            container.append_child(&desc_div);
            desc_node = Some(desc_div);
        }

        // Error element
        let mut err_node = None;
        if !self.error.is_empty() {
            let err = &self.error;
            let err_div = rinch_macros::rsx! { div { class: "rinch-text-input__error", {err} } };
            container.append_child(&err_div);
            err_node = Some(err_div);
        }

        // The label names the field (#2034).
        ids.wire(
            &input,
            true,
            label_node.as_ref(),
            desc_node.as_ref(),
            err_node.as_ref(),
        );

        container
    }
}
