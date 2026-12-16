//! Button and action-icon fixtures.

use rinch::prelude::*;

#[component]
pub(super) fn test_button_variants() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm",
                Button { variant: "filled", "Filled" }
                Button { variant: "light", "Light" }
                Button { variant: "outline", "Outline" }
                Button { variant: "subtle", "Subtle" }
                Button { variant: "default", "Default" }
            }
        }
    }
}

#[component]
pub(super) fn test_button_sizes() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm", align: "center",
                Button { size: "xs", "XS" }
                Button { size: "sm", "SM" }
                Button { size: "md", "MD" }
                Button { size: "lg", "LG" }
                Button { size: "xl", "XL" }
            }
        }
    }
}

#[component]
pub(super) fn test_button_colors() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "xs",
                Group { gap: "xs",
                    Button { variant: "filled", color: "blue", "Blue" }
                    Button { variant: "filled", color: "cyan", "Cyan" }
                    Button { variant: "filled", color: "teal", "Teal" }
                    Button { variant: "filled", color: "green", "Green" }
                    Button { variant: "filled", color: "lime", "Lime" }
                    Button { variant: "filled", color: "yellow", "Yellow" }
                }
                Group { gap: "xs",
                    Button { variant: "filled", color: "orange", "Orange" }
                    Button { variant: "filled", color: "red", "Red" }
                    Button { variant: "filled", color: "pink", "Pink" }
                    Button { variant: "filled", color: "grape", "Grape" }
                    Button { variant: "filled", color: "violet", "Violet" }
                    Button { variant: "filled", color: "indigo", "Indigo" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_button_radius() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm",
                Button { radius: "xs", "Sharp" }
                Button { radius: "sm", "SM" }
                Button { radius: "md", "MD" }
                Button { radius: "lg", "LG" }
                Button { radius: "xl", "Pill" }
            }
        }
    }
}

#[component]
pub(super) fn test_button_states() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm",
                Button { disabled: true, "Disabled" }
                Button { variant: "outline", disabled: true, "Disabled Outline" }
                Button { loading: true, "Loading" }
                Button { variant: "light", loading: true, "Loading Light" }
            }
        }
    }
}

#[component]
pub(super) fn test_button_full_width() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "xs",
                Button { full_width: true, variant: "filled", "Full Width Filled" }
                Button { full_width: true, variant: "outline", "Full Width Outline" }
                Button { full_width: true, variant: "light", "Full Width Light" }
                Button { full_width: true, variant: "subtle", "Full Width Subtle" }
            }
        }
    }
}

#[component]
pub(super) fn test_action_icon_variants() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm",
                ActionIcon { variant: "filled" }
                ActionIcon { variant: "light" }
                ActionIcon { variant: "outline" }
                ActionIcon { variant: "subtle" }
                ActionIcon { variant: "default" }
                ActionIcon { variant: "filled", color: "red" }
                ActionIcon { variant: "filled", color: "green" }
                ActionIcon { variant: "filled", disabled: true }
            }
        }
    }
}

#[component]
pub(super) fn test_close_button() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm",
                CloseButton {}
                CloseButton { size: "sm" }
                CloseButton { size: "lg" }
                CloseButton { disabled: true }
            }
        }
    }
}
