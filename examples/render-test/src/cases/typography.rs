//! Typography fixtures: titles, text, code, kbd, highlight, blockquote, anchor.

use rinch::prelude::*;

#[component]
pub(super) fn test_title_levels() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "xs",
                Title { order: 1, "Heading 1" }
                Title { order: 2, "Heading 2" }
                Title { order: 3, "Heading 3" }
                Title { order: 4, "Heading 4" }
                Title { order: 5, "Heading 5" }
                Title { order: 6, "Heading 6" }
            }
        }
    }
}

#[component]
pub(super) fn test_text_sizes() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "xs",
                Text { size: "xs", "Extra Small Text (xs)" }
                Text { size: "sm", "Small Text (sm)" }
                Text { size: "md", "Medium Text (md)" }
                Text { size: "lg", "Large Text (lg)" }
                Text { size: "xl", "Extra Large Text (xl)" }
            }
        }
    }
}

#[component]
pub(super) fn test_text_weights() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "xs",
                Text { weight: "400", "Normal (400)" }
                Text { weight: "500", "Medium (500)" }
                Text { weight: "600", "Semibold (600)" }
                Text { weight: "700", "Bold (700)" }
                Text { weight: "900", "Black (900)" }
            }
        }
    }
}

#[component]
pub(super) fn test_text_colors() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "xs",
                Group { gap: "md",
                    Text { color: "blue", "Blue" }
                    Text { color: "cyan", "Cyan" }
                    Text { color: "teal", "Teal" }
                    Text { color: "green", "Green" }
                    Text { color: "red", "Red" }
                }
                Group { gap: "md",
                    Text { color: "orange", "Orange" }
                    Text { color: "yellow", "Yellow" }
                    Text { color: "violet", "Violet" }
                    Text { color: "dimmed", "Dimmed" }
                    Text { color: "grape", "Grape" }
                }
            }
        }
    }
}

#[component]
pub(super) fn test_text_align() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "xs",
                Text { align: "left", "Left aligned text" }
                Text { align: "center", "Center aligned text" }
                Text { align: "right", "Right aligned text" }
            }
        }
    }
}

#[component]
pub(super) fn test_code_variants() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "sm",
                Group { gap: "sm",
                    Text { "Inline: " }
                    Code { "let x = 42;" }
                }
                Code { block: true, "fn main() {\n    println!(\"Hello\");\n}" }
                Code { color: "blue", "blue code" }
                Code { color: "red", "red code" }
            }
        }
    }
}

#[component]
pub(super) fn test_kbd_variants() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "sm",
                Kbd { "Ctrl" }
                Kbd { "+" }
                Kbd { "C" }
                Kbd { "Shift" }
                Kbd { "Cmd" }
                Kbd { "Enter" }
            }
        }
    }
}

#[component]
pub(super) fn test_highlight_colors() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "md",
                Highlight { highlight: "default", "Default highlight" }
                Highlight { highlight: "yellow", color: "yellow", "Yellow highlight" }
                Highlight { highlight: "cyan", color: "cyan", "Cyan highlight" }
                Highlight { highlight: "pink", color: "pink", "Pink highlight" }
            }
        }
    }
}

#[component]
pub(super) fn test_blockquote() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Stack { gap: "md",
                Blockquote { cite: "— Author",
                    "Life is what happens when you're busy making other plans."
                }
                Blockquote { color: "green", cite: "— Scientist",
                    "The important thing is not to stop questioning."
                }
            }
        }
    }
}

#[component]
pub(super) fn test_anchor() -> NodeHandle {
    rsx! {
        div { style: "padding: 12px; background: white;",
            Group { gap: "md",
                Anchor { href: "#", "Default link" }
                Anchor { href: "#", size: "sm", "Small link" }
                Anchor { href: "#", size: "lg", "Large link" }
            }
        }
    }
}
