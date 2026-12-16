//! Overlay fixtures, rendered in their static states.

use rinch::prelude::*;

#[component]
pub(super) fn test_tooltip_positions() -> NodeHandle {
    rsx! {
        div { style: "padding: 40px 12px; background: white;",
            Group { gap: "xl", justify: "center",
                Tooltip { label: "Top tooltip", position: "top",
                    Button { variant: "outline", "Top" }
                }
                Tooltip { label: "Right tooltip", position: "right",
                    Button { variant: "outline", "Right" }
                }
                Tooltip { label: "Bottom tooltip", position: "bottom",
                    Button { variant: "outline", "Bottom" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_modal_static() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white; position: relative;",
            // Render a modal-like structure statically
            div { style: "background: rgba(0,0,0,0.5); padding: 40px; border-radius: 8px;",
                div { style: "background: white; padding: 20px; border-radius: 8px; max-width: 500px;",
                    Stack { gap: "md",
                        Title { order: 3, "Modal Title" }
                        Text { size: "sm", "This is the modal body content. It demonstrates how a modal looks when rendered." }
                        Group { justify: "flex-end",
                            Button { variant: "subtle", "Cancel" }
                            Button { variant: "filled", "Confirm" }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_loading_overlay() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            div { style: "position: relative; height: 160px;",
                Stack { gap: "sm", p: "md",
                    Text { "Content behind overlay" }
                    Text { size: "sm", color: "dimmed", "This text should be dimmed by the overlay." }
                }
                LoadingOverlay { visible: true }
            }
        }
    }
}
