//! Form-input fixtures.

use rinch::prelude::*;

#[component]
pub(super) fn test_text_input_states() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                TextInput { label: "Username", placeholder: "Enter username" }
                TextInput { label: "Email", placeholder: "name@example.com", description: "We'll never share your email" }
                TextInput { label: "Error field", error: "This field is required" }
                TextInput { label: "Disabled", placeholder: "Cannot edit", disabled: true }
            }
        }
    }
}

#[component]
pub(super) fn test_text_input_sizes() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                TextInput { label: "XS", size: "xs", placeholder: "Extra small" }
                TextInput { label: "SM", size: "sm", placeholder: "Small" }
                TextInput { label: "MD", size: "md", placeholder: "Medium" }
                TextInput { label: "LG", size: "lg", placeholder: "Large" }
            }
        }
    }
}

#[component]
pub(super) fn test_textarea() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Textarea { label: "Comment", placeholder: "Write a comment...", description: "Markdown supported" }
                Textarea { label: "Error", error: "Too short" }
            }
        }
    }
}

#[component]
pub(super) fn test_password_input() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                PasswordInput { label: "Password", placeholder: "Enter password" }
            }
        }
    }
}

#[component]
pub(super) fn test_number_input() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                NumberInput { label: "Quantity", placeholder: "0", min: 0.0, max: 100.0, step: 1.0 }
                NumberInput { label: "Price", placeholder: "0.00", min: 0.0, step: 0.01 }
            }
        }
    }
}

#[component]
pub(super) fn test_checkbox_states() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Checkbox { label: "Unchecked" }
                Checkbox { label: "Checked", checked: true }
                Checkbox { label: "Disabled unchecked", disabled: true }
                Checkbox { label: "Disabled checked", checked: true, disabled: true }
                Checkbox { label: "Indeterminate", indeterminate: true }
            }
        }
    }
}

#[component]
pub(super) fn test_checkbox_sizes() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "lg",
                Checkbox { label: "XS", size: "xs", checked: true }
                Checkbox { label: "SM", size: "sm", checked: true }
                Checkbox { label: "MD", size: "md", checked: true }
                Checkbox { label: "LG", size: "lg", checked: true }
            }
        }
    }
}

#[component]
pub(super) fn test_switch_states() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Switch { label: "Off" }
                Switch { label: "On", checked: true }
                Switch { label: "Disabled off", disabled: true }
                Switch { label: "Disabled on", checked: true, disabled: true }
            }
        }
    }
}

#[component]
pub(super) fn test_switch_sizes() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "lg",
                Switch { label: "XS", size: "xs", checked: true }
                Switch { label: "SM", size: "sm", checked: true }
                Switch { label: "MD", size: "md", checked: true }
                Switch { label: "LG", size: "lg", checked: true }
            }
        }
    }
}

#[component]
pub(super) fn test_radio_group() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            RadioGroup { label: "Select a plan", description: "Choose your subscription",
                Stack { gap: "xs",
                    Radio { name: "plan", value: "free", label: "Free" }
                    Radio { name: "plan", value: "pro", label: "Pro", checked: true }
                    Radio { name: "plan", value: "enterprise", label: "Enterprise" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_slider_basic() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "md",
                Slider { min: 0.0, max: 100.0, value: 40.0, label: "Volume" }
                Slider { min: 0.0, max: 100.0, value: 70.0, color: "orange", label: "Brightness" }
            }
        }
    }
}

#[component]
pub(super) fn test_select_basic() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Select { label: "Framework", placeholder: "Pick one" }
                Select { label: "Disabled", placeholder: "Cannot change", disabled: true }
            }
        }
    }
}

#[component]
pub(super) fn test_color_swatch() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm",
                ColorSwatch { color: "#228be6", size: "30px" }
                ColorSwatch { color: "#40c057", size: "30px" }
                ColorSwatch { color: "#fab005", size: "30px" }
                ColorSwatch { color: "#fa5252", size: "30px" }
                ColorSwatch { color: "#7950f2", size: "30px" }
                ColorSwatch { color: "rgba(0,0,0,0.5)", size: "30px" }
                ColorSwatch { color: "#228be6", size: "30px", radius: "xl" }
            }
        }
    }
}
